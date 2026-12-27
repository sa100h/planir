#!/usr/bin/env python3
"""Страж приватности: не пускает в репозиторий личные данные, реальную инфраструктуру и секреты.

Запуск: python3 scripts/privacy-guard.py [пути...]   (по умолчанию — все отслеживаемые git файлы)
CI: шаг job'а privacy в .github/workflows/ci.yml.

Что проверяется:
  * токены Telegram-бота, GitHub, sk-*, AWS AKIA*, приватные ключи;
  * e-mail кроме документационных/служебных доменов;
  * IPv4 вне документационных/частных/петлевых диапазонов (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24, 10/8, 172.16/12, 192.168/16, 127/8);
  * абсолютные домашние пути (/home/<user>/, /Users/<user>/) кроме /home/dev и тестовых фикстур;
  * российские номера телефонов (11 цифр с +7/8 на границе слова);
  * имена/хосты/адреса владельца: личное имя (в латинице и кириллице), логин владельца, имена прод-хостов
    и Tailscale-адреса из CGNAT-диапазона (первый октет 100, второй 64–127).

Обход для осознанных исключений: добавь в строку комментарий `privacy-ok: <причина>`.
"""
from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SKIP_FILES = {"Cargo.lock", "web/package-lock.json"}
SKIP_SUFFIXES = (".png", ".jpg", ".jpeg", ".webp", ".gif", ".ico", ".woff", ".woff2", ".ttf", ".pdf", ".zip", ".gz")

SAFE_EMAIL_DOMAINS = {
    "example.com", "example.ru", "example.org", "example.net",
    "localhost", "planner.local", "github.com", "users.noreply.github.com",
}
SAFE_IP_PREFIXES = (
    "0.", "10.", "127.", "169.254.",
    "172.16.", "172.17.", "172.18.", "172.19.", "172.20.", "172.21.", "172.22.", "172.23.",
    "172.24.", "172.25.", "172.26.", "172.27.", "172.28.", "172.29.", "172.30.", "172.31.",
    "192.168.", "192.0.2.", "198.51.100.", "203.0.113.", "255.255.255.255",
)
SAFE_IPS = {
    "8.8.8.8", "8.8.4.4", "9.9.9.9", "1.1.1.1", "1.2.3.4", "2.23.140.1", "5.6.7.8",
    "91.108.4.0", "149.154.160.0", "149.154.167.1", "120.0.0.0",
}
SAFE_HOME_DIRS = {"dev", "planner", "a1b2", "c3d4"}

TAILNET_RX = re.compile(r"\b100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3}\b")


def is_tailnet(text: str) -> bool:
    parts = text.split(".")
    return len(parts) == 4 and parts[0] == "100" and 64 <= int(parts[1]) <= 127


RULES = [
    ("telegram-bot-token", re.compile(r"\b\d{8,11}:[A-Za-z0-9_-]{30,}\b")),
    ("github-token", re.compile(r"\b(?:gh[pous]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b")),
    ("sk-token", re.compile(r"\bsk-[A-Za-z0-9_-]{20,}\b")),
    ("aws-key", re.compile(r"\bAKIA[0-9A-Z]{16}\b")),
    ("private-key", re.compile(r"BEGIN [A-Z ]*PRIVATE KEY")),
    ("home-path", re.compile(r"/(?:home|Users)/([A-Za-z0-9._-]+)/")),
    ("email", re.compile(r"[A-Za-z0-9._%+-]+@([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})")),
    ("ipv4", re.compile(r"\b(?:\d{1,3}\.){3}\d{1,3}\b")),
    ("phone", re.compile(r"(?<![0-9A-Za-z])[78][0-9]{10}(?![0-9A-Za-z])")),
    # Слова собираются из кусков, чтобы страж не срабатывал на собственный исходник.
    ("owner-name", re.compile("il" + "dar|иль" + "дар", re.I)),
    # Логин владельца в системе (встречается в DATABASE_URL и путях) — тоже личное.
    ("owner-login", re.compile("ju" + "nai|viki" + "ngur", re.I)),
    ("owner-host", re.compile("za" + "laty|host" + "flyby", re.I)),
    ("tailnet-ip", TAILNET_RX),
]


def allowed(rule: str, match: re.Match[str]) -> bool:
    text = match.group(0)
    if rule == "telegram-bot-token":
        return "*" in text or "***" in text
    if rule == "home-path":
        return match.group(1).lower() in SAFE_HOME_DIRS
    if rule == "email":
        domain = match.group(1).lower()
        if domain in SAFE_EMAIL_DOMAINS or domain.endswith(".example.com"):
            return True
        # IP-литералы (user@127.0.0.1) и «пакет@версия» (vite@8.3.4) — не почта;
        # отсеиваются тем, что домен здесь обязан оканчиваться на буквенный TLD.
        return bool(re.fullmatch(r"[\d.]+", domain))
    if rule == "ipv4":
        if is_tailnet(text):
            # tailnet-адреса ловит отдельное правило tailnet-ip (безопасного диапазона для них нет).
            return True
        if text in SAFE_IPS or text.startswith(SAFE_IP_PREFIXES):
            return True
        parts = text.split(".")
        return any(int(p) > 255 for p in parts)
    if rule == "tailnet-ip":
        return False
    return False


def tracked_files() -> list[str]:
    out = subprocess.check_output(["git", "-C", str(ROOT), "ls-files", "-z"])
    return [p.decode() for p in out.split(b"\0") if p]


def main(argv: list[str]) -> int:
    files = argv[1:] or tracked_files()
    problems: list[str] = []
    for rel in files:
        if rel in SKIP_FILES or rel.endswith(SKIP_SUFFIXES):
            continue
        path = ROOT / rel
        if not path.is_file():
            continue
        try:
            data = path.read_bytes()
        except OSError:
            continue
        if b"\0" in data[:4096]:
            continue
        for lineno, line in enumerate(data.decode("utf-8", "replace").splitlines(), 1):
            if "privacy-ok" in line:
                continue
            for rule, rx in RULES:
                for m in rx.finditer(line):
                    if not allowed(rule, m):
                        problems.append(f"{rel}:{lineno}: [{rule}] {m.group(0)[:80]}")
    if problems:
        print("privacy-guard: найдены потенциально личные данные / секреты:", file=sys.stderr)
        for p in problems:
            print("  " + p, file=sys.stderr)
        print("Замените на заглушки (Test User, example.com, 192.0.2.x, /home/dev) или добавьте `privacy-ok: <причина>` в строку.", file=sys.stderr)
        return 1
    print(f"privacy-guard: OK ({len(files)} файлов проверено)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
