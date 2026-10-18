# Развёртывание prod-контура «Планир» (P9-T1)

Руководство по ручному развёртыванию deploy/prod на prod-хосте. Это **не**
автоматизированный шаг — все команды выполняются оператором. CI/CD не настроен
(см. docs/ops/ci-runner.md).

> Все секреты — **вне** репозитория (ТЗ §12.2). Никаких значений по умолчанию.

## Что нужно до старта

1. **Хост**: podman + podman-compose (rootless), PostgreSQL 18, Redis 7, MinIO.
   Смотри docs/ops/runbook.md.
2. **Фаервол** (nftables, из P8-T2): ограничить 443 подсетями Telegram.
   ```bash
   sudo deploy/firewall.sh --allow-backends --dry-run   # сначала проверить
   sudo deploy/firewall.sh --allow-backends
   ```
3. **Домен с валидным сертификатом** для `WEBHOOK_DOMAIN` (ТЗ §12.3).
   Caddy выпускает его через ACME (TLS-ALPN-01 на :443).

## 1. Секреты (ТЗ §12.2)

Рекомендуется **systemd credentials** (паттерн — deploy/hardening.md:59):

```bash
# /etc/systemd/system/deploy_app.service.d/credentials.conf
# (создаётся вручную, вне репозитория)
```

Альтернатива — env-файл на хосте `/run/planner/app.env` (смонтирован `ro` в
compose). Шаблон переменных — deploy/prod/.env.example (все значения пустые).

Список переменных: PG_URL, REDIS_URL, S3_*, TELEGRAM_BOT_TOKEN,
WEBHOOK_*_TOKEN, WEBHOOK_DOMAIN, WEBHOOK_PATH, PII_SALT, ADMIN_TG_ID,
RUST_LOG.

## 2. Фиксация образов по digest

Все образы в deploy/prod/compose.yaml стоят как `@sha256:PLACEHOLDER_DIGEST_*`.
Заменить на реальные digests (получить через `podman pull` + `podman inspect`):

```bash
podman pull registry.example/plansrv:latest
DIGEST=$(podman inspect registry.example/plansrv:latest --format '{{index .RepoDigests 0}}')
# подставить в compose.yaml вместо PLACEHOLDER_DIGEST_APP
```

## 3. Запуск

```bash
# prod-контур без мониторинга
podman-compose -f deploy/prod/compose.yaml up -d

# prod-контур с мониторингом
podman-compose --profile monitoring -f deploy/prod/compose.yaml up -d
```

Порядок поднимается автоматически:
`migrate` (одноразово) → `postgres/redis/minio` (healthcheck) → `app/jobs` →
`caddy`. Мониторинг — отдельно по profile.

## 4. Проверка

- `podman ps` — все сервисы `Up`.
- `podman logs deploy_migrate_1` — миграции применились, exit 0.
- `podman logs deploy_app_1` — app слушает `127.0.0.1:8080`.
- Публичный доступ только через Caddy на `https://<WEBHOOK_DOMAIN>`.
- Дашборды Grafana — только по loopback (`127.0.0.1:3000`).

## 5. Откат

```bash
podman-compose -f deploy/prod/compose.yaml down
# или отдельный сервис:
podman-compose -f deploy/prod/compose.yaml down app
```

## Ограничения

- **/metrics (P9-T2) ещё не запущен.** Мониторинг приложения — из JSON-лога
  (docs/ops/monitoring.md).
- **systemd не в репозитории.** systemd units устанавливаются на хосте вручную
  (паттерн — scripts/install-disk-guard.sh).
- **Нет CI/CD.** Развёртывание — ручное. CI — docs/ops/ci-runner.md.
