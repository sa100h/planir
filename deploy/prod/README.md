# prod — продакшн-контур «Планир» (P9-T1)

Продакшн-контур на `podman-compose`. Отличается от dev-стэнда `deploy/compose.yaml`:
образы фиксированы по digest, секреты — из systemd credentials / env-файла
**вне** репозитория (ТЗ §12.2), миграции — отдельный одноразовый шаг,
приложение слушает `0.0.0.0:8080` внутри сети `planner-net`, но порт на хост не
публикуется: публичный HTTPS — только через Caddy (443).

> ⚠️ **Это конфигурация, а не развёртывание.** Файлы не имеют side-эффектов без
> ручных шагов на хосте. Развёртывание — `../../docs/ops/deploy.md`.

## Файлы

Пути считаются от каталога `deploy/` — именно так их монтирует
`podman-compose` (относительные источники тома берутся от каталога самого
compose-файла, то есть от `deploy/prod/`, поэтому в `compose.yaml` стоят `../`).

| Файл | Назначение |
|------|------------|
| `deploy/prod/compose.yaml` | сервисы: migrate, app, jobs, postgres, redis, minio, caddy + профиль `monitoring` |
| `deploy/prod/.env.example` | шаблон переменных (значения — пустые заглушки) |
| `deploy/Caddyfile.prod` | публичный HTTPS-периметр (ТЗ §12.3) |
| `deploy/prometheus/prometheus.yaml` | скрейп + `rule_files` + Alertmanager |
| `deploy/prometheus/rules/app.rules.yml` | пять алертов §12.5 |
| `deploy/prometheus/alertmanager.yaml` | route → Telegram (шаблон, значения — у оператора) |
| `deploy/grafana/{provisioning,dashboards}` | датасурсы и дашборд |

## Секреты (ТЗ §12.2)

Секреты **не** в репозитории. Два рабочих варианта:

1. **systemd credentials** (рекомендуется) — см. `../hardening.md:59`;
2. **env-файл на хосте** — `/run/planner/app.env`, смонтированный `ro`.

`deploy/prod/.env.example` — полный список переменных (сверен с `src/config.rs`,
все значения пустые). В compose стоят формы `${VAR:?…}`: незаданная переменная
останавливает запуск, а не подставляется литералом.

## Запуск

```bash
# dev-стэнд
podman-compose -f deploy/compose.yaml up -d

# prod-контур (без мониторинга)
podman-compose -f deploy/prod/compose.yaml up -d

# prod-контур с мониторингом
podman-compose --profile monitoring -f deploy/prod/compose.yaml up -d
```

Обязательно перед запуском (руками, на хосте):

- заполнить systemd credentials или `/run/planner/app.env`;
- **подложить конфиги, которые compose монтирует** (иначе podman-compose создаст
  на их месте ПУСТЫЕ КАТАЛОГИ и сервис получит каталог вместо файла): реальные
  файлы уже лежат в репозитории — `deploy/Caddyfile.prod`, `deploy/prometheus/*`,
  `deploy/grafana/*`; проверить можно так:
  `podman-compose -f deploy/prod/compose.yaml config | grep -A2 'source: \.\.'`;
- сделать хостовую копию конфига Alertmanager с реальными `bot_token`/`chat_id`
  и указать её в `ALERTMANAGER_CONFIG` (`../../docs/ops/deploy.md` §2);
- зафиксировать digests образов (`../../docs/ops/deploy.md` §3);
- задать `WEBHOOK_DOMAIN` с валидным сертификатом.

## Мониторинг

Prometheus + Alertmanager + node/postgres-exporter + Grafana живут под
`profiles: ["monitoring"]` (строки 188, 202, 215, 228, 237 в
`deploy/prod/compose.yaml`), запускаются отдельной командой (см. выше).
Конфиги — `deploy/prometheus/*`, дашборды — `deploy/grafana/*`.
Детали, таблица «сигнал → правило → порог» и ограничения —
`../../docs/ops/monitoring.md`.
