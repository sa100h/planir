# CI на локальном раннере (self-hosted)

Дата установки: 2026-10-12. Хост: `ci-host` (машина стенда, где живут
PostgreSQL 18, Redis и рабочий чекаут `~/projects/planner`).

## Почему переехали

У приватного репозитория GitHub отводит **2000 минут** GitHub-hosted раннеров в
месяц. Когда они кончаются, джобы **не стартуют вовсе** — в журнале прогона
видно «The job was not started because recent account payments have failed or
your spending limit needs to be increased», а у каждой джобы ноль выполненных
шагов. Это ровно то, что произошло с прогоном `38205853089` (все джобы
`ubuntu-latest` — `failure` за 0 с).

Self-hosted раннеры **не тарифицируются**, поэтому лимит минут на них не
действует. Проверено живым прогоном, а не по документации: в том же пуше, где
все джобы `ubuntu-latest` упали с нулём шагов, пробный workflow `self-hosted
check` (`38205852793`) прошёл на раннере `ci-host-planner` полностью —
6 шагов, `success`.

## Что установлено на хосте

- `~/actions-runner` — раннер `actions/runner` v2.338.0 (tarball 217 МБ,
  контрольная сумма сверена с текстом релиза: `af4b794c…41d32` для linux-x64).
- Регистрация: репозиторий `sa100h/planir`, имя `ci-host-planner`,
  ярлыки `self-hosted, linux, x64, planner`, рабочий каталог `_work`.
- `~/actions-runner/.env` — окружение джоб:
  `PATH` с `~/.cargo/bin` и `~/.local/bin`, `CARGO_TARGET_DIR`, `CARGO_INCREMENTAL=0`.
- Зависимости джоб (вне репозитория): rustup 1.99.0 + компоненты `clippy` и
  `rustfmt` (версия фиксирована `rust-toolchain.toml`), `cargo-audit` 0.22.2,
  `cargo-deny` 0.20.2 (политика `deny.toml` проверена именно на ней),
  `podman-compose`, `psql`, `python3`.

## Как запускать и останавливать

```bash
cd ~/actions-runner && ./run.sh     # запуск (держит соединение с GitHub)
# остановка: Ctrl+C в этой сессии либо kill процесса Runner.Listener
```

Раннер **не поставлен службой**: после перезагрузки хоста его нужно запустить
заново. Запускать в фоне:

```bash
cd ~/actions-runner && nohup ./run.sh >/tmp/runner.log 2>&1 &
```

Снять регистрацию (например, перед переносом на другую машину):

```bash
./config.sh remove --token <removal-token>   # токен: POST /repos/sa100h/planir/actions/runners/remove-token
```

Проверить, что раннер виден и свободен:

```bash
python3 - <<'PY'
import json, os, urllib.request
tok = ...  # токен из ~/.hermes/.env (GITHUB_TOKEN)
req = urllib.request.Request("https://api.github.com/repos/sa100h/planir/actions/runners",
    headers={"Authorization": f"Bearer {tok}", "User-Agent": "hermes"})
print(json.load(urllib.request.urlopen(req))["runners"])
PY
```

## Что изменилось в workflow

`ci.yml` и `audit.yml`: `runs-on: [self-hosted, linux]`, сервисные контейнеры
`postgres`/`redis` убраны (раннер видит живой стенд хоста — PostgreSQL по
unix-сокету с peer-аутентификацией, Redis на 6379), шаг установки тулчейна убран
(он уже стоит на хосте), `rustsec/audit-check` → `cargo audit`,
`EmbarkStudios/cargo-deny-action` → `cargo deny check`, джоба `docker` →
`stand` (`podman-compose config -q` и `podman build` — docker на хосте нет).

Добавлена проверка, что **ни одно испытание не пропущено**: без живой БД
испытания печатают `[пропуск]` и не падают, то есть зелёный прогон ничего не
проверил бы. Шаг считает `[пропуск]` и падает при ненулевом счётчике.

## Замеры (прогон `38206441710`, ветка `chore/selfhosted-check`)

| Джоба | Раннер | Время | Итог |
| --- | --- | --- | --- |
| fmt | ci-host-planner | 13 с | success |
| clippy | ci-host-planner | 13 с | success |
| test | ci-host-planner | 83 с | success (пропусков 0) |
| audit | ci-host-planner | 18 с | success |
| deny | ci-host-planner | 16 с | success |
| build-release | ci-host-planner | 63 с | success |
| stand | ci-host-planner | ~2.5 мин | success (образ `plansrv:ci`) |

Для сравнения: тот же набор на GitHub-hosted стоил 20–40 тарифицируемых минут за
push, а после исчерпания квоты не запускался вообще. Локальный гейт
`scripts/gate.sh` на тёплом кэше проходит за 26 с — им удобно проверять до пуша,
CI остаётся внешним доказательством.

## Место на диске (главный риск)

- `CARGO_TARGET_DIR` у CI **общий** с рабочим чекаутом (`~/projects/planner/target`)
  и задан в `env:` самого workflow — он перекрывает `CARGO_TARGET_DIR` из `.env`
  раннера, поэтому каталог `~/ci-target` так и остаётся пустым (его можно не
  создавать или убрать, чтобы не путал). Артефакты зависимостей
  переиспользуются, холодной сборки нет. Побочный эффект — у каждого пути (свой
  worktree, чекаут раннера) свои хеши метаданных, поэтому каталог растёт: после
  полного прогона CI он доходил до 26 ГБ при 16 ГБ свободных (95 % занято), а на
  карте P6-T1b — до 1.5 ГБ свободных (99 %) после трёх прогонов гейта с новыми
  наборами испытаний. Лечится одним и тем же рычагом (см. ниже).
- Рабочий рычаг — `cargo clean -p plannir` из рабочего чекаута: замерено
  **вернул 21.7 ГиБ** (11370 файлов), цельность чужих зависимостей не трогает,
  следующая сборка занимает минуты.
- Второй рычаг — `podman image prune -f`: висячие образы после сборок стенда
  занимали ~5–6 ГБ (`podman images` показывает `<none>` по 0.5–1.7 ГБ). Команда
  деструктивная (согласие владельца хоста), а главное — **она сносит кэш слоёв
  сборки `stand`**. Замерено на карте P7-T1: после очистки следующая сборка идёт
  вхолодную — **4:47 и ~9 ГБ слоёв** (3.4 ГБ приходится на `cargo chef cook`,
  который заново компилирует все зависимости) — и на этой ноде **падает**
  (`unpacking failed … no space left on device`, прогон `38217337690`). Холодной
  сборке нужно ~9–10 ГБ свободных, тёплой — около нуля. Отсюда правило: очищать
  висячие слои можно, но это цена одной холодной сборки; перед прогоном `stand`
  освободите место заранее (следующий рычаг).
- Третий рычаг — `cargo clean -p plannir` (уже описан выше): вернул 21.7 ГиБ, и
  после него холодная сборка образа (≈9 ГБ) проходит с запасом, а кэш слоёв снова
  становится тёплым — следующие прогоны снова 8 с.
- Джоба `stand` при отказе сборки сама делает `podman image prune -f` и повторяет
  сборку один раз (см. шаг «Build plansrv image» в `ci.yml`) — так прогон
  зелёный даже с холодным кэшем, если место есть. Молча сборка не пропускается:
  «пропуск неотличим от успеха».
- Перед прогоном CI стоит смотреть `df -h /home`: при менее 5 ГБ свободных
  линковка тестовых бинарников падает (`Bus error` в `ld`), и джоба `test`
  краснеет по причине, не связанной с кодом.

## Ограничения

- Раннер выполняет **одну джобу за раз**: остальные стоят в очереди (в прогоне
  выше видно `queued` у fmt/deny, пока шли audit/clippy). Для этого проекта
  хватает: полный прогон — около четырёх минут.
- Джобы идут от пользователя `dev` на хосте стенда: у них тот же доступ, что у
  разработки (в том числе запись в базу `planner`). Доверять можно только
  workflow-файлам этого репозитория — сторонние действия из marketplace на
  self-hosted раннере запускать не стоит.
- Джоба `test` использует ту же БД, что разработка, и таблица `jobs` общая на
  весь прогон `cargo test --workspace`. Набор `tests/jobs_queue.rs` считал
  глубину очереди **по всей таблице** и выбирал задачи **без фильтра по виду** —
  когда рядом появился новый вид строк (напоминания P6-T1), джоба `test` стала
  красной: `depth_counts_pending_jobs` упал при зелёном одиночном прогоне, а тик
  набора мог пометить чужую строку `failed`. Правило, которое из этого следует:
  испытание считает только свои строки — `queue::depth_of_kind` для счётчиков и
  `queue::claim_kinds`/`RunConfig.kinds` для выборки. Утверждение «не считают
  абсолютные числа» из более ранней версии этого документа было неверным —
  проверено красным CI прогона `38209007370`.
- `stand` собирает образ `plansrv:ci` (78.8 МБ). До карты P6-T1b сборка шла с
  `--no-cache` и стоила **5.5–5.6 минуты и ~5.2 ГБ новых слоёв** (3.43 + 1.74 +
  0.08) за прогон: флаг перекрывал кэш, ради которого Dockerfile и написан
  (stage `chef` + `cargo chef cook`), и каждый прогон заново ставил `cargo-chef`
  и пересобирал все зависимости. Теперь `--no-cache` снят, а шаг печатает
  `time` и `df -h /home` до и после сборки — длительность и прирост диска видно
  прямо в логе.

## Таймер очистки кэша (user-level, без root)

Ветка: `rc-0.4.0`, карта t_81b9b172. Скрипт `deploy/hardening/cache-clean.sh`
(в ветке задачи `task/0.4.0-cache-cleanup` @ c919389), установленный на хост как
`~/.local/bin/planner-cache-clean` (mode 755, побайтово идентичен ветке).

**Установка.** User-level systemd (без root): `~/.config/systemd/user/planner-cache-clean.service`
(ExecStart `/bin/bash %h/.local/bin/planner-cache-clean`, Type=oneshot) и
`planner-cache-clean.timer` (OnCalendar=weekly, Persistent=true,
RandomizedDelaySec=1h, WantedBy=timers.target). Timer enabled в креде
пользователя `junai`.

**Проверка (2026-12-13):**
- `systemctl --user status planner-cache-clean.timer` — active (waiting),
  next run Mon 2026-12-14 00:40:59 UTC.
- Живой прогон 13.12 16:42:13: удалены 4 записи (~35 МБ), `done: 4 entries, freed 35M`,
  service Finished/SUCCESS (journalctl --user --unit planner-cache-clean.service).
- Повторный dry-run 13.12 (после live-прогона): `free on /: 28G (threshold 5G)`,
  `dry-run: 0 entries, would free 0B` — ожидаемо: все записи старше 7 дней уже удалены.
- Предохранитель: скрипт сам пропускает очистку, если свободного места >= порога
  (28G >= 5G — не чистит); при активной сборке тоже.

**Замечания.** Таймер user-level (без root); root не требуется. Среда: хост
раннера, пользователь `junai`. Файлы и конфиги — в `deploy/hardening/` ветки
`task/0.4.0-cache-cleanup` (см. `docs/tasks/0.4.8.md`).
