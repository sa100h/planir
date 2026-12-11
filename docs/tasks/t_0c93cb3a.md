# t_0c93cb3a — Релиз 0.3.1

Версия: 0.3.1 (0.2.1 → 0.3.1). Тег v0.3.1 на коммите c00df9f.
URL релиза: https://github.com/sa100h/planner/releases/tag/v0.3.1

## Шаг 0 · Чистка диска и веток
- `df -h /` до: 77G total / 63G used / **15G avail**
- После: 28G avail (-13G): удалены worktree t_8784da79, t_f1a9fcf0 (6.8G target внутри),
  `target/` в чекауте (6.8G), локальные ветки t_8784da79-0.3.0-1 и task/0.3.1-voice-time
  (влиты в main), удалённые ветки origin planner/t_5d060046-0.3.0-1-13 и task/0.3.1-voice-time
  (влиты в main). **Свой worktree t_0c93cb3a и текущую ветку сохранены** (иначе слетел бы воркраннер).
- `podman image prune -f` — без изменений.
- Гейт ≥15G: соблюден (28G после).

## Шаг 1 · main
- `git fetch origin && git switch -C main origin/main` → b761d13; `git pull --ff-only` → up to date.
- CI по голове: CI run 48716612518 completed/success, Security 48716612517 completed/success (8/8 + 2/2, stand skipped на push — ожидаемо).

## Шаг 2 · bump версии
- `Cargo.toml` + `Cargo.lock` (строка plannir) → 0.3.1.
- `cargo build --release --bins` — exit 0; `server --version` → `plannir 0.3.1`;
  `jobs --version` → `plannir 0.3.1`; `seed --version` — флага нет (seed не поддерживает --version,
  только --help), это не бинарь-сервер, в образе входит в комплект — проверен через `--help`.
- `cargo fmt --check` — чисто; `cargo clippy --all-targets -- -D warnings` — exit 0.

## Шаг 3 · release-notes.md
- Обновлён под 0.3.1 (заголовок, «Что вошло» по `git log v0.2.1..HEAD`, «Проверка», «Раскатка»).

## Шаг 4-5 · коммит, тег, пуш
- Коммит `c00df9f R: версия 0.3.1 — время из фразы (0.3.0-1), release-notes` (3 файла, +31/-44).
- `git push origin main` → `b761d13..c00df9f`.
- Аннотированный тег `v0.3.1` создан с `--cleanup=verbatim -F release-notes.md`, запушен.

## Шаг 6 · CI release
- `ci-verdict.py --wait c00df9f` → Release completed/success:
  `Сборка и публикация релиза` success, `Образ в GHCR (после сборки релиза) / build и push по тегу` success.
  CI main: clippy/web/deny/audit/fmt/test/build-release/stand — все success.
  Security: Скан образа и живость бинарника success, Секреты и ПДн success,
  Стенд/k6/restore — skipped (ожидаемо на push run). ВЕРДИКТ: ЗЕЛЕНО.

## Шаг 7 · артефакты
- `podman pull -q ghcr.io/sa100h/planner:0.3.1` (на prod-host) → ок.
- digest (RepoDigests): `ghcr.io/sa100h/planner@sha256:418283abfd146a2afab3e70ef0b751342c259e8799cff4c9065fcfccb13cf8d7`
- `podman run --rm ghcr.io/sa100h/planner:0.3.1 --version` → `plannir 0.3.1`
- GitHub release v0.3.1 (не draft, не prerelease):
  `plannir-0.3.1-linux-x86_64.tar.gz` — 23 526 240 байт (~22.4 МБ), SHA256SUMS — 102 байт.
- URL: https://github.com/sa100h/planner/releases/tag/v0.3.1

## Ограничения / незакрытые
- `seed --version` не поддерживается (ожидаемо: seed — CLI-уйти-на-пол, только `--help`).
- Прод НЕ тронут: раскатка отдельно и вручную.
