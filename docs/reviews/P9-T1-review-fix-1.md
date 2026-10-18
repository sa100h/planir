# P9-T1 · отчёт-ревью правок после `t_2987ac79` (ревьюер) — карта `t_7f1660ac`

**ВЕРДИКТ: ПРИНЯТО — правки достаточны.** Все 6 блокирующих находок прошлого ревью
закрыты, и каждую я воспроизвёл своим прогоном (5 гейтов, все зелёные). Осталось
6 неблокирующих замечаний: 2 конфигурационных (рекомендую внести до реального
деплоя, каждое — 1–2 строки), 3 расхождения документации с фактическим выводом
команд и 1 мелочь про порог. Ни одно из них не опровергает ни одной находки
прошлого ревью и не ломает критериев приёмки P9-T1.

- Ревьюируемое: `origin/planner/t_be7f33d0-p9-t1-prod-deploy-monitoring`,
  HEAD `0660d264ecfff339cfa4ef7de278920143e768e1` (сверено и локально, и
  `git ls-remote origin`; предпросмотренная сдача — `3047c57`).
- Правки — один коммит `0660d26`, 11 файлов (9 M, 2 A), +663/−215:
  `.github/workflows/deploy.yml` (A), `docs/tasks/P9-T1.md` (A),
  `deploy/Caddyfile.prod`, `deploy/prod/{compose.yaml,.env.example,README.md}`,
  `deploy/prometheus/{prometheus.yaml,alertmanager.yaml,rules/app.rules.yml}`,
  `docs/ops/{deploy.md,monitoring.md}`. Вся ветка против `origin/main` — 14 файлов,
  все `A`; `src/` и `web/` не тронуты (0 файлов) — правило карты соблюдено.
- Метод: копия ветки распакована отдельно
  (`git archive 0660d26 | tar -x -C /home/dev/.hermes/profiles/reviewer-remote/cache/scratch/p9t1fix.vRDi`),
  свой worktree (`planner/t_7f1660ac-…`) не переключался и не менялся: в нём только
  этот отчёт. Образы для гейтов — те же, что в прошлом ревью:
  `docker.io/prom/prometheus:latest`, `docker.io/prom/alertmanager:latest`,
  `docker.io/library/caddy:2.8-alpine` (тот же тег, что запинован в
  `deploy/prod/compose.yaml:169`), `podman-compose` системный (1.5.0, podman 5.7.0).

## 1. Пять команд-гейтов — сырой вывод моих прогонов

Переменные окружения для рендера (заглушки):
`WEBHOOK_DOMAIN=planner.example.org`, `WEBHOOK_PATH=/webhook/0123456789ab`,
`PG_URL=postgresql://planner:pw@postgres:5432/planner`, `PG_PASSWORD=pw`,
`MINIO_ROOT_USER=minioadmin`, `MINIO_ROOT_PASSWORD=minioadminpw`,
`PG_EXPORTER_DSN=postgresql://planner:pw@postgres:5432/planner?sslmode=disable`,
`GRAFANA_ADMIN_USER=admin`, `GRAFANA_ADMIN_PASSWORD=adminpw`.

### Гейт 1 — `podman-compose -f deploy/prod/compose.yaml config` → exit 0

```
exit=0            # stderr пуст, stdout 150 строк
$ grep -E '^  [a-z_]+:'  → 14 совпадений
  app: caddy: jobs: migrate: minio: postgres: redis:
  amdata: caddydata: grafdata: miniodata: pgdata: promdata:
```

### Гейт 2 — `podman-compose --profile monitoring -f deploy/prod/compose.yaml config` → exit 0

```
exit=0            # stderr пуст, stdout 218 строк
  alertmanager: app: caddy: grafana: jobs: migrate: minio: node_exporter:
  postgres: postgres_exporter: prometheus: redis:
  amdata: caddydata: grafdata: miniodata: pgdata: promdata:
$ diff <find deploy -type d до> <после>  →  (no new dirs)
```

Находка 1 прошлого ревью закрыта: `node_exporter.volumes` теперь
`['/proc:/proc:ro', '/sys:/sys:ro', '/:/host:ro']` — строки, а не словарь; профиль
рендерится (12 сервисов, 6 томов).

### Гейт 3 — `promtool check config` → exit 0

```
$ podman run --rm --entrypoint /bin/promtool -v ./deploy/prometheus:/etc/prometheus:ro \
    prom/prometheus:latest check config /etc/prometheus/prometheus.yaml
Checking /etc/prometheus/prometheus.yaml
  SUCCESS: 1 rule files found
 SUCCESS: /etc/prometheus/prometheus.yaml is valid prometheus config file syntax

Checking /etc/prometheus/rules/app.rules.yml
  SUCCESS: 5 rules found

exit=0
```

Находка 3 закрыта: `rule_files` — в корне (`prometheus.yaml:47`), в
`alerting:` остался только `alertmanagers`.

### Гейт 4 — `amtool check-config` → exit 0

```
$ podman run --rm --entrypoint /bin/amtool \
    -v ./deploy/prometheus/alertmanager.yaml:/etc/alertmanager/alertmanager.yaml:ro \
    prom/alertmanager:latest check-config /etc/alertmanager/alertmanager.yaml
Checking '/etc/alertmanager/alertmanager.yaml'  SUCCESS
Found:
 - global config
 - route
 - 0 inhibit rules
 - 1 receivers
 - 0 templates
exit=0
```

Находка 4 закрыта: `telegram_configs` — список (одна запись), поля ровно
`bot_token`/`chat_id`/`send_resolved`.

### Гейт 5 — `caddy validate` на `caddy:2.8-alpine` → exit 0

```
$ podman run --rm -v ./deploy/Caddyfile.prod:/etc/caddy/Caddyfile:ro \
    -e WEBHOOK_DOMAIN=planner.example.org -e WEBHOOK_PATH=/webhook/0123456789ab \
    --entrypoint caddy caddy:2.8-alpine validate --config /etc/caddy/Caddyfile --adapter caddyfile
{"level":"info","msg":"adapted config to JSON","adapter":"caddyfile"}
{"level":"info","logger":"http.auto_https","msg":"server is listening only on the HTTPS port but
  has no TLS connection policies; adding one to enable TLS","server_name":"srv0"}
{"level":"info","logger":"http.auto_https","msg":"automatic HTTP->HTTPS redirects are disabled","server_name":"srv0"}
Valid configuration
exit=0
```

Находка 5 закрыта. Дополнительно сверил адаптированный JSON с контролем —
минимальный Caddyfile `https://planner.example.org { reverse_proxy ... }` в том же
образе:

```
$ caddy adapt  →  наш файл: apps: ['http']  (tls-приложения нет)
$ caddy adapt  →  контроль:  apps: ['http']  (tls-приложения нет)
$ caddy adapt (наш файл, реальный домен): "match":[{"host":["planner.example.org"]},
                                            "match":[{"path":["/webhook/0123456789ab"]}
```

То есть `auto_https disable_redirects` не отменяет автоматический HTTPS (набор
приложений такой же, как у голого `https://domain`), а скрытый путь реально стал
матчером в `handle`, как и заявлено в отчёте.

## 2. Что сверил по существу

| Пункт карты | Чем проверял | Вывод |
|---|---|---|
| Находка 2: относительные источники bind | `python3` — `join(dirname(compose), src)` для каждого `:ro`-тома | 6/6 источников разрешаются от `deploy/prod/` и существуют (`../Caddyfile.prod`, `../prometheus/prometheus.yaml`, `../prometheus/rules`, `../grafana/provisioning/*.yml`, `../grafana/dashboards`) |
| Находка 2: «podman-compose создаст пустые каталоги» | проба: мини-compose с несуществующим источником `./missing-dir-target/cfg.yaml` | подтверждено замером — `podman-compose up` создал и каталог, и сам `cfg.yaml` **каталогом**. Значит правка путей не косметика: с прежними путями сервисы получили бы каталог вместо конфига |
| Находка 6: набор алертов | `promtool check rules` (5 правил) + чтение `app.rules.yml` | в файле ровно 5 правил, поимённо совпадают с §12.5 ТЗ (стр. 462): `Webhook401Spike`, `JobsQueueDepthHigh`, `HttpP95Slow`, `CalendarSyncFailures`, `TelegramUpdatesSilent`; лишних (`AppDown`, `DiskFull`, `PostgresErrors`) нет |
| Находки 8–10: секреты | `grep -rnE "(password\|bot_token\|secret\|api_secret\|access_key)['\"]?\s*[:=]\s*['\"]?[A-Za-z0-9_./:-]{4,}" deploy/prod deploy/prometheus deploy/Caddyfile.prod \| grep -v '$\{\|__TELEGRAM\|123456789\|placeholder'` | пусто. `POSTGRES_PASSWORD`, `MINIO_ROOT_*`, `DATABASE_URL`, `PG_EXPORTER_DSN`, `GF_SECURITY_ADMIN_*` — только формы `${VAR:?…}`/`${VAR}`; `alertmanager.yaml` — `__TELEGRAM_BOT_TOKEN__` и `123456789`; `caddydata:/data` |
| Находка 7: digest | `grep -c 'image:'` → 12, `grep -o 'PLACEHOLDER_DIGEST_[A-Z]*' \| sort -u` → 10 | 12 ссылок, 10 различных заглушек — как и заявлено в отчёте; заглушки названы в `docs/tasks/P9-T1.md` §«что нельзя проверить» |
| Находка 7: команда получения digest | собрал свой образ (`FROM scratch`) и снял `podman inspect` на podman 5.7.0 | `Digest=sha256:ecc49e29…` — **непустой**; `RepoDigests=[localhost/plansrv-digtest@sha256:ecc49e29…]`. То есть `podman inspect --format '{{.Digest}}'` (deploy.md §3, `deploy.yml:99`) действительно даёт значение, в отличие от прежнего `{{index .RepoDigests 0}}`. Форма совпадает с уже принятым правилом `deploy/hardening.md:64` |
| Находка 11: отчёт карты | чтение `docs/tasks/P9-T1.md` (117 строк) | есть; что сделано, гейты с выводом, таблица алертов, раздел «что нельзя проверить без прод-хоста», таблица правок по находкам 1–15 |
| Находка 12: деплой/откат/вебхук/CI | чтение `docs/ops/deploy.md` (§4 тег, §5 `setWebhook`/`getWebhookInfo`, §6 тестовый алерт, §7 откат на предыдущий digest) и `.github/workflows/deploy.yml` | есть; `deploy.yml` — `workflow_dispatch` с тегом, `environment: production`, сборка `podman build`, проверка обоих профилей compose, `podman push`, печать digest |
| Находка 13: `.env.example` | сверка с `src/config.rs` (29 переменных clap `env = "…"`) | не хватает только `BIND_ADDR`, `DATABASE_URL`, `TRUSTED_PROXY_CIDRS`; первые два compose задаёт сам, третий — см. Н1 |
| Находка 15: «хост vs контейнеры» | чтение `docs/ops/deploy.md` §«Что должно быть на хосте» | есть таблица, хостовых PG/Redis/MinIO не требуется |
| YAML всего `deploy/` и workflows | `python3 yaml.safe_load` по glob | 11 файлов, 0 ошибок — совпадает с заявленным в отчёте числом |
| Порядок «миграции до старта» | `grep -n service_completed_successfully /usr/lib/python3/dist-packages/podman_compose.py` | `1373: "service_completed_successfully": ServiceDependencyCondition.STOPPED` — **в проекте нет docker, есть podman-compose 1.5.0**, и он эту зависимость понимает (не игнорирует), так что критерий держится тем инструментом, которым проект пользуется |
| Отчёт обещает отсутствие `--config.expand-env` у Alertmanager | `podman run --entrypoint /bin/alertmanager prom/alertmanager:latest --help \| grep -ci expand` | 0 совпадений — посылка правки подтверждена замером |

## 3. Расхождения между докладом координатора и фактическим выводом команд

Все — неблокирующие. Доверяю выводу команд (что и записано).

- **Н3. `.env.example:70` противоречит самой правке.** Комментарий утверждает:
  «Alertmanager → Telegram (подставляется через `--config.expand-env=true`)», тогда
  как шапка `deploy/prometheus/alertmanager.yaml:10-14`, `docs/ops/deploy.md` §2 и
  мой замер (`--help`, 0 совпадений по `expand`) говорят обратное: флага нет,
  значения подставляет оператор в хостовую копию. Строка осталась от прежнего
  подхода и уводит оператора в несуществующий флаг.
- **Н4. Подсказка в `deploy/prod/README.md:58` не находит ничего.** Предложено
  `podman-compose -f deploy/prod/compose.yaml config | grep -A2 'source: \.\.'`;
  в выводе `config` тома рендерятся короткой формой строкой
  (`'../Caddyfile.prod:/etc/caddy/Caddyfile:ro'`), ключа `source:` нет ни разу —
  `grep -c 'source:'` = 0 и для базового профиля, и для `monitoring`. Работающая
  проверка той же цели: `grep -oE '\.\./[^:]+' ` по выводу `config` (или `find` по
  `deploy/`).
- **Н6. Обещание «пустое значение останавливает запуск» верно не для всех
  переменных.** `docs/ops/deploy.md:9`, `deploy/prod/README.md:35`,
  `deploy/prod/.env.example:74-75` обещают формы `${VAR:?…}`; из
  `WEBHOOK_DOMAIN`/`WEBHOOK_PATH` таких форм нет. Замеры: `config` без этих
  переменных → `exit=0`, в рендере `caddy.environment = {'WEBHOOK_DOMAIN': '',
  'WEBHOOK_PATH': ''}`; `caddy validate` при пустых значениях тоже `exit=0`, а
  адаптированный конфиг получает сервер без host-матчера (в JSON нет
  `"host":[...]`, есть только `automatic_https.disable_redirects`) — то есть
  отказ будет не на старте, а на хосте, и не «остановкой запуска», а тихим
  отсутствием сайта/сертификата. Лечится двумя символами: `${WEBHOOK_DOMAIN:?…}`,
  `${WEBHOOK_PATH:?…}` в `deploy/prod/compose.yaml:179-180`.

## 4. Находки этого ревью (все неблокирующие)

1. **Н1 (рекомендую закрыть до реального деплоя). `TRUSTED_PROXY_CIDRS` нигде не
   задана и не упомянута.** `src/config.rs:82-88` — переменная с дефолтом `""`,
   и именно она решает, брать ли адрес клиента из `X-Forwarded-For`
   (`src/http/middleware/ratelimit.rs:117,185-235`). В проде Caddy ходит на
   `app:8080` из сети `planner-net`, то есть сокет-пир — адрес контейнера Caddy,
   а не loopback. С пустым списком все запросы атрибутируются адресу Caddy:
   per-IP лимит вырождается в один общий бакет на всех пользователей, а в
   админ-панели (`src/admin/routes.rs:175-181`) показывается адрес Caddy.
   Ни `deploy/prod/compose.yaml`, ни `.env.example` переменную не содержат.
   Минимум: строка `TRUSTED_PROXY_CIDRS=<CIDR сети planner-net>` в шаблоне и в
   `environment` сервисов `app`/`jobs`.
2. **Н2 (рекомендую закрыть до реального деплоя, 1 строка). Том `amdata` смонтирован
   в `/etc/alertmanager`, а состояние Alertmanager лежит в другом месте.** Замер:
   `alertmanager --help` → `--storage.path="data/"`, `podman inspect` → WORKDIR
   образа `/alertmanager`; значит silences/nflog живут в `/alertmanager/data` и
   при пересоздании контейнера теряются. Это тот же класс, что закрытая находка 10
   (у Caddy том перенесён из `/etc/caddy` в `/data`), у Alertmanager — не перенесён:
   `deploy/prod/compose.yaml:220` `amdata:/etc/alertmanager`. Проверил заодно, что
   сам конфиг том не затеняет (внутри `/etc/alertmanager` виден ровно тот файл,
   `md5` совпадает с репозиторием: `0fc9f9a0159d67ea9c877b2a5a9ad54f`), так что
   дефект только в потерянном состоянии.
3. **Н5. `ALERTMANAGER_CONFIG` отсутствует в шаблоне.** `docs/ops/deploy.md` §2
   велит оператору прописать её в env-файле, а `deploy/prod/.env.example`
   объявлен полным списком переменных (`deploy/prod/README.md:34`
   «сверен с `src/config.rs`») — этой переменной в нём нет, хотя она читается
   compose (`compose.yaml:219`).
4. **Н7 (мелочь). Порог `CalendarSyncFailures` и его описание расходятся на
   единицу.** Спека: «5+ failed calendar sync for connection» (стр. 462), то есть
   срабатывание на 5-й неудаче; выражение
   `sum by (connection_id) (increase(planner_calendar_sync_failures_total[15m])) > 5`
   срабатывает на 6-й. Таблица в `docs/tasks/P9-T1.md:68`/`monitoring.md:27`
   написана верно («> 5»), а проза рядом — «правило срабатывает на 5 неудачах»
   (стр. 74 отчёта, стр. 36 monitoring.md). Порог — решение координатора и назван
   решением; если нужна буквальная буква спеки, это `>= 5`.
5. **Н8 (наблюдение, не дефект). Из набора убраны `DiskFull`/`PostgresErrors`/
   `AppDown`** — требование карты «ровно пять сигналов §12.5» выполнено, но в
   `docs/ops/monitoring.md:50-51` сказано, что инфраструктурные метрики
   «покрывают инцидент №5 (диск) из runbook». Собираются — да, правило по диску
   теперь отсутствует; если диск нужен как алерт, это отдельная карта.

Пороги-решения координатора, которые карта просила оценить, **приемлемы**:
401-всплеск «>5 за 5 мин» — единственное разумное число при отсутствии его в
спеке (в ТЗ числа нет, стр. 462), «5 неудач за 15 мин против алерта после 3 неудач
на стр. 290» — обосновано против шума ретраев с backoff ×2, и оба явно названы
решениями, а не цитатами, в `docs/tasks/P9-T1.md` §«панель порогов» и
`docs/ops/monitoring.md` §«Про пороги честно». Требовать подмены на букву спеки
не вижу оснований, кроме Н7 (сдвиг на единицу).

## 5. Критерии приёмки P9-T1

| Критерий (декомпозиция P9-T1) | Проверено репозиторно | Вердикт |
|---|---|---|
| прод-URL по HTTPS, полная цепочка, без редиректов | `caddy validate` → `Valid configuration`; в адаптированном JSON `automatic_https.disable_redirects`, host-матчер по `{$WEBHOOK_DOMAIN}` | **репозиторная часть чиста**; выпуск сертификата ACME — только на хосте |
| `getWebhookInfo` чист | процедура и критерий («url совпадает, `last_error_*` отсутствуют») описаны в `deploy.md` §5 | **проверяется только на хосте** (нужен живой бот) |
| тестовый алерт доставлен | `deploy.md` §6, `monitoring.md` §«Куда идут алерты»; конфиг Alertmanager грузится (`amtool check-config` → SUCCESS) | **доставка — на хосте** |
| деплой и откат воспроизведены | `deploy.md` §4 (тег, migrate, up), §7 (откат на предыдущий digest, `--force-recreate app jobs`), `deploy.yml` (сборка/публикация по тегу) | **процедуры в репозитории есть**; прогон — на хосте (см. Н4/§7 про `grep -m1` — проверка вывода команды отката на живом репозитории не выполнялась) |
| пять алертов §12.5 | 5/5 поимённо, `promtool check rules` 5 rules | **выполнено** |

## 6. Чего не смог проверить (и почему это нормально)

Согласен со списком карты и добавляю от себя:

- выпуск сертификата ACME (TLS-ALPN-01, лимиты Let's Encrypt) — нужен публичный
  хост с DNS; `caddy validate` проверяет только разбор;
- `getWebhookInfo`, доставка тестового алерта, миграции на живой БД, рендер
  дашбордов Grafana, реальные digest'ы образов, ходовая копия
  `ALERTMANAGER_CONFIG` — как в `docs/tasks/P9-T1.md` §«что нельзя проверить без
  прод-хоста» (раздел есть, выдачи хостового за проверенное не нашёл);
- **корректность метрик `planner_*`** (`planner_webhook_requests_total`,
  `planner_jobs_queue_depth`, `planner_http_request_duration_seconds_bucket`,
  `planner_calendar_sync_failures_total`, `planner_telegram_updates_total`):
  правил пять и они валидны, но endpoint `/metrics` — карта P9-T2, имена метрик в
  ТЗ §12.5 не зафиксированы. Эти пять имён — фактически контракт для P9-T2, и его
  стоит закрепить в карте P9-T2, иначе правила будут молчать по иной причине, чем
  «endpoint ещё не готов»;
- поведение rootless podman при монтировании `/`, `/proc`, `/sys` в контейнер
  `node_exporter` (SELinux/права) — хоста исполнителя у меня нет;
- **Н1** (адрес клиента за Caddy) — корректность поведения при заданном
  `TRUSTED_PROXY_CIDRS` подтверждается только на живом стенде; сейчас проверено
  только отсутствие переменной в конфигурации.

## 7. Что осталось координатору

1. Этот отчёт (`docs/reviews/P9-T1-review-fix-1.md`) — в ветке
   `planner/t_7f1660ac-p9-t1-fix-1-t_2987ac79`; чтобы карта-приёмщик `t_7b17e56e`
   и `main` его увидели, ветку нужно слить в `main` (как и прошлый
   `docs/reviews/P9-T1-review.md` из `planner/t_2987ac79-p9-t1 @42c6005`).
2. Н1 и Н2 — по 1–2 строки; предлагаю внести их той же правкой, что и merge, либо
   отдельной картой на исполнителя. Решение по политике — за координатором.
3. Н3–Н6 — правки текста документации; можно закрыть одной картой «доки P9-T1».
