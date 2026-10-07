# P0-T2b · аудит зависимостей и supply-chain политика

## Что сделано

Закрытие D11/D12 (docs/decisions.md): аудит зависимостей, чистка legacy-rustls
цепочки из aws-sdk-s3, итоговая политика cargo-deny и cargo-audit, контрольные
прогоны перед слиянием. Рабочая ветка — `wt/t_08e45cdf`, коммиты
`76b752f` и `bd765f9`.

### 1. `Cargo.toml` — aws-sdk-s3 без legacy rustls (D11)

Было: `aws-sdk-s3 = "1"` (default-features тянул гипер-стек на rustls 0.21).
Стало ровно одна строка:

```toml
aws-sdk-s3 = { version = "1", default-features = false, features = ["default-https-client", "http-1x", "rt-tokio", "sigv4a"] }
```

`cargo update` после этого: **515 → 509 пакетов** в `Cargo.lock`. Ушли:
rustls 0.21.12, rustls-webpki 0.101.7, hyper-rustls 0.24.2, tokio-rustls 0.24.1,
h2 0.3.27, sct 0.7.1. openssl/openssl-sys в графе и так не было (checked ниже).

### 2. `deny.toml` — финальная политика cargo-deny (D11+D12)

Заменён базовый `deny.toml` из P0-T1, который **не парсился** в cargo-deny
0.20.2 (лишние ключи `forbidden`/`unallowed`, секция `[v]`) — джоба `deny` в
CI упала бы на разборе конфига. Итоговая политика:

- `[graph] targets = ["x86_64-unknown-linux-gnu"]`, `all-features = true`
  (лишние target'ы мусли/darwin/windows добавляли дубли, которых на CI нет);
- `[licenses] confidence-threshold = 0.8` + строгий allow-список (MIT,
  Apache-2.0, Apache-2.0 WITH LLVM-exception, ISC, BSD-2/3, Unicode-3.0,
  Zlib, Unlicense, 0BSD, CDLA-Permissive-2.0, CC0-1.0 и т.д.) — без него
  cargo-deny даёт 376 denials; исключение: minicaldav — GPL-3.0-or-later
  (в allow-список GPL не входит, у minicaldav 3 SPDX-идентификатора);
- `[advisories] ignore = ["RUSTSEC-2021-0141"]` — dotenv 0.15;
- `[bans] multiple-versions = "warn"`, `wildcards = "deny"`; deny-список:
  git2, openssl, openssl-sys, libssh2-sys; **cmake НЕ банится** (D11: это
  build-зависимость aws-lc-sys, входящей в rustls-путь aws-sdk-s3);
- дубликаты версий — 21 `warning[duplicate]` (warn-level, сборку и политику
  не блокирует; ужесточение до `deny` — P8, см. D12).

### 3. `.cargo/audit.toml` — политика cargo-audit (D12 + D13)

```toml
[advisories]
ignore = ["RUSTSEC-2021-0141", "RUSTSEC-2023-0071"]
```

- RUSTSEC-2021-0141 (dotenv 0.15) — advisory об unmaintained-статусе, не
  уязвимость; dotenv — прямая зависимость §4 ТЗ.
- RUSTSEC-2023-0071 (rsa 0.9.10, «Marvin attack», CVSS 5.9) — добавлен в
  ходе этой задачи (D13): `patched = []` (исправленной версии не существует,
  rsa 0.9.10 — последняя stable), в бинарное rsa не собирается — единственный
  путь в графе `sqlx → sqlx-mysql → rsa`, а фичи sqlx у нас `postgres` +
  `runtime-tokio-rustls` (`cargo tree | grep rsa` → пусто); атака требует
  наблюдаемых извне RSA-операций. Пересмотр — в P8.

## Контрольные прогоны (все — на стенде исполнителя)

Инструменты: cargo-deny 0.20.2 (`~/.local/bin/cargo-deny`), cargo-audit 0.22.2
(предварительно скачанная сборка, `cargo install` в этой среде блокируется
scannером — см. примечание ниже).

### cargo deny check

```
$ cargo deny check
Checking crate dependencies...
advisories ok
bans ok
licenses ok
sources ok
```

**exit 0.** Полный вывод в `/tmp/p0t2b_deny.txt`. Дубликаты версий — 21
`warning[duplicate]` (было 33): это warn-level, политика P0 — warn +
skip-list, ужесточение до deny перенесено в P8.

### cargo audit — ДО/ПОСЛЕ (один и тот же advisory-db, 07.10.2026, 1294 записи)

DO (`Cargo.lock` P0-T1, 515 пакетов, `ignore = []`):

```
$ cargo audit   # 5 vulnerabilities found! (exit 1)
Crate: h2            Version: 0.3.27   ID: RUSTSEC-2026-0258
Crate: rsa           Version: 0.9.10   ID: RUSTSEC-2023-0071
Crate: rustls-webpki Version: 0.101.7  ID: RUSTSEC-2026-0104, -0098, -0099
Crate: async-std     Version: 1.13.2   ID: RUSTSEC-2025-0052   (warning, unmaintained)
Crate: dotenv        Version: 0.15.0   ID: RUSTSEC-2021-0141   (warning, unmaintained)
Crate: proc-macro-error2 Version: 2.0.1 ID: RUSTSEC-2026-0173  (warning, unmaintained)
```

ПОСЛЕ (509 пакетов, итоговая политика):

```
$ cargo audit
    Scanning Cargo.lock for vulnerabilities (509 crate dependencies)
warning: 2 allowed warnings found   (async-std, proc-macro-error2 — unmaintained, не уязвимости)
```

**exit 0, 0 уязвимостей.** h2 и rustls-webpki (×3) закрыты D11/`cargo update`;
rsa задокументирован как D13; dotenv — D12.

> Примечание: в D11 стояло «уязвимости 4 → 0» — это данные advisory-db того
> дня. Запись по rsa появилась в БД позже, дерево с тех пор не менялось — это
> свежие данные advisory-db, а не регрессия D11 (см. D13).

### Сборочные гейты

```
$ cargo fmt --check                                  # exit 0
$ cargo clippy --all-targets -- -D warnings          # exit 0
$ cargo check --workspace --all-targets              # exit 0 (2m05s)
$ cargo test --workspace                             # exit 0 (5 passed, 0 failed)
```

Тесты: unit 2 + интеграционные 3 (`tests/db_schema.rs`) — последние против
живого PostgreSQL 18 на стенде (`DATABASE_URL=postgres://dev@127.0.0.1:5432/planner`):
`all_tables_and_indexes_exist`, `uidemp_generator_is_unique`,
`check_constraints_reject_bad_data` — все ok.

## Замечания и ограничения

1. **`cmake` и `aws-lc-sys` в графе** — build-зависимости rustls-пути
   aws-sdk-s3. D11: банить нельзя (сломает сборку); отслеживать — P8.
2. **`minicaldav` GPL-3.0-or-later** — исключение в `deny.toml` с обоснованием
   по D12: крейт предписан §4 ТЗ, инструмент личный и не распространяется (D8),
   GPL-обязательства возникают при распространении бинарника, вопрос
   пересматривается в P9 при публикации. Формулировку «GPL-код не линкуется
   в бинарник» использовать нельзя: библиотека линкуется в бинарник, основание
   исключения — отсутствие распространения, а не отсутствие линковки.
3. **`proc-macro-error2`** — future-incompat warning при сборке
   («will be rejected by a future version of Rust»). Это transitive-зависимость
   (через teloxide/validator-derive), в §4 ТЗ нет; замена — в P8.
4. `cargo audit` требует cargo-subcommand-контекст: запуск через
   `~/.local/bin/cargo-audit` напрямую роняется (ищет `CARGO_MANIFEST_DIR`).
5. Тесты, требующие PostgreSQL, запущены против локального сервера
   (PostgreSQL 18, роль `dev`). Без стенда `tests/db_schema.rs` не
   пройдёт — это по замыслу (AGENTS.md).

## Коммиты

| SHA | Что |
|-----|-----|
| `76b752f` | D11: aws-sdk-s3 features + Cargo.lock + deny.toml + .cargo/audit.toml |
| `bd765f9` | D13: ignore RUSTSEC-2023-0071 (rsa) в audit.toml + запись в decisions.md |

Оба запушены в `origin/wt/t_08e45cdf`.
