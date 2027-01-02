#!/usr/bin/env python3
"""SQL-гейт: проверка, что в src/ нет конкатенации SQL.

Требования ТЗ (0.8.0-1, §3.5):
- Искать в src/**/*.rs вызовы:
  * sqlx::query(format!
  * sqlx::query_as(format!
  * sqlx::query_scalar(format!
  * sqlx::raw_sql
  * QueryBuilder
- Падать с ненулевым кодом если найдено.
- Осознанное исключение — комментарий `sql-gate-ok: <причина>` в той же строке.
- Прогон по всем файлам src/**/*.rs.
"""

import re
import sys
from pathlib import Path

# Запрещённые паттерны (regex).
FORBIDDEN = [
    r"sqlx::query\s*\(\s*format!",
    r"sqlx::query_as\s*\(\s*format!",
    r"sqlx::query_scalar\s*\(\s*format!",
    r"sqlx::raw_sql",
    r"QueryBuilder",
]


def scan_file(path: Path) -> list[tuple[int, str, str]]:
    """Возвращает список (строка_номер, паттерн, строка_кода) для найденных нарушений."""
    findings = []
    try:
        content = path.read_text(encoding="utf-8", errors="replace")
    except Exception:
        return findings

    lines = content.split("\n")
    for lineno, line in enumerate(lines, start=1):
        # Пропускаем строки с явным исключением.
        if "sql-gate-ok:" in line:
            continue

        for pattern in FORBIDDEN:
            if re.search(pattern, line):
                findings.append((lineno, pattern, line.strip()))

    return findings


def main():
    # Если передан путь — сканируем его, иначе сканируем src/ по умолчанию.
    if len(sys.argv) > 1:
        target = Path(sys.argv[1])
        if target.is_file():
            # Скан单一单个文件.
            findings = scan_file(target)
            for lineno, pattern, line in findings:
                print(f"✗ {target}:{lineno}", file=sys.stderr)
                print(f"  паттерн: {pattern}", file=sys.stderr)
                print(f"  строка: {line}", file=sys.stderr)
            sys.exit(1 if findings else 0)
        elif target.is_dir():
            src_dir = target
        else:
            print(f"✗ Путь не найден: {target}", file=sys.stderr)
            sys.exit(1)
    else:
        src_dir = Path(__file__).parent.parent / "src"
        if not src_dir.is_dir():
            print(f"✗ Каталог src/ не найден: {src_dir}", file=sys.stderr)
            sys.exit(1)

    all_findings = []
    for rs_file in src_dir.rglob("*.rs"):
        findings = scan_file(rs_file)
        for lineno, pattern, line in findings:
            rel_path = rs_file.relative_to(src_dir.parent)
            all_findings.append((rel_path, lineno, pattern, line))

    if not all_findings:
        print("✓ SQL-гейт: конкатенация SQL не найдена.")
        sys.exit(0)

    # Вывод нарушений.
    print("✗ SQL-гейт: найдена конкатенация SQL (запрещено):", file=sys.stderr)
    print("", file=sys.stderr)
    for rel_path, lineno, pattern, line in all_findings:
        print(f"  {rel_path}:{lineno}", file=sys.stderr)
        print(f"    паттерн: {pattern}", file=sys.stderr)
        print(f"    строка: {line}", file=sys.stderr)
        print("", file=sys.stderr)

    print(
        "Если это осознанное исключение, добавьте комментарий `sql-gate-ok: <причина>` "
        "в ту же строку.",
        file=sys.stderr,
    )
    sys.exit(1)


if __name__ == "__main__":
    main()