# Инструкция: вход в Планир через российский VPS (обход блокировки хостера)

Статус: **runbook**, проверено частично (см. «Проверка»). Актуально на 19.12.2026.

## Зачем

Хост `prod-host` живёт на IP `203.0.113.124` (Минск, example-host). Из российских сетей
TCP до этого IP на 443/80 **не открывается** (таймаут), поэтому и сайт
`https://planir.example.com`, и Mini App недоступны из РФ, хотя
приложение и сам сервер исправны (мир видит `200`, `healthz=200`).

Схема обхода — российский VPS как TLS-фронт, дальше через Tailscale-туннель к
`prod-host`:

```
Telegram / браузер (РФ)
        │  HTTPS 443 (валидный сертификат)
        ▼
[ RU VPS: Caddy ]  planir.<ваш-домен>
        │  127.0.0.1:18080 (SSH-туннель через Tailscale)
        ▼
[ prod-host: planner-app ] 127.0.0.1:8080  (podman, BIND_ADDR=0.0.0.0:8080 внутри)
```

Telegram вызывает webhook по новому адресу; `MINI_APP_URL` и `WEBHOOK_PUBLIC_URL`
перевешиваются на новый домен. Старый домен на `prod-host` можно оставить как есть.

Что понадобится:
- российский VPS (1 vCPU / 1 ГБ RAM достаточно) с публичным IPv4;
- **домен или поддомен** (например `planir.example.ru`) — Telegram WebView не
  принимает самоподписанные сертификаты, а Let's Encrypt на голый IP обычные
  сертификаты не выдаёт; A-запись домена → IP VPS;
- аккаунт Tailscale (та же tailnet, где `prod-host` = `192.0.2.10`).

---

## Шаг 1. Российский VPS: базовая подготовка

```bash
# Ubuntu 24.04
sudo apt update && sudo apt install -y caddy autossh openssh-client
# Если пакета tailscale нет в репозитории:
#   curl -fsSL https://tailscale.com/install.sh | sh
```

- В панели провайдера/фаерволе открыть входящие **80/tcp** и **443/tcp**
  (и 41641/udp для Tailscale, если не получается NAT traversal).
- DNS: `planir.<domain>  A  <IP VPS>` (AAAA не создавать, у `prod-host` IPv6 нет).
  Проверка: `dig +short planir.<domain>` → IP VPS.

### 1.1. Tailscale на VPS

В админке Tailscale создать auth-key (Settings → Keys → Generate auth key) и:

```bash
sudo tailscale up --auth-key=<TS_AUTHKEY> --hostname=planir-ru-vps
tailscale status | grep -i prod-host        # должен быть 192.0.2.10
```

### 1.2. SSH-ключ для туннеля

```bash
sudo useradd -m -s /usr/bin/bash planner 2>/dev/null || true
sudo -u planner ssh-keygen -t ed25519 -N "" -f /home/planner/.ssh/id_ed25519
sudo cat /home/planner/.ssh/id_ed25519.pub
```

Публичный ключ добавить на `prod-host` в `~/.ssh/authorized_keys` пользователя
`junai` (с ноутбука/через tailnet доступ):

```bash
ssh prod-host 'cat >> ~/.ssh/authorized_keys' <<'KEY'
ssh-ed25519 AAAA... planner@planir-ru-vps
KEY
```

⚠️ `prod-host` достижим только через Tailscale (`192.0.2.10`), т.к. его публичный IP
из РФ недоступен. Убедитесь, что Tailscale на VPS в статусе `active`.

Проверка с VPS (под пользователем `planner`):

```bash
sudo -u planner ssh -i /home/planner/.ssh/id_ed25519 -o StrictHostKeyChecking=accept-new \
  dev@192.0.2.10 'hostname; podman exec planner-app /app/server --version'
# → prod-host-... / plannir 0.6.0
```

### 1.3. Постоянный SSH-туннель (systemd)

`sudo tee /etc/systemd/system/planner-tunnel.service`:

```ini
[Unit]
Description=SSH tunnel RU-VPS → prod-host planner-app 8080
After=network-online.target tailscaled.service
Wants=network-online.target
Requires=tailscaled.service

[Service]
User=planner
ExecStart=/usr/bin/autossh -M 0 -N -T \
  -o "ServerAliveInterval=15" -o "ServerAliveCountMax=3" \
  -o "ExitOnForwardFailure=yes" -o "StrictHostKeyChecking=accept-new" \
  -i /home/planner/.ssh/id_ed25519 \
  -L 127.0.0.1:18080:127.0.0.1:8080 dev@192.0.2.10
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now planner-tunnel
systemctl is-active planner-tunnel              # active
curl -sS http://127.0.0.1:18080/healthz         # {"status":"ok"}
```

(Без `autossh` можно обычный `ssh` — `Restart=always` в systemd сам поднимет.)

### 1.4. Caddy на VPS

`/etc/caddy/Caddyfile`:

```caddyfile
planir.<domain> {
    encode zstd gzip

    # Трафик идёт: клиент → Caddy → SSH-туннель → planner-app.
    # Caddy сам проставляет X-Forwarded-For: <реальный IP клиента>; приложение
    # доверяет этому заголовку, т.к. видит соединение с podman-шлюза (172.28.0.0/16
    # входит в TRUSTED_PROXY_CIDRS) — rate-limit и логи считают по IP клиента.
    reverse_proxy 127.0.0.1:18080
}
```

```bash
sudo systemctl reload caddy
curl -sS -I https://planir.<domain>/healthz   # HTTPS 200, сертификат Let's Encrypt
```

> Если провайдер блокирует 80 (ACME HTTP-01), переключить Caddy на DNS-01
> (нужен API-токен DNS-провайдера) или использовать уже существующий сертификат.

---

## Шаг 2. `prod-host`: переключить адреса

На `prod-host` в `~/planner-deploy/planner.env`:

```bash
cd ~/planner-deploy
cp planner.env planner.env.bak-ru-ingress
sed -i 's#^MINI_APP_URL=.*#MINI_APP_URL=https://planir.<domain>#' planner.env
sed -i 's#^WEBHOOK_PUBLIC_URL=.*#WEBHOOK_PUBLIC_URL=https://planir.<domain>#' planner.env
chmod 600 planner.env
systemctl --user restart planner-app planner-jobs
```

Проверка:

```bash
systemctl --user is-active planner-app planner-jobs         # active active
journalctl --user -u planner-app --since "2 min ago" | grep -E "webhook настроен|HTTP-сервис"
```

При старте приложение само вызывает `setWebhook` на новом хосте (в логе —
`webhook настроен`, path `/webhook/<WEBHOOK_PATH_TOKEN>`). Проверить через Telegram:

```bash
# на prod-host, токен берётся из planner.env, в вывод не печатать
python3 - <<'PY'
import re, urllib.request, json, os
env = open(os.path.expanduser("~/planner-deploy/planner.env")).read()
tok = re.search(r"^TELEGRAM_BOT_TOKEN=(.+)$", env, re.M).group(1).strip().strip('"')
d = json.loads(urllib.request.urlopen(f"https://api.telegram.org/bot{tok}/getWebhookInfo").read())
print({k: d["result"].get(k) for k in ("url", "pending_update_count", "last_error_message")})
PY
# ожидаем url = https://planir.<domain>/webhook/...
```

---

## Шаг 3. Проверка из РФ

1. С телефона в российской сети (без VPN) открыть `https://planir.<domain>` —
   должен открыться Mini App.
2. В Telegram нажать кнопку Mini App у бота — откроется тот же адрес
   (`MINI_APP_URL`), бот продолжит отвечать (webhook на новом домене).
3. `curl -sS https://planir.<domain>/healthz` с любого РФ-хоста → `{"status":"ok"}`.

---

## Откат (если что-то не так)

На `prod-host`:

```bash
cd ~/planner-deploy
cp planner.env.bak-ru-ingress planner.env
systemctl --user restart planner-app planner-jobs
```

Вебхук вернётся на старый домен автоматически при старте. На VPS можно погасить
`planner-tunnel` и Caddy-сайт; старый домен `203.0.113.80...` продолжает
работать для всех, кому он доступен.

---

## Подводные камни

- **Нужен домен.** На голый IP нормальный сертификат не получить; Mini App в
  Telegram не откроется с ошибкой сертификата.
- **Не открывайте 8080 на VPS наружу** — туннель слушает только `127.0.0.1:18080`.
- **Не кладите токены в Git**; `planner.env` — `600`.
- **Один VPS на всех.** 1 vCPU/1 ГБ достаточно для старта (трафик — JSON API и
  статика 3–4 файлов); при росте добавить второй VPS и DNS-балансировку.
- **Tailscale как транспорт** — если Key Expires у ключа узла, VPS отвалится от
  tailnet; в админке отключить expiry у auth-key (`Reusable`, `Ephemeral` не нужен).
- **`TRUSTED_PROXY_CIDRS`** менять не нужно: приложение видит соединение от
  podman-шлюза (172.28.0.0/16), а реальный IP клиента читает из крайнего правого
  `X-Forwarded-For`, который ставит Caddy на VPS.
- **Порядок** при отладке: проверить `curl 127.0.0.1:18080/healthz` на VPS (туннель
  жив) → потом `https://planir.<domain>/healthz` (Caddy+TLS) → потом Telegram.
