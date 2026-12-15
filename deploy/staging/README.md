# Staging: проверка webhook-а бота (`setWebhook` / `getWebhookInfo`)

Одна команда на staging-прогон регистрации и снятия вебхука.
Артефакт — `deploy/staging/webhook-check.sh`, без ручной возни и без секретов в репозитории.

## Что нужно

| Переменная | Назначение | Зачем |
|---|---|---|
| `TELEGRAM_BOT_TOKEN` | токен бота (из env-файла / секреты хоста, НЕ в репозитории) | вызов Bot API |
| `WEBHOOK_URL` | полный публичный **HTTPS**-адрес вебхука, например `https://example.com/webhook/0123456789ab` | `setWebhook`; Telegram не примет `http://` |
| `WEBHOOK_SECRET_TOKEN` | секрет вебхука (`x-telegram-bot-api-secret-token`) | `setWebhook` |

Публичный HTTPS-адрес:
- Основной способ — прод-контур: caddy + сертификат через `deploy/prod/compose.yaml`
  (см. `docs/ops/deploy.md`), `WEBHOOK_PUBLIC_URL` в `/run/planner/app.env`.
- Из контура теневого стенда (tailnet) — туннель из `tailscale` или `cloudflared`
  (см. ниже). Telegram требует публичного HTTPS с валидным сертификатом —
  loopback/`127.0.0.1` **не** подойдут.

## Как прогнать

```bash
export TELEGRAM_BOT_TOKEN=...    # значения — из секретного env-файла, НЕ в репозитории
export WEBHOOK_URL=https://<публичный-адрес>
export WEBHOOK_SECRET_TOKEN=...

# Пробный прогон: что пойдёт в Telegram, ничего не шлет
deploy/staging/webhook-check.sh --dry-run

# Реальный прогон: setWebhook → getWebhookInfo → deleteWebhook
deploy/staging/webhook-check.sh
```

## Как читать ответы Telegram

Все ответы Bot API — `{"ok": true, "result": …}` или `{"ok": false, "description": …}`.

| Ошибка | Причина | Действие |
|---|---|---|
| `401 Unauthorized` | токен неверный/отменённый ботом | Проверьте `TELEGRAM_BOT_TOKEN` (бот активен, токен ровно тот же, что у бота, не от другой среды) |
| `400 Bad Request` | параметры отклонены (url не `https://`, `secret_token` не `[A-Za-z0-9_-]{1,256}`, неверный метод) | Проверьте `WEBHOOK_URL` (HTTPS, без query) и секрет |
| `409 Conflict` | вебхук уже зарегистрирован (например, `REGISTER_WEBHOOK=true` при старте приложения) | Скрипт уже пытается снести вебхук в конце; 409 обычно значит «второй» вызов — посмотрите, не стартовал ли приложение в это время, и повторите. Если 409 повторяется — сначала `deleteWebhook` вручную (одноразово), затем прогон |
| `getWebhookInfo чист` | `result.url` совпадает с `WEBHOOK_URL`, нет `last_error_message` | Критерий приёмки — это именно это |
| `pending_update_count` > 0 | Telegram ждёт доставки апдейтов | Ищет причину: недоступен ли URL (сетевой сбой), контролируется ли доставка — не блокирует ок(✓) проверки, но печатается |

Важно: **`getWebhookInfo` НЕ возвращает `allowed_updates`** — это ограничение
самого Telegram Bot API. Проверка набора типов идёт через сам `setWebhook`
(Telegram принимает payload с ожидаемым набором
`["message","edited_message","callback_query","my_chat_member"]` — это и есть
проверка «allowed_updates»). Скрипт печатает набор в плане и отчёте.

## Коды выхода

| Код | Смысл |
|---|---|
| 0 | успех (или `--dry-run` с напечатанным планом) |
| 2 | недостаток env / неверные аргументы |
| 3 | транспорт/HTTP/ошибка разбора во время запросов |
| 4 | `setWebhook` отклонён Telegram |
| 5 | `getWebhookInfo` не чистый (url не совпал или `last_error_message`) |
| 6 | `deleteWebhook` не удался — **вебхук может остаться зарегистрированным**, проверьте вручную |

## Туннель (не настроен в контуре)

Скрипту нужен публичный HTTPS. В контуре tailnet доступен `tailscale` (CLI на хосте),
но `tailscale funnel` **не настроен** (`No serve config`) и требует включения в
adмин-консоли Tailscale — это публичное открытие хоста наружу и не делалось без
предварительного разрешения владельца. Варианты, если нужно:

- `tailscale funnel <порт>` — публичный URL вида `https://<host>.<tailnet>.ts.net`
  (⚠️ требует включения funnel у владельца tailnet);
- `cloudflared` — не установлен;
- `ngrok` — не установлен;
- основной прод-сценарий — caddy + сертификаты (см. `docs/ops/deploy.md`).

Пока туннель не настроен — единственным артефактом является скрипт
(`--dry-run`), который и проверяется на чистом стенде.
