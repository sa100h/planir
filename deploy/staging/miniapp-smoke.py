#!/usr/bin/env python3
"""Smoke-проверка Mini App «Планир» против стенда.

Карта 0.4.0-10. Не требует зависимостей вне Python stdlib.

Смотрит: `/` (200, html, CSP, нет no-store, нет редиректа), каждый ассет из
`--dist` (200, разумный Content-Type, нет no-store), `/healthz` (200, JSON
`"status":"ok"`). Рендерит таблицу и честный exit code.

Использование:
  python3 deploy/staging/miniapp-smoke.py --base https://localhost:8443 \
      [--dist web/dist] [--timeout 10] [--json]
"""
import argparse
import json
import sys
import urllib.error
import urllib.request
from pathlib import Path

JS_EXT = {".js", ".mjs"}
CSS_EXT = {".css"}
DOC_EXT = {".html"}


def fetch(base, path, timeout):
    url = base.rstrip("/") + "/" + path.lstrip("/")
    req = urllib.request.Request(url, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            body = resp.read()
            return {
                "url": url,
                "status": resp.status,
                "content_type": resp.headers.get("Content-Type", ""),
                "cache_control": resp.headers.get("Cache-Control", ""),
                "csp": resp.headers.get("Content-Security-Policy", ""),
                "location": resp.headers.get("Location", ""),
                "body": body,
            }
    except urllib.error.HTTPError as exc:
        return {
            "url": url,
            "status": exc.code,
            "content_type": exc.headers.get("Content-Type", "") if exc.headers else "",
            "cache_control": exc.headers.get("Cache-Control", "") if exc.headers else "",
            "csp": exc.headers.get("Content-Security-Policy", "") if exc.headers else "",
            "location": exc.headers.get("Location", "") if exc.headers else "",
            "body": b"",
        }
    except urllib.error.URLError as exc:
        return {
            "url": url,
            "status": 0,
            "content_type": "",
            "cache_control": "",
            "csp": "",
            "location": "",
            "body": b"",
            "error": str(exc),
        }


def normalize_dist(dist_dir):
    dist = Path(dist_dir)
    if not dist.is_dir():
        raise SystemExit(f"error: dist directory not found: {dist_dir}")
    files = []
    for p in sorted(dist.rglob("*")):
        if p.is_file() and p.name != "index.html":
            files.append(p.relative_to(dist).as_posix())
    files.sort(key=lambda f: (f != "index.html", f))
    if "index.html" in {p.name for p in dist.iterdir()}:
        files.insert(0, "index.html")
    return files


def check_static(base, dist, timeout):
    checks = []
    # Expectation 1: GET / — 200, html, CSP, no no-store, no redirect
    root = fetch(base, "/", timeout)
    checks.append(("GET /", root))
    # Expectation 2: GET each asset — 200, sane content type, no no-store
    for rel in dist:
        if rel == "index.html":
            continue
        checks.append((f"GET /{rel}", fetch(base, rel, timeout)))
    # Expectation 3: GET /healthz — 200, JSON with status ok
    checks.append(("GET /healthz", fetch(base, "/healthz", timeout)))
    return checks


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base", required=True, help="base URL of the stand (e.g. http://127.0.0.1:8080)")
    ap.add_argument("--dist", default="web/dist", help="path to built web/dist (default: web/dist)")
    ap.add_argument("--timeout", type=float, default=10.0, help="HTTP timeout per request, seconds")
    ap.add_argument("--json", action="store_true", help="print machine-readable JSON instead of the table")
    ap.add_argument("--allow-https-self-signed", action="store_true",
                    help="accept a self-signed certificate (dev stand only)")
    args = ap.parse_args()

    if args.allow_https_self_signed:
        import ssl
        ctx = ssl.create_default_context()
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
        urllib.request.install_opener(urllib.request.build_opener(urllib.request.HTTPSHandler(context=ctx)))

    dist = normalize_dist(args.dist)
    checks = check_static(args.base, dist, args.timeout)

    results = []
    all_ok = True

    def make_result(label, resp, problems, kind="static"):
        ok = not problems
        return {"check": label, "ok": ok, "status": resp["status"],
                "content_type": resp["content_type"].split(";")[0].strip().lower(),
                "cache_control": resp["cache_control"],
                "csp_present": bool(resp["csp"]),
                "problems": problems,
                "kind": kind}

    for label, resp in checks:
        path = label.split("GET ", 1)[1]
        problems = []
        status = resp["status"]
        if status != 200:
            problems.append(f"status {status}")
        if resp["location"]:
            problems.append(f"redirect -> {resp['location']}")
        ct = resp["content_type"].split(";")[0].strip().lower()
        cc = resp["cache_control"].lower()

        if path == "/":
            if "html" not in ct:
                problems.append(f"Content-Type {ct!r} != text/html")
            if not resp["csp"]:
                problems.append("CSP header missing (должен задаваться площадкой/кодом)")
            if "no-store" in cc:
                problems.append(f"Cache-Control contains no-store: {cc!r}")
        elif path == "/healthz":
            if ct and "json" not in ct and "text/" not in ct:
                problems.append(f"Content-Type {ct!r} не JSON")
            try:
                body = json.loads(resp["body"])
                if body.get("status") != "ok":
                    problems.append(f"healthz status={body.get('status')!r}")
            except Exception as exc:
                problems.append(f"healthz body не JSON: {exc}")
        else:
            # static asset
            suffix = Path(path).suffix.lower()
            if suffix in JS_EXT and ct != "text/javascript":
                problems.append(f"Content-Type {ct!r} != text/javascript")
            if suffix in CSS_EXT and not ct.startswith("text/css"):
                problems.append(f"Content-Type {ct!r} != text/css")
            if suffix in DOC_EXT and "html" not in ct:
                problems.append(f"Content-Type {ct!r} != text/html")
            if "no-store" in cc:
                problems.append(f"Cache-Control contains no-store: {cc!r}")

        r = make_result(label, resp, problems)
        results.append(r)
        all_ok = all_ok and r["ok"]

    # Report
    print("── MINI APP SMOKE ──────────────────────────────────────────")
    print(f"  base:  {args.base}")
    print(f"  dist:  {args.dist}")
    if args.json:
        print(json.dumps({"base": args.base, "dist": args.dist, "ok": all_ok, "results": results}, indent=2))
    else:
        for r in results:
            verdict = "PASS" if r["ok"] else "FAIL"
            print(f"  [{verdict}] {r['check']}")
            print(f"          status={r['status']}  type={r['content_type'] or '-'}  csp={'y' if r['csp_present'] else 'n'}")
            if r["problems"]:
                for p in r["problems"]:
                    print(f"          ✗ {p}")
        print("─────────────────────────────────────────────────────────────")
        print(f"  OVERALL: {'PASS' if all_ok else 'FAIL'}  ({sum(1 for r in results if r['ok'])}/{len(results)})")

    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
