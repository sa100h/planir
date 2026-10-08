# Планир — локальный стэнд (podman-compose)

Локальный деплой «Планир»: PostgreSQL 18, Redis 7, MinIO (object storage)
и контейнер приложения `app`, поднимаемые одной командой `podman-compose`.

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

## Профиль HTTPS (опционально)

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
- `app` — поднят, прошёл depends_on проверки.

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

## Экология секретов

Секреты в `compose.yaml` **не** дублируются (см. `..` `.gitignore`).
Токены/пароли/ключи читаются из `.env` (dev) или systemd credentials
(prod). Раздаёмые в compose значения (MINIO_ROOT_PASSWORD,
TELEGRAM_BOT_TOKEN) — дефы для dev-среды; для prod их переопредели
в credentials-файле.

## Версии образов

- `postgres:18` — в точности как сервис в CI (`.github/workflows/ci.yml`);
- `redis:7` — соответствует ТЗ (`redis >= 6.2`);
- `minio/minio` — object storage для голосовых вложений.
