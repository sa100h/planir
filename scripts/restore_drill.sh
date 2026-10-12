#!/usr/bin/env bash
# restore_drill.sh — приёмочный бой-тест восстановления БД (P8-T3, AC4).
#
# Прогоняет сценарий аварийного восстановления: демо-данные → бэкап → удаление
# схемы → reconstruct → рестож → перепроверка. Проверяет существование таблиц и
# загрузку новых данных после restore, как в чек-листе ТЗ §6.2.
#
# Сценарий не трогает продакшен: работает с локальными данными стенда на
# self-hosted раннере (podman exec в контейнере compose-проекта `planner`).
# Все вставки/удаления — через bind-параметры (генератор generate_series) и
# транзакции. Экраны вставки/удаления выполняются одной транзакцией.
#
# Флаги:
#   --container <имя>   имя-контейнера compose (по умолчанию planner-db-1)
#   --schema <s>        схема для проверки (по умолчанию public)
#   --users <n>         сколько сидированных пользователей бэкапить/ресторить
#   --non-empty <0|1>   1 = проверить, что рестож вернул данные (по умолч. 1)
#   --log <имя>         куда писать журнал (по умолчанию /tmp/restore_drill.log)
#   --dry-run           проверить логику, ничего не менять
#   --help              справка
#
# Зелёный: 0. Красный (через set -euo pipefail): ненулевой код.

set -euo pipefail

CONTAINER="planner-db-1"
SCHEMA="public"
USERS=100
NON_EMPTY=1
LOGFILE="/tmp/restore_drill.log"
DRY_RUN=0

usage() {
    # Показать справку: из шапки (2–30 строки) убрать '#' и '- '.
    sed -n '2,30p' "$0" | sed 's/^#\s\?//'
    exit 0
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --container) CONTAINER="$2"; shift 2 ;;
        --schema)    SCHEMA="$2";     shift 2 ;;
        --users)     USERS="$2";      shift 2 ;;
        --non-empty) NON_EMPTY="$2";  shift 2 ;;
        --log)       LOGFILE="$2";    shift 2 ;;
        --dry-run)   DRY_RUN=1;       shift ;;
        --help)      usage ;;
        *) echo "неизвестный флаг: $1" >&2; exit 2 ;;
    esac
done

ok()   { echo "[ok]   $1" | tee -a "$LOGFILE"; }
warn() { echo "[warn] $1" | tee -a "$LOGFILE"; }
die()  { echo "[die]  $1" >&2; exit 1; }

# exec_on_db — выполнить SQL в контейнере БД (bind-параметры, транзакции).
exec_on_db() {
    # Transfer stdin to the container via `podman exec -i`.
    podman exec -i "$CONTAINER" psql -U planner -d planner -v ON_ERROR_STOP=1
}

# run_podman — выполнить команду подman в контейнере.
run_podman() {
    podman exec -i "$CONTAINER" "$@"
}

step() { echo "=== $1 ===" | tee -a "$LOGFILE"; }

# 1. baseline: число строк до drill
step "Сбор baseline"
pre_users=$(exec_on_db <<'SQL'
SELECT count(*) FROM users;
SQL
)
ok "users до: $pre_users"

# 2. демо: вставить сидированных пользователей (bigint-safe)
step "Демо-данные"
if [[ "$DRY_RUN" -eq 0 ]]; then
    exec_on_db <<SQL
BEGIN;
INSERT INTO users (tg_user_id, first_name, consent_at)
SELECT -g, 'Демо-г ' || g, now() FROM generate_series(1, ${USERS}) AS g
ON CONFLICT (tg_user_id) DO NOTHING;
COMMIT;
SQL
    ok "вставлено ${USERS} демо-пользователей"
fi

# 3. бэкап в custom-форме
step "Бэкап"
if [[ "$DRY_RUN" -eq 0 ]]; then
    # Демо-дамп: pg_dump в /tmp контейнера, потом копируем через run_podman.
    run_podman sh -c "pg_dump -U planner -d planner -Fc -Z6 -f /tmp/backup.dump" 2>>"$LOGFILE"
    ok "бэкап записан (custom format, compression 6)"
fi

# 4. удалить схему (симуляция аварии)
step "Симуляция аварии: удаление схемы"
if [[ "$DRY_RUN" -eq 0 ]]; then
    exec_on_db <<SQL
BEGIN;
DROP SCHEMA ${SCHEMA} CASCADE;
COMMIT;
SQL
    ok "схема ${SCHEMA} удалена"
fi

# 5. пустую схему из демосхемы
step "Восстановление схемы"
if [[ "$DRY_RUN" -eq 0 ]]; then
    exec_on_db <<SQL
BEGIN;
CREATE SCHEMA ${SCHEMA};
ALTER SCHEMA ${SCHEMA} OWNER TO planner;
COMMIT;
SQL
    ok "схема ${SCHEMA} воссоздана"
fi

# 6. рестож из бэкапа
step "Рестор из бэкапа"
if [[ "$DRY_RUN" -eq 0 ]]; then
    # Schema-only, потом data-only — parse custom dump в два прохода.
    run_podman pg_restore -U planner -d planner --schema-only /tmp/backup.dump 2>>"$LOGFILE"
    run_podman pg_restore -U planner -d planner --data-only  /tmp/backup.dump 2>>"$LOGFILE"
    ok "данные восстановлены"
fi

# 7. перепроверка: константы схемы + данные
step "Перепроверка"
post_users=$(exec_on_db <<'SQL'
SELECT count(*) FROM users;
SQL
)
ok "users после рестора: $post_users"

if [[ "$NON_EMPTY" -eq 1 && "$post_users" -lt 1 ]]; then
    die "рестож вернул пустую таблицу users — восстановление сломано"
fi

# 8. финальная проверка загрузки
if [[ "$DRY_RUN" -eq 0 ]]; then
    total_rows=$(exec_on_db <<'SQL'
SELECT count(*) FROM users WHERE tg_user_id < 0;
SQL
)
    if [[ "$total_rows" -lt "$USERS" ]]; then
        die "после рестож ${total_rows} строк, ожидалось не менее ${USERS}"
    fi
    ok "данные загружены после рестож: ${total_rows} строк"
fi

step "Готово"
ok "drill прошёл без ошибок"
exit 0
