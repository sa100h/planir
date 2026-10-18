# prod — продакшн-контур «Планир» (P9-T1)

Продакшн-контур на `podman-compose`. Отличается от dev-стэнда `deploy/compose.yaml`:
образы зафиксированы по digest, секреты — из systemd credentials / env-файла
**вне** репозитория (ТЗ §12.2), миграции — отдельный одноразовый шаг,
приложение слушает loopback, публичный HTTPS — только через Caddy.

> ⚠️ **Это конфигурация, а не развёртывание.** Файлы не имеют side-эффектов без
> ручных шагов на хосте. Развёртывание — docs/ops/deploy.md.

## Файлы

| Файл | Назначение |
|------|------------|
| `compose.yaml` | Все сервисы: migrate, app, jobs, postgres, redis, minio, caddy, monitoring-профиль |
| `Caddyfile.prod` | Публичный HTTPS-периметр (ТЗ §12.3) |
| `.env.example` | Шаблон переменных (значения — пустые заглушки) |

## Секреты (ТЗ §12.2)

Секреты **не** в репозитории. Два рабочих варианта:

1. **systemd credentials** (recommended) — см. `../hardening.md:59`.
   `/etc/systemd/system/deploy_app.service.d/credentials.conf`.
2. **env-файл на хосте** — `/run/planner/app.env`, смонтированный `ro`.
   Создаётся вручную; в репозитории отсутствует.

`deploy/prod/.env.example` — только список переменных, все значения пустые.

## Запуск

```bash
# dev-стэнд
podman-compose -f deploy/compose.yaml up -d

# prod-контур (без мониторинга)
podman-compose -f deploy/prod/compose.yaml up -d

# prod-контур с мониторингом
podman-compose --profile monitoring -f deploy/prod/compose.yaml up -d
```

Обязательно перед запуском:
- заполнить systemd credentials или `/run/planner/app.env`;
- зафиксировать digests образов (docs/ops/deploy.md);
- задать `WEBHOOK_DOMAIN` с валидным сертификатом.

## Мониторинг

Prometheus + Alertmanager + Grafana — в `profiles: ["monitoring"]`
(`deploy/prod/compose.yaml:400`). Конфы — `../prometheus/*`, дашборды — `../grafana/*`.
Детали и ограничения — `../ops/monitoring.md`.
