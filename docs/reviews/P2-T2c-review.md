# Ревью P2-T2c · единая обёртка ошибок тела запроса

Вердикт: **ядро карты работает и воспроизведено, но критерий «применено
единообразно ко ВСЕМ маршрутам с телом» не выполнен — нужны правки
(находка 1, маршрут `POST /api/v1/voice` пропущен) и правка документации
(находка 2, отказ по лимиту тела). Находок 4, блокирующих дефектов в
изменённом коде нет.**

Проверенный head — `3a6f08e35def915634beef7cceaeec04e3cbf8c8`
(`origin/planner/t_6dbe006d-p2-t2c`, единственная ветка карты на origin;
в ветке есть мерж `main` коммитом `43f55fb`).
Гейты на этом head: fmt 0, clippy 0, `cargo test --workspace` — 35 наборов /
484 passed / 0 failed / 0 ignored (числа отчёта исполнителя совпали с моим
прогоном до единицы).

Ревью выполнено повторным исполнением: свежий worktree
`.worktrees/t_694ea05f-rev` (detached на `3a6f08e`) для гейтов и для пробы,
плюс тот же worktree на `main` (`1e956a6`) для обратного контроля.
Проба — свой файл `tests/zz_review_probe_p2t2c.rs` (45 случаев: успешные
ответы, доменные ошибки, отказы разбора тела на четырёх маршрутах, лимит
тела, chunked-тело неизвестной длины, минимальный роутер `JsonBody` +
`RequestBodyLimitLayer`), построенный на живом PostgreSQL и настоящем роутере
приложения; выводы нормализованы (UUID/метки времени → плейсхолдеры) и
сравнены между ревизиями. Файл пробы после замера удалён, в ветке его нет.

## Что проверено и каким выводом

Отдельно про формат тела, который называет карта: и моя карта, и карта приёмщика
ожидают `{"error": {"code","status","reason"}}`. Фактический контракт проекта
другой и другим быть не должен — `{"error": {"code","message"}}` плюс
`fields` у `validation_failed` и `consentUrl` у 403 (`src/error.rs:217-231`,
разбирается клиентом в `web/src/api.js:126-132`). Карта требовала «тот же
формат, что у доменных ошибок» — это и выполнено; расхождение в тексте карт
(«status/reason») считаю опечаткой карт, а не дефектом кода. Приёмщику не нужно
искать поля `status`/`reason` в ответах — их в проекте не было и нет.

| # | Проверка | Команда / способ | Вывод |
|---|---|---|---|
| 1 | Состав диффа | `git diff --stat origin/main...3a6f08e` | 9 файлов, лишнего нет: `src/http/reject.rs` (+66, новый), `src/error.rs` (+12), `src/http/mod.rs` (+3/−1), `src/http/routes/tasks.rs` (+6/−3), `me.rs` (+2/−1), `calendars.rs` (+2/−1), `confirmations.rs` (+2/−1), `tests/tasks_api.rs` (+127), `docs/tasks/P2-T2c.md` (+108). `Cargo.lock`/`Cargo.toml` не тронуты, `src/tasks/**` не тронут |
| 2 | Формат | `cargo fmt --check` | exit 0 |
| 3 | Линт | `cargo clippy --all-targets -j2 -- -D warnings` | exit 0 (3m08s у исполнителя, 40s у меня — кэш общий), единственное замечание — предсуществующее `proc-macro-error2 v2.0.1` (future-incompat), как и в `main` |
| 4 | Испытания | `DATABASE_URL=… cargo test --workspace --no-fail-fast -- --test-threads=2` | exit 0: **35 наборов / 484 passed / 0 failed / 0 ignored**, `test body_rejections_use_common_error_wrapper ... ok`. Ни одной строки `[пропуск]` — значит стенд был живой и новые проверки реально исполнялись, а не пропустились |
| 5 | Все места приёма JSON-тела | `search_files 'Json<\|JsonBody<'` по `src/http` | ровно шесть обработчиков переведены на `JsonBody`: `tasks.rs:99,164,217`, `me.rs:81`, `calendars.rs:92`, `confirmations.rs:229`. `axum::Json` в этих файлах остался только для **ответов** — успешные ответы не менялись по построению |
| 6 | Почему «шесть мест» = все | перебор маршрутов с телом | других `Json`-приёмников в `src/http` нет: `webhook.rs` читает сырые байты через `to_bytes` и сам отдаёт `AppError::Malformed` (было и раньше), `voice.rs` берёт `Multipart` напрямую — он и оказался пропущен (находка 1) |
| 7 | Тело ошибки 400 | проба, `POST /api/v1/tasks` с `{"title": ` | `400` `application/json` `{"error":{"code":"malformed_body","message":"некорректное тело запроса"}}`; на `main` — `400 text/plain` «Failed to parse the request body as JSON: title: EOF while parsing…» |
| 8 | Тело ошибки 422 (нет `title`) | проба, `{"status":"todo"}` | `422` `{"error":{"code":"bad_request","message":"запрос отклонён валидацией"}}`; на `main` — `422 text/plain` axum (проверено и с `title: null`, и с неверным типом `priority: "высокий"`, и на `PATCH …/status` со статусом-строкой) |
| 9 | Тело ошибки 415 | проба, `Content-Type: text/plain` и запрос вовсе без `Content-Type` | `415` `{"error":{"code":"unsupported_media_type","message":"тело запроса должно быть в формате JSON"}}` в обоих случаях; на `main` — `415 text/plain` «Expected request with `Content-Type: application/json`». Код статуса не изменился, изменилось только тело |
| 10 | Положительный контроль | `application/json; charset=utf-8` + валидное тело; `PUT /api/v1/me` с пустым `{}`; `GET`/`PATCH`/`DELETE` | `201 Created` с прежним телом задачи; `200` профиля; параметр `charset` отказом не считается |
| 11 | Обратный контроль (успешные ответы и доменные коды) | та же проба на `main` и на `3a6f08e`, нормализованный `diff` 45 случаев | изменились **только** случаи отказа разбора тела (13 строк: 400/415/422 на tasks, me, calendars, confirmations и oversized-chunked). Побайтово совпали: `POST /tasks` 201, `GET /tasks` 200 (список+курсор), `PUT /tasks/{id}` 200, `PATCH …/status` 200, `GET /tasks/{uuid}` → `404 not_found`, `GET /me`/`PUT /me` 200, `PUT /me` с `tzOffsetMinutes: 9999` → `422 bad_request`, `POST /calendars` с пустыми полями → `422 validation_failed` + `error.fields` (4 поля), `GET /calendars` 200, `confirmations/{id}/fields` с пустым `text` → `400 malformed_body`, `GET /tasks` без согласия → `403 forbidden` + `consentUrl: "/privacy-policy"`, `GET /tasks?limit=abc` → `422 validation_failed` + `fields.limit` |
| 12 | Не тронуто зафиксированное поведение: null-семантика | проба на обеих ревизиях | `PATCH/PUT /tasks/{id}` с `{"description":null,"dueAt":null}` → `200`, `description: null`, `dueAt: null` (поле снято); с `{"title":null,"tags":null,"priority":null}` → `200`, `title`/`tags`/`priority` **не изменились**. Результаты на ревизии и на `main` идентичны |
| 13 | `count_by_user` не тронут | `grep` + дифф | функция на месте (`src/tasks/repo.rs:449`, реэкспорт `src/tasks/mod.rs:24`, используется в `tests/task_domain.rs:582`), `src/tasks/**` в диффе отсутствует |
| 14 | Клиент не требует правок | чтение `web/src/api.js:120-135` | клиент читает `payload.error.code/message/fields/consentUrl`, фоллбек — `http_<status>` и пустое `message`. Утверждение отчёта верно: обёртка приходит в том виде, который клиент уже разбирает |
| 15 | Веб-тесты | `node --test web/test/` | 53 passed / 0 failed (`api.js` не менялся, регресса нет) |
| 16 | Механизм маппинга отказов | своя проба на минимальном роутере (`JsonBody` + `RequestBodyLimitLayer(1 КБ)`) | known-length oversize → `413 text/plain` от слоя лимита (до экстрактора); chunked oversize → `400` в общей обёртке (сработала ветка `BytesRejection`). Оба наблюдения повторены на полном приложении |

Ключевые замеры:

```text
# ревизия 3a6f08e                                  # main 1e956a6
T1 malformed JSON     400 {"error":{code:malformed_body}}    400 text/plain «Failed to parse…»
T2 Content-Type text  415 {"error":{code:unsupported_media_type}}  415 text/plain «Expected request with…»
T5 нет title          422 {"error":{code:bad_request}}       422 text/plain «Failed to deserialize…»
T20 тело 200 КБ (Content-Length)   413 text/plain «length limit exceeded»   ← то же на main
CH2 тело 200 КБ (chunked)          400 {"error":{code:malformed_body}}      413 text/plain «Failed to buffer…»
V1 voice, Content-Type: application/json  400 text/plain «Invalid `boundary` for `multipart/form-data`»  ← то же на main
T11 {"description":null,"dueAt":null}  200, поля сняты            ← то же на main
T12 {"title":null,"tags":null,"priority":null}  200, поля не изменились   ← то же на main
```

## Находки

1. **(обязательная, критерий приёмки «применено ко всем маршрутам с телом» не
   выполнен) `POST /api/v1/voice` остался с текстом axum.**
   `src/http/routes/voice.rs:59` принимает `multipart: Multipart` напрямую,
   поэтому отказ **экстрактора** (чужой `Content-Type`, нет `boundary`) уходит
   мимо общей обёртки — замерено, на обеих ревизиях одинаково:

   ```text
   POST /api/v1/voice, Content-Type: application/json   → 400, ct=text/plain, «Invalid `boundary` for `multipart/form-data` request»
   POST /api/v1/voice, Content-Type: multipart/form-data (без boundary) → то же
   POST /api/v1/voice, без Content-Type                → то же
   ```

   Важно, почему это не «придирка»: клиент (`web/src/api.js:126-132`) на такое
   тело покажет `code: "http_400"` и **пустое** `message` — ровно тот симптом,
   ради которого карта и заводилась («клиент видел `code: "http_400"` и пустое
   `message`» пишет и отчёт исполнителя). В карте `voice` прямо назван в списке
   маршрутов с телом, отчёт же помечает его как «без изменений» — это и есть
   пропущенный маршрут. Доменные отказы voice (`Malformed`, `AudioRejected`)
   обёртку и правда проходят — мимо идут только отказы разбора тела.
   Что сделать: свой экстрактор по образцу `JsonBody` (`MultipartRejection:
   MissingMultipartContentType`/`MissingBoundary` → `AppError::Unsupported →
   MediaType`, остальное → `Malformed`) либо снять с `Multipart` приём тела в
   обработчике и вызвать `AppError`… но лучше отдельный тип-обёртка, чтобы
   правило было одно на входе. Тест: тот же контракт на `POST /api/v1/voice`.

2. **(обязательная правка документации/отчёта) Отказ по лимиту тела (128 КБ)
   обёртку не получает в обычном случае.**
   `src/http/reject.rs:15` обещает «тело не прочитано (обрыв связи, **лимит
   размера**) → 400 `malformed_body`», отчёт повторяет это в «Ограничениях».
   Замерено на обеих ревизиях:

   ```text
   POST /api/v1/tasks, тело 200 КБ с Content-Length → 413 text/plain «length limit exceeded»   (на main то же)
   POST /api/v1/tasks, тело 200 КБ chunked          → 400 {"error":{code:"malformed_body"}}    (на main 413 text/plain)
   ```

   Причина: `RequestBodyLimitLayer` (`src/http/mod.rs:100`) видит `Content-Length`
   > лимита и отдаёт свой текстовый 413 **до** экстрактора — при `JsonBody` до
   `map_rejection` дело не доходит; ветка `BytesRejection` работает только при
   неизвестной длине. То есть половина утверждения неверна, и клиент с обычным
   `Content-Length` структурной ошибки не получает (`http_413`, пустое
   `message`). Что сделать: либо описать это как известное ограничение в
   доккомментарии `reject.rs` и в отчёте (быстрее), либо обернуть и этот случай
   (отдельный код, например `payload_too_large`, вместо текста слоя).
   Текущая строчка таблицы вводит в заблуждение следующего читателя.

3. **(наблюдение про среду, не вина исполнителя; риск для гейтов всех карт)
   Общий `CARGO_TARGET_DIR` даёт сборку чужого чекаута.**
   Карты проекта собирают в `/home/dev/projects/planner/target`
   (`NOTES-CARD.md`, «Правила прогона»). Cargo переиспользует там одну и ту же
   единицу сборки `plannir` для разных worktree, поэтому ревизия кода в
   собранном артефакте зависит от того, кто собирал последним. Я это поймал
   дважды: в ревью-копии получил `error[E0433]: cannot find `reject` in `http``
   (то есть линковалась библиотека из соседнего чекаута на `main`) и «413
   вместо 400» в замерах; после `touch src/lib.rs` (заставляющего пересобрать
   библиотеку из текущих исходников) — ожидаемые 400 и успешная компиляция.
   Практический вывод: «зелёные гейты» и любые замеры могут относиться к
   другому коду. Рекомендация координатору: в картах перед прогоном делать
   `touch src/lib.rs` (или `cargo clean -p plannir`) и добавлять в пробы
   дискриминатор, отличающий ревизию (у меня им были случаи 400/422/415 —
   в этой ветке они обёрнуты, в `main` — текстом). В идеале — свой
   `target` на worktree, но на 13 ГБ свободного места это уже впритык.

4. **(мелкое, качество испытаний) Предъявленный тест не защищает от находки 1.**
   `tests/tasks_api.rs::body_rejections_use_common_error_wrapper` покрывает
   ровно один маршрут на каждый класс отказа и **не трогает** ни `voice`, ни
   лимит тела; кроме того он молча завершается `Ok(())`, если PostgreSQL
   недоступен (`live_app()` → `None`) — как и остальные испытания файла
   (соглашение проекта, не нарушение, но зелёный прогон без стенда о контракте
   не говорит ничего). Достаточно добавить в него один блок про voice
   (после находки 1) и, при желании, блок про 413/лимит.

## Чего не удалось проверить

- **Обрыв связи на середине тела** (недописанное тело, «тело не прочитано») —
  воспроизводил только превышение лимита в двух формах (Content-Length и
  chunked). Отдельного кода «слишком большое тело» в карте и не планировалось.
- **CI на self-hosted раннере** (`~/actions-runner`, минуты GitHub исчерпаны) —
  вне рамок карты, мерж и CI — за координатором.
- **Нагрузочный прогон** (`tests/load/checks.js`) не запускал; его ожидание
  «тело 200 КБ → 413» согласуется с моим замером T20 (413 текстом), то есть
  находка 2 этому испытанию не противоречит.
- Точное число **иных** попыток улучшить `map_rejection` (например, `other =>
  Malformed` для будущих вариантов `JsonRejection`) не оценивал: это осознанный
  дефолт, кода не ломает.

## Служебное

- Ветка карты на origin содержит промежуточный коммит сторожа коммитов
  `1eb65ce «t_694ea05f: WIP сторожа коммитов — 1 file changed, 687 insertions»`,
  который зафиксировал **временный файл пробы этого ревью**
  (`tests/zz_review_probe_p2t2c.rs`). Моим следующим коммитом файл удалён; в
  итоговом дереве ветки его нет, в `main` он не попадёт. Отдельно стоит
  помнить: сторож коммитов пишет в ветку всё, что лежит в worktree, поэтому
  временные файлы лучше держать вне рабочего дерева.
- Рабочие площадки после ревью: `.worktrees/t_694ea05f-rev` (detached на
  `3a6f08e`) удалён, вложенный `target` не создавался, лишних копий репозитория
  и кэшей не осталось.
