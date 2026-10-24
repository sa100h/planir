# Техдолг-5б · ревью: разложение `confirm.rs` и бот-хендлеров задач

- **Карта ревью:** `t_1db4d223` (ревьюер), **карта исполнителя:** `t_b0510fc5` (@ornith-agent, дочинил координатор)
- **Ветка:** `planner/t_b0510fc5-5-src-voice-confirm.rs-src-bot-handlers`, **HEAD: `e681f27`**, **база: `origin/main` = `3973b28`**
- **Дата:** 2026-10-24, узел `ci-host` (4 vCPU / 7.8 ГБ RAM)
- **Метод:** свежий worktree `e681f27` + независимый статический анализ диффа (мультимножественные сравнения строк, сверка литералов) + полный собственный прогон гейтов. Текст отчёта исполнителя ни на что не опирался как доказательство — каждая цифра перепроверена командой.

## ВЕРДИКТ: **принято**

Расхождений поведения и текстов: **0**. Находок: **2** (1 косметическая, 1 наблюдение — обе не блокирующие). Все гейты зелёные на HEAD `e681f27`. Дифф против `origin/main` — чистое перемещение с модульной обвязкой; `impl Dispatcher` — побайтово идентичен main.

## Таблица проверок

| # | Проверка | Команда | Вывод | Итог |
| --- | --- | --- | --- | --- |
| 1 | База ветки | `git merge-base origin/main e681f27` | `3973b282…` = `origin/main` (мерж `t_7d494f7b` в базе; правки 5а/логов в дифф не попали) | ✅ |
| 2 | Состав диффа | `git diff --stat origin/main..e681f27` | 9 файлов: `src/voice/confirm.rs`→`confirm/{mod,job,apply,repo,ui}.rs`, `src/bot/handlers/tasks.rs`→`tasks/{mod,render}.rs`, отчёт `docs/tasks/t_b0510fc5.md`. `src/voice/mod.rs` и `src/bot/handlers/mod.rs` **не тронуты** (пути модулей `confirm`/`tasks` не изменились) — как и требовалось | ✅ |
| 3 | Дифф = перемещение (tasks) | `comm` по отсортированным строкам `tasks.rs`(main) vs `tasks/{mod,render}.rs` (без `use`-строк) | **0** строк удалено, +10 (доки, `mod render;`, `pub use render::*;`, пустые) — чистое перемещение | ✅ |
| 4 | Дифф = перемещение (confirm) | то же: `confirm.rs`(main) vs `confirm/{mod,job,apply,repo,ui}.rs` | net: −11 / +88. Все 11 удалённых и все 88 добавленных атрибутированы: 6 вызовов получили префикс `super::` (5-кратный `load_pending`/`extract_fields`/`user_tz_offset_minutes`/`delete_pending`), `fn task_from_payload` → `pub(super) fn`, 4 блока `pub use …` + `mod …`, док-комменты, перегруппированные `use`, пустые строки. Строк кода с изменённой семантикой — **0** | ✅ |
| 5 | Тексты и разметка | `git show origin/main:<файл>` → `grep -oE '"…"'` → `sort` → `diff` против тех же 6 новых файлов | отсортированные списки (с учётом дублей) **идентичны: 215 = 138 + 77**. Значки `status_icon`, подписи `status_button`, `due_text`/`truncate`/`line`/`render_list`/`empty_list`, тексты подтверждения голоса — без изменений | ✅ |
| 6 | Действия бота побайтово | `diff` блока `impl Dispatcher` (main `tasks.rs` vs `tasks/mod.rs`) | **идентичен, 228 строк, diff пуст** — включая `TaskDetails`/`TaskStatus`/`TaskDelete`, запись задачи, `sync::enqueue_sync_logged`, `reminders::reschedule_logged` | ✅ |
| 7 | Порядок вызовов P5-T5c (confirm) | `sed -n '/pub async fn confirm_pending/,/^}/p'` + `grep -nE` в обоих деревьях | последовательность построковая как в main: `load_pending` → проверки → `tasks_repo::insert` → `reminders::reschedule_logged` → `sync::enqueue_sync` → `ConfirmOutcome::Created` | ✅ |
| 8 | Цифры P5-T5c | `grep -rn enqueue_sync_logged src/bot` / `grep -c 'enqueue_sync(' src/voice/confirm/*` / `grep -c sqlx::query` | бот-хендлеры: **2** = main (`tasks/mod.rs:133,:205`); confirm: `enqueue_sync(` **1** = main (`apply.rs:95`); `sqlx::query` **13** = main (3+2+0+8+0) | ✅ |
| 9 | `delete_task` читает задачу до удаления | п. 6 (блок побайтово идентичен) | сохранено: `if task.is_none()` → `NOT_FOUND`, затем удаление и постановка sync | ✅ |
| 10 | Внешние имена | `git grep 'voice::confirm::\|handlers::tasks::' origin/main -- src/ tests/` vs то же в новой ветке | использование идентично: `src/bin/jobs.rs` (`VoiceProcessHandler`), `src/bot/handlers/mod.rs` (`{self, ConfirmOutcome, EditOutcome}`), `src/http/routes/confirmations.rs` (`MAX_EDIT_ATTEMPTS`, `{self, ConfirmOutcome, EditOutcome}`), `tests/voice_e2e.rs` (`{self, VoiceProcessHandler}`). В этих 5 файлах **ни одного изменения**. Поимённая сверка: все 36 `pub`-элементов main (6 констант, `DEFAULT_TZ_OFFSET_MINUTES`, `PendingConfirm`+5 методов, `ConfirmOutcome`, `EditOutcome`, 13 функций, `VoiceProcessHandler`, `run_voice_job`) доступны на тех же путях через `pub use` + определения в `mod.rs` | ✅ |
| 11 | `NOT_FOUND` | `grep -rn NOT_FOUND` в обоих деревьях | main: 1 `pub(crate) const` + 6 использований; новая ветка: то же (`tasks/mod.rs:27` + 6 использований). Мёртвый дубликат воркера в `tasks/render.rs` удалён координатором — итог = main | ✅ |
| 12 | `cargo fmt --check` | `cargo fmt --check` | 0 расхождений (FMT_OK) | ✅ |
| 13 | `cargo clippy --all-targets -- -D warnings` | там же | exit 0 (2 мин 06 с; единственная заметка — future-incompat `proc-macro-error2 v2.0.1` из upstream, есть и в main, под `-D` не попадает) | ✅ |
| 14 | `cargo test --workspace` | `cargo test --workspace` (живые PostgreSQL 18 :5432 + `planner-redis` :6379) | exit 0: **36 наборов, 491 passed / 0 failed / 0 ignored**, «[пропуск]» — **ноль**. Обязательные: `bot_commands` 12/12, `voice_e2e` 8/8 (`voice_pipeline_creates_task_on_confirm_and_never_twice`, `edit_is_limited_to_two_extractions`, `mini_app_reports_state_and_confirms_idempotently`), `reminders` 12/12, lib 222/222 | ✅ |
| 15 | `cargo deny check` | `cargo deny check` | exit 0: advisories ok, bans ok, licenses ok, sources ok | ✅ |
| 16 | `cargo audit` | `cargo audit` | exit 0: 1 allowed warning — `proc-macro-error2` unmaintained (RUSTSEC-2026-0173), pre-existing upstream, разрешён конфигом; не введён этой веткой | ✅ |
| 17 | Длины файлов | `wc -l src/voice/confirm/*.rs src/bot/handlers/tasks/*.rs` | mod 384, job 269, apply 249, repo 185, ui 62, tasks/mod 416, render 162. Максимум **416** (`tasks/mod.rs`) — см. F2 | ⚠️ допустимо |

## Расхождения поведения и текстов

**Пусто.** Сверка прошла: литералы идентичны (215 = 215), `impl Dispatcher` побайтово, порядок вызовов в `confirm_pending` пословно, все цифры P5-T5c совпадают с main.

## Находки

| # | Тип | Путь/строка | Суть | Влияние |
| --- | --- | --- | --- | --- |
| F1 | косметическая | `docs/tasks/t_b0510fc5.md` (раздел «Поведение не изменилось») | Строчки `tasks/mod.rs:135`/`:207` для `enqueue_sync_logged` — от промежуточной ревизии; на HEAD `e681f27` это `:133`/`:205`. Все числа (2/1/13) верны | нет — поправка чисел в отчёте, на код не влияет |
| F2 | наблюдение (не дефект) | `src/bot/handlers/tasks/mod.rs` — 416 строк | Формально выше «~400» из критериев карты: в файле действия + ~140 строк тестового модуля. «~400» трактуется как приближённое (16 строк ≈ 4% превышения; было 568/1073), перенос тестов — косметический шаг, на поведение и API не влияет. В отчёте исполнителя вынесение тестов уже зафиксировано как допустимый отдельный шаг | не блокирует; по желанию — follow-up-карта на вынесение `mod tests` в `tasks/tests.rs` |

## Оправдательная часть: правки координатора (коммиты `5f06544`, `e681f27`)

Скажу прямо: коммиты координатора **выходят за рамки «только перемещение»** — но все четыре операции это ремонт сбитого воркером промежуточного состояния (23 ошибки компиляции после таймаута на 2743 с), а не самостоятельные изменения:

1. **Импортные правки** (`apply.rs`: `Value`, `Row`, `PgPool`, `Config`, `ConfirmOutcome`, `KEY_*`; `tasks/mod.rs`/`render.rs`: перенос тестовых импортов в `mod tests`) — без них ветка не компилировалась.
2. **`task_from_payload`: `pub` → `pub(super)`** — воркер расширял API модуля (`pub` + реэкспорт); в main функция приватная. `pub(super)` даёт доступ только внутри модуля `confirm` (тесты берут её через `use super::apply::task_from_payload`) — **публичный API наружу не расширен**, сверка п. 10 это подтверждает.
3. **Удаление мёртвого дубликата `NOT_FOUND`** (был в `tasks/render.rs`, живой — в `tasks/mod.rs`) — в main константа одна; итог = main.
4. **Разделение `mod.rs` 795 → `repo.rs` + `job.rs`** — по связности (SQL / job-пайплайн), с той же модульной обвязкой.

Ключевой факт: **финальный дифф против `origin/main` — чистое перемещение** (п. 3–9): промежуточный мусор воркера в итог не попал.

## Чего не смог проверить

- **Вердикт CI на `e681f27`** — координатор доложит отдельно; независимо от него все 6 гейтов ревью (fmt/clippy/test --workspace/deny/audit + статическая сверка) прогнаны здесь зелёными.
- **Оригинальные ран воркера** (393/394) — только по отчёту координатора и истории коммитов (`e78963d` — дерево с 23 ошибками, `5f06544`/`e681f27` — ремонт).
- **Живая интеграция** с Telegram-ботом и реальными STT/LLM-провайдерами — в тестах проекта они заглушены (стандартная практика репо); живые — только PostgreSQL и Redis, оба зелёные.
- **Полный прогон `cargo test --workspace` со стороны исполнителя** не прогонялся (RAM ноды, swap-thrash) — щель закрыта этим ревью: п. 14 прогнан до конца на HEAD.

## Команды воспроизведения

```bash
git fetch origin
git worktree add --detach /tmp/rev-techdolg5b e681f27
cd /tmp/rev-techdolg5b
CARGO_TARGET_DIR=<scratch-на-диске> cargo fmt --check
CARGO_TARGET_DIR=<scratch-на-диске> cargo clippy --all-targets -- -D warnings
CARGO_TARGET_DIR=<scratch-на-диске> cargo test --workspace   # живые PG :5432 + redis :6379
cargo deny check && cargo audit
# статика:
git diff -M origin/main..e681f27 -- src/voice src/bot           # дифф сохр. в /tmp/diff5b.txt
# мультимножественные сверки строк/литералов — см. метод (comm/diff по sort-спискам)
```
