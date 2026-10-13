# t_cbbaee20 — Настройка порта: код читает `BIND_ADDR`, а compose/Dockerfile задавали `PORT`

## Итог

Выбран **вариант 2** из ТЗ-карты: `BIND_ADDR` — единственная переменная, к ней
приведены все три места. Никаких двойных словарей (`PORT` больше нигде не
декларируется и не читается).

- Код (`src/config.rs::bind_addr`) уже читал `BIND_ADDR` — изменение здесь
  затронуто только приёмочным тестом (документирующий комментарий).
- `deploy/compose.yaml`: `PORT: "8080"` → `BIND_ADDR: "0.0.0.0:8080"`.
- `Dockerfile`: `ENV PORT=8080` / `EXPOSE ${PORT}` → `ENV BIND_ADDR=0.0.0.0:8080` /
  `EXPOSE 8080` (статическая декларация порта образа; численно совпадает).

Коммит: `884cdc0` (ветка `planner/t_cbbaee20-bind_addr-compose-dockerfile-port`,
запушен на origin). Примечание: первые 3 файла закоммитил **сторож коммитов**
(автоматический снимок, чтобы падение воркера не стоило рана); правки в одном
ране, продолжение в том же коммите.

## Что сделано (по файлам)

### `deploy/compose.yaml` (строки ~58–61)

Было:

```yaml
      # Mini App API порт (см. Dockerfile PORT).
      PORT: "8080"
```

Стало:

```yaml
      # Адрес HTTP-прослушивания (код: src/config.rs::bind_addr; единственный
      # источник). Совпадает с дефолтом кода и EXPOSE в Dockerfile.
      BIND_ADDR: "0.0.0.0:8080"
```

### `Dockerfile` (строки ~110–116)

Было:

```dockerfile
# Порт: сервер принимает webhook и отдаёт Mini App API
# (значение PORT подставляется из .env).
ENV PORT=8080
EXPOSE ${PORT}
```

Стало:

```dockerfile
# Адрес прослушивания: сервер принимает webhook и отдаёт Mini App API.
# Единственный источник — переменная BIND_ADDR (код: src/config.rs::bind_addr,
# дефолт `0.0.0.0:8080`). `EXPOSE` — статическая декларация порта образа,
# численно совпадает с портом в BIND_ADDR.
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
```

### `src/config.rs` (приёмочный тест, `mod tests`)

Добавлен тест `bind_addr_is_read_from_env`:

```rust
#[test]
fn bind_addr_is_read_from_env() {
    let _guard = locked_env();
    let prev = std::env::var_os("BIND_ADDR");
    unsafe { std::env::set_var("BIND_ADDR", "0.0.0.0:8123") };
    let config = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
    assert_eq!(
        config.bind_addr,
        SocketAddr::from_str("0.0.0.0:8123").unwrap()
    );
    match prev {
        Some(v) => unsafe { std::env::set_var("BIND_ADDR", v) },
        None => unsafe { std::env::remove_var("BIND_ADDR") },
    }
}
```

Он подтверждает, что значение из `BIND_ADDR` с нестандартным портом (8123)
попадает в `config.bind_addr` **целиком** (адрес + порт) — то есть разбор
`SocketAddr` работает, а не «сработал дефолт 8080».

Потому что `set_var` идёт в процессе, а `cargo test` гоняет тесты параллельно,
введён `locked_env()` (мьютекс через `OnceLock<Mutex<()>>`): он сериализует
тесты, читающие `BIND_ADDR` (`defaults_apply_in_clean_environment` — читает
окружение, и новый `bind_addr_is_read_from_env` — пишет его), чтобы запись
`BIND_ADDR` в новом тесте не затекла в параллельного читателя. `set_var`/
`remove_var` обёрнуты в `unsafe` (Rust 2024); восстановление исходного значения
идёт в конце блока.

## Проверки

### `cargo fmt --check`

```
$ cargo fmt --check
(no output)
FMT=0
```

### `cargo clippy --all-targets -- -D warnings`

```
$ cargo clippy --all-targets -- -D warnings
    Checking plannir v0.1.0
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.03s
warning: ... proc-macro-error2 v2.0.1 ... (future-incompat, не из этого проекта)
CLIPPY=0
```

(Предупреждение — future-incompatibility заёмной зависимости `proc-macro-error2`,
не из кода проекта; `-D warnings` не срабатывает — exit 0.)

### `cargo test --workspace`

```
$ cargo test --workspace
...
TOTAL passed=429 failed=0
```

Новый тест по имени:

```
$ cargo test --lib config
test config::tests::bind_addr_is_read_from_env ... ok
test config::tests::defaults_apply_in_clean_environment ... ok
test result: ok. 18 passed; 0 failed; ...
```

### Живая проверка: сервер на заданном порту

Скрипт `bash /tmp/live-bind-addr.sh`: поднимает `target/release/server` с
`BIND_ADDR=127.0.0.1:18085` (DB/Redis локальные), стучится в `/healthz` и
`/readyz`, затем завершает процесс.

```
$ bash /tmp/live-bind-addr.sh
=== /healthz на 18085 (BIND_ADDR=127.0.0.1:18085) ===
{"status":"ok"}
=== /readyz ===
{"status":"ready"}
=== строка старта из лога ===
{"addr":"127.0.0.1:18085","level":"info","message":"HTTP-сервис запущен","target":"server","timestamp":"2026-10-13T01:48:15.309999304+00:00"}
LIVE_CHECK_OK
```

Сервер поднялся **на 18085** (не на дефолт 8080), как требует
`BIND_ADDR`. Это ровно та точка, где раньше при запуске с `PORT=8123` сервер
молча поднимался на 8080 и падал `AddrInUse`.

### Разбор compose-конфигурации

```
$ podman-compose -f deploy/compose.yaml config -q
COMPOSE_CONFIG_OK
```

(Джоба `stand` в CI `.github/workflows/ci.yml` делает тот же вызов — остаётся
зелёной.)

### Остатки `PORT`

`grep -n "PORT" Dockerfile deploy/compose.yaml src/config.rs` — функциональных
вхождений `PORT` как переменной окружения больше нет. В `src/config.rs`
встречаются 2 упоминания `PORT` только в doc-комментарии нового теста, где
рассказывается о прошлом дефекте.

## Ограничения и незакрытые пункты

- `web/vite.config.js:29` — doc-комментарий `('PORT' в '.env')` остался как есть:
  он описывает dev-API, а `PLANNIR_DEV_API`/дефолт 8080 не зависят от
  переменной запуска сервера, и `.env` для vite не содержит `PORT`. Вне
  тройки мест карты — не тронуто.
- `deploy/hardening.md`, `scripts/k6-flags.md`, `.github/workflows/*` уже
  используют `BIND_ADDR` (полный адрес) — рассинхрония с ними отсутствовала.

## Гейты

- [x] `cargo fmt --check`
- [x] `cargo clippy --all-targets -- -D warnings`
- [x] `cargo test --workspace` (429 passed, 0 failed)
- [x] Живая проверка `/healthz` на `BIND_ADDR=127.0.0.1:18085`
- [x] `podman-compose -f deploy/compose.yaml config -q`
- [x] Отчёт `docs/tasks/t_cbbaee20.md`
