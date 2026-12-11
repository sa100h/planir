#!/usr/bin/env bash
# Локальный гейт «Планир»: тот же набор проверок, что делает CI, но на этой машине.
#
# Зачем: у приватного репозитория минуты GitHub Actions ограничены (2000 в месяц),
# и когда они кончаются, джобы вообще не стартуют — «зелёный CI» перестаёт быть
# доступным гейтом. Скрипт воспроизводит шаги `.github/workflows/ci.yml`
# (fmt → clippy → test → deny → audit → release) на живых PostgreSQL и Redis и
# печатает одну строку вердикта, которую можно вставить в отчёт карты.
#
# Использование:
#   scripts/gate.sh            # полный набор
#   scripts/gate.sh --quick    # без release-сборки (самый долгий шаг)
#
# Переменные окружения: DATABASE_URL и REDIS_URL (по умолчанию — локальный стенд
# через unix-сокет и redis на 6379), GATE_LOG — журнал прогона.
#
# Вердикт «зелёный» требует нуля пропущенных испытаний: без живой БД испытания
# печатают `[пропуск]` и не падают — такой прогон ничего не проверил.

set -uo pipefail

cd "$(dirname "$0")/.." || exit 2

export DATABASE_URL="${DATABASE_URL:-postgres:///planner?host=/var/run/postgresql&user=$(id -un)}"
export REDIS_URL="${REDIS_URL:-redis://127.0.0.1:6379}"

# Каталог сборки — общий с основным чекаутом.
#
# В worktree своего `target` быть не должно: он собирается с нуля (15 ГБ и
# холодная сборка на 15 минут) и на почти полном диске роняет линковку
# (`ld terminated with signal 7`). `--git-common-dir` в worktree показывает
# `.git` основного чекаута, поэтому его `target` и берётся.
if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    common_dir=$(git rev-parse --git-common-dir 2>/dev/null || true)
    main_root=$(cd "$(dirname "$common_dir")" 2>/dev/null && pwd || true)
    if [[ -n "$main_root" && -d "$main_root/target" ]]; then
        export CARGO_TARGET_DIR="$main_root/target"
    fi
fi
echo "гейт: CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-<по умолчанию cargo>}"

QUICK=0
[[ "${1:-}" == "--quick" ]] && QUICK=1

LOG="${GATE_LOG:-/tmp/plannir-gate.log}"
: >"$LOG"

declare -a NAMES=()
declare -a STATES=()
FAILED=0

step() {
    local name="$1"
    shift
    local start
    start=$(date +%s)
    printf '\n=== %s\n' "$name" >>"$LOG"
    if "$@" >>"$LOG" 2>&1; then
        STATES+=("ok")
    else
        STATES+=("FAIL")
        FAILED=1
    fi
    NAMES+=("$name")
    printf '%s: %s (%ss)\n' "$name" "${STATES[-1]}" "$(( $(date +%s) - start ))"
}

echo "гейт: DATABASE_URL=$DATABASE_URL"
echo "гейт: REDIS_URL=$REDIS_URL, журнал $LOG"

step "fmt" cargo fmt --check
step "clippy" cargo clippy --workspace --all-targets -- -D warnings
step "test" cargo test --workspace
if [[ "$QUICK" -eq 0 ]]; then
    step "release" cargo build --release --locked
else
    NAMES+=("release"); STATES+=("skip")
    echo "release: пропущен (--quick)"
fi
step "deny" cargo deny check
step "audit" cargo audit

# Разбор журнала испытаний: числа, а не «прошло».
python3 - "$LOG" <<'PY'
import re, sys

text = open(sys.argv[1], encoding="utf-8").read()
suites = re.findall(r"test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored", text)
passed = sum(int(s[1]) for s in suites)
failed = sum(int(s[2]) for s in suites)
ignored = sum(int(s[3]) for s in suites)
skips = text.count("[пропуск]")
bad = [s for s in suites if s[0] != "ok"]

print(f"\nиспытания: наборов {len(suites)}, passed {passed}, failed {failed}, ignored {ignored}, пропусков стенда {skips}")
if bad:
    print("не ok:", bad)
if failed or ignored or skips or not suites:
    print("вердикт: КРАСНЫЙ — испытания либо падали, либо не выполнялись на живом стенде")
    sys.exit(1)
print("вердикт: испытания зелёные, пропусков нет")
PY
TESTS=$?
[[ "$TESTS" -ne 0 ]] && FAILED=1

echo
echo "итог гейта:"
for i in "${!NAMES[@]}"; do
    printf '  %-8s %s\n' "${NAMES[$i]}" "${STATES[$i]}"
done
if [[ "$FAILED" -eq 0 ]]; then
    echo "ВЕРДИКТ: ЗЕЛЁНЫЙ (журнал $LOG)"
    exit 0
fi
echo "ВЕРДИКТ: КРАСНЫЙ (журнал $LOG)"
exit 1
