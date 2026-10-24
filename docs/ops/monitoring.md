# Мониторинг «Планир» (P9-T1)

Конфигурация мониторинга: Prometheus + Alertmanager + Grafana. Применяется к
prod-контуру (`deploy/prod/compose.yaml`, profile `monitoring`).

Требования ТЗ §12.5 и карточки P9-T1: алерты ровно на пять сигналов —
401-всплеск, глубина очередей, p95, падение синка, отсутствие апдейтов.

## Файлы

| Файл | Что делает |
|------|------------|
| `deploy/prometheus/prometheus.yaml` | job-таргеты, `rule_files` (верхнего уровня), `alerting` → Alertmanager |
| `deploy/prometheus/rules/app.rules.yml` | ровно 5 правил из §12.5 (см. таблицу ниже) |
| `deploy/prometheus/alertmanager.yaml` | route → Telegram; секретов нет, значения оператор вносит в хостовую копию (`docs/ops/deploy.md` §2) |
| `deploy/grafana/provisioning/dashboards.yml` | провайдер дашбордов |
| `deploy/grafana/provisioning/datasources.yml` | Prometheus как источник данных |
| `deploy/grafana/dashboards/planner-infra.json` | панель инфраструктуры |

## Пять алертов §12.5: сигнал → правило → метрика → порог

| Сигнал (спека) | Правило | Метрика | Порог | Severity |
|---|---|---|---|---|
| 401-всплеск | `Webhook401Spike` | `planner_webhook_requests_total{code="401"}` | > 5 отказов за 5 мин, `for: 5m` | page |
| глубина очередей | `JobsQueueDepthHigh` | `planner_jobs_queue_depth` | > 10 000, `for: 5m` | page |
| p95 | `HttpP95Slow` | `planner_http_request_duration_seconds_bucket` | p95 > 1 с за 5 мин | warning |
| падение синка | `CalendarSyncFailures` | `planner_calendar_sync_failures_total` | > 5 неудач на `connection_id` за 15 мин | warning |
| отсутствие апдейтов | `TelegramUpdatesSilent` | `planner_telegram_updates_total` | ни одного апдейта за 5 мин (`rate == 0`, `for: 5m`) | page |

Про пороги честно:

- **очередь > 10 000** — единственный порог, прямо названный в спеке (стр. 308);
- **401-всплеск**: в спеке порога нет, выбран координатором (>5 за 5 минут) — это
  решение, а не цитата, и оно помечено как решение в отчёте `docs/tasks/P9-T1.md`;
- **падение синка**: в спеке есть «алерт после 3 неудач» (стр. 290, про ретраи
  задачи синка). Здесь правило срабатывает на 5 неудачах за 15 минут, чтобы не
  шуметь на разовых сбоях с backoff ×2; расхождение вынесено в отчёт карты.

Все правила ссылаются на метрики `planner_*`, которые экспонирует `/metrics`
приложения (реализован картой **P9-T2**, см. ниже).

## Экспозиция /metrics (P9-T2)

Приложение экспортирует `/metrics` (`GET`, формат Prometheus `text/plain;
version=0.0.4`). Контракт — ровно пять имён из ТЗ §12.5, имена зафиксированы
правилами в `deploy/prometheus/rules/app.rules.yml`:

- `planner_webhook_requests_total{code}` — счётчик запросов вебхука по коду
  ответа (правило `Webhook401Spike`);
- `planner_telegram_updates_total` — счётчик принятых апдейтов
  (`TelegramUpdatesSilent`);
- `planner_http_request_duration_seconds` — гистограмма длительности запросов,
  бакеты `_bucket{le}` (`HttpP95Slow`, `histogram_quantile(0.95, …)`);
- `planner_jobs_queue_depth{kind}` — глубина очереди заданий (`JobsQueueDepthHigh`);
- `planner_calendar_sync_failures_total{connection_id}` — неудачные синхронизации
  (`CalendarSyncFailures`).

Кардинальность меток ограничена: в метки идут только `code` (~4 значения),
`kind` (виды работ) и `connection_id`. `user_id`/`task_id` в метки не выводятся —
это закреплено испытанием `tests/metrics.rs`.

Опрашивает endpoint scrape-таргет `app_metrics` в `deploy/prometheus/prometheus.yaml`
(`targets: ["app:8080"]`). Метрики инфраструктуры (`node_exporter`,
`postgres_exporter`) собираются независимо и покрывают инцидент №5 (диск) из
runbook.

Поля `scrape_class` у Prometheus не существует (это понятие ТЗ/декомпозиции): в
конфиге метка контура задаётся оператором, при необходимости флагом
`--web.external-url` (находка 14 ревью `t_2987ac79`).

## Куда идут алерты и как проверить доставку

Prometheus → Alertmanager (`alertmanager:9093`) → Telegram-чат оператора
(`route.receiver: telegram`). Значения бота подставляет оператор в хостовую
копию конфига — порядок в `docs/ops/deploy.md` §2.

Проверка тестовым алертом:

```bash
podman exec prod_alertmanager_1 amtool alert add \
  alertname=TestAlert severity=page \
  --alertmanager.url=http://localhost:9093
```

## Дашборды

`grafana/dashboards/planner-infra.json` — диск, соединения Postgres, дедлоки,
доступность Postgres. Панели app-overview / app-latency требуют P9-T2. Grafana
слушает только loopback (`deploy/prod/compose.yaml`, сервис `grafana`).

## Отключение мониторинга

Мониторинг — отдельный profile: без `--profile monitoring` сервисы
prometheus/alertmanager/node_exporter/postgres_exporter/grafana не поднимаются.
