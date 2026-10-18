# P9-T1 · отчёт-ревью (ревьюер) — prod-deploy-monitoring, карта t_be7f33d0

**Вердикт: НЕ ПРИНЯТО.** Блокирующих находок 6, всего 15 (6 блокирующих + 9
неблокирующих). Пятеро из шести блокирующих — конфиги, которые не грузятся тем
самым инструментом, для которого написаны: это замерено, а не выведено из чтения.

- Ревьюируемое: `origin/planner/t_be7f33d0-p9-t1-prod-deploy-monitoring`,
  HEAD `3047c5729a202fda23c561692cef8303ede64270` (коммиты `942deab` + `3047c57`),
  merge-base `origin/main` = `1e956a69f6372c20c213435861932b525f6c16a0`.
- Метод: повторное исполнение в **отдельном** worktree
  `git worktree add --detach /tmp/rev-p9t1 3047c57` (4.2 МБ; свой чекаут не
  использовался — в нём нет ветки исполнителя). `git status` в нём чист.
- Инструменты, которыми проверял (образы после прогона удалены, `podman rmi`):
  `podman-compose` (системный, `/usr/bin/podman-compose`),
  `quay.io/prometheus/prometheus:latest` → `promtool`,
  `prom/alertmanager:latest` → `amtool`,
  `docker.io/library/caddy:2.8-alpine` — **тот же тег, что запинован в
  `deploy/prod/compose.yaml:166`**.
- Факт окружения (не дефект работы): ветка отсутствовала на `origin` до пуша
  координатора в 00:34; читал её с `origin` после `git fetch`.

## Гейты — сырой вывод

### 1. `podman-compose -f deploy/prod/compose.yaml config` — exit 0

```
$ podman-compose -f deploy/prod/compose.yaml config
exit=0            # stderr пуст, stdout 150 строк
$ grep -E '^  [a-z_]+:' <вывод>
  app: caddy: jobs: migrate: minio: postgres: redis:
  amdata: caddydata: grafdata: miniodata: pgdata: promdata:
```

**Вывод:** критерий приёмки «`podman-compose -f deploy/prod/compose.yaml config`
валиден» формально выполнен — но он **слеп к мониторингу**: сервисов
`prometheus`, `alertmanager`, `node_exporter`, `postgres_exporter`, `grafana` в
выводе нет (они под `profiles: ["monitoring"]`), а с профилем команда падает —
см. находку 1.

### 2. `podman-compose --profile monitoring -f deploy/prod/compose.yaml config` — exit 1

```
$ podman-compose --profile monitoring -f deploy/prod/compose.yaml config
Traceback (most recent call last):
  ...
  File "/usr/lib/python3/dist-packages/podman_compose.py", line 2435, in _parse_compose_file
    mnt_dict = get_mnt_dict(self, cnt, volume)
  File "/usr/lib/python3/dist-packages/podman_compose.py", line 559, in get_mnt_dict
    return fix_mount_dict(compose, volume, srv_name)
  File "/usr/lib/python3/dist-packages/podman_compose.py", line 217, in fix_mount_dict
    if mount_dict["type"] == "volume":
       ~~~~~~~~~~^^^^^^^^
KeyError: 'type'
exit=1
```

Причина — в разборе YAML:

```
$ python3 -c "import yaml;d=yaml.safe_load(open('deploy/prod/compose.yaml'));print(d['services']['node_exporter']['volumes'])"
['/proc:/proc:ro', '/sys:/sys:ro', {'/': '/host:ro'}]     # третья запись — СЛОВАРЬ, не строка
```

Строка 219 `      - /: /host:ro` — это YAML-mapping `{"/": "/host:ro"}`
(двоеточие + пробел = признак пары ключ/значение), а не строка тома.
Контрпример (в копии, вне ветки, `/tmp/p9t1-probe`): заменяю **только** эту
строку на `- "/:/host:ro"` → `config --profile monitoring` даёт exit 0, 12
сервисов и 6 томов в выводе (в т.ч. `node_exporter.volumes: ['/proc:/proc:ro',
'/sys:/sys:ro', '/:/host:ro']`). Значит, причина именно она.

### 3. Парсинг всех YAML в `deploy/` через `python3` — 7 файлов OK

```
$ python3 - <<'PY'   # yaml.safe_load по glob deploy/**/*.y{a,}ml
files: 7
OK   deploy/compose.yaml  top-level keys: ['x-app-env', 'services', 'volumes', 'networks']
OK   deploy/prod/compose.yaml  top-level keys: ['services', 'volumes', 'networks']
OK   deploy/prometheus/alertmanager.yaml  top-level keys: ['global', 'route', 'receivers']
OK   deploy/prometheus/prometheus.yaml  top-level keys: ['global', 'scrape_configs', 'alerting']
OK   deploy/grafana/provisioning/dashboards.yml  top-level keys: ['apiVersion', 'providers']
OK   deploy/grafana/provisioning/datasources.yml  top-level keys: ['apiVersion', 'datasources']
OK   deploy/prometheus/rules/app.rules.yml  top-level keys: ['groups']
```

**Вывод:** YAML-синтаксис везде валиден — но это ровно тот «зелёный гейт», на
котором проект уже горел: синтаксически корректный YAML может быть
некорректным конфигом своего инструмента (находки 2–5).

### 4. `promtool check config` — FAILED; `promtool check rules` — SUCCESS

```
$ podman run --rm -v /tmp/rev-p9t1/deploy/prometheus:/etc/prometheus:ro \
    --entrypoint promtool quay.io/prometheus/prometheus:latest \
    check config /etc/prometheus/prometheus.yaml
Checking /etc/prometheus/prometheus.yaml
  FAILED: parsing YAML file /etc/prometheus/prometheus.yaml: yaml: unmarshal errors:
  line 51: field rule_files not found in type config.plain
exit=1

$ ... check rules /etc/prometheus/rules/app.rules.yml
Checking /etc/prometheus/rules/app.rules.yml
  SUCCESS: 5 rules found
exit=0
```

### 5. `amtool check-config` — FAILED

```
$ podman run --rm -v /tmp/rev-p9t1/deploy/prometheus:/etc/alertmanager:ro \
    --entrypoint amtool prom/alertmanager:latest check-config /etc/alertmanager/alertmanager.yaml
Checking '/etc/alertmanager/alertmanager.yaml'  FAILED: yaml: unmarshal errors:
  line 30: cannot unmarshal !!map into []*telegram.TelegramConfig
amtool: error: failed to validate 1 file(s)
exit=1
```

Контрпримеры (список из одного элемента; `/tmp/p9t1-probe/am/*.yaml`):

```
$ amtool check-config list-form.yaml     # telegram_configs: [- bot_token… webhook_path… api_secret…]
  FAILED: yaml: unmarshal errors:
  line 31: field webhook_path not found in type telegram.plain
  line 32: field api_secret not found in type telegram.plain

$ amtool check-config list-min.yaml      # telegram_configs: [- bot_token, chat_id, send_resolved]
Checking '/etc/alertmanager/list-min.yaml'  SUCCESS
Found:
 - global config
 - route
 - 0 inhibit rules
 - 1 receivers
 - 0 templates
```

### 6. `caddy validate` — FAILED (две независимые ошибки)

```
$ podman run --rm -v /tmp/rev-p9t1/deploy/Caddyfile.prod:/etc/caddy/Caddyfile:ro \
    -e WEBHOOK_DOMAIN=planner.example.org -e WEBHOOK_PATH=/webhook/0123456789ab \
    --entrypoint caddy caddy:2.8-alpine validate --config /etc/caddy/Caddyfile --adapter caddyfile
{"level":"info","msg":"using config from file","file":"/etc/caddy/Caddyfile"}
Error: adapting config using caddyfile: parsing caddyfile tokens for 'auto_https':
  auto_https must be one of 'off', 'disable_redirects', 'disable_certs', or 'ignore_loaded_certs',
  at /etc/caddy/Caddyfile:21
exit=1
```

Контрпример (в копии убрана строка 21 — изолирую вторую ошибку):

```
Error: adapting config using caddyfile: /cfg/no-autohttps.Caddyfile:28: unrecognized directive: ${WEBHOOK_PATH}
```

(с `auto_https disable_redirects` вместо `enabled` — ошибка та же, строка 29)

## Что проверено и каким выводом (по пунктам карты ревью)

1. **Состав диффа.** `git diff --name-status origin/main...3047c57` →
   ровно 12 файлов, все `A` (новые), 811 вставок, 0 удалений:
   `deploy/Caddyfile.prod`, `deploy/prod/{compose.yaml,.env.example,README.md}`,
   `deploy/prometheus/{prometheus.yaml,alertmanager.yaml,rules/app.rules.yml}`,
   `deploy/grafana/provisioning/{dashboards,datasources}.yml`,
   `deploy/grafana/dashboards/planner-infra.json`,
   `docs/ops/{deploy.md,monitoring.md}`.
   **Вывод:** совпадает с `metadata.changed_files` отчёта исполнителя. Но список
   файлов карты-исполнителя шире: `.github/workflows/deploy.yml` — нет (`ls
   .github/workflows/` = `audit.yml ci.yml security.yml`), `docs/tasks/P9-T1.md`
   — нет (проверено и в ветке (`git ls-tree -r`), и в рабочем дереве
   исполнителя: `ls: cannot access 'docs/tasks/P9-T1.md': No such file or
   directory`). `scripts/*` — не тронуты, там остались прежние файлы.
   Находки 11, 13.

2. **`podman-compose … config`.** См. гейты 1 и 2. Без профиля — exit 0, с
   профилем `monitoring` — exit 1. Находка 1.

3. **YAML через `python3`.** См. гейт 3: 7/7 файлов разбираются; но
   `node_exporter.volumes` содержит словарь вместо строки. Находка 1.

4. **Пять алертов из спеки.** В `deploy/prometheus/rules/app.rules.yml` пять
   правил (`promtool check rules` → `5 rules found`), но **спека требует других
   пяти**. ТЗ §12.5, строка 462 дословно: «**Alerts:** 401 spike (fake webhook),
   queue depth > 10k, p95 > 1s, webhook down (no updates for 5 min), 5+ failed
   calendar sync for connection.» Декомпозиция P9-T1: «алерты (401-всплеск,
   глубина очередей, p95, падение синка, отсутствие апдейтов)».

   | Сигнал из спеки (порог) | Что реализовано | Итог |
   |---|---|---|
   | 401-всплеск (поддельный вебхук) | — | **нет** |
   | очередь > 10 000 | `PostgresQueueDepth`: `pg_stat_activity_count{datname="planner"} > 100`, for 5m | **другая метрика и порог** (соединения PG вместо глубины очереди; 100 вместо 10 000) |
   | p95 > 1 с | `HighLatency`: `histogram_quantile(0.95, rate(http_request_duration_seconds_bucket[5m])) > 0.5` | **порог 0.5 с вместо 1 с** |
   | вебхук молчит (нет апдейтов 5 мин) | — | **нет** |
   | 5+ неудачных синков календаря на подключение | — | **нет** |
   | — | `AppDown` (доля 5xx > 2 %, for 5m) | лишний |
   | — | `DiskFull` (> 85 %, for 15m) | лишний (полезен, но не из списка) |
   | — | `PostgresErrors` (`pg_up == 0` или дедлоки, for 5m) | лишний |

   Пороги у реализованных правил есть, `for:` есть — недостающие три сигнала
   просто отсутствуют. Находка 6 (блокирующая).

5. **Порядок «миграции до старта новой версии».** Реализован в compose, а не
   только в документе: сервис `migrate` (`deploy/prod/compose.yaml:30-41`) с
   `command: ["--migrate"]`, `restart: "no"`, `depends_on: postgres:
   service_healthy`; `app` и `jobs` ждут `depends_on: migrate:
   service_completed_successfully` (строки 60-61, 92-93). Флаг существует в коде:
   `src/bin/server.rs:44` (`if config.migrate`), `src/bin/server.rs:134-146`
   («`--migrate`: миграции применены, завершение»), `run_migrations` идемпотентен
   (sqlx пропускает применённые). Образ тот же, `ENTRYPOINT=/app/server`
   (`Dockerfile`, последняя строка) — команда `--migrate` доходит до бинарника.
   **Вывод:** критерий выполнен.

6. **Образы по digest.** Все 12 ссылок на образы (10 различных образов) имеют
   форму `repo@sha256:…`, но значения — литералы `sha256:PLACEHOLDER_DIGEST_*`
   (`APP`, `PG`, `REDIS`, `MINIO`, `CADDY`, `PROM`, `AM`, `NODE`, `PGEXP`, `GRAF`;
   `grep -c 'image:'` → 12, `grep -o 'PLACEHOLDER_DIGEST_[A-Z]*' | sort -u` → 10).
   То есть в репозитории **не
   зафиксирован ни один реальный digest**, а сам `compose` в текущем виде не
   поднимается: `caddy:2.8-alpine@sha256:PLACEHOLDER_DIGEST_CADDY` — невалидная
   ссылка на образ. В `metadata.open_items` исполнитель это честно пишет, но в
   summary заявлено «pinned digest images». Находка 7.

7. **Откат.** Раздел «5. Откат» (`docs/ops/deploy.md:70-76`) — это
   `podman-compose … down` / `down app`, то есть **остановка**, а не возврат на
   предыдущую версию: нет ни процедуры деплоя по тегу (шаг 6 карты, ТЗ §15
   «deploy (manually by tag)»), ни переустановки предыдущего digest/тега, ни
   порядка действий при несовместимой миграции. `grep -n 'setWebhook\|getWebhookInfo\|amtool\|promtool\|тег'`
   по `docs/ops/deploy.md`, `docs/ops/monitoring.md`, `deploy/prod/README.md` →
   пусто: в документации нет ни регистрации вебхука (шаг 4 карты), ни проверки
   тестовым алертом (шаг 5 карты). Находка 12.

8. **Раздел «что нельзя проверить без прод-хоста».** Файла отчёта задачи
   (`docs/tasks/P9-T1.md`, объявлен артефактом в `kanban_complete` родительской
   карты) в ветке нет вообще — сверять нечего; частично его заменяет
   `metadata.open_items` родительской карты (там перечислены digest-заглушки,
   `/metrics` (P9-T2) и хостовые секреты). Разделов «нельзя проверить без
   прод-хоста» в `docs/ops/deploy.md` / `docs/ops/monitoring.md` нет — есть
   раздел «Ограничения» (`deploy.md:78-84`) и «Ограничение: /metrics»
   (`monitoring.md:30-42`); хостовые шаги помечены как ручные («Это **не**
   автоматизированный шаг…»), выдачи хостового за выполненное не нашёл.
   **Вывод:** критерий «в отчёте есть раздел» — не выполнен (нет отчёта).
   Находка 11.

## Находки

### Блокирующие

1. **Профиль мониторинга не поднимается: `podman-compose --profile monitoring
   … config` падает (`KeyError: 'type'`).** Причина — `deploy/prod/compose.yaml:219`,
   `      - /: /host:ro` разбирается YAML как словарь `{'/': '/host:ro'}`, а не
   как строка тома (`podman-compose` вызывает `mount_dict["type"]`). Должно быть
   `- /:/host:ro`. Гейт 2 + контрпример. Следствие: две команды, которые
   документация предлагает оператору (`deploy/prod/README.md:40`,
   `docs/ops/deploy.md:55`), не работают, а критерий приёмки «`podman-compose …
   config` валиден» зелёный только потому, что без `--profile` сервисы
   мониторинга вообще не рендерятся.

2. **Пути bind-mount в `deploy/prod/compose.yaml` не соответствуют расположению
   файла.** Относительные пути считаются от каталога compose-файла
   (`podman_compose.py`, `assert_volume`: `basedir = os.path.realpath(compose.dirname)`,
   затем `os.path.join(basedir, source)`, а при отсутствии — `os.makedirs(mount_src)`),
   то есть от `deploy/prod/`:
   `:170 ./Caddyfile.prod`, `:194 ./prometheus/prometheus.yaml`,
   `:206 ./prometheus/alertmanager.yaml`,
   `:244 ./grafana/provisioning/dashboards.yml`,
   `:245 ./grafana/provisioning/datasources.yml`.
   В `deploy/prod/` лежат только `.env.example`, `README.md`, `compose.yaml`
   (`find deploy/prod`), реальные файлы — в `deploy/Caddyfile.prod`,
   `deploy/prometheus/*`, `deploy/grafana/*`. Ни при одном толковании (от
   каталога файла или от CWD `planner/`) эти пути не находят файл; podman-compose
   создаст вместо них **пустые каталоги** и смонтирует их — Caddy получит
   каталог на месте Caddyfile, Prometheus/Alertmanager/Grafana — каталоги на
   месте конфигов. Нужны `../Caddyfile.prod`, `../prometheus/*`, `../grafana/*`.

3. **`deploy/prometheus/prometheus.yaml` не грузится Prometheus.**
   `promtool check config` → `line 51: field rule_files not found in type
   config.plain`: `rule_files:` стоит внутри блока `alerting:` (строки 47-52), а
   в схеме Prometheus это **поле верхнего уровня**. `promtool` отклоняет конфиг,
   Prometheus не стартует. Список правил при этом сам по себе валиден
   (`promtool check rules` → `SUCCESS: 5 rules found`) — то есть ошибка целиком в
   размещении `rule_files`.

4. **`deploy/prometheus/alertmanager.yaml` не грузится Alertmanager.**
   `amtool check-config` → `line 30: cannot unmarshal !!map into
   []*telegram.TelegramConfig`: `telegram_configs` — **список**, а не словарь.
   Контрпример: тот же файл со списком из одного элемента проходит, но тогда
   вылезают ещё два поля: `field webhook_path not found in type telegram.plain`
   и `field api_secret not found in type telegram.plain` — в Telegram-ресивере
   Alertmanager таких полей нет (проверено `amtool`, версия образа `latest`).
   Минимальная рабочая форма (`bot_token`, `chat_id`, `send_resolved`) —
   `SUCCESS`. Следствие: тестовый алерт из критериев приёмки доставить нечем.

5. **`deploy/Caddyfile.prod` отвергается Caddy.** Две независимые ошибки (обе
   воспроизведены на образе `caddy:2.8-alpine` — том же теге, что в compose):
   - `:21 auto_https enabled` — недопустимое значение; допустимы `off`,
     `disable_redirects`, `disable_certs`, `ignore_loaded_certs`. Требование ТЗ
     «без редиректов» закрывается `auto_https disable_redirects`, а не
     `enabled`;
   - `${WEBHOOK_DOMAIN}` / `${WEBHOOK_PATH}` (строки 24, 29) — **не** синтаксис
     подстановки Caddy (у Caddy это `{$VAR}`); файл монтируется в контейнер как
     есть, docker/podman-compose подстановку в него не делает, поэтому на строке
     28/29 Caddy получает `unrecognized directive: ${WEBHOOK_PATH}`.
   То есть публичный HTTPS-периметр не запускается ни при каких значениях
   переменных; скрытый путь вебхука из переменной (шаг 2 карты) фактически не
   реализован. Проверить caddy-«валидность» этого файла исполнитель не мог (в
   окружении нет `caddy`), и он этого не утверждал — но и в отчётности
   «подстановка через переменную» подана как сделанная.

6. **Алерты не соответствуют спеке.** Три из пяти требуемых сигналов
   отсутствуют (401-всплеск, «вебхук молчит 5 минут», «5+ неудачных синков на
   подключение»), у глубины очереди другая метрика и порог (100 соединений PG
   вместо очереди > 10 000), у p95 порог 0.5 с вместо 1 с; вместо них добавлены
   `AppDown`/`DiskFull`/`PostgresErrors`. Критерий приёмки «все пять алертов из
   спеки присутствуют поимённо» не выполнен, при этом `docs/ops/monitoring.md:20-28`
   и шапка `app.rules.yml` называют этот набор «5 алертов ТЗ §12.5». Разбор по
   таблице — пункт 4 выше.

### Не блокирующие

7. **Digest'ы — заглушки, и указанная в `deploy.md` команда их так не подставит.**
   `sha256:PLACEHOLDER_DIGEST_*` (12 ссылок на образы, 10 различных) — критерий
   «образы зафиксированы по digest» фактически не выполнен (в `open_items` исполнителя это признано, в
   summary — нет). Сверх того, `docs/ops/deploy.md:44`:
   `DIGEST=$(podman inspect registry.example/plansrv:latest --format '{{index .RepoDigests 0}}')`
   возвращает **`repo@sha256:…`** целиком; подстановка этой строки «вместо
   `PLACEHOLDER_DIGEST_APP`» даст `registry.example/plansrv@registry.example/plansrv@sha256:…`.
   Нужен либо `--format '{{.Digest}}'`, либо другой приём (см.
   `deploy/hardening.md:64-69`, где формат указан верно).

8. **Креденшелы прода в репозитории и обход env-файла.**
   `deploy/prod/compose.yaml:35` — `DATABASE_URL: "${PG_URL}?user=planner&password=planner"`,
   `:115 POSTGRES_PASSWORD: planner`, `:148 MINIO_ROOT_PASSWORD: planner123456`.
   sqlx применяет query-параметры `user`/`password` уже после разбора URI
   (`sqlx-postgres-0.8.6/src/options/parse.rs`: цикл по `url.query_pairs()` —
   строки 50-88, ветки `user`/`password` — 86-88), то есть **пароль БД в
   проде задан литералом из репозитория** и значение `password` внутри `PG_URL`
   им же и перекрывается; при незаданном `PG_URL` config-вывод показывает
   `DATABASE_URL: ?user=planner&password=planner` (не строка подключения).
   Это противоречит и критерию «ни одного секрета в репозитории», и
   `docs/ops/deploy.md:7` («Никаких значений по умолчанию»). Сводка исполнителя
   «no secrets committed … DATABASE_URL uses ${PG_URL}» неточна: подставляется
   только хост/база, а логин с паролем — литералы. `grep` по новым файлам других
   секретов не нашёл: реальных токенов, ключей и паролей в диффе нет (значения
   `deploy/prod/.env.example` пустые; в `alertmanager.yaml` — только плейсхолдеры
   `__SECRET__`).

9. **`postgres_exporter` не подключится к базе:** `:230`
   `DATA_SOURCE_URL: "postgresql://planner:***@postgres:5432/planner?sslmode=disable"` —
   пароль-литерал `***`; `pg_up`/`pg_stat_*` в этом конфиге будут отсутствовать,
   а на них завязаны `PostgresErrors`, `PostgresQueueDepth` и три панели
   дашборда. Значение должно приходить извне (env/секрет), а не быть заглушкой.

10. **Grafana: логин/пароль из файлов, которых compose не предоставляет.**
    `:240-241` `GF_SECURITY_ADMIN_USER__FILE=/run/secrets/grafana_admin_user`,
    `GF_SECURITY_ADMIN_PASSWORD__FILE=/run/secrets/grafana_admin_pw`, но в файле
    нет ни секции `secrets:`, ни монтирования `/run/secrets`; `deploy/prod/README.md`
    отправляет за этим в «systemd credentials (см. deploy/prod/README.md)» —
    процедуры нет. Плюс рядом: `caddydata` смонтирован в **`/etc/caddy`**
    (`:171`) вместо `/data`, где Caddy держит ACME-сертификаты, — при
    пересоздании контейнера сертификаты теряются и Caddy выпускает их заново
    (риск лимитов Let's Encrypt). `:-X-Powered-By`/`Server ""` в Caddyfile не
    проверялись (нет запуска).

11. **Нет файла отчёта задачи `docs/tasks/P9-T1.md`.** Объявлен артефактом в
    `kanban_complete` родительской карты, но отсутствует и в ветке, и в рабочем
    дереве исполнителя, и в `metadata.changed_files`. Требование AGENTS.md
    («каждая задача оставляет отчёт `docs/tasks/<ID>.md`: что сделано, точные
    команды и их вывод») не выполнено; заявленные «проверки» исполнителя
    (например «no secrets committed») проверить по отчёту нечем.

12. **Нет шага деплоя по тегу, нет настоящего отката, нет регистрации вебхука.**
    `docs/ops/deploy.md` не содержит ни `setWebhook`/`getWebhookInfo` (шаг 4
    карты, AC «`getWebhookInfo` чист»), ни деплоя по тегу (шаг 6 карты, ТЗ §15),
    ни проверки тестовым алертом (шаг 5 карты, AC «тестовый алерт доставлен»);
    «Откат» = `down`. `.github/workflows/deploy.yml` из списка файлов карты и
    шага 6 отсутствует полностью (в `.github/workflows/` только `audit.yml`,
    `ci.yml`, `security.yml`), то есть сборка образа по тегу и публикация в
    реестр с ручным подтверждением через environment не сделаны и не описаны.

13. **Шаблон `.env.example` не покрывает переменные, которые читает приложение.**
    В нём есть `PG_URL, REDIS_URL, S3_*, TELEGRAM_BOT_TOKEN, WEBHOOK_PATH_TOKEN,
    WEBHOOK_SECRET_TOKEN, WEBHOOK_DOMAIN, WEBHOOK_PATH, PII_SALT, ADMIN_TG_ID,
    ADMIN_TELEGRAM_IDS, RUST_LOG`. Нет `MINI_APP_URL`, `WEBHOOK_PUBLIC_URL`,
    `STT_*`, `EXTRACT_*`, `STATIC_DIR`, `LOG_FORMAT` (`src/config.rs:108-232`).
    Следствия при дефолтах: `STT_PROVIDER=local` и
    `STT_BASE_URL=http://127.0.0.1:8081/v1` — а сервиса `whisper`, который есть в
    dev-стенде (`deploy/compose.yaml`, сервис `whisper`, healthcheck), в prod-compose
    нет, то есть голосовой путь в проде не заработает; `EXTRACT_PROVIDER` по
    умолчанию `none` (`src/config.rs:212`) — извлечение полей задачи выключено;
    без `MINI_APP_URL` бот отвечает без кнопки Mini App (`src/config.rs:127`,
    `deploy/compose.yaml:26`). В шаблоне `S3_ENDPOINT_URL=https://minio.internal:9000`,
    хотя MinIO поднимается сервисом `minio` в сети `planner-net` (нужно
    `http://minio:9000`, как `:13`).

14. **Мелкие расхождения документации.** `deploy/prod/README.md:51` ссылается на
    `deploy/prod/compose.yaml:400` — в файле 263 строки, и «profiles: monitoring»
    стоит на строках 188, 202, 215, 228, 237; `docs/ops/monitoring.md:13`
    называет `scrape_class:prod` полем `prometheus.yaml` — такого поля у
    Prometheus нет (в самом конфиге это только комментарий, а в
    закомментированном `app_metrics` он стоял бы невалидным; `scrape_class` —
    понятие из ТЗ/декомпозиции, механизма в конфиге нет); `deploy/prod/README.md`
    в разделе «Обязательно перед запуском» не упоминает, что до старта нужно
    вручную подложить файлы, перечисленные в находке 2; шапка `prometheus.yaml`
    ссылается на «§231 ТЗ», а `app.rules.yml` — на «§12.5» (внутри одного файла
    разные основания для одного и того же набора правил).

15. **`postgres`-сервис и хостовый PostgreSQL.** `docs/ops/deploy.md:11`
    требует «PostgreSQL 18, Redis 7, MinIO» на хосте, а compose поднимает их
    контейнерами (`postgres`, `redis`, `minio`), при этом `postgres` не
    публикует порт, а бэкапы/restore drill (`scripts/restore_drill.sh`) в
    документе не упомянуты. Двойственность «на хосте или в контейнере» не
    разведена: оператор не знает, что именно он должен установить, а что
    поднимется само.

## Чего не удалось проверить

- **Всё хостовое, и это ожидаемо:** выпуск реального сертификата ACME,
  `getWebhookInfo`, тестовый алерт в Telegram, поведение реальных digests,
  порядок обновления на проде, restore/бэкапы, лимиты Let's Encrypt. Живого
  деплоя не было: `podman ps -a` на хосте — только dev-стенд
  (`deploy_caldav_1`, `planner-redis`), prod-контейнеров нет.
- **`/metrics` (P9-T2).** Синтаксис правил и конфигов я проверил, но
  **существование** метрик `http_requests_total`, `http_request_duration_seconds_bucket`
  в бинарнике не проверяется: endpoint ещё не реализован, `app_metrics` в
  `prometheus.yaml` закомментирован. Проверить, будут ли имена метрик совпадать с
  тем, что добавит P9-T2, нельзя (в ТЗ §12.5 имена метрик не зафиксированы).
- **Имена метрик `pg_stat_activity_count`, `pg_stat_database_deadlocks`, `pg_up`**
  сверены только по документации postgres-exporter: поднять экспортёр нечем —
  у него в конфиге пароль `***` (находка 9), а образы в compose — заглушки.
- **`node_exporter` healthcheck/поведение** (сбор метрик хоста через
  `/:/host`-монтирование) не запускал: монтирование сломано (находка 1), а
  проверка требовала бы запуска профиля.
- **SELinux/права на хосте** (чтение `/proc`, `/sys`, монтирование `/` внутрь
  rootless-контейнера) — вне проверки, хоста исполнителя у меня нет.
- **`caddy validate` для `:-X-Powered-By` и `header Server ""`** — до этих строк
  адаптер не доходит из-за ошибок 5; корректность самих директив не проверена.

## Что сделать перед повторным ревью (кратко)

`- /:/host:ro`; пути монтирований через `../`; `rule_files` в корень
`prometheus.yaml`; `telegram_configs` — списком без `webhook_path`/`api_secret`;
в Caddyfile — `{$WEBHOOK_*}` и допустимое значение `auto_https`; набор алертов
привести к ТЗ §12.5 (401-всплеск, очередь > 10k, p95 > 1s, нет апдейтов 5 мин,
5+ неудачных синков) с порогами; убрать литеральные пароли (PG/MinIO/экспортёр)
и брать их из env-файла/секретов; добавить `docs/tasks/P9-T1.md` и
`.github/workflows/deploy.yml`; дополнить `.env.example` (STT/EXTRACT/MINI_APP_URL);
описать деплой по тегу, откат на предыдущий тег, `setWebhook`/`getWebhookInfo` и
проверку тестовым алертом. Перепроверка — теми же четырьмя командами:
`podman-compose [--profile monitoring] … config`, `promtool check config`,
`amtool check-config`, `caddy validate`.
