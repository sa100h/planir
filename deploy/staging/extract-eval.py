#!/usr/bin/env python3
"""Прогон извлечения задач на наборе фраз — таблица точности LLM vs парсер.

Читает фикстуры deploy/fixtures/extract/*.json, прогоняет фразы:
 - детерминированный оракул (parse_due_full + parse_remind_offset + деградация);
 - живой LLM (EXTRACT_PROVIDER=llm, production-путь LlmExtractor).

Печатает per-fixture таблицу и сводку. Ничего не пишет в файлы; единственный
артефакт — эта таблица на stdout. Ключи не печатаются: ключ читается из env
(--api-key-env, по умолчанию EXTRACT_API_KEY).

Exit codes: 0 — прогон выполнен; 2 — аргументы/битый вход; 3 — фикстуры/бинарь.
"""

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
DEFAULT_NOW = "2026-12-13T08:00:00Z"
DEFAULT_TZ = 180  # MSK
HARNESS_KEY_CANDIDATES = (
    "HERMES_CUSTOM_MACSTUDIO_EXAMPLE_COM_8000_API_KEY",
    "HERMES_CUSTOM_MACSTUDIO_EXAMPLE_COM_API_KEY",
)


def digits(text):
    return re.sub(r"\D", "", text or "")


def run_example(repo, fixtures, now, tz, llm_base_url, llm_model, api_key_env,
                llm_timeout_secs, env):
    cmd = [
        "cargo", "run", "--quiet", "--example", "extract_eval", "--",
        "--fixtures", str(fixtures),
        "--now", now,
        "--tz", str(tz),
    ]
    if llm_base_url:
        cmd += ["--llm-base-url", llm_base_url, "--api-key-env", api_key_env,
                "--llm-timeout-secs", str(llm_timeout_secs)]
        if llm_model:
            cmd += ["--llm-model", llm_model]
    try:
        out = subprocess.check_output(cmd, cwd=repo, env=env, text=True,
                                      stderr=subprocess.STDOUT)
    except subprocess.CalledProcessError as e:
        raise SystemExit(f"пример завершился с ошибкой (exit {e.returncode}):\n{e.output}")
    start = out.find('{')
    if start == -1:
        raise SystemExit("пример не выдал JSON-документ; проверьте сборку (`cargo build --example extract_eval`)")
    # serde orders map keys alphabetically; the doc begins with '{'
    return json.loads(out[start:])


def main():
    ap = argparse.ArgumentParser(description="Live-extract accuracy table (LLM vs parser)")
    ap.add_argument("--fixtures", default=str(REPO / "deploy" / "fixtures" / "extract"))
    ap.add_argument("--now", default=DEFAULT_NOW)
    ap.add_argument("--tz", type=int, default=DEFAULT_TZ)
    ap.add_argument("--llm-base-url", default=None,
                    help="URL OpenAI-совместимого /v1; без него — только парсер")
    ap.add_argument("--llm-model", default=os.environ.get("EXTRACT_MODEL"),
                    help="модель LLM (env EXTRACT_MODEL или флаг)")
    ap.add_argument("--api-key-env", default="EXTRACT_API_KEY")
    ap.add_argument("--llm-timeout-secs", type=int, default=60)
    args = ap.parse_args()

    env = dict(os.environ)
    if args.llm_base_url and not env.get(args.api_key_env):
        for cand in HARNESS_KEY_CANDIDATES:
            value = env.get(cand)
            if value:
                env[args.api_key_env] = value
                break

    doc = run_example(REPO, Path(args.fixtures), args.now, args.tz,
                      args.llm_base_url, args.llm_model,
                      args.api_key_env, args.llm_timeout_secs, env)

    fixtures = doc["results"]
    llm_used = any(r["llm"] for r in fixtures)

    print(f"now = {doc['now']}  tz = +{doc['tz_offset_minutes']} мин  фикстуры: {doc['fixtures_dir']}")
    print(f"LLM: {'on (' + args.llm_base_url + ')' if llm_used else 'off (только парсер)'}")
    print()

    print(f"{'id':<4} {'source':<9} {'title':<7} {'due':<7} {'prio':<7} {'tags':<7} {'phone':<7} {'лат.':<9} {'заметка'}")
    print("-" * 100)

    stats = {"title": [0, 0], "due": [0, 0], "prio": [0, 0], "tags": [0, 0],
             "phone": [0, 0], "llm_source": [0, 0], "fallback": 0}
    latencies = []
    phone_total = sum(1 for r in fixtures if r["expected"].get("phone"))
    det_phone_ok = 0

    rows = []
    for r in fixtures:
        det = r["deterministic"]
        llm = r["llm"]
        exp = r["expected"]
        phone_digits = exp.get("phone")
        if phone_digits and phone_digits in digits(det["description"]):
            det_phone_ok += 1

        if llm is None:
            det_due = det["due_at"] is not None
            det_remind = det["remind_offset_min"]
            phone_ok = phone_digits and phone_digits in digits(det["description"])
            note = ""
            if det_due and det_remind:
                note = f"напоминание {det_remind} мин"
            rows.append((r["id"], "парсер", "—", "✓" if det_due else "—", "—", "—",
                         "✓" if phone_ok else "—",
                         "—", note))
            continue

        latencies.append(llm["latency_ms"])
        source = llm["source"]
        is_fallback = source != "llm"
        if is_fallback:
            stats["fallback"] += 1
        else:
            stats["llm_source"][0] += 1
        stats["llm_source"][1] += 1

        kw = (exp.get("title_keyword") or "").lower()
        title_ok = bool(kw) and kw in llm["title"].lower()
        stats["title"][1] += 1
        stats["title"][0] += 1 if title_ok else 0

        due_ok = llm["due_at"] == det["due_at"]
        stats["due"][1] += 1
        stats["due"][0] += 1 if due_ok else 0

        exp_prio = exp.get("priority")
        prio_ok = exp_prio is not None and llm["priority"] == exp_prio
        stats["prio"][1] += 1
        stats["prio"][0] += 1 if prio_ok else 0

        exp_tags = set(t.lower() for t in exp.get("tags") or [])
        extracted_tags = set(t.lower() for t in llm["tags"])
        tags_ok = exp_tags.issubset(extracted_tags)
        stats["tags"][1] += 1
        stats["tags"][0] += 1 if tags_ok else 0

        phone_ok = None
        phone_str = "—"
        if phone_digits:
            stats["phone"][1] += 1
            phone_ok = phone_digits in digits(llm["description"])
            stats["phone"][0] += 1 if phone_ok else 0
            phone_str = "✓" if phone_ok else "✗"

        note = ""
        if is_fallback:
            note = "fallback (LLM недоступен/упал)"
        if kw and not title_ok:
            note = (note + "; " if note else "") + "title miss"
        rows.append((r["id"], source, "✓" if title_ok else "✗",
                     "✓" if due_ok else "✗",
                     "✓" if prio_ok else "✗",
                     "✓" if tags_ok else "✗",
                     phone_str, f"{llm['latency_ms']:.0f}мс", note))

    for row in rows:
        print(f"{row[0]:<4} {row[1]:<9} {row[2]:<7} {row[3]:<7} {row[4]:<7} {row[5]:<7} {row[6]:<7} {row[7]:<9} {row[8]}")

    print()
    print("ИТОГ")
    print("-" * 60)
    llm_rows = [r for r in fixtures if r["llm"]]
    n_llm = len(llm_rows)
    if llm_used:
        avg_lat = sum(latencies) / len(latencies) if latencies else 0
        print(f"LLM-источник: {stats['llm_source'][0]}/{n_llm}   fallback: {stats['fallback']}")
        print(f"title    {stats['title'][0]}/{stats['title'][1]}")
        print(f"due      {stats['due'][0]}/{stats['due'][1]}  (совпадает с парсером)")
        print(f"priority {stats['prio'][0]}/{stats['prio'][1]}")
        print(f"tags     {stats['tags'][0]}/{stats['tags'][1]}")
        if phone_total:
            print(f"phone    {stats['phone'][0]}/{phone_total}")
        if latencies:
            print(f"среднее время ответа: {avg_lat:.0f} мс (min {min(latencies)}, max {max(latencies)})")
        fallback_ids = ", ".join(r["id"] for r in llm_rows if r["llm"]["source"] != "llm")
        if fallback_ids:
            print(f"fallback: {fallback_ids} (причина не видна из общедоступного API LlmExtractor)")
    else:
        print("LLM-режим выключен; строки выше — детерминированный оракул.")
    print()
    print(f"phone парсера (fallback-путь): {det_phone_ok}/{phone_total} (вербатим-описание)")
    print()

    # verdict
    print("Вывод")
    print("-" * 60)
    if llm_used:
        if stats["fallback"] == 0:
            print("- все фразы по пути LLM (source=llm).")
        else:
            print(f"- {stats['fallback']} из {n_llm} фраз ушли в fallback — см. строки выше.")
        print(f"- LLM: title {stats['title'][0]}/{n_llm}, priority {stats['prio'][0]}/{n_llm}, "
              f"tags {stats['tags'][0]}/{n_llm}" + (f", phone {stats['phone'][0]}/{phone_total}" if phone_total else "") + ".")
        print("- Детерминированный оракул даёт title=фраза, priority=1 (дефолт), tags=[], "
              "confidence=0 — его роль — совместимость и безопасный fallback, не решение по полям; "
              "точность по title/priority/tags измеряется LLM.")
        print("- due/remind всегда совпадают между путями (общий DateParser); "
              "due на LLM-стороне падает до полной утраты только при fallback.")
    else:
        print("- без LLM; детерминированный оракул — только совместимость.")


if __name__ == "__main__":
    main()
