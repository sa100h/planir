# P9-T1 · приёмка работы (приёмщик) — карта `t_7b17e56e`

**ВЕРДИКТ: НЕ ПРИНЯТО** — одна блокирующая находка приёмки (B1): контур в том виде,
в каком он лежит в репозитории, не может отдать прод-URL по HTTPS, потому что Caddy
не дотягивается до `app`. Ни отчёту исполнителя (`docs/tasks/P9-T1.md`), ни ревью
(`t_2987ac79`, `t_7f1660ac`) в этом месте доверять нельзя: находка воспроизведена
моими прогонами, а не вычитана из документов.

## Что принято к проверке и как я проверял

- Ревизия: `origin/planner/t_be7f33d0-p9-t1-prod-deploy-monitoring` @
  `0660d264ecfff339cfa4ef7de278920143e768e1` (сверено `git ls-remote --heads origin`).
  Родительский коммит `3047c57` не рассматривался: находки прошлого ревью на нём живы.
- Свой worktree: `git worktree add --detach .worktrees/acc-p9t1 0660d26` (ветка карты не
  переключалась, правок в дерево не вносилось; `git status --porcelain` после всех
  прогонов пуст).
- Состав ветки против `origin/main` (87353f3): 14 файлов, все — добавления,
  `src/`/`web/` не тронуты:
  `.github/workflows/deploy.yml`, `deploy/Caddyfile.prod`,
  `deploy/grafana/{dashboards/planner-infra.json,provisioning/{dashboards,datasources}.yml}`,
  `deploy/prod/{.env.example,README.md,compose.yaml}`,
  `deploy/prometheus/{alertmanager.yaml,prometheus.yaml,rules/app.rules.yml}`,
  `docs/ops/{deploy.md,monitoring.md}`, `docs/tasks/P9-T1.md`.
- Среда прогонов: podman 5.7.0, podman-compose 1.5.0 (системный), образы локальные —
  `prom/prometheus:latest`, `prom/alertmanager:latest`, `caddy:2.8-alpine`,
  `docker.io/library/node:22-alpine` (для проб механики), `python3` 3.14 + PyYAML 6.0.3.
- Отчёты ревью читал из веток (`git show`): `docs/reviews/P9-T1-review.md`
  @ `42c6005` (`planner/t_2987ac79-p9-t1`), `docs/reviews/P9-T1-review-fix-1.md`
  @ `0a0a0d8` (`planner/t_7f1660ac-p9-t1-fix-1-t_2987ac79`) — **в `main` они не слиты**,
  поэтому карта-приёмщик их видит только через `git show`.
- Живой деплой не выполнялся (запрещено картой): проверялась репозиторная часть плюс
  пробы механики podman-compose на одноразовых мини-стендах. Всё хостовое перечислено
  в §6 как непроверенное.

## 1. B1 (блокирующая). `BIND_ADDR=127.0.0.1:8080` делает шлюз Caddy недостижимым

**Что написано в репозитории:**

| Место | Содержимое |
|---|---|
| `deploy/prod/compose.yaml:49` | `BIND_ADDR: "127.0.0.1:8080"` (сервис `app`), комментарий: «app слушает только loopback; публичный доступ — через Caddy» |
| `deploy/Caddyfile.prod:36,40` | `reverse_proxy http://app:8080` (скрытый путь вебхука и Mini App) |
| `src/bin/server.rs:63` | `tokio::net::TcpListener::bind(config.bind_addr)` — адрес из `BIND_ADDR` уходит прямо в слушатель |
| `deploy/compose.yaml:51` (dev-стенд) | `BIND_ADDR: "0.0.0.0:8080"` — в стенде caddy и app сосуществуют ровно так же, но app слушает все интерфейсы |

`app` и `caddy` — разные сервисы, разные контейнеры, разные сетевые пространства имён:
podman-compose создаёт под с параметрами по умолчанию `--infra=false --share=`
(`podman_compose.py:2102`, `resolve_pod_name` → `pod_<project>`), а такое сочетание
даёт **пустой** набор общих пространств имён — замер:

```
$ podman pod create --name acc-probe-pod --infra=false --share=
$ podman pod inspect acc-probe-pod --format '{{json .SharedNamespaces}}'
[]
```

Значит `127.0.0.1:8080` внутри контейнера `app` — это его собственный loopback, к
которому соседний контейнер `caddy` не имеет доступа. Прокси-цель `app:8080`
разрешается в адрес контейнера app в сети `planner-net`, где никто не слушает.

**Замер (одноразовый мини-стенд, механика 1:1: два сервиса, один `networks: planner-net`,
клиент — `caddy:2.8-alpine` бьёт `http://srv:8080`):**

```
# PROBE A: сервер слушает 127.0.0.1 (как prod-compose:49)
$ podman pod inspect pod_accp9probe --format '{{json .SharedNamespaces}}'
[]
$ podman-compose run --rm cli
wget: can't connect to remote host (10.89.2.2): Connection refused

# PROBE B (контроль): сервер слушает 0.0.0.0 (как dev-стенд)
$ podman-compose run --rm cli
probe-ok
```

Различие ровно в адресе прослушивания, топология та же — значит поломка внесена
строкой `BIND_ADDR` в prod-compose, а не топологией.

**Оператор не может это починить через `/run/planner/app.env`:** в podman-compose
записи `env_file` подставляются первыми, `environment` — вторыми
(`podman_compose.py:1146-1168`), а в podman последний `-e` побеждает. Замер:

```
# compose: env_file LOOP=0.0.0.0, environment LOOP=127.0.0.1
$ podman exec precedence_srv_1 printenv LOOP
127.0.0.1
$ podman-compose run --rm cli
wget: can't connect to remote host (10.89.2.2): Connection refused
```

**Следствия:**

1. Критерий приёмки «прод-URL по HTTPS (полная цепочка, без редиректов)» не
   выполняется в принципе — цепочка обрывается между Caddy и app, независимо от
   сертификата ACME. Проверка `caddy validate` этого не показывает: она разбирает
   конфиг, но не проверяет достижимость upstream.
2. Отчёт карты §«что нельзя проверить без прод-хоста» перечисляет ACME, `getWebhookInfo`,
   доставку алерта, миграции, дашборды, digest'ы — и не называет этот обрыв. Строка
   `deploy/prod/README.md:6` и комментарий `compose.yaml:166-167` подают loopback как
   свойство архитектуры («caddy — единственный публичный вход»), хотя он же и делает
   шлюз нерабочим. Хостовое (запуск контура) тут выдано за спроектированное.
3. Ревьюер `t_7f1660ac` в находке Н1 сам пишет «в проде Caddy ходит на `app:8080` из
   сети `planner-net`» — то есть исходит из того, что ход работает; эта посылка неверна,
   и находка Н1 (атрибуция адреса клиента) вторична по отношению к B1.

**Что чинит (решение за координатором, я правку не делаю):**

- либо `BIND_ADDR: "0.0.0.0:8080"` для `app` в prod-compose (как в dev-стенде),
  изоляция периметра — фаервол `deploy/firewall.sh` + отсутствие публикации портов;
- либо `caddy` в одном сетевом пространстве с app (`network_mode: service:app`) и
  `reverse_proxy http://127.0.0.1:8080` — тогда loopback-замысел сохраняется буквально.

## 2. Критерий → команда → вывод → итог

### A. Пункты карточки приёмщика

| Критерий | Команда | Вывод | Итог |
|---|---|---|---|
| `podman-compose config`, базовый профиль | `podman-compose -f deploy/prod/compose.yaml config` (env-заглушки: `PG_URL`, `PG_PASSWORD`, `MINIO_ROOT_*`, `PG_EXPORTER_DSN`, `GRAFANA_ADMIN_*`, `WEBHOOK_DOMAIN`, `WEBHOOK_PATH`) | `exit=0`, 150 строк | ✅ |
| то же, профиль monitoring | `podman-compose --profile monitoring -f deploy/prod/compose.yaml config` | `exit=0`, 218 строк, 12 сервисов, 6 томов; новых каталогов в `deploy/` не создано (`git status` пуст) | ✅ |
| порядок «миграции до старта app» | `python3` по разобранному YAML + чтение `podman_compose.py` | `app.depends_on.migrate = {'condition': 'service_completed_successfully'}`, то же у `jobs`; `migrate.command=['--migrate']`, `restart=no`; podman-compose 1.5.0 понимает условие (`podman_compose.py:1373` → `ServiceDependencyCondition.STOPPED`), то есть порядок держится инструментом проекта | ✅ |
| все YAML `deploy/` парсятся | `python3 yaml.safe_load` по `deploy/**/*.y(a)ml` + `.github/workflows/*.yml` | 11/11 OK, ошибок 0 | ✅ |
| пять алертов §12.5 с порогами | `promtool check rules` + разбор `app.rules.yml` | 4 группы, ровно 5 правил (см. §3), `promtool check config` → `SUCCESS: 1 rule files found` + `SUCCESS: 5 rules found`; лишних (`AppDown`, `DiskFull`, `PostgresErrors`) нет | ✅ |
| фиксация образов по digest | разбор `image:` в prod-compose | 12 сервисов, 12 ссылок вида `repo:tag@sha256:…`, 10 различных образов, но **все значения — `PLACEHOLDER_DIGEST_*`** | ⚠️ синтаксис есть, значений нет; отчёт это называет явно (`docs/tasks/P9-T1.md`, раздел про digest'ы) |
| отсутствие секретов | своя проверка (шаблоны: telegram-токен `\d{8,10}:[A-Za-z0-9_-]{30,}`, длинный base64, `(password\|secret\|token\|api_key\|salt\|dsn)\s*[:=]\s*<литерал>`, `BEGIN … PRIVATE KEY`) по 14 файлам карты | 0 находок; два срабатывания на «длинный base64» — это пути томов Grafana (`…/provisioning/dashboards.yml`), ложные. В `alertmanager.yaml` — `__TELEGRAM_BOT_TOKEN__` и `chat_id: 123456789`, в `.env.example` значения пусты, в compose — формы `${VAR:?…}` | ✅ |
| наличие `.github/workflows/deploy.yml` | чтение + воспроизведение его гейта | файл есть (109 строк): `workflow_dispatch` + тег, `environment: production`, сборка `podman build`, гейт обоих профилей, `podman push`, печать digest. Гейт повторён с теми же заглушками, что в файле | ✅ |
| инструментальные прогоны (не из списка карточки, но из отчёта) | `promtool check config`, `amtool check-config`, `caddy validate` | см. ниже §4 — все три зелёные | ✅ |

### B. Критерии приёмки ТЗ/декомпозиции P9-T1

| Критерий | Команда/проверка | Вывод | Итог |
|---|---|---|---|
| прод-URL по HTTPS, полная цепочка, без редиректов | `caddy validate` + `caddy adapt` + пробы достижимости | `Valid configuration`; в адаптированном JSON `"host":["planner.example.org"]`, `"path":["/webhook/0123456789ab"]`, `automatic_https.disable_redirects: true` — разбор и «без редиректов» чисты. **Но** цепочка Caddy→app обрывается (B1) | ❌ блокирует |
| `getWebhookInfo` чист | — | нужен живой бот и публичный URL; процедура и критерий описаны (`docs/ops/deploy.md` §5) | ⏸ только на хосте |
| тестовый алерт доставлен | — | нужен запущенный Alertmanager и реальные `bot_token`/`chat_id`; конфиг грузится (`amtool check-config` → SUCCESS) | ⏸ + команда в доке с неверным именем контейнера (B2) |
| деплой и откат воспроизведены | `podman-compose up --help`, `run --help`, чтение `podman_compose.py` | `--force-recreate` есть; `run --rm <service>` принимает сервис и сам поднимает зависимости (`podman_compose.py:3424-3442`); `git log -p -1 -- deploy/prod/compose.yaml \| grep -m1 'image: registry'` печатает строку образа. Процедуры отката синтаксически воспроизводимы; проверка «после запуска» (§6) — нет: B2 и B3 | ⏸ частично |
| пять алертов §12.5 | `promtool check rules` | 5/5 поимённо | ✅ |

Итого: все гейты-прогоны зелёные (9/10 — провален ключевой критерий HTTPS-цепочки),
полностью выполнено 5 пунктов карточки из 8, два — с оговоркой (digest'ы, цепочка).

## 3. Пять алертов §12.5 — правило, метрика, порог (мой разбор файла)

| Сигнал (ТЗ стр. 462) | Правило | Метрика | Порог в файле | Severity | Соответствие спеке |
|---|---|---|---|---|---|
| 401-всплеск (fake webhook) | `Webhook401Spike` | `planner_webhook_requests_total{code="401"}` | `> 5` за 5 мин, `for: 5m` | page | числа в спеке нет — решение координатора, названо решением |
| глубина очередей | `JobsQueueDepthHigh` | `planner_jobs_queue_depth` | `> 10000`, `for: 5m` | page | совпадает (стр. 308) |
| p95 > 1s | `HttpP95Slow` | `planner_http_request_duration_seconds_bucket` | `histogram_quantile(0.95, …) > 1` за 5 мин, `for: 5m` | warning | совпадает |
| вебхук молчит 5 мин | `TelegramUpdatesSilent` | `planner_telegram_updates_total` | `sum(rate(…[5m])) == 0`, `for: 5m` | page | совпадает |
| 5+ неудачных синков на подключение | `CalendarSyncFailures` | `planner_calendar_sync_failures_total` | `sum by (connection_id)(increase(…[15m])) > 5`, `for: 5m` | warning | **сдвиг на единицу**: «5+» = срабатывание на 5-й неудаче, `> 5` — на 6-й; проза рядом (`docs/tasks/P9-T1.md:74`, `docs/ops/monitoring.md:36`) говорит «на 5 неудачах», таблицы в тех же файлах — «> 5» |

Пометки `contour: prod` у всех пяти правил есть; `for:` у синка 5 мин при окне 15 мин
(то есть фактическое срабатывание ≈ 20 мин после начала серии отказов) — решение, в
доках не оговорено.

## 4. Находки ревьюера: подтверждение (8/8 воспроизведены)

| Находка (`docs/reviews/P9-T1-review-fix-1.md`) | Моя проверка | Подтверждение |
|---|---|---|
| Н1. `TRUSTED_PROXY_CIDRS` нигде не задана | `grep -rn TRUSTED_PROXY_CIDRS deploy/ docs/ops/` → пусто; переменная есть только в `src/config.rs:84` | ✅ подтверждена |
| Н2. Том `amdata` смонтирован в `/etc/alertmanager`, состояние живёт в другом месте | `podman run … alertmanager --help` → `--storage.path="data/"`; `podman image inspect prom/alertmanager:latest` → `WorkingDir=/alertmanager`, `Cmd=[--config.file=/etc/alertmanager/alertmanager.yml --storage.path=/alertmanager]`; в compose `command` перекрывает `Cmd`, значит состояние — `/alertmanager/data` вне тома (`compose.yaml:220` `amdata:/etc/alertmanager`) | ✅ подтверждена |
| Н3. `.env.example:70` обещает `--config.expand-env=true` | строка на месте; `alertmanager --help \| grep -ci expand` → `0` | ✅ подтверждена |
| Н4. Подсказка `README.md:58` (`grep -A2 'source: \.\.'`) не находит ничего | `grep -c 'source:'` по выводу `config` → 0 в базовом профиле и 0 в monitoring (тома рендерятся строкой `../Caddyfile.prod:/etc/caddy/Caddyfile:ro`) | ✅ подтверждена |
| Н5. `ALERTMANAGER_CONFIG` отсутствует в `.env.example` | `grep -rn ALERTMANAGER_CONFIG` → только `compose.yaml:215,219`, `README.md:60`, `deploy.md:46`; в шаблоне её нет | ✅ подтверждена |
| Н6. «Пустое значение останавливает запуск» верно не для всех переменных | в `compose.yaml` 10 форм подстановки: 7 защищены `${VAR:?…}` (`PG_URL`, `PG_PASSWORD`, `MINIO_ROOT_*`, `PG_EXPORTER_DSN`, `GRAFANA_ADMIN_*`), у `ALERTMANAGER_CONFIG` — дефолт `${VAR:-…}`, а `WEBHOOK_DOMAIN`/`WEBHOOK_PATH` — голые `${VAR}`. Замер: `config` с пустыми значениями → `exit=0`; `caddy validate` с пустыми → `Valid configuration` | ✅ подтверждена |
| Н7. Порог синка сдвинут на единицу относительно «5+» | см. §3 (выражение `> 5`, проза «на 5 неудачах») | ✅ подтверждена |
| Н8. Убраны `DiskFull`/`AppDown`/`PostgresErrors` | `grep -rn 'DiskFull\|AppDown\|PostgresErrors' deploy/prometheus/` → пусто; при этом `docs/ops/monitoring.md:50-51` утверждает, что инфраструктурные метрики «покрывают инцидент №5 (диск) из runbook» — метрики собираются, правила по диску нет | ✅ подтверждена (как наблюдение) |

Все шесть блокирующих находок прошлого ревью (`t_2987ac79`) закрыты — воспроизвёл:

```
$ podman-compose -f deploy/prod/compose.yaml config                     → exit=0 (150 строк)
$ podman-compose --profile monitoring -f deploy/prod/compose.yaml config → exit=0 (218 строк)
$ podman run --rm -v ./deploy/prometheus:/etc/prometheus:ro --entrypoint /bin/promtool \
    prom/prometheus:latest check config /etc/prometheus/prometheus.yaml
  SUCCESS: 1 rule files found / SUCCESS: … is valid prometheus config file syntax / SUCCESS: 5 rules found
$ podman run --rm --entrypoint /bin/amtool -v ./deploy/prometheus/alertmanager.yaml:/etc/alertmanager/alertmanager.yaml:ro \
    prom/alertmanager:latest check-config /etc/alertmanager/alertmanager.yaml
  Checking '/etc/alertmanager/alertmanager.yaml'  SUCCESS   → 1 receivers
$ podman run --rm -e WEBHOOK_DOMAIN=planner.example.org -e WEBHOOK_PATH=/webhook/0123456789ab \
    -v ./deploy/Caddyfile.prod:/etc/caddy/Caddyfile:ro caddy:2.8-alpine caddy validate --config /etc/caddy/Caddyfile
  Valid configuration
```

Плюс сверенные мелочи: относительные источники всех шести bind-томов существуют
(`../Caddyfile.prod`, `../prometheus/{prometheus.yaml,rules}`, `../grafana/{provisioning/*.yml,dashboards}`);
дашборд `planner-infra.json` — 4 панели (диск, соединения/дедлоки/доступность Postgres),
метрик `planner_*` в нём нет (ожидаемо до P9-T2); датасурс Grafana —
`http://prometheus:9090`.

## 5. Находки приёмки (неблокирующие)

- **B2. Имена контейнеров в процедурах не соответствуют прод-контуру.** Имя проекта
  podman-compose берёт из имени каталога compose-файла (`podman_compose.py:2199-2200,
  2265`). Для `deploy/prod/compose.yaml` это `prod`, замер:
  `podman-compose up -d` в каталоге `…/prod/` создал контейнер `prod_srv_1`.
  Значит реальные имена — `prod_app_1`, `prod_migrate_1`, `prod_jobs_1`,
  `prod_alertmanager_1`, а в документации стоят имена dev-стенда
  (`deploy/compose.yaml` → проект `deploy`): `docs/ops/deploy.md:109-111,121,125`
  (`deploy_migrate_1`, `deploy_app_1`, `deploy_alertmanager_1`) и
  `docs/ops/monitoring.md:68`. Команды «проверка после запуска» и «тестовый алерт»
  в таком виде не выполнятся.
- **B3. `wget` в образе приложения нет, а команды проверки на нём построены.**
  Runtime-стадия `Dockerfile:106` — `debian:trixie-slim` без единой установки пакетов
  (`grep -rn 'apt-get install\|apk add'` по репозиторию → 0 совпадений). Содержимое
  базового слоя (31 МБ, распакован из `podman save … debian:trixie-slim`): 3271 запись,
  `usr/bin/wget`, `usr/bin/curl`, `usr/bin/nc` — ни одного. То есть
  `podman exec … wget -qO- http://127.0.0.1:8080/healthz` (`docs/ops/deploy.md:111`,
  также `docs/vps-deploy.md:141-142,239`) не сработает; нужен внешний клиент
  (`podman run --rm --network container:prod_app_1 …` или проверка через Caddy/логи).
- **B4. `deploy/prod/.env.example:7-8` про `.gitignore` неверно.** Там сказано «см.
  `.gitignore`: root `.env.example` игнорируется». В `.gitignore` — `.env` плюс
  исключение `!.env.example`, а корневой `.env.example` вообще отслеживается git
  (`git ls-files .env.example` → путь; `git check-ignore -v .env.example` → не игнорируется).
- **B5. Мелочи расхождений текста с фактами.** (а) `compose.yaml:12-14` обещает, что до
  P9-T2 «метрики приложения собираются из JSON-лога и `/healthz`» — `docs/ops/monitoring.md:52-53`
  говорит только про JSON-лог, скрейпа `/healthz` в `prometheus.yaml` нет;
  (б) `deploy/grafana/provisioning/dashboards.yml:8-9` упоминает дашборды
  `app_overview`/`app_requests` и «работают dashboards: postgres и infrastructure» —
  в репозитории один файл дашборда (`planner-infra.json`).

## 6. Чего не смог проверить (и почему)

| Не проверено | Причина |
|---|---|
| выпуск сертификата ACME (TLS-ALPN-01, лимиты Let's Encrypt) | нужен публичный хост с DNS; `caddy validate` проверяет только разбор конфига |
| `getWebhookInfo` | нужен живой бот, `setWebhook` и публичный URL |
| доставка тестового алерта в Telegram | нужны запущенный Alertmanager и реальные `bot_token`/`chat_id` в хостовой копии конфига |
| миграции на живой БД и фактический порядок «migrate → app» при `up -d` | прод-хоста нет; проверена только структура (`depends_on: service_completed_successfully`) и поддержка условия инструментом |
| реальные digest'ы образов | образы не опубликованы; в файле 12 заглушек `PLACEHOLDER_DIGEST_*` (10 различных) |
| имена метрик `planner_*` | `/metrics` — карта P9-T2; имена в ТЗ не зафиксированы, то есть это контракт для P9-T2, а не проверенный факт |
| рендер панелей Grafana | нужны живые серии в Prometheus |
| rootless-монтирование `/`, `/proc`, `/sys` для `node_exporter` | нужен сам прод-хост (SELinux/права) |
| сквозной `podman-compose up -d` прод-контура | образы — заглушки реестра `registry.example`; запуск локального образа приложения заблокирован политикой окружения (сканер не пропускает образы из `localhost`), поэтому B1 проверен пробой механики 1:1, а не этим контуром |

## 7. Что нужно координатору

1. Закрыть **B1** (репозиторная правка, 1 строка + согласование с Caddyfile) и вернуть
   карту на исполнителя/ревьюера: без этого критерий «прод-URL по HTTPS, полная
   цепочка» не выполним.
2. Решить по Н1 и Н2 (по 1–2 строки, ревьюер рекомендовал до реального деплоя) — их
   можно внести одним заходом с B1.
3. B2–B5 — правки документации (имена контейнеров, команда проверки, два абзаца), также
   одним заходом.
4. Слить в `main` оба отчёта ревью (ветки `planner/t_2987ac79-p9-t1` @ `42c6005`,
   `planner/t_7f1660ac-p9-t1-fix-1-t_2987ac79` @ `0a0a0d8`) и этот отчёт приёмки, чтобы
   следующая итерация видела всю историю.

---

### Приложение: как воспроизвести B1 (≈1 минута, прод не нужен)

```bash
mkdir -p /tmp/acc-b1/prod && cat > /tmp/acc-b1/compose.yaml <<'YAML'
services:
  srv:
    image: docker.io/library/node:22-alpine
    environment:
      LOOP: "127.0.0.1"          # заменить на 0.0.0.0 — контроль
    command: ["sh","-c","node -e \"require('http').createServer((q,s)=>s.end('ok')).listen(8080, process.env.LOOP)\""]
    networks: [planner-net]
  cli:
    image: docker.io/library/caddy:2.8-alpine
    depends_on: [srv]
    command: ["sh","-c","sleep 3; wget -q -O- --timeout=5 http://srv:8080"]
    networks: [planner-net]
networks:
  planner-net: {driver: bridge}
YAML
cd /tmp/acc-b1 && podman-compose up -d srv && podman-compose run --rm cli
# 127.0.0.1 → «wget: can't connect to remote host (10.89.x.x): Connection refused»
# 0.0.0.0   → «ok»
# после пробы: podman-compose down
```
