#!/usr/bin/env bash
# install-disk-guard.sh — ставит сторож места на хост (systemd user-timer
# или строка cron), НО НИЧЕГО НЕ ДЕЛАЕТ без явного --yes.
#
# Зачем: scripts/disk-guard.sh — то, что надо; этот скрипт — точный план
# установки и её применение. Планирование и применение — раздельные шаги:
# без --yes напечатается план ((timer-юнит + служба) ИЛИ строка cron), а
# хост не изменится. Установка на хост делает координатор, а не воркер.
#
# Использование:
#   scripts/install-disk-guard.sh            # только план, без изменений
#   scripts/install-disk-guard.sh --yes      # поставить timer (по умолч.)
#   scripts/install-disk-guard.sh --cron --yes   # строка в crontab вместо timer
#   scripts/install-disk-guard.sh --help
#
# Что ставится (по умолчанию):
#   ~/.config/systemd/user/plannir-disk-guard.service
#   ~/.config/systemd/user/plannir-disk-guard.timer   # каждый 15 минут
#   enable + start timer
# Альтернатива --cron: строка «*/15 * * * * bash <repo>/scripts/disk-guard.sh --threshold 12»
# в пользовательском crontab.
#
# Ключи: --threshold <N> (default 12), --interval <сек> (default 900),
#        --cron, --yes, --help.

set -uo pipefail

usage() { sed -n '2,33p' "$0" | sed 's/^#\s\?//'; exit 0; }

MODE="timer"        # timer | cron
THRESHOLD_GB=12
INTERVAL_S=900
YES=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --threshold) [[ -n "${2:-}" ]] || { echo "--threshold требует значение" >&2; exit 2; }
                     THRESHOLD_GB="$2"; shift 2 ;;
        --interval)  [[ -n "${2:-}" ]] || { echo "--interval требует значение" >&2; exit 2; }
                     INTERVAL_S="$2"; shift 2 ;;
        --cron)      MODE="cron"; shift ;;
        --yes)       YES=1; shift ;;
        --help)      usage ;;
        *) echo "неизвестный флаг: $1" >&2; exit 2 ;;
    esac
done

case "$THRESHOLD_GB" in (*[!0-9]*|"") echo "порог должен быть целым ГиБ" >&2; exit 2 ;; esac
case "$INTERVAL_S"   in (*[!0-9]*|"") echo "интервал должен быть целыми секундами" >&2; exit 2 ;; esac

script_dir=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(dirname "$script_dir")
REPO_ROOT="${REPO_ROOT_OVERRIDE:-${REPO_ROOT%/}}"
GUARD="$REPO_ROOT/scripts/disk-guard.sh"

user_systemd_dir="${HOME}/.config/systemd/user"
unit_name="plannir-disk-guard"
service_file="$user_systemd_dir/$unit_name.service"
timer_file="$user_systemd_dir/$unit_name.timer"

minute_expr=$(( INTERVAL_S / 60 ))
# cron: если интервал < 1 минуты — каждый час; иначе */N минут.
if [[ "$minute_expr" -lt 1 ]]; then cron_sched="0 * * * *"; else cron_sched="*/$minute_expr * * * *"; fi

echo "════════════════════════════════════════════════════════════"
echo " install-disk-guard: план установки"
echo "   скрипт:   $GUARD"
echo "   режим:    $MODE"
echo "   порог:    $THRESHOLD_GB ГиБ (free < порог → чистить)"
echo "   интервал: ${INTERVAL_S} с"
echo "════════════════════════════════════════════════════════════"

if [[ "$MODE" == "timer" ]]; then
    echo
    echo "Создаются файлы:"
    echo "  $service_file"
    echo "  $timer_file"
    echo
    echo "Содержимое .service:"
    cat <<EOF
[Unit]
Description=Plannir disk guard (автоуборка артефактов сборки)

[Service]
Type=oneshot
ExecStart=$GUARD --threshold $THRESHOLD_GB
Environment=REPO_ROOT=$REPO_ROOT
EOF
    echo
    echo "Содержимое .timer:"
    cat <<EOF
[Unit]
Description=Plannir disk guard — запуск каждые $INTERVAL_S с

[Timer]
OnBootSec=2min
OnUnitActiveSec=$INTERVAL_S
Persistent=true

[Install]
WantedBy=timers.target
EOF
    echo
    echo "Затем команды:"
    echo "  systemctl --user daemon-reload"
    echo "  systemctl --user enable --now $unit_name.timer"
    echo "  systemctl --user list-timers | grep $unit_name"
else
    echo
    echo "Добавляется строка в пользовательский crontab:"
    echo "  $cron_sched bash $GUARD --threshold $THRESHOLD_GB"
    echo
    echo "Команда:"
    echo "  (crontab -l 2>/dev/null; echo '$cron_sched bash $GUARD --threshold $THRESHOLD_GB') | crontab -"
fi

echo
echo "Откат: systemctl --user disable --now $unit_name.timer && rm -f $service_file $timer_file"
echo "        или из crontab: строка выше (см. комментарии)."

if [[ "$YES" -ne 1 ]]; then
    echo
    echo "НИЧЕГО НЕ УСТАНОВЛЕНО: повторить с --yes, чтобы применить."
    echo "  (план выше — точные файлы/команды, координатор применяет на хосте)"
    exit 0
fi

echo
echo "применяю ($MODE)…"

if [[ ! -x "$GUARD" ]]; then
    echo "ошибка: $GUARD не найден или не исполняемый" >&2
    exit 2
fi

mkdir -p "$user_systemd_dir"

if [[ "$MODE" == "timer" ]]; then
    cat > "$service_file" <<EOF
[Unit]
Description=Plannir disk guard (автоуборка артефактов сборки)

[Service]
Type=oneshot
ExecStart=$GUARD --threshold $THRESHOLD_GB
Environment=REPO_ROOT=$REPO_ROOT
EOF
    cat > "$timer_file" <<EOF
[Unit]
Description=Plannir disk guard — запуск каждые $INTERVAL_S с

[Timer]
OnBootSec=2min
OnUnitActiveSec=$INTERVAL_S
Persistent=true

[Install]
WantedBy=timers.target
EOF
    systemctl --user daemon-reload
    systemctl --user enable --now "$unit_name.timer"
    systemctl --user list-timers | grep "$unit_name" || true
    echo "установлен: $unit_name.timer (every ${INTERVAL_S} с)"
else
    ( crontab -l 2>/dev/null | grep -vF "disk-guard.sh"; \
      echo "$cron_sched bash $GUARD --threshold $THRESHOLD_GB" ) | crontab -
    echo "установлено: cron $cron_sched → $GUARD"
fi
exit 0
