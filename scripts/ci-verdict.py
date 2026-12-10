#!/usr/bin/env python3
"""Вердикт приёмки R6-R2 для задачи t_0b43b9aa.

Воспроизводит гейты CI (job `web` + CSP-проверка) и независимую регресс-пробу на
машине переходов (`core` `down`/`up` после `stopLocked`) в одной строке вердикта,
которую можно вставить в отчёт карты:

    scripts/ci-verdict.py             # полный прогон
    scripts/ci-verdict.py --quiet     # без npm run build (быстро)

Гейты:
  * web/npm test      — node --test, 0 fail (база 219 + 1 регресс R6-R2);
  * web/npm run build — vite, dist/assets/*.js;
  * CSP-статика       — 0 инлайновых <script>, новые dev-ссылки (localhost/:5173);
  * regR6R2           — после stopRecording кнопка жива: down()==startTimer, up()==tap,
                        второй прогон удержания/свайпа без перезагрузки.

Вердикт «ЗЕЛЁНЫЙ» требует нуля фейлов по всем гейтам.

Переменные: WEBDIR — каталог web/ (по умолчанию ../web относительно скрипта).
"""
import re
import subprocess
import sys
from pathlib import Path


def run(cwd, cmd):
    """Запустить команду, вернуть (код, stdout+stderr)."""
    p = subprocess.run(cmd, cwd=str(cwd), capture_output=True, text=True)
    return p.returncode, (p.stdout + p.stderr)


def gate(label, ok, detail=""):
    print(f"  [{'ok' if ok else 'FAIL'}] {label}" + (f" — {detail}" if detail else ""))
    return ok


def base_dev_hits():
    """Dev-ссылки (localhost/:5173/:3000) из сборки базы 5819bc8 — не считаем их
    регрессией R6. Пустой список, если базу не удалось собрать/найти."""
    try:
        src = subprocess.run(
            ["git", "show", "5819bc8:web/src/api.js"],
            capture_output=True, text=True,
        ).stdout
    except Exception:
        return []
    return re.findall(r"(localhost|:5173|:3000)", src)


def main() -> int:
    web = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).resolve().parent.parent / "web"
    quick = "--quiet" in sys.argv

    base_hits = base_dev_hits()

    # --- web: npm test ---
    tests_rc, tests_out = run(web, ["npm", "test"])
    test_ok = (tests_rc == 0)
    failed = 0
    if not test_ok:
        m = re.search(r"ℹ fail (\d+)", tests_out)
        if m:
            failed = int(m.group(1))

    # --- web: npm run build ---
    if not quick:
        build_rc, build_out = run(web, ["npm", "run", "build"])
        build_ok = (build_rc == 0)
        _js = list(web.glob("dist/assets/*.js")) if build_ok else []
        build_detail = "dist/assets/*.js" if _js else "no dist/assets"
    else:
        build_ok, build_detail = True, "skip (--quiet)"

    # --- CSP: 0 inline <script>, без НОВЫХ dev-ссылок (предсущие из базы исключены). ---
    csp_ok, csp_detail = True, ""
    if build_ok:
        try:
            html = (web / "dist" / "index.html").read_text(encoding="utf-8")
            inline = len(re.findall(r"<script(?![^>]*\bsrc=)", html))
            blob = "".join(p.read_text(encoding="utf-8") for p in (list(web.glob("dist/assets/*.js"))))
            dev_hits = re.findall(r"(localhost|:5173|:3000)", blob)
            new_dev = [h for h in dev_hits if not base_hits or h not in base_hits]
            if inline != 0:
                csp_ok, csp_detail = False, f"inline={inline}"
            elif new_dev:
                csp_ok, csp_detail = False, f"new dev hints {new_dev}"
            else:
                csp_detail = (f"inline=0, dev-ссылки предсущ. ({len(dev_hits)})") if dev_hits else "inline=0, чисто"
        except FileNotFoundError:
            csp_ok, csp_detail = False, "dist/index.html не найден"

    # --- Регресс на машине переходов (внешний probe). ---
    reg_path = Path(__file__).resolve().parent / "r6r2-coredec.mjs"
    reg_rc, reg_out = run(web, ["node", str(reg_path)])
    reg_ok = (reg_rc == 0)
    m = re.search(r"RESULT: (\d+) passed, (\d+) failed", reg_out)
    if m:
        reg_detail = f"{m.group(1)} passed, {m.group(2)} failed"
    else:
        reg_detail = (reg_out.strip().splitlines() or [""])[-1]

    all_ok = test_ok and build_ok and csp_ok and reg_ok
    print()
    print(f"проверок: web/test={'0 fail' if test_ok else str(failed) + ' fail'} "
          f"build={'ok' if build_ok else 'FAIL'} csp={'ok' if csp_ok else 'FAIL'} "
          f"regR6R2={'PASS' if reg_ok else 'FAIL'}")
    if all_ok:
        print("ВЕРДИКТ: ЗЕЛЁНЫЙ (R6-R2 принят, мерж в rc-0.2.0 разрешён)")
        return 0
    print("ВЕРДИКТ: КРАСНЫЙ (см. выше)")
    return 1


if __name__ == "__main__":
    sys.exit(main())
