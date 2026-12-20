# Security: serde 1.0.229 → 1.0.230

**Дата:** 2026-12-20
**Задача:** t_7dc89e22 (`ornith-agent`)
**Ветка:** `planner/t_7dc89e22-fix-yanked-serde-1.0.229-1.0.230`
**Base:** `8db6f69` → merge `2a332b4` в `origin/main` (--no-ff)

## Причина
`cargo audit` предупреждал: `serde 1.0.229`, `serde_core 1.0.229`, `serde_derive 1.0.229` — **yanked** (версия отозвана с crates.io). Не CVE, но закреплённая в `Cargo.lock` отозванная версия.

## Изменение
`cargo update -p serde --precise 1.0.230`:

| Пакет | До | После |
|---|---|---|
| serde | 1.0.229 | 1.0.230 |
| serde_core | 1.0.229 | 1.0.230 |
| serde_derive | 1.0.229 | 1.0.230 |

Только `Cargo.lock` (6 строк). Без изменений исходников.

SHA-256 (checksum из Cargo.lock):
- serde: `8437a8b4601ee770ce0c773480d21c760ee62f8fd64acfa662c4ab70a984f7a9`
- serde_core: `10d1b8f4d9b0d838d1d99669695e4f1624eee663c864b8082bf19e9ee97d9d28`
- serde_derive: `b0ae7ca74a3d1f19b1f0505dd53c9be96d8f4b54175516764124da7422cfb85e`

## Гейты

### cargo audit
```
Crate:     chrono
Version:   0.4.45
Warning:   unmaintained
Title:     chrono is unmaintained
ID:        RUSTSEC-2026-0543

Crate:     proc-macro-error2
Version:   2.0.1
Warning:   unmaintained
Title:     proc-macro-error2 is unmaintained
ID:        RUSTSEC-2026-0173

warning: 2 allowed warnings found
```
Предупреждений про yanked serde — нет. Оставшиеся 2 unmaintained (chrono, proc-macro-error2) — принятые риски.

### cargo deny check
`advisories ok, bans ok, licenses ok, sources ok` (exit 0)

### cargo test --workspace
Проходит (tail вывода: voice_e2e 10/10 ok, webhook_security 11/11 ok, doc-tests 0; exit 0).

### cargo build --release --locked
`Finished `release` profile [optimized] target(s) in 2m 19s` (exit 0; warning про proc-macro-error2 future-incompat — известный принятый риск).

## CI
- Merge commit `2a332b4` → `origin/main` (serde), `14ff7ce` (этот отчёт) → `origin/main`.
- CI run `50595385205` (14ff7ce): completed / success — fmt, clippy, privacy, deny, web, audit, test, build-release, stand — 9/9 OK.
- Security run `50595385217` (14ff7ce): completed / success — Секреты и ПДн, Скан образа и живость бинарника OK, Стенд SKIP.
- VERDICT: GREEN. (Run 50595192891/...92865 для 2a332b4 cancelled — вызвано пушем 14ff7ce; тот же код верифицирован в прогоне 50595385205.)

## Ограничения
- Только `Cargo.lock`; исходный код не менялся.
- Unmaintained chrono/proc-macro-error2 не устранялись (принятые риски, out of scope).
