#!/usr/bin/env bash
# restore_drill.sh — приёмочный бой-тест восстановления БД (P8-T3).
#
# Что проверяет: бэкап стенда действительно восстанавливается и данные после
# восстановления совпадают со снятыми. Сценарий: baseline → pg_dump (custom) →
# восстановление в ОТДЕЛЬНУЮ базу → сверка по таблицам и по журналу миграций →
# замер времени (RTO) → уборка. Исходная база не меняется: скрипт её только
# читает, поэтому его можно гонять на живом стенде.
#
# Два режима:
#   * DSN (по умолчанию, если задан --source): локальные psql/pg_dump/pg_restore;
#   * контейнер (`--container`): `podman exec` в контейнере compose-стенда —
#     для случая, когда у БД нет опубликованного порта.
#
# Флаги:
#   --source <dsn>      откуда снимать дамп (режим DSN)
#   --target <dsn>      куда восстанавливать (по умолч. <source>_drill)
#   --container <имя>   режим контейнера compose (по умолч. off)
#   --tables <список>   таблицы для сверки (по умолч. users,tasks,jobs)
#   --keep              не удалять целевую базу после сверки
#   --dry-run           только показать план, ничего не делать
#   --log <файл>        журнал (по умолч. /tmp/restore_drill.log)
#   --help              эта справка
#
# Код возврата: 0 — восстановление подтверждено; 1 — расхождение или отказ.

set -euo pipefail

SOURCE=""
TARGET=""
CONTAINER=""
TABLES="users,tasks,jobs"
KEEP=0
DRY_RUN=0
LOGFILE="/tmp/restore_drill.log"
STARTED_AT=$(date +%s)

usage() { sed -n '2,30p' "$0" | sed 's/^#\s\?//'; exit 0; }

while [[ $# -gt 0 ]]; do
    case "$1" in
        --source)    SOURCE="$2";    shift 2 ;;
        --target)    TARGET="$2";    shift 2 ;;
        --container) CONTAINER="$2"; shift 2 ;;
        --tables)    TABLES="$2";    shift 2 ;;
        --keep)      KEEP=1;         shift ;;
        --dry-run)   DRY_RUN=1;      shift ;;
        --log)       LOGFILE="$2";   shift 2 ;;
        --help)      usage ;;
        *) echo "неизвестный флаг: $1" >&2; exit 2 ;;
    esac
done

ok()   { echo "[ok]   $1" | tee -a "$LOGFILE"; }
step() { echo "=== $1 ===" | tee -a "$LOGFILE"; }
die()  { echo "[die]  $1" >&2 | tee -a "$LOGFILE"; exit 1; }

# ── Режим контейнера: БД без опубликованного порта ────────────────────
if [[ -n "$CONTAINER" ]]; then
    DB_USER="${DB_USER:-planner}"
    DB_NAME="${DB_NAME:-planner}"
    sql() { podman exec -i "$CONTAINER" psql -U "$DB_USER" -d "$DB_NAME" -tA -v ON_ERROR_STOP=1; }
    step "Режим контейнера $CONTAINER (база $DB_NAME)"
    [[ "$DRY_RUN" -eq 1 ]] && { ok "dry-run: дамп, схема и восстановление пропущены"; exit 0; }
    sql <<'SQL' >/dev/null
SELECT 1;
SQL
    podman exec -i "$CONTAINER" pg_dump -U "$DB_USER" -d "$DB_NAME" -Fc -Z6 -f /tmp/restore_drill.dump
    ok "дамп снят: /tmp/restore_drill.dump в контейнере"
    sql <<'SQL' >/dev/null
BEGIN;
DROP SCHEMA public CASCADE;
CREATE SCHEMA public;
COMMIT;
SQL
    podman exec -i "$CONTAINER" pg_restore -U "$DB_USER" -d "$DB_NAME" /tmp/restore_drill.dump
    ok "восстановлено в контейнере"
    count=$(sql <<SQL
SELECT count(*) FROM users;
SQL
)
    [[ "$count" -gt 0 ]] || die "после восстановления users пуст"
    ok "users после восстановления: $count"
    ok "drill прошёл без ошибок"
    exit 0
fi

# ── Режим DSN ─────────────────────────────────────────────────────────
[[ -n "$SOURCE" ]] || { echo "нужен --source <dsn> или --container <имя>" >&2; exit 2; }
if [[ -z "$TARGET" ]]; then
    TARGET="${SOURCE%%\?*}_drill"
fi

# scalar — одиночное значение из SQL (psql -tA не печатает заголовков).
scalar() { psql "$1" -tA -v ON_ERROR_STOP=1 -c "$2"; }
# table_counts — «таблица=строк» по списку.
table_counts() {
    local dsn="$1" out=""
    IFS=',' read -r -a list <<< "$TABLES"
    for table in "${list[@]}"; do
        out+="${table}=$(scalar "$dsn" "SELECT count(*) FROM ${table};") "
    done
    echo "$out"
}

step "План"
echo "  источник:      $SOURCE" | tee -a "$LOGFILE"
echo "  цель:          $TARGET" | tee -a "$LOGFILE"
echo "  таблицы:       $TABLES" | tee -a "$LOGFILE"
echo "  миграции:      _sqlx_migrations" | tee -a "$LOGFILE"
if [[ "$DRY_RUN" -eq 1 ]]; then
    ok "dry-run: ничего не изменено"
    exit 0
fi

step "Baseline источника"
before=$(table_counts "$SOURCE")
migrations_before=$(scalar "$SOURCE" "SELECT count(*) FROM _sqlx_migrations;")
ok "строк до: $before"
ok "миграций: $migrations_before"

dump="/tmp/restore_drill_$(date +%s).dump"
dump_started=$(date +%s)
step "Дамп (custom, -Fc -Z6)"
pg_dump "$SOURCE" -Fc -Z6 -f "$dump"
ok "дамп: $dump ($(du -h "$dump" | cut -f1), $(($(date +%s) - dump_started)) с)"

step "Восстановление в отдельную базу"
dropdb --if-exists --maintenance-db="$SOURCE" "${TARGET##*/}"
createdb --maintenance-db="$SOURCE" "${TARGET##*/}"
restore_started=$(date +%s)
pg_restore --exit-on-error -d "$TARGET" "$dump"
restore_seconds=$(($(date +%s) - restore_started))
ok "восстановлено за ${restore_seconds} с"

step "Сверка"
after=$(table_counts "$TARGET")
migrations_after=$(scalar "$TARGET" "SELECT count(*) FROM _sqlx_migrations;")
ok "строк после: $after"
ok "миграций: $migrations_after"

[[ "$before" == "$after" ]] || die "расхождение по таблицам: было [$before], стало [$after]"
[[ "$migrations_before" == "$migrations_after" ]] \
    || die "расхождение журнала миграций: было $migrations_before, стало $migrations_after"

if [[ "$KEEP" -eq 0 ]]; then
    dropdb --maintenance-db="$SOURCE" "${TARGET##*/}"
    rm -f "$dump"
    ok "целевая база и дамп убраны"
fi

rto=$(($(date +%s) - STARTED_AT))
step "Готово"
ok "RTO (дамп + восстановление + сверка): ${rto} с"
ok "drill прошёл без ошибок"
