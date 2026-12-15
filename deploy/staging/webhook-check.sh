#!/usr/bin/env bash
# deploy/staging/webhook-check.sh — однокомандная проверка staging-вебхука.
#
# Что делает (без --dry-run):
#   1. setWebhook  — регистрирует публичный HTTPS-адрес вебхука в Telegram
#                    (url, secret_token, max_connections=40, allowed_updates,
#                    drop_pending_updates=true);
#   2. getWebhookInfo — читает состояние: url совпадает с ожидаемым,
#                    last_error_message отсутствует; pending_update_count печатается;
#   3. deleteWebhook — снимает вебхук (даже при провале проверки), чтобы staging
#                    не оставался с зарегистрированным вебхуком;
#
# С --dry-run: печатает план (запросы и поля), НИЧЕГО не шлёт в Telegram.
#
# Секреты (TELEGRAM_BOT_TOKEN, WEBHOOK_SECRET_TOKEN) — только из env; скрипт
# их не печатает, не логает и не включает в вывод.
#
# Переменные окружения (обязательные, кроме --dry-run):
#   TELEGRAM_BOT_TOKEN   — токен бота (ENV-файл/секреты, НЕ в репозитории)
#   WEBHOOK_URL          — полный публичный HTTPS-адрес вебхука
#                         (например https://example.com/webhook/0123456789ab)
#   WEBHOOK_SECRET_TOKEN — секрет вебхука (x-telegram-bot-api-secret-token)
#
# Коды выхода:
#   0 — успех (или --dry-run с напечатанным планом)
#   2 — недостаток переменных окружения / неверные аргументы
#   3 — транспорт/HTTP/ошибки парсинга во время запросов (сетевые сбои)
#   4 — setWebhook отклонён Telegram
#   5 — getWebhookInfo не чистый (url не совпал или был last_error_message)
#   6 — deleteWebhook не удался (вебхук мог остаться зарегистрированным)
#
# Известное ограничение: Telegram getWebhookInfo НЕ возвращает allowed_updates —
# проверка «allowed_updates» означает, что setWebhook принят с ожидаемым набором;
# список типов апдейтов берётся из репозитория (src/bot/webhook.rs) и печатается
# в плане/отчёте.

set -euo pipefail

API_BASE="https://api.telegram.org"
MAX_CONNECTIONS=40
# Та же пара ожидаемых типов, что задаёт src/bot/webhook.rs (ALLOWED_UPDATES).
ALLOWED_UPDATES='["message","edited_message","callback_query","my_chat_member"]'

DRY_RUN=0
usage() {
    sed -n '2,35p' "$0" | sed 's/^# \{0,1\}//'
    exit "${1:-0}"
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) usage 0 ;;
        *) echo "неизвестный аргумент: $1" >&2; usage 2 ;;
    esac
done

present() {
    # present <env-name> — <задан>/<не задан> без значения
    if [ -n "${!1:-}" ]; then echo "<задан>"; else echo "<не задан>"; fi
}

fail() { # fail <exit-code> <сообщение>
    local code="$1" msg="$2"
    echo "webhook-check: $msg" >&2
    exit "$code"
}

require_env() {
    local name="$1" value="${!1:-}"
    if [ -z "$value" ]; then
        fail 2 "переменная окружения $name не задана (см. usage)"
    fi
}

# Всё, что может содержать токен, — только внутри процесса; URL не печатается.
api_get() {
    # api_get <method> <output-file>
    local method="$1" out="$2"
    curl -sS -X GET \
        "${API_BASE}/bot${TELEGRAM_BOT_TOKEN}/${method}" -o "$out"
}

api_post() {
    # api_post <method> <json-payload> <output-file>
    local method="$1" payload="$2" out="$3"
    curl -sS -X POST \
        -H 'Content-Type: application/json' \
        -d "$payload" \
        "${API_BASE}/bot${TELEGRAM_BOT_TOKEN}/${method}" -o "$out"
}

if [ "$DRY_RUN" -eq 1 ]; then
    echo "=== webhook-check (--dry-run) — план запросов, Telegram НЕ вызывается ==="
    echo "API base        : ${API_BASE} (не выводится с токеном)"
    echo "TELEGRAM_BOT_TOKEN   : $(present TELEGRAM_BOT_TOKEN)"
    echo "WEBHOOK_URL          : ${WEBHOOK_URL:-<не задан>}"
    echo "WEBHOOK_SECRET_TOKEN: $(present WEBHOOK_SECRET_TOKEN)"
    echo
    echo "1. POST setWebhook"
    echo "   url              = <${WEBHOOK_URL:-WEBHOOK_URL (не задан)}>"
    echo "   secret_token     = <из WEBHOOK_SECRET_TOKEN>"
    echo "   max_connections  = ${MAX_CONNECTIONS}"
    echo "   allowed_updates  = ${ALLOWED_UPDATES}"
    echo "   drop_pending_updates = true"
    echo "2. GET getWebhookInfo"
    echo "   проверка: url совпадает с WEBHOOK_URL, last_error_message отсутствует"
    echo "   pending_update_count печатается (не берётся успехом/провалом)"
    echo "3. POST deleteWebhook"
    echo "   (всегда, даже при провале проверки 2)"
    echo
    echo "Коды выхода: 0 успех · 2 конфиг · 3 транспорт · 4 setWebhook ✗ · 5 getWebhookInfo ✗ · 6 deleteWebhook ✗"
    exit 0
fi

require_env TELEGRAM_BOT_TOKEN
require_env WEBHOOK_URL
require_env WEBHOOK_SECRET_TOKEN

if [[ "$WEBHOOK_URL" != https://* ]]; then
    fail 2 "WEBHOOK_URL должен быть https://… (Telegram не примет http/без ssl)"
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/webhook-check.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

set_payload="$(jq -nc \
    --arg url "$WEBHOOK_URL" \
    --arg secret "$WEBHOOK_SECRET_TOKEN" \
    --argjson max "$MAX_CONNECTIONS" \
    --argjson allowed "$ALLOWED_UPDATES" \
    '{url: $url, secret_token: $secret, max_connections: $max, allowed_updates: $allowed, drop_pending_updates: true}')"

# --- 1. setWebhook ------------------------------------------------------
echo "→ setWebhook (url, secret_token, max_connections=${MAX_CONNECTIONS}, allowed_updates, drop_pending_updates)"
if ! api_post setWebhook "$set_payload" "$TMP_DIR/set.json"; then
    fail 3 "setWebhook: сетевая ошибка транспорта (проверьте доступ до api.telegram.org)"
fi
if ! jq -e '.ok == true' "$TMP_DIR/set.json" > /dev/null 2>&1; then
    desc="$(jq -r '.description // "(нет description)"' "$TMP_DIR/set.json" 2>/dev/null || echo '(не разобран)')"
    fail 4 "setWebhook отклонён Telegram: ${desc}"
fi
echo "  ✓ setWebhook принято"

# --- 2. getWebhookInfo ----------------------------------------------------
echo "→ getWebhookInfo"
# Провал шага 2 не прерывает сценарий: deleteWebhook из шага 3 выполняется
# ВСЕГДА после успешного setWebhook, чтобы staging не остался с вебхуком.
step2_transport=0
step2_api_reject=0
if ! api_get getWebhookInfo "$TMP_DIR/info.json"; then
    step2_transport=1
    echo "  ✗ getWebhookInfo: сетевая ошибка транспорта" >&2
elif ! jq -e '.ok == true' "$TMP_DIR/info.json" > /dev/null 2>&1; then
    step2_api_reject=1
    desc="$(jq -r '.description // "(нет description)"' "$TMP_DIR/info.json" 2>/dev/null || echo '(не разобран)')"
    echo "  ✗ getWebhookInfo отклонён Telegram: ${desc}" >&2
fi

check_failed=0
if [ "$step2_transport" -eq 0 ] && [ "$step2_api_reject" -eq 0 ]; then
    info_url="$(jq -r '.result.url // ""' "$TMP_DIR/info.json")"
    pending="$(jq -r '.result.pending_update_count // "?"' "$TMP_DIR/info.json")"
    last_err="$(jq -r '.result.last_error_message // ""' "$TMP_DIR/info.json")"
    has_cert="$(jq -r '.result.has_custom_certificate // "?"' "$TMP_DIR/info.json")"

    echo "  url               = ${info_url:-<отсутствует>}"
    echo "  pending_update_count = ${pending}"
    echo "  last_error_message   = ${last_err:-<нет>}"
    echo "  has_custom_certificate = ${has_cert}"

    if [ "$info_url" != "$WEBHOOK_URL" ]; then
        echo "  ✗ url не совпадает: ожидается ${WEBHOOK_URL}" >&2
        check_failed=1
    fi
    if [ -n "$last_err" ]; then
        echo "  ✗ последняя ошибка доставки: ${last_err}" >&2
        check_failed=1
    fi
fi

# --- 3. deleteWebhook (всегда, чтобы не оставить вебхук зарегистрированным)
echo "→ deleteWebhook (снятие вебхука)"
delete_ok=1
if ! api_post deleteWebhook '{}' "$TMP_DIR/del.json"; then
    echo "  ✗ deleteWebhook: сетевая ошибка транспорта" >&2
    delete_ok=0
elif ! jq -e '.ok == true' "$TMP_DIR/del.json" > /dev/null 2>&1; then
    desc="$(jq -r '.description // "(нет description)"' "$TMP_DIR/del.json" 2>/dev/null || echo '(не разобран)')"
    echo "  ✗ deleteWebhook отклонён Telegram: ${desc}" >&2
    delete_ok=0
else
    echo "  ✓ deleteWebhook выполнен"
fi

if [ "$delete_ok" -eq 0 ]; then
    echo "  ВНИМАНИЕ: deleteWebhook не выполнен — вебхук может оставаться зарегистрированным в Telegram. Проверьте вручную: https://api.telegram.org/bot<TOKEN>/getWebhookInfo (не публикуйте токен/URL)." >&2
    exit 6
fi

if [ "$step2_transport" -eq 1 ] || [ "$step2_api_reject" -eq 1 ]; then
    exit 3
fi

if [ "$check_failed" -eq 1 ]; then
    exit 5
fi

echo "OK: getWebhookInfo чистый (url совпадает, без ошибок доставки), вебхук снят"
exit 0
