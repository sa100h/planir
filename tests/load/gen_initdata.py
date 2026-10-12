#!/usr/bin/env python3
"""Генератор фикстур `initData` для нагрузочных испытаний (P8-T3).

Подпись — официальная схема Telegram Mini Apps (та же, что проверяет
`src/auth/initdata.rs`):

    secret_key = HMAC_SHA256(key="WebAppData", data=bot_token)
    hash       = HMAC_SHA256(key=secret_key, data=data_check_string)

где `data_check_string` — пары `key=value` (без `hash`), отсортированные по
ключу и соединённые `\\n`. Значения в строке `initData` percent-кодируются.

Пользователи берутся те, кого создаёт `target/release/seed`: `tg_user_id`
от `-1` до `-N` (по умолчанию N = 20). Токен бота здесь — **фикстура
локального стенда**, не боевой секрет; он же передаётся серверу в
`TELEGRAM_BOT_TOKEN`.

Пример: `python3 tests/load/gen_initdata.py --users 20 --out /tmp/load-initdata.json`
"""

from __future__ import annotations

import argparse
import hashlib
import hmac
import json
import time
from urllib.parse import quote

FIXTURE_TOKEN = "123456:TEST-FIXTURE-TOKEN"


def sign(fields: dict[str, str], bot_token: str) -> str:
    """Вернуть hex-подпись для набора полей (без `hash`)."""
    check_string = "\n".join(f"{key}={value}" for key, value in sorted(fields.items()))
    secret = hmac.new(b"WebAppData", bot_token.encode(), hashlib.sha256).digest()
    return hmac.new(secret, check_string.encode(), hashlib.sha256).hexdigest()


def init_data(user_id: int, bot_token: str, auth_date: int) -> str:
    """Собрать подписанный `initData` для пользователя `user_id`."""
    user = {
        "id": user_id,
        "first_name": "Нагрузка",
        "username": f"load{abs(user_id)}",
        "language_code": "ru",
    }
    fields = {
        "auth_date": str(auth_date),
        "query_id": f"AAF{abs(user_id):06d}",
        "user": json.dumps(user, ensure_ascii=False, separators=(",", ":")),
    }
    fields["hash"] = sign(fields, bot_token)
    return "&".join(f"{key}={quote(value, safe='')}" for key, value in fields.items())


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--users", type=int, default=20, help="сколько сидированных пользователей")
    parser.add_argument("--token", default=FIXTURE_TOKEN, help="токен бота стенда (фикстура)")
    parser.add_argument("--out", default="/tmp/load-initdata.json", help="куда писать фикстуры")
    args = parser.parse_args()

    auth_date = int(time.time())
    entries = [
        {"tg_user_id": -user_id, "init_data": init_data(-user_id, args.token, auth_date)}
        for user_id in range(1, args.users + 1)
    ]
    payload = {"auth_date": auth_date, "users": entries}
    with open(args.out, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, ensure_ascii=False, indent=2)

    print(f"фикстуры: {len(entries)} пользователей (tg_user_id -1..-{args.users}) → {args.out}")
    print(f"auth_date={auth_date}, длина первого initData={len(entries[0]['init_data'])} символов")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
