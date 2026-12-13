# Runbook: инциденты (ТЗ §12.5)

Четыре сценария из ТЗ §12.5. По каждому: признаки, немедленные действия, команды
проверки, откат. Все команды — для этого проекта: compose-файл `deploy/compose.yaml`,
контейнеры стенда `deploy_db_1` / `deploy_whisper_1` (имена по compose-проекту),
скрипт фаервола `deploy/firewall.sh` (nftables, из P8-T2), приёмочное
восстановление — `scripts/restore_drill.sh` (см. раздел «Drill» ниже).

Секреты живут в `.env` (не в репозитории). В логах персональные данные
маскируются (`PII_SALT`): идентификаторы видны как `u_<10 hex>`, а не сырыми
числами.

---

## 1. Утечка токена бота

**Признаки:** токен найден в логе, переписке, пул-реквесте или в бэкапе; либо
всплеск отказов `401` на вебхуке при том, что наш сервис ничего не менял.

**Немедленно:**

1. Отозвать токен у Telegram: `POST https://api.telegram.org/bot<TOKEN>/revokeToken`
   (кнопкой в BotFather или этим вызовом). Старый токен умирает сразу.
2. Выпустить новый и положить его в `.env` хоста (`TELEGRAM_BOT_TOKEN`), не в
   репозиторий и не в переписку.
3. Перезапустить сервис, чтобы он взял новый токен:
   `podman restart deploy_app_1` (или `systemctl restart` для хостового запуска).
4. Переставить вебхук на новый токен: он снова подписывается `secret_token`
   (сценарий 2, пункт 1).

**Проверка:**

- `POST https://api.telegram.org/bot<NEW_TOKEN>/getMe` отвечает `ok: true` и
  `result.username` — нужный бот.
- `getWebhookInfo` показывает свежий `last_error_date` (или его отсутствие) и
  ожидаемый `url` со `/webhook/<hex12>`.
- В журнале администратора нет чужих действий:
  `GET /api/v1/admin/audit?limit=50` (заголовок с подписью оператора) — видно
  `action`, `user_id`, `created_at`, включая исходы отказов.

**Откат:** старый токен мёртв, вернуть его нельзя; откат = вернуть предыдущий
деплой с новым значением `TELEGRAM_BOT_TOKEN`.

---

## 2. Фейковый вебхук (поддельные апдейты)

**Признаки:** поток `403`/`401` на `/webhook/<hex12>` с адресов вне подсетей
Telegram; в теле запросов — не наш формат апдейта; всплеск `404` на случайных
путях (`/webhook/anything`).

**Немедленно:**

1. Ротировать секрет: `setWebhook(url=<наш url>, secret_token=<новый>,
   allowed_updates=[...])` — путь `/webhook/<hex12>` при этом не меняется, а
   заголовок `x-telegram-bot-api-secret-token` должен совпадать с новым
   секретом, иначе 403.
2. Обновить `WEBHOOK_SECRET_TOKEN` в `.env` и перезапустить сервис.
3. Сузить доступ на фаерволе до подсетей Telegram:
   `sudo deploy/firewall.sh --allow-backends --dry-run`, затем без `--dry-run`.
   Проверка правил: `sudo deploy/firewall.sh --check`.

**Проверка:**

- Апдейт от Telegram проходит: `200` и запись в логе «webhook: получен апдейт».
- Повторный тот же `update_id` получает `200`, но НЕ создаёт вторую задачу (в
  логе — «повторный апдейт проигнорирован»); так же проверяется в
  `tests/load/webhook.js` (каждая пятая итерация повторяет `update_id`).
- Отказы вне подсетей: `403` без секрета и с неверным секретом
  (`tests/load/checks.js`), плюс счётчик отказов в логе.

**Откат:** вернуть прежний `secret_token` в `.env` и перезапустить сервис; на
время ротации Bot API принимает запросы со старым секретом недолго — специально
рассчитывать на это не стоит.

---

## 3. Компрометация контейнера

**Признаки:** неожиданный процесс внутри контейнера, скачок CPU/сети, попытки
записи в корень контейнера, обращения к чужим сервисам из его сети.

**Немедленно:**

1. Отключить контейнер от сети, не удаляя улики:
   `podman network disconnect deploy_default deploy_app_1`, затем
   `podman stop deploy_app_1`.
2. Снять состояние: `podman inspect deploy_app_1 > /tmp/forensics-inspect.json`,
   `podman logs deploy_app_1 > /tmp/forensics-logs.txt`,
   `podman export deploy_app_1 -o /tmp/forensics-rootfs.tar`.
3. Ротировать секреты, к которым мог добраться процесс: `TELEGRAM_BOT_TOKEN`,
   `WEBHOOK_SECRET_TOKEN`, `S3_ACCESS_KEY_ID`/`S3_SECRET_ACCESS_KEY`,
   `STT_API_KEY`, `PII_SALT` (после смены соли старые псевдонимы `u_<hash>`
   не сопоставляются с новыми — это ожидаемо).
4. Поднять новый контейнер из того же образа (`podman-compose -f deploy/compose.yaml up -d app`).

**Проверка:**

- `podman inspect deploy_app_1` показывает `User=1001:1001`,
  `ReadonlyRootfs=true`, `CapDrop=[ALL]`, `SecurityOpt=[no-new-privileges:true]`,
  а внутри — нулевые capabilities (`CapEff=0000000000000000`).
- `touch /probe` внутри контейнера не проходит, `touch /tmp/probe` — проходит
  (корень read-only, `/tmp` — tmpfs).
- В `audit_log` нет действий, которых мы не совершали (см. `GET /api/v1/admin/audit`).

**Откат:** обжжённый контейнер не лечим — только пересоздание из образа. Если
скомпрометирован хост-том с данными, порядок — восстановление из бэкапа
(раздел «Drill»).

---

## 4. Отказ БД

**Признаки:** `/readyz` отдаёт не `200`; `/api/v1/*` отвечает `500 database_error`;
в логе `relation … does not exist` (потеря схемы) или ошибки соединения.

**Немедленно:**

1. Проверить БД: `podman exec deploy_db_1 pg_isready -U planner -d planner`,
   `podman logs deploy_db_1 | tail -50` (OOM, паника, диск),
   `podman exec deploy_db_1 df -h /var/lib/postgresql/data` (диск — частая
   причина на этом стенде, см. `docs/ops/ci-runner.md` про место).
2. Если контейнер жив, но схема пуста (стенд собирается с нуля) — накатить
   миграции и сид: `./target/release/seed --users 20 --tasks-per-user 200`
   (сид сам применяет миграции).
3. Если данные повреждены — поднимать из бэкапа (раздел «Drill»), сервис на это
   время отдаёт `503` на `/readyz`, а вебхук продолжает принимать апдейты в
   очередь Redis.

**Проверка:**

- `/readyz` снова `200` (`{"status":"ready"}`), `/healthz` — `200`.
- `GET /api/v1/me` с подписью оператора отдаёт профиль (не `500`).
- Сверка после восстановления — как в разделе «Drill» (совпадение счётчиков).

**Откат:** восстановление из дампа и есть откат. PITR (WAL в S3) — в роадмапе
v2; сейчас RPO = точка последнего `pg_dump`.

---

## Drill: приёмочное восстановление из бэкапа (ТЗ §12.5)

Ежеквартальный бой-тест: снять дамп, восстановить в **отдельную** базу,
сверить счётчики строк и журнал миграций, замерить время. Исходная база не
меняется — скрипт её только читает.

```bash
# Режим DSN (есть psql/pg_dump на хосте)
bash scripts/restore_drill.sh \
  --source 'postgres:///planner_load?host=/var/run/postgresql&user=planner' \
  --log /tmp/restore_drill.log

# Только план, без изменений
bash scripts/restore_drill.sh --source '<dsn>' --dry-run

# Режим контейнера (у БД нет опубликованного порта)
bash scripts/restore_drill.sh --container deploy_db_1
```

Ключевые флаги: `--source`, `--target` (по умолчанию `<source>_drill`),
`--container`, `--tables` (по умолчанию `users,tasks,jobs`), `--keep`,
`--dry-run`, `--log`.

**Зелёный:** в конце `[ok] drill прошёл без ошибок` и `[ok] RTO … с`.
**Красный:** `[die] расхождение по таблицам…` или `[die] расхождение журнала
миграций…` — восстановление неполное, разбираться до следующего прогона.

Замер прогона (2026-10-12, стенд `planner_load`: 20 пользователей, 4000 задач,
4 миграции): дамп 148 КБ, восстановление 1 с, сверка совпала, RTO 4 с.

Прогон в CI — `.github/workflows/security.yml`, джоба `load` (по кнопке «Run
workflow»), там же нагрузка 500 RPS и проверки периметра.

---

## 5. Не хватает места на диске

**Признаки:** джоба CI падает с `No space left on device` или `ld terminated
with signal 7` (линковка); `df -h /` показывает 90%+; воркер-запуск не
завершается и не делает коммит (диск не даёт собрать).

**Немедленно (ручная уборка, без изменения кода):**

```bash
bash scripts/disk-guard.sh --threshold 1   # чистить всё, что разрешено
bash scripts/disk-guard.sh                 # если хватает порога 12 ГиБ — хватит
```

Скрипт печатает «до/после» и списывает освобождённые ГиБ в `/tmp/plannir-disk-guard.log`.

**Авто**: координатор разово ставит сторож на хост:

```bash
bash scripts/install-disk-guard.sh              # только план, без изменений
bash scripts/install-disk-guard.sh --yes        # systemd user-timer, каждые 15 мин
# или
bash scripts/install-disk-guard.sh --cron --yes # строка cron вместо timer
```

Скрипт НЕ ставит ничего без явного `--yes` — по умолчанию только печатает
план и команды, их применяет координатор.

**Что чистит сторож (в порядке):**

1. `cargo clean --profile dev` в `$CARGO_TARGET_DIR` (или `./target`);
   **не трогает** `target/release` и `target` целиком;
2. `rm -rf .worktrees/*/target` — каталоги сборки worktree (собираются с нуля);
3. `podman image prune -f` — только dangling-образы.

**Что запрещено (и почему):**

- `podman image prune -a` — убирает кэш слоёв; замер: джоба скана образа
  росла с 25–32 с до 476 с после первого запуска.
- `rm -rf target` целиком, удаление `target/release`, удаление образов по
  имени — прерывали активные сборки и ломали джобы (уборка идёт точечно:
  `cargo clean --profile dev`, а не «всё в чём бы не терялось»).
- Любые действия с базой и каталогами вне репозитория.

**Предохранитель**: если в этот момент идёт `cargo`/`rustc` (локальная
сборка), выполняется задание self-hosted раннера (признак — процесс
`Runner.Worker`; постоянно живой `Runner.Listener` признаком не считается, иначе
уборка была бы запрещена всегда) или есть карта в статусе `running` на борде
`planner` — скрипт напечатает причину и выйдет `0`, не трогая ничего. Уборка —
эвристика, а не причина: нормальный исход — `0`.

**Порог**: по умолчанию 12 ГиБ свободного. Меняется флагом `--threshold`
(в install-скрипте записывается в юнит/строку cron).

**Откат**:

```bash
systemctl --user disable --now plannir-disk-guard.timer
rm -f ~/.config/systemd/user/plannir-disk-guard.{service,timer}
systemctl --user daemon-reload
# из cron: crontab -e и убрать строку с disk-guard.sh
```

Проверка, что сняли: `systemctl --user list-timers | grep plannir` → пусто.

---

## Применение hardening-слоя (t_8327e78e, 2026-12-13)

Hardening прод-хоста живёт в ветке `task/0.4.0-host-hardening` (`a456688`):
`deploy/hardening/nftables.conf` (таблица `inet planner_host`, priority 1 после
`inet planner` firewall.sh), `deploy/hardening/apply.sh` (бэкап + --dry-run),
`deploy/hardening/planner-hardening.conf` (systemd drop-in). `deploy/firewall.sh`
(P8-T2) — таблица `inet planner` (вход только из подсетей Telegram на 8080,
egress-lockdown).

**Статус (2026-12-13):** живой прогон НЕ выполнен — прод-хоста нет (P9-T1),
SSH/root не предоставлены. Приёмка карты — по артефактам (bash -n, dry-run,
systemd-analyze verify, честные честные диагностики). Не применять на хосте
до получения SSH/root и списка исключений сети стенда.

Порядок (нужен root):

```bash
sudo deploy/hardening/apply.sh --dry-run          # синтаксис + печать ruleset
sudo deploy/hardening/apply.sh                    # бэкап → /var/backups/nftables/, применение
sudo nft list table inet planner_host
sudo deploy/firewall.sh --check                   # синтаксис firewall.sh (sudo)
sudo deploy/firewall.sh --allow-backends ...      # при необходимости исключений стенда
# drop-in:
sudo cp deploy/hardening/planner-hardening.conf /etc/systemd/system/planner-app.service.d/hardening.conf
sudo systemctl daemon-reload && sudo systemctl restart planner-app
```

Откат: `sudo nft delete table inet planner_host` (firewall.sh — `sudo deploy/firewall.sh --remove`).
