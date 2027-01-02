# t_fbe53c92 — 0.8.0-2 приёмка и merge

- Ветка исполнителя: `planner/t_ef3e4aee-0.8.0-2-backend` (tip 047a415, фикс t_917bde3b)
- Merge-коммит: `b88883a` (`git merge --no-ff` в `main`)
- Проверки (в worktree t_fbe53c92, ветка accept-2b):
  - `cargo fmt --check` — OK
  - `cargo clippy --all-targets -- -D warnings` — OK (только future-incompat warning на proc-macro-error2)
  - `cargo test --workspace` (DATABASE_URL=planner_check, REDIS_URL local) — OK, 0 failed
  - `python3 scripts/privacy-guard.py` — OK (699 файлов)
- CI main (b88883a): GREEN — clippy, privacy, web, fmt, deny, audit, test, build-release, stand; Security: Секреты и ПДн OK, Скан образа OK
