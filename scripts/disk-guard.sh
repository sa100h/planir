#!/usr/bin/env bash
# disk-guard.sh — сторож свободного места (автоуборка артефактов сборки).
#
# Зачем: параллельные холодные сборки в общем CARGO_TARGET_DIR съедают диск
# быстрее, чем он освобождается (замер — 26 ГиБ за cargo clean --profile dev;
# джоба test в CI падала по месту, а не по коду). Скрипт периодически:
#   1. cargo clean --profile dev в $CARGO_TARGET_DIR (или ./target),
#   2. rm -rf .worktrees/*/target,
#   3. podman image prune -f
# но ТОЛЬКО когда свободно меньше порога и в момент уборки нет живой сборки.
#
# Что запрещено (категорически, вне зависимости от порога):
#   podman image prune -a (сносит кэш слоёв — джоба скана образа росла до 476 с),
#   rm -rf target целиком, удаление target/release, удаление образов по имени,
#   любые действия с БД и каталогами вне репозитория.
#
# Предохранитель: если в этот момент идут cargo/rustc или работающая карта на
# борде planner (живая сборка) — ничего не чистить, напечатать причину и выйти 0.
# Уборка — эвристика, а не причина: нормальный исход — 0, не падение.
#
# Использование:
#   scripts/disk-guard.sh                      # порог 12 ГиБ
#   scripts/disk-guard.sh --threshold 8        # чистить, если свободно < 8 ГиБ
#   scripts/disk-guard.sh --dry-run            # план, ничего не трогать
#   scripts/disk-guard.sh --no-podman          # без podman image prune
#   scripts/disk-guard.sh --help               # эта справка
#
# Переменные окружения:
#   CARGO_TARGET_DIR   общий каталог сборки (по умолчанию <root>/target)
#   REPO_ROOT          корень основного чекаута (автоопределение — если unset)
#   HERMES_KANBAN_DB   путь к БД канбана (для предохранителя)
#   DISK_GUARD_LOG     журнал (по умолчанию /tmp/plannir-disk-guard.log)
#
# Код возврата: 0 — уборка выполнена / не требуется / предохранитель сработал;
#               2 — ошибка использования.

set -uo pipefail

usage() { sed -n '2,40p' "$0" | sed 's/^#\s\?//'; exit 0; }

THRESHOLD_GB=12
DRY_RUN=0
NO_PODMAN=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --threshold)
            [[ -n "${2:-}" ]] || { echo "--threshold требует значение (ГиБ)" >&2; exit 2; }
            THRESHOLD_GB="$2"; shift 2 ;;
        --dry-run)   DRY_RUN=1; shift ;;
        --no-podman) NO_PODMAN=1; shift ;;
        --help)      usage ;;
        *) echo "неизвестный флаг: $1" >&2; echo "попробуйте: scripts/disk-guard.sh --help" >&2; exit 2 ;;
    esac
done

# Порог — целое число ГиБ.
case "$THRESHOLD_GB" in
    (*[!0-9]*|"") echo "порог должен быть целым числом ГиБ, задано: $THRESHOLD_GB" >&2; exit 2 ;;
esac

# Журнал.
LOGFILE="${DISK_GUARD_LOG:-/tmp/plannir-disk-guard.log}"

# Корень основного чекаута. Скрипт лежит в scripts/; если мы в worktree
# (<root>/.worktrees/<id>), основной чекаут — на два уровня выше; если в
# основным — на один. Переопределение — REPO_ROOT (если задан, берётся как есть).
script_dir=$(cd "$(dirname "$0")" && pwd)
if [[ -z "${REPO_ROOT:-}" ]]; then
    git_dir_rel=$(git -C "$script_dir" rev-parse --git-dir 2>/dev/null || true)
    if [[ "${git_dir_rel:-}" == *worktrees* ]]; then
        REPO_ROOT="$(dirname "$(dirname "$script_dir")")"
    else
        REPO_ROOT="$(dirname "$script_dir")"
    fi
fi
REPO_ROOT="${REPO_ROOT%/}"

# Каталог сборки: общий с основным чекаутом, если переменная задана.
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"

TS=$(date '+%Y-%m-%d %H:%M:%S')

# ── Вспомогательные: df avail в КБ и человекочитаемая строка ─────────
avail_kb() { df -k "$1" | awk 'NR==2 {print $4}'; }
df_h_line() { df -h "$1" | awk 'NR==2 {print $6, $4"св", $5"зан"}'; }

log() { printf '%s\n' "$*" | tee -a "$LOGFILE"; }

# ── Предохранитель: живая сборка (процессы + карты борда) ────────────
build_running_reasons() {
    local reasons=""
    if command -v pgrep >/dev/null 2>&1; then
        if pgrep -x cargo >/dev/null 2>&1; then reasons+="cargo идёт; "; fi
        if pgrep -x rustc  >/dev/null 2>&1; then reasons+="rustc идёт; "; fi
        # self-hosted CI-раннер (защита от самозапуска; облачный GitHub CI не здесь).
        # Проверять надо именно **задание**, а не слушателя: на этом хосте (13 окт 2026)
        # `Runner.Listener` живёт постоянно (он зарегистрирован как сервис), поэтому
        # признак «слушатель есть» ничего не значит и уборку запретил бы навсегда.
        # Работающее задание поднимает дочерний `Runner.Worker` — по нему и судим.
        # Имена `runner`/`actions-runner`/`ActionsRunner` оставлены на случай другой
        # установки раннера (на этом хосте таких процессов нет).
        if pgrep -x runner >/dev/null 2>&1 || \
           pgrep -x actions-runner >/dev/null 2>&1 || \
           pgrep -x ActionsRunner >/dev/null 2>&1 || \
           pgrep -x Runner.Worker >/dev/null 2>&1 || \
           pgrep -f 'actions-runner/bin/Runner\.Worker' >/dev/null 2>&1; then
            reasons+="задание CI выполняется; "
        fi
    fi
    # Карта в статусе running на борде planner → воркер может быть посреди сборки.
    local db="${HERMES_KANBAN_DB:-$HOME/.hermes/kanban.db}"
    if [[ -f "$db" ]] && command -v python3 >/dev/null 2>&1; then
        while IFS= read -r line; do
            [[ -n "$line" ]] && reasons+="карта «$line» в статусе running; "
        done < <(python3 - "$db" <<'PY' 2>/dev/null
import sqlite3, sys
try:
    con = sqlite3.connect(sys.argv[1])
    for r in con.execute(
        "SELECT title FROM tasks WHERE status='running' ORDER BY id"):
        print(r[0][:60])
except Exception:
    pass
PY
)
    fi
    printf '%s' "${reasons% }"
}

# ── Измерение до ─────────────────────────────────────────────────────
log "── $TS │ диск: $(df_h_line "$REPO_ROOT") │ порог: $THRESHOLD_GB ГиБ │ режим: $([[ $DRY_RUN -eq 1 ]] && echo dry-run || echo live)"

if [[ ! -d "$TARGET_DIR" ]]; then
    log "каталог сборки $TARGET_DIR не найден — нечего чистить, выход 0"
    echo "сторож: каталог сборки $TARGET_DIR отсутствует, выход 0"
    exit 0
fi

before_kb=$(avail_kb "$TARGET_DIR")
before_gb=$(awk -v kb="$before_kb" 'BEGIN{printf "%.2f", kb/1048576}')

# ── Порог ────────────────────────────────────────────────────────────
threshold_kb=$(( THRESHOLD_GB * 1048576 ))
if (( before_kb >= threshold_kb )); then
    log "порог не достигнут: свободно ${before_gb} ГиБ >= порога $THRESHOLD_GB ГиБ — не чищу"
    echo "сторож: порог не достигнут (свободно ${before_gb} ГиБ >= $THRESHOLD_GB ГиБ), ничего не сделано"
    exit 0
fi

log "порог достигнут: свободно ${before_gb} ГиБ < $THRESHOLD_GB ГиБ — план уборки:"

# ── План уборки ──────────────────────────────────────────────────────
# Что будет сделано (в live) / что было бы (в dry-run).
worktree_targets=()
shopt -s nullglob
for d in "$REPO_ROOT"/.worktrees/*/target; do
    [[ -d "$d" ]] && worktree_targets+=("$d")
done
shopt -u nullglob

plan=""
plan+="1. cargo clean --profile dev в $TARGET_DIR"
if [[ ${#worktree_targets[@]} -gt 0 ]]; then
    plan+="
2. rm -rf .worktrees/*/target (${#worktree_targets[@]} шт.: ${worktree_targets[*]})"
else
    plan+="
2. .worktrees/*/target — пусто (ничего не удалять)"
fi
if [[ $NO_PODMAN -eq 1 ]]; then
    plan+="
3. podman image prune — пропущено (--no-podman)"
elif command -v podman >/dev/null 2>&1; then
    plan+="
3. podman image prune -f"
else
    plan+="
3. podman image prune — podman не найден, пропускаю"
fi

log "план уборки:$plan"

# ── Dry-run: показать план и выйти, ничего не трогая ────────────────
if [[ $DRY_RUN -eq 1 ]]; then
    log "dry-run: ничего не изменено (будет сделано:$plan)"
    echo "сторож: dry-run — план выше, ничего не сделано"
    exit 0
fi

# ── Предохранитель: живая сборка — ничего не чистить (только live) ──
reasons=$(build_running_reasons)
if [[ -n "$reasons" ]]; then
    log "предохранитель: живая сборка ($reasons) — ничего не чищу"
    echo "сторож: предохранитель сработал — живая сборка ($reasons), ничего не сделано"
    exit 0
fi

# ── Уборка ───────────────────────────────────────────────────────────
# 1. dev-профиль. cargo clean сам знает, что убирать, и не трогает release.
did=()
( cd "$REPO_ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo clean --profile dev ) \
    >>"$LOGFILE" 2>&1 \
    && did+=("cargo clean --profile dev") \
    || log "предупреждение: cargo clean завершился не с 0 (см. журнал)"

# 2. target worktree'ев (собираются с нуля; на полном диске роняют линковку).
for d in "${worktree_targets[@]:-}"; do
    [[ -n "$d" && -d "$d" ]] || continue
    if rm -rf "$d"; then
        did+=("rm -rf ${d#"$REPO_ROOT"/}")
    else
        log "предупреждение: не удалось удалить $d"
    fi
done

# 3. dangling-образы podman (без -a: кэш слоёв остаётся).
if [[ $NO_PODMAN -eq 0 ]] && command -v podman >/dev/null 2>&1; then
    if podman image prune -f >>"$LOGFILE" 2>&1; then
        did+=("podman image prune -f")
    else
        log "предупреждение: podman image prune завершился не с 0 (см. журнал)"
    fi
fi

# ── Измерение после ──────────────────────────────────────────────────
after_kb=$(avail_kb "$TARGET_DIR")
after_gb=$(awk -v kb="$after_kb" 'BEGIN{printf "%.2f", kb/1048576}')
freed_kb=$(( after_kb - before_kb ))
freed_gb=$(awk -v kb="$freed_kb" 'BEGIN{printf "%.2f", kb/1048576}')

log "после: $(df_h_line "$REPO_ROOT")"
if [[ ${#did[@]} -gt 0 ]]; then
    log "сделано: ${did[*]}"
else
    log "сделано: ничего (все шаги оказались пустыми)"
fi
log "освобождено: ${freed_gb} ГиБ (свободно было ${before_gb}, стало ${after_gb})"
log "── конец ──"

echo "сторож: освобождено ${freed_gb} ГиБ (${before_gb} → ${after_gb}); сделано: ${did[*]:-ничего}"
exit 0
