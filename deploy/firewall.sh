#!/usr/bin/env bash
# P8-T2 · сетевые ограничения «Планир»: вход только из Telegram, egress без
# частных и служебных сетей.
#
# Правила ставятся в отдельную таблицу nftables `inet planner` — снимаются одной
# командой (`--remove`), чужих правил хоста не трогают. Скрипт идемпотентен:
# таблица пересоздаётся целиком.
#
# Использование:
#   sudo ./deploy/firewall.sh --app-port 8080 [--allow-backends CIDR,CIDR]
#                              [--allow-proxy CIDR] [--dry-run|--check|--remove]
#
# Почему нельзя просто «включить везде»: на локальном стенде PostgreSQL, Redis и
# MinIO живут в частной сети рядом с приложением, поэтому стендовый запуск
# требует --allow-backends; в проде зависимости выносятся за пределы хоста и
# список пуст (по умолчанию).
set -euo pipefail

APP_PORT=8080
ALLOW_BACKENDS=""
ALLOW_PROXY=""
MODE="apply"

# Подсети вебхуков Telegram (статический список; IPv6 — тем же скриптом).
TELEGRAM4=(149.154.160.0/20 91.108.4.0/22)
TELEGRAM6=(2001:b28:f23d::/48 2001:b28:f23f::/48 2001:67c:4e8::/48)

# Что сервису запрещено на выходе: частные сети, CGNAT/оверлеи, link-local
# (в нём же 169.254.169.254 — метаданные облака, цель SSRF-атак).
DENY_EGRESS4=(10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 192.0.2.0/10 169.254.0.0/16)
DENY_EGRESS6=(fc00::/7 fe80::/10)

usage() {
  sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
  exit "${1:-0}"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --app-port) APP_PORT="${2:?--app-port требует значение}"; shift 2 ;;
    --allow-backends) ALLOW_BACKENDS="${2:?}"; shift 2 ;;
    --allow-proxy) ALLOW_PROXY="${2:?}"; shift 2 ;;
    --dry-run) MODE="dry-run"; shift ;;
    --check) MODE="check"; shift ;;
    --remove) MODE="remove"; shift ;;
    -h|--help) usage 0 ;;
    *) echo "неизвестный аргумент: $1" >&2; usage 1 ;;
  esac
done

command -v nft >/dev/null 2>&1 || { echo "nft не установлен (пакет nftables)" >&2; exit 1; }

if [ "$MODE" = "remove" ]; then
  # shellcheck disable=SC2024  # перенаправление нужно root'у, а не sudo
  sudo nft delete table inet planner 2>/dev/null || true
  echo "таблица inet planner удалена (если была)"
  exit 0
fi

# Список адресов в синтаксисе nftables: `{ a, b }`.
join_set() { local IFS=', '; echo "{ $* }"; }

ipv4_join() { local IFS=', '; echo "$*"; }

ruleset=$(cat <<EOF
table inet planner
delete table inet planner
table inet planner {
  # Подсети Telegram: только им открыт порт приложения.
  set telegram4 {
    type ipv4_addr
    flags interval
    elements = $(join_set "${TELEGRAM4[@]}")
  }
  set telegram6 {
    type ipv6_addr
    flags interval
    elements = $(join_set "${TELEGRAM6[@]}")
  }
  # Исключения egress (зависимости стенда, обратный прокси).
  set backends4 {
    type ipv4_addr
    flags interval
    elements = $(join_set ${ALLOW_BACKENDS:-127.0.0.1/32})
  }
  set proxy4 {
    type ipv4_addr
    flags interval
    elements = $(join_set ${ALLOW_PROXY:-127.0.0.1/32})
  }
  set deny_egress4 {
    type ipv4_addr
    flags interval
    elements = $(join_set "${DENY_EGRESS4[@]}")
  }
  set deny_egress6 {
    type ipv6_addr
    flags interval
    elements = $(join_set "${DENY_EGRESS6[@]}")
  }

  chain input {
    type filter hook input priority filter; policy accept;
    ct state established,related accept
    iif lo accept
    # Вебхуки Telegram — единственные, кому нужен публичный порт.
    tcp dport $APP_PORT ip saddr @telegram4 accept
    tcp dport $APP_PORT ip6 saddr @telegram6 accept
    tcp dport $APP_PORT counter drop
  }

  chain output {
    type filter hook output priority filter; policy accept;
    ct state established,related accept
    oif lo accept
    # Свои зависимости и прокси — можно (порядок важен: до запретов).
    ip daddr @backends4 accept
    ip daddr @proxy4 accept
    # Метаданные облака и частные сети — нельзя, со счётчиком.
    ip daddr @deny_egress4 counter drop
    ip6 daddr @deny_egress6 counter drop
  }
}
EOF
)

check=$(mktemp)
trap 'rm -f "$check"' EXIT
printf '%s\n' "$ruleset" > "$check"

case "$MODE" in
  dry-run)
    printf '%s\n' "$ruleset"
    echo "--- проверка синтаксиса ---" >&2
    # shellcheck disable=SC2024
    sudo nft -c -f "$check"
    echo "dry-run: правила показаны и разобраны, но не применены" >&2
    ;;
  check)
    # shellcheck disable=SC2024
    sudo nft -c -f "$check"
    echo "синтаксис правил корректен (ничего не применено)"
    ;;
  apply)
    # shellcheck disable=SC2024
    sudo nft -f "$check"
    echo "правила применены: table inet planner (порт $APP_PORT открыт только подсетям Telegram)"
    echo "посмотреть: sudo nft list table inet planner"
    ;;
esac
