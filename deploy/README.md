# Планир — локальный стэнд (podman-compose)

Локальный деплой «Планир»: PostgreSQL 18, Redis 7, MinIO (object storage)
и контейнер приложения `app`, поднимаемые одной командой `podman-compose`.

> Замечание по среде: локальный PostgreSQL слушает `127.0.0.1:5432`, поэтому
> пробрасывать порт БД на хост нельзя — будет коллизия `address already in use`.
> Смотри ниже, как запустить, не травмируя локальную БД.

## Данные и порты

- **Порт БД на хосте не пробрасываем.** Контейнеры общаются между собой
  через сеть `planner-net`; к локальному `127.0.0.1:5432` контейнер `db`
  обращаться не будет.
- **Порт приложения** (`PORT=8080` в контейнере) пробрасываем на **неосновной**
  порт хоста — например `55432` или другой, не занятый. Не используй `8080`
  на хосте, если там что-то уже работает.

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
Проверить из контейнера:

```bash
podman exec app sh -c 'curl -s http://minio:9000'  # 301/redirect на bucket
```

Список bucket'ов (контейнер `minio-setup` уже завершился):

```bash
podman run --rm --network planner-net minio/mc:latest alias set local http://minio:9000 planner planner123456
podman run --rm --network planner-net minio/mc:latest ls local
```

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
