# Runbook: инциденты (TZ §12.5)

Четыре сценария из ТЗ §12.5 (пункт 4 — «отказ БД»). По каждому: признание,
немедленные действия, команды проверки, откат. Работает на self-hosted раннере
против контейнера compose-проекта `planner` (по умолчанию `planner-db-1`).

Рестор из бэкапа — часть сценария 4. Приёмочный бой-тест Drill — отдельный файл,
`scripts/restore_drill.sh`, см. ниже.

---

## 1. Утечка токена бота

**Признак:** алерт «401/403 spike» или находка токена в логах/пул-реквесте. Токен
— это `secrecy::SecretString`, в коде его нет (см. `.env`).

**Немедленно:**
1. Отозвать у Telegram: `curl -sS https://api.telegram.org/bot<TOKEN>/revokeToken`
   (через `bot` API, не через веб-интерфейс). Токен «мёртв» мгновенно.
2. Сгенерировать новый: `/revoke` → fresh token (в dashboard/файл `.env`, не в
   репозиторий).
3. Деплой — `just build`/`just deploy` (вектор `SECRET` подхватится из env).

**Проверка:**
- Бот ответил на новое сообщение (`getMe` — `is_bot: true`).
- В `audit_log` нет аномальной активности между ревок и деплоем:
  `SELECT * FROM audit_log WHERE event ilike '%webhook%' OR event ilike '%admin%';`

**Откат:** старый токен уже мёртв, откатить нельзя — достаточно нового деплоя.

---

## 2. Фейковый вебхук

**Признак:** алерт «401 spike (fake webhook)» — много отказов по 443 извне, или
`last_error` в `audit_log` ≠ пусто. Диапазон разрешёных IP (TZ §12.3):
`149.154.160.0/20` + `91.108.4.0/22`, всё остальное — закрыто фаерволом.

**Немедленно:**
1. Подротировать `secret_token`: `setWebhook(url, NEW_SECRET, max_connections=40,
   allowed_updates=[...])`. Хит-путь `/webhook/<hex12>` не меняется (в коде).
2. Проверить IP-журнал запросов к `/webhook`: какие адреса били 401.

**Проверка:**
- Новый токен принимается: 200 fast (< 100 ms, TZ §12.3).
- Старые запросы с 404/401 (body_limit 128 KB, ответ 200 fast) — только из
  разрешёного подсети; остальные — 403/стоп.

**Откат:** ротация токена НЕ ломает легитимные обновления — бот принимает оба,
пока старый не перепроверят. Если надо «вернуть как было» — держите старый
`secret_token` в базе (.env) до ротации; хранение в секрете.

---

## 3. Компромация контейнера

**Признак:** подозрительный процесс/контейнер, скачок CPU, сети, неожиданная
монтажVolumes. Инициатор — alert на CPU/сети или manual audit.

**Немедленно:**
1. Изолировать: `podman stop planner-web-1` (или `podman network disconnect
   planner_net planner-web-1`), отключить от `planner_net`.
2. Секреты уже ротируемы — смените `secret_token` (сценарий 2) и все
   `SecretString` в `.env`.
3. Форензика артефакта: сохранить `podman inspect planner-web-1`, `podman logs`,
   дамп файловой системы в `/tmp/forensics-<ts>`.

**Проверка:**
- `podman inspect` — нет `cap_add`, rootless (`User` ≠ 0), `ReadonlyRootfs:
  true`, без лишних `CapDrop`.
- `podman inspect` — volume монтируется с `:ro` там, где данные не пишутся.

**Откат:** контейнер выжжен — поднять новый из того же Dockerfile, не «лечить»
рабочий. Локальный debug-контейнер для форензики — отдельный, `planner-db-1` не
трогаем.

---

## 4. Отказ БД

**Признак:** `/readyz` упадал, 5xx на read, `psql` «connection refused», бот
диагностирует потерю соединения.

**Немедленно:**
1. Проверить состояние: `podman inspect planner-db-1` (memory, disk),
   `podman logs planner-db-1` — OOM/panic, `pg_controldata`.
2. Если DB-контейнер мёртв: поднять (`podman-compose -f deploy/compose.yaml
   up -d`), проверить pgdata объём (`podman volume inspect`).
3. Если данные на диске целы — поднять реплику (v2) / релоад из бэкапа
   (см. Drill).

**Проверка:**
- `/readyz` вернул 200.
- Сервис подхватил БД: `getServerInfo` / `/me` отвечают норм (не 502).
- Загрузка из дампа — см. Drill, RTO зафиксировано.

**Откат:** восстановление из бэкапа — это сам откат (см. Drill). PITR: WAL в
S3 (v2), point-in-time recovery до секунды.

---

## Drill: приёмочное восстановление из бэкапа (TZ §12.5, «Restore drill»)

Ежеквартал: восстановить PG из бэкапа, проверить данные, поднять сервис.
Скрипт: `scripts/restore_drill.sh`. Сценарий:
демо-данные → бэкап (pg_dump, custom) → удаление схемы → reconstruct →
рестож (pg_restore, schema+data) → перепроверка строк.

Команды:

```bash
# Прогон (локальный стенд, контейнер planner-db-1)
scripts/restore_drill.sh

# Только проверка логики, ничего не менять
scripts/restore_drill.sh --dry-run

# Помочь
scripts/restore_drill.sh --help
```

Ключевые флаги: `--container` (planner-db-1), `--schema` (public),
`--users` (число сидированных), `--non-empty` (перепроверка, 1=по умолч.),
`--log` (куда лог, /tmp/… по умолч.), `--dry-run`.

**Зелёный:** `[ok] drill прошёл без ошибок` в конце лога.
**Красный:** `[die] …` — причина в строке (пустая таблица после рестож, данные
не за loaders и т.п.).

См. также: `.github/workflows/security.yml` (джоба `restore` — по
`workflow_dispatch`, daily-прогон не срабатывает от drm-скрипта).
