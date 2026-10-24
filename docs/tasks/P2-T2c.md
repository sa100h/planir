# P2-T2c · единая обёртка ошибок тела запроса

Карта `t_6dbe006d` (роль — исполнитель), ветка `planner/t_6dbe006d-p2-t2c`,
база — `main` после P2-T2b (`1e956a6`, слит в ветку коммитом `43f55fb`).

Карту выполнил координатор: три рана воркера сожгли около 1,7 ч (две стены `507`
на загрузке модели и таймаут 1 ч при большом контексте) и не оставили в ветке ни
одного коммита, а карта лежит на критичном пути запуска. Работа сделана в том же
worktree `.worktrees/t_6dbe006d`.

**Итог:** отказы разбора тела приведены к общей обёртке
`{"error":{"code","message"}}` на всех маршрутах с JSON-телом; успешные ответы и
существующие доменные коды не изменились.

## Что было и что стало

Один общий экстрактор `src/http/reject.rs::JsonBody<T>` заменил `axum::Json` в
местах приёма тела. Было: axum отдавал **свой текст** (`Failed to deserialize…`,
`Expected request with Content-Type: application/json`) — клиент
(`web/src/api.js`) видел `code: "http_400"` и пустое `message`, потому что
структурного `error` в теле не было.

| Маршрут | Тело | Стало после карты |
|---|---|---|
| `POST   /api/v1/tasks` | `CreateTaskRequest` | сломанный JSON → 400 `malformed_body`; нет `title`/`status` или тип не тот → 422 `bad_request`; не `application/json` → 415 `unsupported_media_type` |
| `PUT    /api/v1/tasks/{id}` | `UpdateTaskRequest` | то же |
| `PATCH  /api/v1/tasks/{id}/status` | `StatusChangeRequest` | то же |
| `PUT    /api/v1/me` | `SettingsUpdate` | то же |
| `POST   /api/v1/calendars` | `CreateCalendarRequest` | то же |
| `POST   /api/v1/confirmations/{id}/fields` | `FieldsUpdate` | то же |
| `POST   /api/v1/voice` | multipart | отказ разбора тела (чужой `Content-Type` или нет `boundary`) → 415 `unsupported_media_type` в общей обёртке. **Было:** текст axum «Invalid `boundary` for `multipart/form-data` request» со статусом 400 — то есть статус изменился 400 → 415, тело — с текста на обёртку. Доменные отказы voice (`Malformed`, `AudioRejected`) как и раньше проходят обёртку |
| `POST   /webhook/telegram` | сырые байты | без изменений: `Malformed` был и раньше (P3-T1) |

Успешные ответы (201/200/204 и их тела) не менялись: обёртка стоит только на входе,
`axum::Json` в ответах остался прежним.

## Как сделано

- `src/http/reject.rs` — новый модуль: `JsonBody<T>` (`FromRequest`, отказ —
  `AppError`) и `map_rejection`: `JsonDataError` → 422 `bad_request`,
  `JsonSyntaxError`/`BytesRejection` → 400 `malformed_body`,
  `MissingJsonContentType` → 415.
- `src/error.rs` — новый вариант `AppError::UnsupportedMediaType(String)`: 415,
  код `unsupported_media_type`, публичное сообщение «тело запроса должно быть в
  формате JSON»; текст отказа уходит только в лог (`tracing::warn!`), как у
  `Malformed`.
- Четыре файла маршрутов (`tasks.rs`, `me.rs`, `calendars.rs`,
  `confirmations.rs`) — шесть мест приёма тела переведены на `JsonBody`.
  `axum::Json` в них остался для ответов.
- `web/src/api.js` править не потребовалось: он читает `error.code`/`error.message`
  из общей обёртки, а без структурного `error` подставлял `http_<status>` —
  теперь код приходит с сервера.

## Тесты

`tests/tasks_api.rs::body_rejections_use_common_error_wrapper` (живой PostgreSQL,
роутер приложения, валидный `initData`):

- сломанный JSON → 400 `malformed_body` и непустое `error.message`;
- нет `title` → 422 `bad_request`;
- `text/plain` с валидным JSON → 415 `unsupported_media_type`;
- `application/json; charset=utf-8` → 201 (положительный контроль: параметр
  `Content-Type` отказом не считается);
- тот же контракт на втором маршруте с телом (`PUT /api/v1/me`) → 400
  `malformed_body`.

## Гейты (мой прогон)

```text
$ cargo fmt --check
FMT_EXIT=0

$ cargo clippy --all-targets -j2 -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3m 08s
warning: the following packages contain code that will be rejected by a future version
of Rust: proc-macro-error2 v2.0.1      # предсуществующее, не наше

$ DATABASE_URL="$DATABASE_URL" REDIS_URL="$REDIS_URL" cargo test --workspace --no-fail-fast -- --test-threads=2
TEST_EXIT=0
наборов: 35 | passed: 484 | failed: 0
test body_rejections_use_common_error_wrapper ... ok
```

### Два замечания к прогонам

- **Первый прогон тестов был красным: 16 падений, все — `Error:
  VersionMissing(20261017000000)`.** Не из-за правки: ветка была отрезана от
  `main` до мержа P2-T2b, а на стенде миграция `20261017000000_tasks_fts.sql` уже
  применена — sqlx отказывается работать, пока файла нет в каталоге ветки. Лечится
  слиянием `main` в ветку, а не откатом БД; после слияния прогон зелёный.
- **Ветка слита с `main` (`1e956a6`) перед пушем**: коммит `32da9fa` плюс мерж
  `43f55fb`. Это не «правки за компанию»: без миграции P2-T2b гейт `test` красный
  на любом маршруте.

## Ограничения и что не сделано

- Тело задачи (дальнейшая проверка) не менялось: null-семантика
  (`description`/`dueAt` снимаются, `title`/`tags`/`priority` — нет) и
  `count_by_user` из хвоста P2-T2 не тронуты.
- Сообщение 422 на схему — общее (`запрос отклонён валидацией`), без карты полей:
  карту полей отдаёт доменная валидация (`error.fields`), а `serde`-отказ полей не
  сообщает. Если клиенту нужен разбор «какое поле», это отдельная карта.
- **Отказ по лимиту размера тела (128 КБ) обёртку получает не всегда** (находка 2
  ревью `t_694ea05f`, проверено мной): если `Content-Length` больше лимита,
  `RequestBodyLimitLayer` (`src/http/mod.rs`) отдаёт свой текстовый 413 **до**
  экстрактора — структурного `error.code` такой ответ не получает (было и на
  `main`). В обёртку попадает только тело без известной длины (chunked): там
  работает ветка `BytesRejection` → 400 `malformed_body`. Отдельный код
  `payload_too_large` не вводился — это смена поведения слоя лимита, а не карты;
  описано в доккомментарии `src/http/reject.rs`.
- Тест написан в `tests/tasks_api.rs`, а не отдельным файлом: там уже есть
  харнесс (роутер + живой PostgreSQL + подписанный `initData`), а `Harness::call`
  всегда шлёт валидный JSON — для сырых тел в тесте добавлен локальный помощник
  `raw`.
