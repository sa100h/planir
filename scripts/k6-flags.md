# Запуск нагрузочных испытаний (P8-T3)

Три сценария в `tests/load/`, у каждого своя задача:

| файл | что делает | режим |
|---|---|---|
| `load.js` | нагрузка API: AC «p95 < 1 c при 500 RPS» (сценарий `target`) и поиск потолка разгоном (`ramp`) | десятки тысяч запросов |
| `webhook.js` | приём апдейтов Telegram с настоящим секретом и повторами `update_id` (идемпотентность) | постоянная скорость, 20–60 с |
| `checks.js` | проверки периметра: 401 без подписи, 403 `admin_only`, 403 на вебхуке без секрета, лимит тела | один проход, не нагрузка |

Общее: нужен поднятый стенд (БД с накатанной схемой и сидом, Redis, сервер) и
фикстуры `initData`.

## Порядок

```bash
# 1. Стенд: БД, Redis и сервер (пример для локального прогона)
export DATABASE_URL='postgres:///planner_load?host=/var/run/postgresql&user=planner'
export REDIS_URL='redis://127.0.0.1:6379/3'        # своя база Redis, чтобы не мешать гейту
export BIND_ADDR=127.0.0.1:18080                   # 8080 на хосте занят SearXNG
export TELEGRAM_BOT_TOKEN='123456:TEST-FIXTURE-TOKEN'   # фикстура, не секрет
export WEBHOOK_PATH_TOKEN=0123456789ab WEBHOOK_SECRET_TOKEN=test-webhook-secret
export PII_SALT=local-stand-salt ADMIN_TELEGRAM_IDS=-1
./target/release/seed --users 20 --tasks-per-user 200 --no-explain   # сид сам накатывает миграции
./target/release/server &

# 2. Фикстуры подписи (официальная схема Telegram Mini Apps)
python3 tests/load/gen_initdata.py --users 20 --out /tmp/load-initdata.json

# 3. Проверки периметра, затем нагрузка и вебхук
k6 run -e BASE_URL=http://127.0.0.1:18080 -e OUTSIDER_ID=-2 tests/load/checks.js
k6 run -e BASE_URL=http://127.0.0.1:18080 -e PROFILE=target -e TARGET_RATE=500 \
       -e TARGET_HOLD=60s tests/load/load.js
k6 run -e BASE_URL=http://127.0.0.1:18080 -e RATE=50 -e HOLD=20s \
       -e WEBHOOK_PATH=/webhook/0123456789ab -e WEBHOOK_SECRET=test-webhook-secret \
       tests/load/webhook.js
```

## Переменные

- `BASE_URL` — адрес стенда (по умолчанию `http://127.0.0.1:18080`).
- `FIXTURES` — путь к файлу фикстур (по умолчанию `/tmp/load-initdata.json`).
- `PROFILE` — `target` (только AC), `ramp` (только разгон), `both` (по умолчанию).
- `TARGET_RATE`, `TARGET_HOLD`, `MAX_VUS` — цель и длительность AC-сценария.
- `RAMP_TARGETS`, `RAMP_STEP` — ступени разгона для поиска потолка.
- `RATE`, `HOLD` — скорость и длительность подачи апдейтов в `webhook.js`.
- `OUTSIDER_ID` — пользователь вне `ADMIN_TELEGRAM_IDS` для проверки 403.

Порог p95 живёт внутри сценария (`thresholds`), поэтому `k6 run` сам возвращает
ненулевой код, если AC не выполнен: отдельного разбора JSON-сводки не требуется.
`--summary-export <файл>` полезен только как артефакт прогона.

В CI то же самое запускает джоба `load` в `.github/workflows/security.yml`
(по кнопке «Run workflow»).
