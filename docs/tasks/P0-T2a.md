# P0-T2a · CI: валидные workflows и зелёные джобы

## Попутно вскрытая гонка в испытаниях (tests/db_schema.rs)

Прогон `37678398627` (тот же код, что и зелёный `61b20f6`, отличие — только добавленный отчёт) упал:

```
test all_tables_and_indexes_exist ... FAILED
thread 'all_tables_and_indexes_exist' panicked at tests/db_schema.rs:145:9:
индекс public.audit_log_pkey отсутствует
test result: FAILED. 2 passed; 1 failed
```

Это не флейк инфраструктуры, а **гонка в самих испытаниях**. Причина в `tests/db_schema.rs`:
`fresh_pool()` брал `schema_lock()` локальной переменной (`let _guard = ...`) — guard освобождался
на выходе из функции, то есть сериализовался только «сброс + накат миграций», а **сами утверждения
шли параллельно** с чужим сбросом схемы. Отсюда и симптом: таблица `audit_log` уже пересоздана,
а её `pkey` в этот момент ещё не существует.

Правка: лок берёт само испытание и держит guard до конца тела,
`fresh_pool()` больше не берёт лок (иначе был бы дедлок на нереентерабельном `tokio::sync::Mutex`):

```rust
async fn all_tables_and_indexes_exist() {
    let _guard = schema_lock().lock().await;   // ← держим всю критическую секцию
    let pool = fresh_pool().await;
```

Тронуты три файла: `.github/workflows/ci.yml`, `.github/workflows/audit.yml`, `tests/db_schema.rs`
(последний — файл P0-T3; правка нужна, чтобы CI был воспроизводимо зелёным, а не «зелёным по удаче»).

## Итоговое состояние (после слияния в main)

- `main` = `336de22`, прогон https://github.com/sa100h/planner/actions/runs/37682235756 — **все 8 джоб зелёные**
  (`fmt`, `clippy`, `test`, `audit`, `deny`, `build-release`, `docker`, check-run «Security audit»).
- Ветка `wt/t_112fb890` (`bbb1a75`): прогон `37679240585` **3 раза подряд success** (attempts 1, 2, 3) —
  фикс гонки подтверждён повторяемостью, а не одним удачным прогоном.
- Ветка `probe/ci-min` (диагностический контрольный опыт) удалена с origin.

## Что сделано

`.github/workflows/ci.yml` и `.github/workflows/audit.yml` валидны и дают **полностью зелёный прогон**:
запуск https://github.com/sa100h/planner/actions/runs/37675581232 (SHA `61b20f6`, ветка `wt/t_112fb890`).
Статусы джоб: `fmt` ✅, `clippy` ✅, `test` ✅, `audit` ✅, `deny` ✅, `build-release` ✅, `docker` ✅ (без `Dockerfile`),
плюс check-run «Security audit» ✅ (его публикует `rustsec/audit-check`).

Изменены файлы: `.github/workflows/ci.yml`, `.github/workflows/audit.yml`, `tests/db_schema.rs` (см. раздел о гонке ниже).

## Ход работы (честно: карту довёл координатор)

Воркер `planner-dev` на `qwen3.8-27b` сделал первую версию обоих файлов и запушил её (коммит `7469f77`) —
но GitHub **отверг `ci.yml` целиком**: запуск `37668397059` завершился провалом с 0 джоб и именем запуска,
равным пути файла (характерный признак невалидного workflow-файла). После этого сессия воркера умерла на
лимите контекста модели: `Prompt too long: 64626 tokens exceeds max context window of 64000`,
`Context compression failed after 3 attempts`.

Причину нашёл координатор авторитетным валидатором `actionlint`:

1. `jobs.docker.if: hashFiles('Dockerfile') != ''` — **`hashFiles()` недопустим в `jobs.<id>.if`**
   (доступен только в контекстах шага: `steps.*.if`, `env`, `with` и т.п.). Это дефект исходного черновика,
   который тело карты по ошибке требовало «закрепить» — координатор признаёт свою часть вины.
2. В `DATABASE_URL` и в шаге проверки сервисов осталась заглушка `***` вместо пароля (дефект №2 карты не был исправлен).

Дальше координатор вёл ветку сам: воркер остановлен (`kanban_block`, чтобы двое не писали в одну ветку),
диагноз поставлен контрольным опытом — минимальный workflow на ветке `probe/ci-min` зарегистрировался
и прошёл (`job hello: success`), то есть Actions и триггеры в порядке, дело именно в файле.

## Что чинилось по красным прогонам (одна правка на прогон)

| Запуск | Симптом из лога | Правка |
|--------|-----------------|--------|
| `37668397059` | 0 джоб, имя = путь файла | `hashFiles` вынесен из job-level `if` в шаг: проверка `-f Dockerfile` → `steps.dockerfile.outputs.exists` |
| `37673640618` | audit: `##[error]Input required and not supplied: token` | `with: token: ${{ secrets.GITHUB_TOKEN }}` |
| `37674017741` | test: `redis-cli: command not found` | проверка Redis по протоколу RESP через `python3` (в образе раннера есть), `psql` при этом подтвердил PostgreSQL |
| `37674806541` | audit: `Resource not accessible by integration` (create check-run) | `permissions: checks: write` (+ `issues: write`) |
| `37675581232` | — | **все джобы зелёные** |

## Доказательства из логов (не пересказ)

```
PostgreSQL 18.6 (Debian 18.6-1.pgdg13+2) on x86_64-pc-linux-gnu, compiled by gcc (Debian 14.2.0-19) 14.2.0, 64-bit
redis: redis_version:7.4.11
redis: redis_mode:standalone
```
```
test all_tables_and_indexes_exist ... ok
test check_constraints_reject_bad_data ... ok
test uidemp_generator_is_unique ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.40s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out   # unit
```
```
Всего зависимостей в лок-файле: 509; advisory-db: 1294 записи
No vulnerabilities were found
##[warning]2 warnings found!  Found 2 unmaintained      # async-std, proc-macro-error2 — не уязвимости
```
Повторный прогон (rerun того же запуска, attempt 2) — кэш переиспользован:
```
Cache hit for: v0-rust-test-Linux-x64-ea977744-eb608897
Cache restored successfully
```

## Команды и инструменты

- Валидация workflow: `actionlint .github/workflows/ci.yml .github/workflows/audit.yml` → 0 ошибок
  (бинарник установлен в `~/.local/bin/actionlint`, версия 1.7.7).
- Наблюдение за прогонами: GitHub REST API на Python + urllib (`GITHUB_TOKEN` из `~/.hermes/.env`);
  `gh` в среде нет, `curl` запрещён правилом владельца.

## Незакрытые пункты

- `docs/decisions.md` карта не меняет (по границам). При желании D5 можно дополнить ремаркой про
  обязательные `token` и `checks: write` для `rustsec/audit-check` в приватном репозитории.
- Джоба `docker` проверяет наличие `Dockerfile` и пропускается, пока его нет; сам образ — P0-T4.
- `t_17f03e26` (P0-T2 · ci-pipeline) остаётся в статусе `blocked`: он разбит на T2a/T2b, обе части
  влиты в main. Закрыть или заархивировать карту — решение владельца.
