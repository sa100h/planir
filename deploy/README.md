# Планир — локальный стэнд (podman-compose)

Локальный деплой «Планир»: PostgreSQL 18, Redis 7, MinIO (object storage),
локальный whisper для распознавания речи (P4-T6) и контейнер приложения `app`,
поднимаемые одной командой `podman-compose`.

> Замечание по среде: локальный PostgreSQL слушает `127.0.0.1:5432`, поэтому
> пробрасывать порт БД на хост нельзя — будет коллизия `address already in use`.
> Смотри ниже, как запустить, не травмируя локальную БД.

## Данные и порты

- **Порты по умолчанию не публикуются.** Контейнеры общаются между собой
  через сеть `planner-net`; к локальному `127.0.0.1:5432` контейнер `db`
  обращаться не будет (важно: локальный PostgreSQL на хосте уже занял 5432 —
  публикация порта БД упала бы с `address already in use`).
- **Проверки выполняются изнутри контейнеров** (`podman exec ...`), а не с хоста —
  это следствие того, что порты не проброшены.
- **HTTPS наружу** — только через опциональный профиль `https` (сервис `caddy`,
  `127.0.0.1:8443`): порт приложения `8080` на хост не публикуется.

## Доверие заголовкам прокси (TRUSTED_PROXY_CIDRS)

Трафик в стенде доходит до `app` через caddy (`Caddyfile`: `reverse_proxy app:8080`).
Лимитер определяет субъект запроса из адреса сокета (`ConnectInfo<SocketAddr>`)
и доверяет `X-Forwarded-For`/`X-Real-IP` **только** если источник находится в
`TRUSTED_PROXY_CIDRS` (см. `src/config.rs`). Если переменная пустая — доверие
выключено и субъектом становится сам адрес прокси, то есть все анонимные
клиенты попадают в один бакет лимитера.

В `compose.yaml` для сервиса `app` задано:

```yaml
TRUSTED_PROXY_CIDRS: "172.28.0.0/16"
```

Это подсеть `planner-net`, в которой живут оба контейнера (`caddy` и `app`).
Подсеть зафиксирована явно (`networks.planner-net.ipam.config.subnet`), чтобы
CIDR был детерминированным и не «плавал» от запуска к запуску — иначе
автоматически выделенная подсеть могла бы измениться и доверие сломалось.

> ⚠️ **Не ставьте `0.0.0.0/0`.** Это доверит произвольным `X-Forwarded-For` от
> любого клиента на пути, что позволяет обойти лимитер подстановкой любого
> адреса в заголовке. В проде доверяйте только реальной подсети прокси
> (caddy/nginx/ingress) или конкретным адресам, например
> `TRUSTED_PROXY_CIDRS=10.0.0.0/8,127.0.0.1/32`.

```bash
podman-compose --profile https up -d     # добавляет caddy: 127.0.0.1:8443 -> app:8080
```

## Запуск

```bash
# из deploy/
podman-compose up -d --build

# остановить
podman-compose down

# удалить тома (БД, MinIO) — осторожно: сотрёт локальные данные
podman-compose down -v
```

## Проверка после запуска

Зелёные healthcheck'и в `podman-compose ps`:
- `db` — `pg_isready` отвечает (`SELECT 1` ок);
- `redis` — `redis-cli ping` → `PONG`;
- `minio` — HTTP-проверка на `:9001`;
- `whisper` — `GET /health` → `{"status":"ok","model":"small"}` (первый старт
  скачивает модель, поэтому `start_period` 120 с — это нормально);
- `app` — **живой бинарник, а не заглушка**: `podman-compose exec app /app/server --version`
  → `plannir 0.1.0`; и `GET /healthz` → `{"status":"ok"}` (с профилем https:
  `curl -k https://127.0.0.1:8443/healthz`). Проверять обязательно: до карты P8-T2
  в образе лежала заглушка `cargo-chef` (437 КБ вместо 30 МБ), сборка при этом
  была «успешной», сервер молча выходил с кодом 0 — стенд отвечал 502 на всё.
  Теперь проверка стоит в самом `Dockerfile` и валит сборку.

⚠️ **Схему БД нужно готовить отдельно.** Сервер миграции при старте не выполняет
(их накатывает только `seed`), а `seed` в образ не входит: после
`podman-compose up -d --build` база внутри `db` остаётся пустой, и запросы к API
отвечают `500 database_error` (`relation "audit_log" does not exist`).
Состояние видно так: `podman exec deploy_db_1 psql -U planner -d planner -c '\dt'`
(наблюдение зафиксировано в `docs/tasks/P8-T2.md`; карта на накат схемы — отдельно).

Созданный bucket `plannir-audio` **PRIVATE** (никакого anonymous-доступа).

Проверка изнутри сети стенда (одноразовый контейнер с клиентом `mc`):

```bash
podman run --rm --network planner-net docker.io/minio/mc:latest \
  sh -c 'mc alias set local http://minio:9000 planner planner123456 && \
         mc ls local && \
         mc anonymous get local/plannir-audio'   # ожидаем "none" (доступа нет)
```

> ⚠️ **Ограничение среды (проверено):** образы `minio/minio` и `minio/mc`
> в этой сети отдаются реестром с `requested access to the resource is denied`
> (и `docker.io`, и `quay.io`), тогда как `postgres:18`, `redis:7`,
> `chrislusf/seaweedfs`, `caddy` тянутся нормально. Поэтому сервисы `minio`
> и `minio-setup` в `compose.yaml` оставлены как production-конфигурация
> (на GitHub-раннерах и в проде MinIO доступен), но локально их запуск
> **не подтверждён** — см. `docs/tasks/P0-T4.md`, раздел «Незакрытые пункты».

## Whisper-sidecar (STT, P4-T6)

В минимальный стенд входит сервис `whisper` — локальный распознаватель речи
(образ `docker.io/hwdsl2/whisper-server`, faster-whisper). Приложение ходит в
него по внутренней сети: `STT_BASE_URL=http://whisper:9000/v1`. API
OpenAI-совместимый (`POST /v1/audio/transcriptions`, multipart `file` + `model`
→ `{"text": "..."}`), авторизация — `Bearer $STT_API_KEY`; сервис получает
`WHISPER_API_KEY` из той же переменной, поэтому ключи не расходятся.

Модель скачивается при первом старте и живёт в томе `whisper-data`, поэтому
повторный старт стенда мгновенный:

- `base` — ~150 МБ на томе, ~700 МБ RAM: минимум ресурсов, качество ниже;
- `small` (по умолчанию) — ~464 МБ, ~720 МБ RAM: замерено 2.1–2.4 с на фразу
  ~3 с (4 потока, int8);
- `medium` — ~1.5 ГБ, ~2.5 ГБ RAM: если качество важнее скорости;
- `large-v3-turbo` — ~1.6 ГБ, ~2.5 ГБ RAM: лучший компромисс качество/скорость,
  но на CPU заметно медленнее `small`.

Переключение модели — `WHISPER_MODEL=medium` в `.env` и
`podman-compose up -d whisper`. Наружу сервис не смотрит: порт опубликован
только на loopback (`127.0.0.1:8081` → контейнерные `9000`) и нужен лишь
приёмочным прогонам с хоста — тот же приём, что у профиля `https` с Caddy.

Офлайн-нода (нет доступа к HuggingFace): положить модель заранее и запретить
скачивание — `podman exec whisper whisper_manage --downloadmodel small`, затем
`WHISPER_MODEL=small` и `WHISPER_LOCAL_ONLY=1` в `.env`.

Внешний STT вместо sidecar: задать `STT_BASE_URL` (полный адрес до `/v1`) и
`STT_API_KEY` в `.env` — сервис `whisper` можно не поднимать
(`podman-compose up -d db redis minio minio-setup`).

Приёмка на реальной русской речи (фикстура — `deploy/fixtures/`):

```bash
podman-compose up -d whisper
just stt-live          # настоящий SttProvider (P4-T3) против сервиса стенда
```

## CA-сертификаты в образе

https-S3 и https-STT требуют CA-бандл — он ставится внутри runtime-образа
(`apt-get install ca-certificates` в `Dockerfile`, стадия runtime), а не
хост-монтажом. Хост-монтаж `/etc/ssl/certs/ca-certificates.crt` в юнитах
больше не нужен и убран (P10-T2).

## Сертификаты российских УЦ (превентивное добавление)

В образ добавлены корневые сертификаты российских удостоверяющих центров
Минцифры («Russian Trusted Root CA» и «Russian Trusted Sub CA») как превентивная
мере: они позволяют верифицировать TLS к российским эндпоинтам, подписанных
этим CA. Мера превентивная — ни один используемый сейчас эндпоинт не подписан
этим CA (см. ниже), поэтому текущая польза нулевая.

- **Файлы:** `deploy/certs/russian_trusted_root_ca_pem.crt`,
  `deploy/certs/russian_trusted_sub_ca_pem.crt` — в репозитории (данные, не крейты).
- **Источник:** `https://gu-st.ru/content/lending/russian_trusted_root_ca_pem.crt`
  и `https://gu-st.ru/content/lending/russian_trusted_sub_ca_pem.crt`
  (страница `/content/lending/` отвечает 403 с некоторыми клиентами —
  скачивай по прямым URL файлов).
- **Срок действия:** Root CA — 2022-03-01 → 2032-02-27; Sub CA — 2022-03-02 → 2027-03-06.
  Перепроверяй даты при каждом обновлении.
- **Как обновлять:** ежегодно (и заранее до истечения Sub CA — 2027-03-06):
  скачивай свежие файлы с `gu-st.ru/content/lending/`, замени в `deploy/certs/`,
  пересобери образ (`podman build -t plansrv:local .`), потом проверь в образе
  подсчётом `BEGIN CERTIFICATE` и верификацией цепочки (см. пункт «Проверка в образе»).
- **Проверка в образе.** Бандл Debian — конкатенация bare-PEM без subject-хедеров,
  поэтому `grep -c "Russian Trusted" /etc/ssl/certs/ca-certificates.crt` всегда
  ноль и проверять им содержимое некорректно. Правильная проверка — подсчёт
  сертификатов и верификация цепочки: `grep -c "BEGIN CERTIFICATE" ...` = 150
  (148 системных + 2 новых), а цепочку «sub ← root» проверить так:
  `openssl verify -CAfile russian_trusted_root_ca_pem.crt russian_trusted_sub_ca_pem.crt`
  → `OK`. При живом российском эндпоинте — `openssl s_client -connect <host>:443 -CAfile /etc/ssl/certs/ca-certificates.crt`, `Verify return code: 0`.
- **Текущая польза — ноль** (для координатора): используемые эндпоинты не подписаны
  этим CA — `s3.regru.cloud` верифицируется по GlobalSign из системного бандла
  (`Verify return code: 0` и против полного бандла, и против корня Minифры
  падает с code 19 — значит, цепочка эндпоинта не Russian). `s3.regcloud` не
  резолится (имени нет). STT ходит по http. То есть добавление корня Minифры
  сейчас ничего не верифицирует — это reserve-мера на случай появления российского
  эндпоинта.
- **Ответственный:** координатор волны 0.4.0 (`@sa100h`); напоминание заводить
  минимум за 90 дней до истечения Sub CA.

**Scope доверия (риск для координатора).** Корневой сертификат — trust-anchor для
произвольного имени (pathlen:4): компрометация этого CA или любого сертификата
под ним = MITM любого egress из контейнера (api.telegram.org, s3.regru.cloud,
STT, будущие хосты), не только российских эндпоинтов. CRL/отзывы не настроены —
бандл не проверяет CRL, Rust-рантайм по умолчанию CRL не забирает. Решение
сохранить/отложить добавление — политическое решение координатора.

## Экология секретов

Секреты в `compose.yaml` **не** дублируются (см. `..` `.gitignore`).
Токены/пароли/ключи читаются из `.env` (dev) или systemd credentials
(prod). Раздаёмые в compose значения (MINIO_ROOT_PASSWORD,
TELEGRAM_BOT_TOKEN) — дефы для dev-среды; для prod их переопредели
в credentials-файле.

## Версии образов

- `postgres:18` — в точности как сервис в CI (`.github/workflows/ci.yml`);
- `redis:7` — соответствует ТЗ (`redis >= 6.2`);
- `minio/minio` — object storage для голосовых вложений;
- `hwdsl2/whisper-server` — локальный STT (P4-T6). Версионных тегов у образа
  нет (только `latest` и `cuda`), поэтому зафиксирован дайджест
  `sha256:a602f05d7dcbd2fb3dd3b0ef930c723ac2723471fa45832a8907245f3169bd17`
  (сборка 2026-10-08, revision `97a21dca`): при обновлении образа дайджест
  сверять и обновлять в `compose.yaml`, здесь и в отчёте карты;
- сам файл стенда проверяется в CI: `docker compose -f deploy/compose.yaml
  config -q` в джобе `docker`.
