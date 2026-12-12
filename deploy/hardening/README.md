# Host hardening (0.4.0-3)

Слой ужесточения прод-хоста «Планир». Всё, что нужно для снятия:

- `nftables.conf` — default-drop входящий трафик, 22/80/443 + tailnet, цепочка `planner_net`;
- `apply.sh` — идемпотентное применение (бэкап + --dry-run);
- `planner-hardening.conf` — systemd drop-in для `planner-app` / `planner-jobs`;
- `README.md` — порядок, откат, проверка (этот файл).

Затронуто только то, что не конфликтует с `deploy/firewall.sh` (P8-T2):
там своя таблица `inet planner`, здесь — `inet planner_host`.

## Порядок применения

1. Сначала синтаксис и dry-run:

   ```bash
   bash -n deploy/hardening/apply.sh
   shellcheck deploy/hardening/apply.sh   # если shellcheck в образе
   sudo deploy/hardening/apply.sh --dry-run
   ```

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

4. Проверка:

   ```bash
   sudo nft list ruleset          # и tcp/udp фильтры
   ss -tulpn                      # 22/80/443 + app на 8080 (loopback)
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
- `ProtectSystem=strict` запрещает запись в `/etc`, `/usr`, `/boot`, а
  `ProtectHome=read-only` — к `/home`. Рабочий каталог сервиса и конфиг должны
  лежать в `/var/lib` или вне этих путей.
