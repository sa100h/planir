# Развёртывание prod-контура «Планир» (P9-T1)

Руководство по развёртыванию `deploy/prod` на prod-хосте. Это **не**
автоматизированный шаг: команды выполняет оператор. Сборка образа по тегу и
публикация в реестр описаны в `.github/workflows/deploy.yml` (ручной запуск +
подтверждение через environment `production`).

> Все секреты — **вне** репозитория (ТЗ §12.2). Никаких значений по умолчанию:
> в compose стоят формы `${VAR:?…}`, пустое значение останавливает запуск.

## Что должно быть на хосте, а что поднимается контейнерами

Разведено явно (находка 15 ревью `t_2987ac79`):

| Компонент | Где живёт | Чем поднимается |
|---|---|---|
| podman, podman-compose | хост | пакеты дистрибутива |
| nftables (ограничение 443 подсетями Telegram) | хост | `deploy/firewall.sh` (P8-T2) |
| DNS-запись + валидный сертификат | хост/провайдер | Caddy выпускает через ACME |
| PostgreSQL 18, Redis 7, MinIO | **контейнеры** | сервисы `postgres`, `redis`, `minio` в `deploy/prod/compose.yaml` |
| приложение, воркеры, Caddy | контейнеры | `app`, `jobs`, `caddy` |
| Prometheus, Alertmanager, node/postgres-exporter, Grafana | контейнеры (profile `monitoring`) | те же сервисы под `--profile monitoring` |

Хостового PostgreSQL/Redis/MinIO **не требуется**: приложение ходит на сервисы
по именам в сети `planner-net`. Порт `postgres` наружу не публикуется вовсе.

## 1. Секреты

Основной путь — env-файл `ro`-смонтированный в контейнеры:
`/run/planner/app.env` (создаётся вручную, вне репозитория). Полный список
переменных — `deploy/prod/.env.example` (сверен с `src/config.rs`; там же
`PG_URL` целиком с логином и паролем, `PG_PASSWORD`, `MINIO_ROOT_*`,
`PG_EXPORTER_DSN`, `GRAFANA_ADMIN_*`).

Альтернатива — systemd credentials (паттерн `deploy/hardening.md:59`); в compose
для этого есть закомментированная секция `secrets:` у сервиса `app`.

## 2. Alertmanager с реальными значениями

Alertmanager **не раскрывает переменные окружения** в конфиге (флага
`--config.expand-env` у него нет — проверено `alertmanager --help`). Поэтому:

1. скопировать шаблон на хост: `cp deploy/prometheus/alertmanager.yaml /run/planner/alertmanager.yaml`;
2. заменить в хостовой копии `bot_token: "__TELEGRAM_BOT_TOKEN__"` и
   `chat_id: 123456789` на реальные значения (chat_id — число, непустое);
3. указать путь в env-файле: `ALERTMANAGER_CONFIG=/run/planner/alertmanager.yaml`
   (compose монтирует эту переменную, по умолчанию — шаблон из репозитория);
4. проверить копию тем же инструментом, что и гейт:
   `podman run --rm --entrypoint /bin/amtool -v /run/planner/alertmanager.yaml:/etc/alertmanager/alertmanager.yaml:ro prom/alertmanager:latest check-config /etc/alertmanager/alertmanager.yaml`.

## 3. Фиксация образов по digest

Тег — изменяемая ссылка, digest — нет (правило P8-T2, `deploy/hardening.md:64`).
После публикации образа по тегу в GHCR образ берётся по digest.

Образ публикуется CI (`.github/workflows/deploy.yml`, ручной запуск с тегом).
Джоба печатает digest в `GITHUB_STEP_SUMMARY` (и в outputs `digest`).
Оператор подставляет его в `deploy/prod/compose.yaml`:

```
image: ghcr.io/sa100h/planner@sha256:<digest из GITHUB_STEP_SUMMARY>
```

В `deploy/prod/compose.yaml` стоят заглушки `@sha256:PLACEHOLDER_DIGEST_*`
(10 штук, 3 — приложение `migrate`/`app`/`jobs`, остальные — инфраструктурные
образы). Публикация образа приложения даёт digest только ему; остальные образы
фиксируются оператором отдельно:

```bash
podman pull postgres:18@sha256:<sha>   # или конкретный тег → inspect --format '{{.Digest}}'
```

**На прод-хосте:** `podman pull ghcr.io/sa100h/planner@sha256:<digest>`
— образ скачивается по digest, не по тегу.

## 4. Деплой по тегу: забор образа на прод-хост и откат

1. Собрать и опубликовать образ (CI, `.github/workflows/deploy.yml`,
   ручной запуск с тегом; подтверждение через environment `production`).
   Джоба публикует оба тега (`<version>` и `sha-<short>`) и печатает digest
   в `GITHUB_STEP_SUMMARY` (и outputs `digest`).
2. Подставить digest в `deploy/prod/compose.yaml` (все три сервиса
   `migrate`/`app`/`jobs`).
3. На прод-хосте забрать образ **по digest**:
   ```bash
   podman pull ghcr.io/sa100h/planner@sha256:<digest>
   ```
   Digest — не тег: даже если кто-то переиспользует тег, образ не изменится.
4. Применить миграции **до** старта новой версии — отдельным сервисом:
   ```bash
   podman-compose -f deploy/prod/compose.yaml run --rm migrate
   ```
   Миграции идемпотентны (`sqlx` пропускает применённые); сервис `app` стартует
   только после `service_completed_successfully` от `migrate`, поэтому сломанная
   схема не поднимается молча.
5. Поднять контур:
   ```bash
   podman-compose -f deploy/prod/compose.yaml up -d
   podman-compose --profile monitoring -f deploy/prod/compose.yaml up -d   # с мониторингом
   ```
   Порядок: `migrate` → `postgres/redis/minio` (healthcheck) → `app/jobs` → `caddy`.
6. Проверка: `podman ps`, `podman logs prod_migrate_1` (exit 0), `podman logs
   prod_app_1` (BIND_ADDR 0.0.0.0:8080), внешний `curl /healthz` — §6.
   Откат — см. §7: возврат к предыдущему digest из истории compose.yaml.

## 5. Регистрация вебхука

`WEBHOOK_PUBLIC_URL` — публичный HTTPS-адрес вебхука, `WEBHOOK_SECRET_TOKEN` —
секрет для заголовка `X-Telegram-Bot-Api-Secret-Token`:

```bash
curl -s "https://api.telegram.org/bot${TELEGRAM_BOT_TOKEN}/setWebhook" \
  -d "url=${WEBHOOK_PUBLIC_URL}" \
  -d "secret_token=${WEBHOOK_SECRET_TOKEN}" \
  -d "max_connections=40" \
  -d "allowed_updates=[\"message\",\"callback_query\"]"

curl -s "https://api.telegram.org/bot${TELEGRAM_BOT_TOKEN}/getWebhookInfo"
```

Критерий «`getWebhookInfo` чист»: в ответе `"url"` совпадает с
`WEBHOOK_PUBLIC_URL`, `"last_error_date"`/`"last_error_message"` отсутствуют,
`"pending_update_count"` близко к нулю. Значения токена и скрытого пути в
командах — из env-файла, в репозиторий не попадают.

## 6. Проверка после запуска

```bash
podman ps                                                # все сервисы Up
podman logs prod_migrate_1                               # миграции, exit 0
podman logs prod_app_1                                   # BIND_ADDR 0.0.0.0:8080
# В образе app нет wget/curl (runtime-стадия — debian:trixie-slim без установки
# пакетов), поэтому проверка идёт внешним клиентом в сети контейнера:
podman run --rm --network container:prod_app_1 curlimages/curl \
  -fsS http://127.0.0.1:8080/healthz                     # {"status":"ok"}
```

Плюс: `https://<WEBHOOK_DOMAIN>` отдаёт Mini App (полная цепочка сертификата,
без редиректа на HTTP), Grafana доступна только по loopback
(`127.0.0.1:3000`), `getWebhookInfo` чист.

**Тестовый алерт** (критерий приёмки — «тестовый алерт доставлен»):

```bash
podman exec prod_alertmanager_1 amtool alert add \
  alertname=TestAlert severity=page \
  --alertmanager.url=http://localhost:9093
# → сообщение в Telegram-чат оператора; затем
podman exec prod_alertmanager_1 amtool alert query \
  --alertmanager.url=http://localhost:9093
```

## 7. Откат на предыдущий тег

Откат — это возврат к предыдущему **digest**, а не просто остановка:

```bash
# 1. взять digest прошлой версии (он зафиксирован в истории compose.yaml)
git -C <репозиторий> log -p -1 -- deploy/prod/compose.yaml | grep -m1 'image: ghcr.io/sa100h/planner'
# 2. подставить прошлый digest в deploy/prod/compose.yaml
# 3. пересоздать сервисы приложения (БД и тома не трогаем)
podman-compose -f deploy/prod/compose.yaml up -d --force-recreate app jobs
# 4. проверить §6
```

Миграции **не откатываются автоматически**: схема совместима вперёд, поэтому
откат образа при уже применённой миграции допустим только если миграция была
аддитивной. Если нет — откат данных делается восстановлением из бэкапа
(`scripts/restore_drill.sh`, runbook).

## Ограничения

- **`/metrics` (карта P9-T2) ещё не реализован.** Метрики приложения
  Prometheus не собирает; правила на `planner_*` валидны, но молчат. Состояние
  и способ проверки — `docs/ops/monitoring.md`.
- **systemd units не в репозитории** — устанавливаются на хосте вручную
  (паттерн `scripts/install-disk-guard.sh`).
- **CI/CD**: сборка по тегу и публикация — `.github/workflows/deploy.yml`, но
  запуск на прод-хост остаётся ручным (§4).
- **Живой деплой в карте не выполнялся**: прод-хоста нет, всё выше — процедура
  для оператора. Что именно нельзя проверить без прод-хоста, перечислено в
  отчёте карты `docs/tasks/P9-T1.md`.
