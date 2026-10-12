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
- Регистрация: репозиторий `sa100h/planner`, имя `ci-host-planner`,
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
./config.sh remove --token <removal-token>   # токен: POST /repos/sa100h/planner/actions/runners/remove-token
```

Проверить, что раннер виден и свободен:

```bash
python3 - <<'PY'
import json, os, urllib.request
tok = ...  # токен из ~/.hermes/.env (GITHUB_TOKEN)
req = urllib.request.Request("https://api.github.com/repos/sa100h/planner/actions/runners",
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

- `CARGO_TARGET_DIR` у CI **общий** с рабочим чекаутом (`~/projects/planner/target`):
  артефакты зависимостей переиспользуются, холодной сборки нет. Побочный эффект —
  у каждого пути (свой worktree, чекаут раннера) свои хеши метаданных, поэтому
  каталог растёт: после первого полного прогона CI он дошёл до 26 ГБ при 16 ГБ
  свободных на диске (95 % занято).
- Рабочий рычаг — `cargo clean -p plannir` из рабочего чекаута: замерено
  **вернул 21.7 ГиБ** (11370 файлов), цельность чужих зависимостей не трогает,
  следующая сборка занимает минуты.
- Второй рычаг — `podman image prune -f`: висячие образы после сборок стенда
  занимали ~5 ГБ (`podman images` показывает `<none>` по 1.7–3.4 ГБ).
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
- Джоба `test` использует ту же БД, что разработка. Испытания работают на своих
  фикстурах и не считают абсолютные числа в общих таблицах (AGENTS.md), а
  миграции идемпотентны — параллельный прогон локального гейта и CI конфликтов
  не даёт, но при отладке это стоит помнить.
- `stand` собирает образ `plansrv:ci` (78.8 МБ) с `--no-cache`: база берётся из
  локального кеша podman, новых загрузок нет, но каждый прогон оставляет новый
  слой.
