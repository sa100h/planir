#!/bin/bash
# cache-clean.sh — очистка кэшей из ~/.cache/hermes и ~/.cargo-targets.
# Без root. Использование:
#   cache-clean.sh [--dry-run] [--aggressive]
# Без --aggressive: удаляет каталоги-записи старше 7 дней (по mtime записи).
# --aggressive: удаляет ВСЕ каталоги-записи (не только старые).
# --dry-run: только печатает список и объём, ничего не удаляет.
set -u

DRY_RUN=0
AGGRESSIVE=0
AGE_DAYS=7
FREE_THRESHOLD_G=5
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --aggressive) AGGRESSIVE=1 ;;
    -h|--help) sed -n '1,9p' "$0"; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

CACHE_DIRS=("$HOME/.cache/hermes" "$HOME/.cargo-targets")
REPORT_LINES=0
TOTAL_BYTES=0

human_bytes() {
  local b=$1
  if [ "$b" -ge 1073741824 ]; then echo "$((b/1073741824))G"
  elif [ "$b" -ge 1048576 ]; then echo "$((b/1048576))M"
  elif [ "$b" -ge 1024 ]; then echo "$((b/1024))K"
  else echo "${b}B"; fi
}

for dir in "${CACHE_DIRS[@]}"; do
  [ -d "$dir" ] || continue
  for entry in "$dir"/*/; do
    [ -d "$entry" ] || continue
    age_days=$(( ($(date +%s) - $(stat -c %Y "$entry")) / 86400 ))
    if [ "$AGGRESSIVE" -eq 0 ] && [ "$age_days" -lt "$AGE_DAYS" ]; then
      continue
    fi
    size=$(du -sb "$entry" 2>/dev/null | cut -f1)
    [ -z "$size" ] && continue
    TOTAL_BYTES=$((TOTAL_BYTES + size))
    REPORT_LINES=$((REPORT_LINES + 1))
    tag=""
    [ "$DRY_RUN" -eq 1 ] && tag="[dry-run] "
    echo "${tag}${entry}  age=${age_days}d  size=$(human_bytes "$size")"
    if [ "$DRY_RUN" -eq 0 ]; then
      rm -rf "$entry"
      echo "    -> deleted"
    fi
  done
done

FREE_BYTES=$(df --output=avail -B1 / 2>/dev/null | tail -1 | tr -d ' ')
if [ -n "$FREE_BYTES" ]; then
  echo "free on /: $((FREE_BYTES/1073741824))G (threshold ${FREE_THRESHOLD_G}G)"
  if [ "$FREE_BYTES" -lt $((FREE_THRESHOLD_G*1073741824)) ]; then
    echo "WARNING: free space below threshold" >&2
  fi
fi

echo "$([ "$DRY_RUN" -eq 1 ] && echo "dry-run: ${REPORT_LINES} entries, would free $(human_bytes "$TOTAL_BYTES")" || echo "done: ${REPORT_LINES} entries, freed $(human_bytes "$TOTAL_BYTES")")"
