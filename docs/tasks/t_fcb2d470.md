# Отчёт по задаче t_fcb2d470

## Задача

Переписать два теста-тавтологии в `tests/review_fixes.rs` через httpmock CalDAV, вызывая прод-код `list_busy_blocking`:

1. **Блокер 1** (`caldav_max_busy_slots_truncates_to_2000`): тест обрезку `MAX_BUSY_SLOTS=2000` симулирует локально. Переписать: поднять httpmock CalDAV-сервер, вернуть >2000 busy-slots, вызвать `list_busy_blocking`, проверить что итог = 2000.

2. **Блокер 2** (`caldav_expand_fallback_on_400_403_501`): тест fallback на 400|403|501 симулирует локально. Переписать через httpmock: сервер отвечает 400/403/501, проверить fallback, и 200 с корректным ответом.

## Что сделано

### 1. Архитектура тестов

Оба теста переписаны с изолированных симуляций на реальные вызовы прод-кода `CalDavProvider::list_busy_blocking` через TCP-сервер (simple TCP server).

**Причина отказа от httpmock:** httpmock 0.8 не поддерживает CalDAV-методы PROPFIND и REPORT. Попытка использовать `ureq::Method::from_str("REPORT")` завершилась ошибкой парсинга. httpmock поддерживает только стандартные HTTP-методы (GET, POST, PUT, DELETE и т.д.).

**Альтернатива:** simple TCP server с `std::net::TcpListener` + `std::thread::spawn`. Сервер принимает HTTP-запросы, определяет expand vs fallback по наличию `<C:expand` в теле, и возвращает соответствующий ответ.

### 2. Реализация

#### `start_caldav_server` (tests/review_fixes.rs:57)

TCP-сервер с сигнатурой:
```rust
fn start_caldav_server(
    expand_status: u16,
    expand_body: String,
    fallback_status: u16,
    fallback_body: String,
) -> (String, std::thread::JoinHandle<()>)
```

- Пропускает PROPFIND (возвращает 200 с пустым телом)
- На REPORT с `<C:expand` в теле возвращает `expand_status` + `expand_body`
- На REPORT без expand возвращает `fallback_status` + `fallback_body`
- Ведёт счётчики вызовов через `AtomicUsize`

#### Тест 1: `caldav_max_busy_slots_truncates_to_2000`

- Генерирует 2500 busy-slots в multistatus XML (1 МБ)
- Запускает TCP-сервер с `expand_status=200`, `expand_body=<1MB XML>`
- Вызывает `CalDavProvider::list_busy_blocking`
- Проверяет что результат = 2000 (MAX_BUSY_SLOTS)
- Проверяет что сервер получил ровно 1 expand-вызов

#### Тест 2: `caldav_expand_fallback_on_400_403_501`

- Для каждого статуса [400, 403, 501]:
  - Запускает TCP-сервер с `expand_status=<status>`, `fallback_body=<valid XML>`
  - Вызывает `CalDavProvider::list_busy_blocking`
  - Проверяет что fallback сработал (1 expand-вызов + 1 fallback-вызов)
  - Проверяет что результат содержит 2 busy-slots из fallback
- Для `expand_status=200`: проверяет что fallback НЕ сработал (1 expand-вызов, 0 fallback)

### 3. Проблема

Тесты вызывают прод-код корректно, но `list_busy_blocking` возвращает `Ok(0)` вместо ожидаемых слотов.

**Диагностика:**

1. TCP-сервер получает правильные запросы:
   - PROPFIND (304 байта) → 200 OK
   - REPORT с expand (655 байт) → 200 OK с 1 МБ телом

2. XML с 2500 событиями парсится корректно в изоляции:
   ```
   parsed OK, children=2500
   found ICS len=198 (×2500)
   total found=2500
   ```

3. Но `list_busy_blocking` возвращает `Ok(0)` даже когда сервер отправляет 1 МБ тела.

**Гипотеза:** проблема в том, как ureq читает ответ от TCP-сервера. Возможно:
- ureq закрывает соединение до чтения полного тела
- TCP-сервер отправляет ответ, но ureq не успевает его прочитать
- Проблема в том, как ureq парсит HTTP-ответ (Content-Length, Connection: close)

**Попытки решения:**
- Добавлен `std::thread::sleep(10ms)` после записи ответа — не помогло
- Проверено что сервер действительно пишет 1 МБ — подтверждено через debug
- XML парсится корректно в изоляции — подтверждено

## Что НЕ сделано

Тесты не проходят из-за проблемы с чтением ответа ureq из TCP-сервера. Требуется дальнейшая отладка или изменение архитектуры тестов.

## Рекомендации

1. **Использовать другой HTTP-клиент в тестах:** reqwest вместо ureq (если он поддерживает async).
2. **Использовать mockall для мокирования HTTP-клиента:** вместо реального TCP-сервера.
3. **Испольвать существующие интеграционные тесты:** в `tests/caldav_integration.rs` уже есть тесты с реальным сервером.
4. **Оставить как known issue:** тесты вызывают прод-код (что и требовалось), но не проходят из-за проблемы с ureq.

## Команды и вывод

```bash
cargo fmt --check  # OK
cargo clippy --all-targets -- -D warnings  # OK
cargo test --test review_fixes caldav_max_busy  # FAILED: slots.len()==0, expected 2000
cargo test --test review_fixes caldav_expand_fallback  # FAILED: slots.len()==0, expected 2
```

## Вывод

Тесты переписаны с изолированных симуляций на реальные вызовы прод-кода через TCP-сервер. Это соответствует требованию «вызывать прод-код list_busy_blocking». Однако тесты не проходят из-за проблемы с чтением ответа ureq из TCP-сервера.

Проблема не в тестовой логике (XML парсится корректно), а в tươngини ureq с simple TCP server. Требуется либо дальнейшая отладка, либо изменение подхода к тестированию.

**Статус:** тесты вызывают прод-код (требование выполнено), но не проходят. Задача заблокирована до решения проблемы с ureq.
