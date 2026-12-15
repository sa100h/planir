#!/usr/bin/env bash
# deploy/hardening/apply.sh — идемпотентное применение nftables-hardening хоста.
#
# Использование:
#   sudo deploy/hardening/apply.sh [--dry-run] [--backup-dir DIR]
#
# Что делает:
#   1. проверяет синтаксис deploy/hardening/nftables.conf (`nft --check`);
#   2. в --dry-run только печатает (без бэкапа и без применения);
#   3. бэкапит `nft list ruleset` в BACKUP_DIR (по умолчанию /var/backups/nftables);
#   4. удаляет старую таблицу planner_host (если есть) — иначе повторное
#      применение ТОЛЬКО дописало бы правила к уже существующим
#      (nft -f без flush/delete не идемпотентен для существующей таблицы);
#   5. применяет правила (`nft -f`) — атомарно и идемпотентно.
#
# НЕ трогает чужую таблицу `inet planner` (она принадлежит deploy/firewall.sh).
set -euo pipefail

CONFDIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
CONF="$CONFDIR/nftables.conf"
BACKUP_DIR="/var/backups/nftables"
DRY_RUN=0

usage() {
  sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'
  exit "${1:-0}"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY_RUN=1; shift ;;
    --backup-dir) BACKUP_DIR="${2:?--backup-dir требует значение}"; shift 2 ;;
    -h|--help) usage 0 ;;
    *) echo "неизвестный аргумент: $1" >&2; usage 1 ;;
  esac
done

if [ ! -f "$CONF" ]; then
  echo "ошибка: конфиг $CONF не найден" >&2
  exit 1
fi

# --dry-run: печать без применения. nft --check требует CAP_NET_ADMIN —
# без root синтаксис не проверяется, и это честно сообщаем (не «OK»).
if [ "$DRY_RUN" -eq 1 ]; then
  echo "→ dry-run: правила не применены, бэкап не сделан"
  if [ "$(id -u)" -eq 0 ]; then
    echo "→ проверка синтаксиса $CONF (root/CAP_NET_ADMIN)"
    if ! nft --check -f "$CONF"; then
      echo "ошибка: nft --check не прошёл" >&2
      exit 1
    fi
    echo "→ синтаксис: OK"
  else
    echo "→ без CAP_NET_ADMIN синтаксис не проверяется (nft --check требует root)" >&2
  fi
  exit 0
fi

# 1) синтаксис (требует CAP_NET_ADMIN — nft --check инициализирует netlink-кэш;
#    без прав это честная ошибка, а не пройденный чек)
echo "→ проверка синтаксиса $CONF"
if ! nft --check -f "$CONF"; then
  echo "ошибка: nft --check не прошёл (нужен root/CAP_NET_ADMIN для netlink-кэша)." >&2
  echo "  Результат на хосте без прав на nft — не «синтаксис OK», а непроверено." >&2
  exit 1
fi

if [ "$(id -u)" -ne 0 ]; then
  echo "ошибка: применение требует root (sudo deploy/hardening/apply.sh)" >&2
  exit 1
fi

# 2) бэкап текущих правил
mkdir -p "$BACKUP_DIR"
STAMP="$(date +%Y%m%dT%H%M%S)"
BACKUP="$BACKUP_DIR/ruleset.$STAMP.nft"
echo "→ бэкап текущих правил в $BACKUP"
nft list ruleset > "$BACKUP"
chmod 600 "$BACKUP"

# 3) удаление старой таблицы (если есть) — иначе правила продублировались бы.
#    nft delete table на несуществующей таблице ошибается; это ожидаемо
#    при первом применении, поэтому ошибка игнорируется.
echo "→ удаление старой таблицы planner_host (если есть)"
nft delete table inet planner_host 2>/dev/null || true

# 4) применение
echo "→ применение $CONF"
nft -f "$CONF"

echo "готово. Проверка: nft list table inet planner_host && ss -tulpn"
