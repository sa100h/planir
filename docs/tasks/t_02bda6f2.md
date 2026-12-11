# Релиз 0.3.3 — версия, тег, проверка артефактов

## Шаг 0 — чистка диска и веток
- `df -h /` до: 77G используется 60G, avail 18G
- `git fetch --prune origin` — ok
- `git worktree prune -v` — ok (нет лишних; worktree текущего ранна **исключён** из удаления)
- Локальные ветки, влитые в main: удалены planner/t_ab40b259-0.3.0-3, planner/t_ae332332-0.3.2, planner/t_b31ddd24-0.3.0-3, task/0.3.3-matrix-view (worktree-ветка planner/t_02bda6f2-0.3.3 не удалена — занята воркером)
- Удалённые ветки origin, влитые в main: удалены planner/t_a3a74cb4-0.3.0-3-setview, task/0.3.3-matrix-view (остальные — не ancestor origin/main)
- `podman image prune -f` — нечего убирать (hanging images пусты)
- `df -h /` после: 77G используется 60G, avail 18G (≥ 15G) — гейт пройден

## Шаг 1 — main актуален
- `git switch -C main origin/main && git pull --ff-only` — ok, main = 74ed4bc
- CI (CI + Security) на 74ed4bc: success (id 48757465868 / 48757465851)

## Шаг 2 — версия
- Cargo.toml + Cargo.lock (только plannir): 0.3.2 → 0.3.3
- `cargo build --release --bins` — exit 0 (34s + 8.7s)
- `./target/release/server --version` → `plannir 0.3.3`
- `./target/release/jobs --version` → `plannir 0.3.3`
- `cargo fmt --check` — exit 0; `cargo clippy --all-targets -- -D warnings` — exit 0
- `cargo test --workspace` — 532 passed, 0 failed, 0 ignored

## Шаг 3 — release-notes.md
- заголовок «# Планир 0.3.3 — матрица: починка переключателя вида»
- «Что вошло» по `git log v0.3.2..HEAD`: 0.3.0-3 (дубль setView, заглушка пустого квадранта, VIEW_IDS, тесты), deploy.yml :latest

## Шаг 4 — коммит и push в main
- `git commit -m "R: версия 0.3.3 — матрица: починка переключателя вида"` → 5c016c0, `git push origin main` — ok

## Шаг 5 — тег
- `git tag -a v0.3.3 --cleanup=verbatim -F release-notes.md` — заголовок `#` сохранён
- `git push origin v0.3.3` — ok
- Первая попытка тега: CI Run 48767073190 — `Опубликовать релиз` FAILED (step failure, logs 401, release отсутствует). Ошибка транзиентная: тег v0.3.3 удалён (ни release, ни релизных артефактов не было), локальный/origin тег пересоздан и запушен заново → новый прогон 48770013205.

## Шаг 6 — CI по тегу (новый прогон 48770013205)
- Release · v0.3.3: Сборка и публикация релиза — success; Образ в GHCR (после сборки релиза) — success
- CI main: 8/8 success (web, clippy, audit, deny, fmt, test, build-release, stand)
- Security main: Секреты и ПДн — success; Скан образа и живость бинарника — success;
  Стенд, k6 500 RPS, restore drill — SKIP (пропущено раннером — назовём явно)

## Шаг 7 — образ и бинарники
- `ssh prod-host` → `podman pull -q ghcr.io/sa100h/planner:0.3.3` → ID b3fdc722882b46b7bbcd23efa9eb8b513a123d33e6176ec6c608fcc0ff8d356c
- digest: `ghcr.io/sa100h/planner@sha256:08e35fc6345fc5d5ae2444cc88bcbda4f3b01eb39c3f59fadabbaab84190b42a`
- `podman run --rm ghcr.io/sa100h/planner:0.3.3 --version` → `plannir 0.3.3`
- `podman run --rm --entrypoint /app/jobs ghcr.io/sa100h/planner:0.3.3 --version` → `plannir 0.3.3`

## Итоги
- Версия: 0.3.3; тег: v0.3.3 (аннотированный, --cleanup=verbatim); коммит: 5c016c0
- Ссылка: github.com/sa100h/planner/releases/tag/v0.3.3
- Размер архива: dist/plannir-0.3.3-linux-x86_64.tar.gz = 23,489,404 байт (SHA256SUMS = 102 байт, 2 артефакта)
- Digest образа: sha256:08e35fc6…b42a (полный: 08e35fc6345fc5d5ae2444cc88bcbda4f3b01eb39c3f59fadabbaab84190b42a)
- --version server / jobs → 0.3.3, 0.3.3
- CI: Release (2 джобы) + CI main (8/8) + Security (2/2 + 1 SKIP стенд/k6/restore drill) — ЗЕЛЕНО

## Ограничения
- Логи джобы `Опубликовать релиз` в первой попытке недоступны (HTTP 401 — `per-job logs may refuse the token`); причина отказа установлена как транзиентная, релиз опубликован в новом прогоне. Артефакт релиза (SHA256SUMS) — в release assets (102 байт).
- Стенд/k6/restore drill в Security пропущены самим раннером (skipped).
- Прод не тронут (раскатка отдельно и вручную).
