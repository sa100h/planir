# Мониторинг «Планир» (P9-T1)

Конфигурация мониторинга: Prometheus + Alertmanager + Grafana. Применяется к
prod-ктуру (deploy/prod/compose.yaml, profile `monitoring`).

Требования ТЗ §12.5: время ответа (p95), 5xx, очередь, нагрузка на хосте,
глубина очереди / ошибки Postgres.

## Файлы

| Файл | Что делает |
|------|------------|
| `../prometheus/prometheus.yaml` | Job-таргеты, scrape_class:prod, rules |
| `../prometheus/rules/app.rules.yml` | 5 алертов ТЗ §12.5 |
| `../prometheus/alertmanager.yaml` | Route → Telegram (секреты вне репозитория) |
| `../grafana/provisioning/dashboards.yml` | Провайдер дашбордов |
| `../grafana/provisioning/datasources.yml` | Prometheus как источник данных |
| `../grafana/dashboards/planner-infra.json` | Панель инфраструктуры |

## 5 алертов ТЗ §12.5

| Алерт | Условие | Severity |
|-------|---------|----------|
| `AppDown` | доля 5xx > 2% за 5 мин | page |
| `HighLatency` | p95 > 500ms за 5 мин | warning |
| `DiskFull` | диск > 85% за 15 мин | page |
| `PostgresQueueDepth` | глубина очереди > 100 за 5 мин | warning |
| `PostgresErrors` | Postgres down или дедлоки за 5 мин | page |

## Ограничение: /metrics (P9-T2)

Приложение пока **не** экспортирует `/metrics` — это задача отдельной карты P9-T2.

- `AppDown` и `HighLatency` требуют `app_metrics` (endpoint `/metrics` на
  `app:8080`). До P9-T2 они не будут срабатывать по данным приложения.
- В `prometheus.yaml` scrape-таргет `app_metrics` закомментирован — включить,
  когда P9-T2 запустит endpoint.
- `DiskFull`, `PostgresQueueDepth`, `PostgresErrors` работают независимо (ноды,
  Postgres-экспортёры) и покрывают инцидент №5 (диск) из runbook.

Пока `/metrics` нет, метрики приложения собираются из JSON-лога
(см. docs/ops/runbook.md, раздел про логирование).

## Дашборды

`grafana/dashboards/planner-infra.json` — диск, соединения Postgres, дедлоки,
Postgres reachable. Панели app-overview / app-latency закомментированы (требуют
P9-T2). Grafana слушает только loopback (`deploy/prod/compose.yaml:grafana ports`).

## Отключение мониторинга

Мониторинг — отдельный profile. Без `--profile monitoring` сервисы
prometheus/alertmanager/node_exporter/postgres_exporter/grafana не поднимаются.
