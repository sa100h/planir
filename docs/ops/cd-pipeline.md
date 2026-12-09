# CD-пайплайн (деплой) «Планир» — безопасная схема и инструкция

> Статус: **рекомендации + готовая схема**, не готовые workflow.
> Что уже есть в репо (P9-T1): `.github/workflows/deploy.yml` — ручной запуск
> (`workflow_dispatch` с тегом), сборка образа, валидация прод-compose, push в
> реестр по тегу, печать digest. **Запуск на прод-хост остаётся ручным** —
> у GitHub-раннера нет доступа к прод-хосту. Эта инструкция — как это сделать
> безопасно, включая вариант с автоматизацией.

## 0. Главная идея

CD для этого проекта — **не «push в main = deploy»**. Самый безопасный вариант,
согласованный с ТЗ (ручное подтверждение деплоя) и текущим состоянием репо:

```
CI (зелёный прогон)  →  deploy.yml (ручной, environment: production)
                     →  образ в реестре по тегу + digest
                     →  оператор подставляет digest в deploy/prod/compose.yaml
                     →  оператор запускает migrate + up -d + проверка
```

Три опасности, от которых защищается эта схема:
1. **Изменяемость тега** — тег выступает ссылкой, digest — её содержимым. Деплой
   по digest, не по тегу.
2. **Автодеплой без человека** — пускать не надо: критерии приёмки ЖИВОГО
   деплоя (санити-чек, откат) мерить руками и ставить gate на `environment`.
3. **Секреты на раннере** — раннер стоит на стенде, где есть живая БД и Redis.
   Никаких секретов прод-хоста на нём нет и быть не должно.

## 1. Что уже сделано (проверить перед настройкой CD)

- `deploy.yml` — workflow ручного деплоя образа:
  - `workflow_dispatch` с тегом (например `0.1.0`);
  - `environment: production` и `permissions: contents: read`;
  - джоба собирает образ, проверяет `deploy/prod/compose.yaml` в обоих профилях
    (`config` без секретов — placeholder-значения), логинится в реестр через
    секреты репозитория `REGISTRY_USER`/`REGISTRY_TOKEN` и пушит по тегу;
  - печатает digest digest-строку для compose в summary.
- `production` environment — в настройках репозитория (Settings → Environments →
  production) должен быть **required reviewers** (минимум один человек). Без
  подтверждения джоба не начнётся. `required reviewers` — единственный gate
  на автомате.
- `deploy/prod/compose.yaml` — все образы зафиксированы по `@sha256:PLACEHOLDER_DIGEST_*`
  (заглушки, их подставляет оператор, см. §3).
- `docs/ops/deploy.md` — пошаговый ручной деплой (секреты, digest, миграции до
  app, webhook, проверка, откат).

## 2. Безопасность: карта рисков и правила

| Риск | Решение |
|---|---|
| Раннер (self-hosted, на стенде) читает репо и секреты workflow | Секреты реестра — только в `Settings → Secrets and variables`, не в `.env`, не в workflow. `environment: production` + разрешение на environment. |
| Автоматический деплой при пуше | НЕ ДЕЛАТЬ автодеплой по push. В `deploy.yml` остаться на `workflow_dispatch`. |
| Образ не по digest | В прод-compose — только `image: <repo>/<img>@sha256:<digest>`. Тег — для людей, digest — для запуска. |
| Миграции применены, образ не поднялся (partial deploy) | `migrate` — отдельная одноразовая джоба, `depends_on: postgres`, app стартует только после `service_completed_successfully`. Миграции идемпотентны; откат миграций не делается автоматически (схема совместима вперёд). |
| Секреты в репозитории / в логах | В репо — нет. `PG_URL`/креды — env-файл `/run/planner/app.env` на хосте (`chmod 600`) или systemd credentials. В compose — `${VAR:?…}`, нет значений по умолчанию. |
| Нет проверки после деплоя | Шаблон smoke-проверки (§6 docs/ops/deploy.md): `podman ps`, логи `migrate`/`app`, `/healthz` из внешнего контейнера, `getWebhookInfo`, тестовый алерт. |
| Откат неочевиден | Откат — возврат к digest прошлой версии, не «остановка». §7 docs/ops/deploy.md. |
| Утечка через реестр | Реестр — приватный (или за сетями/firewall), push только из `deploy.yml`, `environment` + reviewers; дайджест фиксируется в compose. |

## 3. Ручной CD — пошаговая инструкция

1. **Подготовить environment `production`** (Settings → Environments):
   required reviewers (≥1), deployment branch — `main`, без автоматических правил
   отказа.
2. **Настройки репозитория**: `Settings → Secrets and variables → Actions` —
   `REGISTRY_USER`, `REGISTRY_TOKEN` (минимальные права на реестр,
   read/write только на `plansrv`). Удалить старые секреты с широким доступом.
3. **CI зелёный на коммите, который выпускаем** — прогнать `ci.yml` и `security.yml`
   (или дождаться прогонов ветки), увидеть `build-release` и `stand` зелёными.
4. **Запустить `deploy.yml`** (`Actions → Deploy image → Run workflow`) с тегом
   `<версия>` — например `0.2.0`. Подождать подтверждения reviewer'а.
5. **Скопировать digest** из summary джобы (строку `image: …@sha256:…`).
6. **На прод-хосте** (`/srv/planner` или смонтированный чекаут, см. docs/vps-deploy.md):
   - подставить digest в `deploy/prod/compose.yaml` (12 ссылок на образы, 10 разных);
   - `git add`/`git commit` — digest в репозитории;
   - `podman-compose -f deploy/prod/compose.yaml run --rm migrate` — миграции ДО старта app;
   - `podman-compose -f deploy/prod/compose.yaml up -d` (+ `--profile monitoring` с мониторингом);
   - проверка §6 docs/ops/deploy.md (healthz, getWebhookInfo, тестовый алерт).
7. **Зарегистрировать webhook** (§5 docs/ops/deploy.md) — если менялись `WEBHOOK_PUBLIC_URL`/`WEBHOOK_SECRET_TOKEN`.
8. **Зафиксировать в журнале/отчёте**: тег, digest, время деплоя, результат `/healthz`, webhook-статус.

## 4. Если хочется частичной автоматизации (опционально)

Автоматизировать можно **плохой** шаг — запуск на хосте — при соблюдении трёх условий:

**4.1. Ключи SSH — в GitHub environment, не в репозитории.**
- `Settings → Environments → production → Deployment secrets`:
  `PROD_SSH_KEY` (приватный ключ, `chmod 600`), `PROD_HOST`, `PROD_USER`.
- Один ключ на один прод-хост, вход в `~/.ssh/authorized_keys` только у этого ключа.
- **Никаких `PasswordAuthentication yes`** на прод-хосте.
- **Ключ — только для деплой-хоста**, без доступа к стенду/БД (`command="..."`
  в authorized_keys с ограничением на `git`/`podman-compose`, если возможна обёртка).

**4.2. Workflow `deploy.yml` расширяет шаг deployment на host:**
```yaml
- name: Deploy (под подтверждением environment)
  env:
    PROD_HOST: ${{ secrets.PROD_HOST }}
    PROD_USER: ${{ secrets.PROD_USER }}
  run: |
    set -euo pipefail
    # SSH с ключа, без интерактива, с таймаутом
    ssh -o StrictHostKeyChecking=accept-new -o ConnectTimeout=15 "$PROD_USER@$PROD_HOST" \
      'cd /srv/planner && git pull && podman-compose -f deploy/prod/compose.yaml run --rm migrate && podman-compose -f deploy/prod/compose.yaml up -d'
```
Ограничения: SSH-ключ должен иметь права **только на этот деплой**, не на shell.
Сборка и push образа остаются в CI.

**4.3. Откат остаётся ручным.**
`git revert` digest в compose.yaml + `up -d --force-recreate app jobs` вручную.
Авто-откат по healthcheck — **не автоматизировать**: аварийный перезапуск в
production — отдельное решение оператора.

## 5. Чего НЕ делать

- Не ставить деплой по push в `main` (нет manual gate, нет digest-дисциплины).
- Не хранить прод-секреты в GitHub Actions secrets (`PG_URL`, `MINIO_ROOT_PASSWORD`):
  workflow `deploy.yml` не должен их видеть — только реестр.
- Не переиспользовать раннер-секреты репозитория на прод-хосте.
- Не запускать `migrate` автоматически без проверки, что миграции аддитивны.
- Не отдавать SSH-ключ всем job'ам: только под `environment: production`.

## 6. Что уже закрыто / что требует работы

| Задача | Состояние |
|---|---|
| Сборка по тегу и push в реестр | готово (deploy.yml) |
| `environment: production` + reviewers | настроить в настройках репо |
| Prod-host + SSH | **нет прод-хоста** (P9-T1); инструкция готова, исполнение — после появления хоста |
| Деплой на хост | ручной (§3); автоматизация — §4 |
| Откат | ручной по digest (§7 deploy.md) |
| Санити-check после деплоя | ручной (§6 deploy.md); CI-гейт «/healthz зелёная» — отдельная карта |
