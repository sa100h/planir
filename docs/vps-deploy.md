# «Планир» на отдельном VPS — инструкция по запуску

Пошаговый запуск проекта на чистом сервере. Всё, что ниже, опирается на файлы
репозитория: `Dockerfile`, `deploy/compose.yaml`, `deploy/Caddyfile`,
`deploy/hardening.md`, `deploy/firewall.sh`, `.env.example`.

> Статус документа: описывает **сегодняшнее** состояние репозитория. Прод-контур
> (отдельный `compose.prod.yaml`, `Caddyfile.prod`, Prometheus с алертами,
> деплой по тегу и откат, секреты через systemd credentials вместо `.env`) —
> это карта **P9-T1** (`t_be7f33d0`). Пока она не закрыта, prod-контур собирается
> вручную по этой инструкции, а раздел «Что ещё не сделано» перечисляет разницу.

## 0. Что понадобится заранее

- **VPS** с публичным IPv4 (проверено на Ubuntu 24.04).
- **Домен и DNS**: поддомен вида `plannir.example.com` с A-записью на IP сервера.
  Telegram требует валидный HTTPS — по IP-адресу webhook и Mini App не работают.
- **Токен бота** от [@BotFather](https://t.me/BotFather) и **ваш Telegram ID**
  (узнать: [@userinfobot](https://t.me/userinfobot)) для админ-доступа.
- **SSH-доступ** к серверу и возможность открыть порты 80/443.

## 1. Требования к серверу

| Ресурс | Минимум | Рекомендуется | Почему |
|---|---|---|---|
| CPU | 2 vCPU | 4 vCPU | сборка образа (cargo release + npm) — самый тяжёлый шаг |
| RAM | 4 ГБ | 8 ГБ | `whisper` ~0.7 ГБ (модель `small`), PostgreSQL + MinIO + Redis + приложение |
| Диск | 40 ГБ | 60+ ГБ | образ ~1.5 ГБ, тома БД/MinIO, кэш сборки Rust (10+ ГБ) |

ОС: Ubuntu 24.04 LTS (Debian 12 тоже подойдёт). Архитектура: x86_64 или arm64 —
образ собирается из исходников, готовые бинарники не скачиваются.

## 2. Подготовка хоста

```bash
# обновление и базовые пакеты
sudo apt update && sudo apt -y upgrade
sudo apt -y install git ufw fail2ban ca-certificates

# Docker + compose (вариант A: официальный репозиторий)
sudo install -m 0755 -d /etc/apt/keyrings
curl -fsSL https://download.docker.com/linux/ubuntu/gpg | sudo tee /etc/apt/keyrings/docker.asc >/dev/null
sudo chmod a+r /etc/apt/keyrings/docker.asc
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/ubuntu $(. /etc/os-release && echo $VERSION_CODENAME) stable" | sudo tee /etc/apt/sources.list.d/docker.list >/dev/null
sudo apt update && sudo apt -y install docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
sudo usermod -aG docker "$USER"   # перелогиниться

# вариант B (как в репозитории): podman + podman-compose
# sudo apt -y install podman podman-compose
```

Файрвол — только 22, 80, 443 наружу. Готовый скрипт репозитория (нужен root):
`sudo deploy/firewall.sh`; либо вручную:

```bash
sudo ufw default deny incoming && sudo ufw default allow outgoing
sudo ufw allow 22/tcp && sudo ufw allow 80/tcp && sudo ufw allow 443/tcp
sudo ufw enable
```

Если RAM ≤ 4 ГБ — добавьте swap, иначе сборка образа падает по OOM:

```bash
sudo fallocate -l 4G /swapfile && sudo chmod 600 /swapfile
sudo mkswap /swapfile && sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

## 3. DNS

```bash
# на сервере, после создания A-записи у регистратора
dig +short plannir.example.com     # должен вернуть IP этого VPS
```

Порты 80/443 должны быть доступны снаружи **до** первого запуска Caddy: Let's
Encrypt проверяет домен по HTTP-01, и без открытого 80 сертификат не выпустится.

## 4. Код на сервере

```bash
sudo mkdir -p /srv && sudo chown "$USER" /srv && cd /srv
git clone git@github.com:sa100h/planir.git && cd planner
git checkout <тег-релиза>     # пока контура деплоя по тегу нет — main или конкретный коммит
```

Развёртывание из готового образа (без сборки на VPS) появится в P9-T1; сейчас
образ собирается на самом сервере.

## 5. Секреты и `.env`

```bash
cp .env.example deploy/.env      # compose читает .env рядом с compose.yaml
chmod 600 deploy/.env
```

Заполните минимум эти значения (генерация — тут же):

| Переменная | Значение | Генерация |
|---|---|---|
| `TELEGRAM_BOT_TOKEN` | токен от BotFather | — |
| `TELEGRAM_BOT_USERNAME` | имя бота без `@` (`planir_bot`) — deep-link входа в PWA (0.6.0-1) | — |
| `WEBHOOK_PATH_TOKEN` | путь приёма апдейтов, секретный | `openssl rand -hex 8` |
| `WEBHOOK_SECRET_TOKEN` | проверка `X-Telegram-Bot-Api-Secret-Token` | `openssl rand -hex 32` |
| `PII_SALT` | соль маскирования ПДн в логах | `openssl rand -hex 32` |
| `CALENDAR_ENCRYPTION_KEY` | ключ конверта для секретов календарей (base64) | `openssl rand -base64 32` |
| `POSTGRES_PASSWORD` | пароль БД (поправить и в `DATABASE_URL`) | `openssl rand -hex 24` |
| `MINIO_ROOT_PASSWORD` | пароль объектного хранилища | `openssl rand -hex 24` |
| `ADMIN_TELEGRAM_IDS` | ваш Telegram ID (админ-маршруты) | — |
| `MINI_APP_URL` | `https://plannir.example.com` | — |
| `WEBHOOK_PUBLIC_URL` | `https://plannir.example.com` | — |
| `REGISTER_WEBHOOK` | `1` — бот сам вызовет `setWebhook` при старте | — |

Важные мелочи, на которых спотыкались:

- **`DATABASE_URL` — в query-форме** (`postgres://db:5432/planner?user=planner&password=...`),
  а не `user:pass@host`: URI-форма маскирует пароль и строка ломается.
- `ADMIN_TG_ID`/`ADMIN_TELEGRAM_IDS` и `TELEGRAM_BOT_TOKEN` — **либо заданы, либо
  не заданы вовсе**. Пустая строка ломает разбор аргументов (`cannot parse integer`),
  а не «пропускается».
- Секреты в `.env` **не коммитить**; в prod-контуре их место — systemd credentials
  (`deploy/hardening.md`).

## 6. Сборка и первый запуск

```bash
cd deploy
docker compose build            # 20–40 мин на 2 vCPU: cargo release + npm build
docker compose up -d
docker compose ps               # все сервисы healthy, migrate — Exited (0)
```

Что происходит по шагам: `migrate` накатывает схему через `plannir::db::run_migrations`
и завершается; `app` ждёт успешного `migrate` (`service_completed_successfully`) —
**сломанная миграция не поднимет сервер молча**. `jobs` — отдельный процесс,
разбирающий таблицу `jobs` (календарная синхронизация, напоминания, голос).

Проверки сразу после старта:

```bash
docker compose exec app /app/server --version          # plannir 0.1.0 — живой бинарник, не заглушка
docker compose exec app wget -qO- http://127.0.0.1:8080/healthz   # {"status":"ok"}
docker compose exec app wget -qO- http://127.0.0.1:8080/readyz    # готовность (БД/Redis)
docker compose logs --tail=50 app jobs
```

До P8-T2 в образе лежала заглушка сборки, сервер молча выходил с кодом 0, а стенд
отвечал 502 — поэтому `/healthz` и `--version` проверять обязательно, а не только
«контейнер поднялся».

## 7. HTTPS наружу (Caddy)

В репозитории лежит `deploy/Caddyfile` для локального стенда (`localhost:8443`,
внутренний CA). Для VPS сделайте `deploy/Caddyfile.prod` (полноценный — в P9-T1):

```caddyfile
{
	email admin@example.com          # для Let's Encrypt
	admin off
}

plannir.example.com {
	encode zstd gzip
	reverse_proxy app:8080

	# вебхук Telegram — единственный маршрут, который должен быть открыт всегда
	@webhook path /webhook/*
	handle @webhook {
		reverse_proxy app:8080
	}

	header {
		Strict-Transport-Security "max-age=31536000; includeSubDomains"
		X-Content-Type-Options "nosniff"
		Referrer-Policy "strict-origin-when-cross-origin"
	}
}

# 80 → 443 редиректит Caddy сам
```

Запуск профиля `https` (Caddy слушает 80/443 на хосте, приложение наружу не смотрит):

```bash
# в compose.yaml у сервиса caddy: ports: ["80:80", "443:443"] для prod-варианта
docker compose --profile https up -d
docker compose logs -f caddy     # ждём "certificate obtained successfully"
```

Проверка: `https://plannir.example.com/healthz` → `{"status":"ok"}`.

## 8. Бот и Mini App в Telegram

1. Если `REGISTER_WEBHOOK=1`, бот сам выставит webhook при старте — проверьте:

```bash
curl -s "https://api.telegram.org/bot<TELEGRAM_BOT_TOKEN>/getWebhookInfo" | jq
# ожидаем: url = https://plannir.example.com/webhook/<WEBHOOK_PATH_TOKEN>, last_error_date отсутствует
```

2. Кнопка Mini App: в BotFather → `/mybots` → ваш бот → *Bot Settings* →
   *Menu Button* → `https://plannir.example.com`. Тот же адрес — в `MINI_APP_URL`.
3. Политика конфиденциальности: приложение отдаёт `/privacy-policy`; укажите её
   в BotFather (*Settings → Privacy Policy*) — Telegram требует ссылку для Mini App.

## 9. Приёмочный смоук на живом контуре

- [ ] `https://<домен>/healthz` и `/readyz` отвечают `ok`.
- [ ] В боте `/start` → приходит сообщение с кнопкой Mini App.
- [ ] Mini App открывается по HTTPS (не «серая» страница), задачи создаются и
      видны после перезагрузки страницы.
- [ ] Задача со сроком → подключение календаря в настройках → событие появилось
      в календаре; снятие срока (`dueAt: null`) → событие из календаря уходит
      (поведение Техдолг-3, влито в main 2026-10-17).
- [ ] Голосовое сообщение боту → текст распознан (`whisper`), задача создана.
- [ ] `docker compose logs jobs` — воркеры разбирают очередь без ошибок.

## 10. Бэкапы

```bash
# /etc/cron.daily/planner-backup
#!/bin/sh
set -e
cd /srv/planner/deploy
docker compose exec -T db pg_dump -U planner planner | gzip > /var/backups/planner-$(date +%F).sql.gz
# тома: minio-data (голосовые вложения), caldav-data (события) — их копировать
# покадрово: tar czf /var/backups/volumes-$(date +%F).tgz -C /var/lib/docker/volumes deploy_minio-data deploy_caldav-data
find /var/backups -name 'planner-*.sql.gz' -mtime +14 -delete
```

Восстановление проверять на отдельной БД: `gunzip -c … | psql -U planner -d planner_restore`
— бэкап без проверенного восстановления бэкапом не считается.

## 11. Обновление и откат

```bash
cd /srv/planner
git fetch --tags && git checkout <новый-тег>
cd deploy && docker compose build && docker compose up -d     # migrate отработает сам
docker compose exec app wget -qO- http://127.0.0.1:8080/healthz
```

Откат **кода** — вернуться на предыдущий тег и повторить `build/up`. Откат
**схемы** невозможен: миграции накатываются только вперёд, поэтому несовместимые
изменения схемы откатываются восстановлением из бэкапа. Деплой по тегу с
автоматическим откатом — карта P9-T1.

## 12. Диагностика

| Симптом | Что смотреть |
|---|---|
| `502` на все запросы | `docker compose logs app`; проверить `/healthz` внутри контейнера, живой ли бинарник (`--version`) |
| `500 database_error`, `relation … does not exist` | не отработал `migrate`: `docker compose logs migrate`, затем `docker compose run --rm migrate` |
| `VersionMissing(...)` при старте | в образе нет применённой к БД миграции — собрали из ветки, где миграции ещё нет; собрать из `main`/тега |
| webhook не приходит | `getWebhookInfo`: `last_error_message`; проверить `WEBHOOK_PATH_TOKEN`, секрет-токен и что домен доступен по HTTPS |
| нет кнопки Mini App | `MINI_APP_URL` + Menu Button в BotFather (только HTTPS) |
| экран входа PWA: 503 «сервис временно не готов» | не задан `TELEGRAM_BOT_USERNAME` (лог: `bot_username не сконфигурирован`) — добавить имя бота без `@` в env и перезапустить |
| голос не распознаётся | `docker compose logs whisper` (первый старт качает модель, `start_period` 120 с) |
| кончилось место | `df -h`, `docker system prune -f`, кэш сборки Rust (`~/…/target`) |

## 13. Что ещё не сделано (разница с прод-контуром P9-T1)

1. **Нет `compose.prod.yaml`/`Caddyfile.prod`** как файлов репозитория — ниже
   приведены рабочие наброски, но они не проверены CI.
2. **Нет Prometheus и правил алертов**, нет health-дашборда — наблюдаемость пока
   ручная (`logs`, `/healthz`, `/readyz`).
3. **Секреты — в `.env`**, а не в systemd credentials (`deploy/hardening.md`).
4. **Нет деплоя по тегу и автоматического отката** — только `git checkout` + `compose build`.
5. **Хостовое усиление** (nftables, seccomp, unattended-upgrades, fail2ban в
   конкретных правилах) — карта про root-доступ; скрипт `deploy/firewall.sh` есть,
   на прод-хосте он ещё не применялся.
6. **MinIO**: в локальной сети репозитория образы `minio/*` отдавались реестром с
   `access denied`; на VPS это надо проверить отдельно, иначе — внешний S3
   (`S3_ENDPOINT_URL` + ключи) или SeaweedFS.
7. Живая приёмка голосового контура и вебхука на реальном staging — отдельные карты,
   заблокированные внешними ресурсами (адрес STT-сервера, staging, выбор провайдера
   извлечения задач).
