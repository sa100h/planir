# Host hardening (0.4.0-3)

Слой ужесточения прод-хоста «Планир». Всё, что нужно для снятия:

- `nftables.conf` — default-drop входящий трафик, 22/443 + tailnet, цепочка `planner_net`;
- `apply.sh` — идемпотентное применение (бэкап + --dry-run);
- `planner-hardening.conf` — systemd drop-in для `planner-app` / `planner-jobs`;
- `README.md` — порядок, откат, проверка (этот файл).

## Взаимодействие с deploy/firewall.sh (P8-T2)

`deploy/firewall.sh` ставит правила в таблицу `inet planner` (app: вход из
Telegram на 8080, egress-lockdown). Здесь — отдельная таблица `inet planner_host`.
Обе таблицы присутствуют на хосте; поведение:

| Область | `inet planner` (firewall.sh) | `inet planner_host` (этот слой) | Применяется |
|---|---|---|---|
| input, порт 8080 (app) | filter/0, accept только Telegram | input priority 1 (после filter), policy drop | telegram-accept из firewall.sh срабатывает **первым** — SYN к app не дропается. Telegram-подсети иначе уходят в наш drop. |
| input, другие порты | filter/0, policy accept (не мешает) | input priority 1, policy drop, только 22/443 + tailscale0 | закрыта политика мимо firewall.sh — то и делает этот слой. |
| output | filter/0, policy accept + drop egress по deny-CIDR (+ counter) | **output-цепочки нет** | egress-lockdown полностью остаётся за firewall.sh. Уборка выхода здесь исключена намеренно. |
| forward | filter/0, policy drop (по умолчанию firewall.sh не пишет — пишет только input/output) | filter/0, policy drop + Jump в `planner_net` | forward не тронут firewall.sh — только наш. |
| planner-net (контейнеры) | — (не трогает) | `planner_net`: established + контейнеры↔внешние/хост | здесь. |

Нюанс priority: `filter` (0) вызывается раньше 1 — поэтому telegram-accept
firewall.sh срабатывает первым независимо от порядка создания таблиц.

**Риск 8080:** этот слой открывает 8080 ЯВНО (policy drop этого слоя иначе
уничтожил бы SYN, который firewall.sh уже принял — accept цепочки одного хука
не прекращает обход последующих). Всё узко: если `deploy/firewall.sh` НЕ
применён (нет таблицы `inet planner`), этот слой открывает 8080 от всех —
МНОГО БОЛЬШЕ, чем политика firewall.sh. `firewall.sh` обязателен; без него
`inet planner_host` обеспечивает только SSH/443/loopback/tailnet/8080 —
не egress-локдаун и не запрет non-Telegram 8080.

## Порядок применения

1. Сначала синтаксис и dry-run:

   ```bash
   bash -n deploy/hardening/apply.sh
   shellcheck deploy/hardening/apply.sh   # если shellcheck в образе
   sudo deploy/hardening/apply.sh --dry-run
   ```

   **Dry-run без sudo работает, но не проверяет синтаксис:** `nft --check`
   требует CAP_NET_ADMIN — без root dry-run печатает «без CAP_NET_ADMIN синтаксис
   не проверяется» и exit 0. С sudo dry-run печатает «→ синтаксис: OK»
   (реальная проверка) или честную ошибку. Шаги не применяют правила и не делают
   бэкап.

2. Бэкап + применение nftables:

   ```bash
   sudo deploy/hardening/apply.sh
   # бэкап: /var/backups/nftables/ruleset.<timestamp>.nft
   sudo nft list table inet planner_host
   ```

3. Drop-in systemd для app и jobs (в проде root):

   ```bash
   install -m 644 deploy/hardening/planner-hardening.conf \
     /etc/systemd/system/planner-app.service.d/hardening.conf
   install -m 644 deploy/hardening/planner-hardening.conf \
     /etc/systemd/system/planner-jobs.service.d/hardening.conf
   systemctl daemon-reload
   systemd-analyze verify planner-app.service planner-jobs.service
   systemctl restart planner-app planner-jobs
   ```

   Base-юниты не в репозитории (docs/ops/deploy.md) — после restart на хосте
   обязательно перепроверить:
   - **ProtectSystem=full** → read-only только /usr и /boot (semantic systemd.exec(5);
     /etc, /var/lib и остальное — доступны для записи; точное подмножество — в
     systemd.exec(5)). Podman storage (/var/lib/containers, rootful;
     ~/.local/share/containers rootless) и рабочий каталог сервиса — вне этих путей,
     остаются доступными для записи. При `ProtectSystem=strict` /var/lib был бы
     read-only — именно поэтому выбран full, а не strict (см. блокер 1 ревью t_b29e7fad).
   - **RestrictAddressFamilies** включает AF_NETLINK — без него netavark
     (сетевой бэкенд podman) не поднимает bridge/veth.
   - **SystemCallFilter=@system-service** — дефолтный набор вызовов сервиса.
     Если сервису нужен лишний вызов, добавить в основной юнит / drop-in
     `SystemCallFilter=` (без `!`) — verify синтаксис не ловит.

4. Проверка:

   ```bash
   sudo nft list ruleset          # и tcp/udp фильтры
   ss -tulpn                      # 22/443 + app на 8080 (loopback)
   systemctl status planner-app planner-jobs
   journalctl -u planner-app -n 50
   ```

## Откат

- nftables: `sudo nft delete table inet planner_host`
  (бэкап в `/var/backups/nftables/ruleset.<timestamp>.nft` — восстановить: `sudo nft -f <бэкап>`).
- systemd drop-in: удалить файл `/etc/systemd/system/<unit>.service.d/hardening.conf`, затем
  `systemctl daemon-reload` и `systemctl restart <unit>`.

## Что НЕ делается этим слоем

- per-service egress для app (Telegram-подсети, отказные egress-CIDR) — там
  `deploy/firewall.sh` (P8-T2), таблица `inet planner`.
- Собственный seccomp-профиль контейнера — P8-T2, §1 (нет полного набора
  вызовов). Здесь drop-in для systemd-юнитов, который отдельно от
  контейнерной seccomp-политики.
- Изменение version/тегов/CI — не в scope 0.4.0-3.

## Известные ограничения / ручная проверка

- Имя tailnet-интерфейса (`tailscale0`) зашито в конфиг — при другом
  имени поменять `iifname` в `nftables.conf` и применить заново.
- Подсеть `planner-net` (`172.28.0.0/16`) фиксирована; при смене подсети в
  compose — менять и здесь.
- `ProtectSystem=full` запрещает запись в `/usr` и `/boot` (см. systemd.exec(5);
  /etc и /var/lib доступны для записи); `ProtectHome=read-only` — к `/home`.
  Podman storage и рабочий каталог сервиса должны лежать вне /usr и /boot;
  verify синтаксис гарантирует синтаксис, НЕ runtime-семантику песочницы.
