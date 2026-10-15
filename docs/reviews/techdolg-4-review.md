# Ревью Техдолг-4/6 · стенд и сервис `jobs` (карта t_c129bb2d, исполнитель @ornith-agent)

Рецензент: reviewer-remote · карта `t_341c7a46` · 2026-10-15 UTC
Проверял ветку `planner/t_c129bb2d-4-6-database_url-app-jobs`, HEAD `1a4b2338c3d9033c5c42cbbf8d24040f2df4b989`
(это WIP-коммит сторожа поверх `a639128`, о котором пишет отчёт; состав против `main` от этого не меняется — см. проверку 1).
Стенд поднимал сам, с нуля, в `/tmp/rev-techdolg4` (свежий worktree).

## ВЕРДИКТ: ПРИНЯТО

Блокирующих находок нет. Пять критериев карты исполнителя проверены живыми прогонами и
воспроизводятся; четыре не блокирующие находки — про отчёт, про чтение логов в этом окружении
и про форму команд (см. ниже). Все находки укладываются в правку отчёта/одну строку compose,
правок кода не требуют.

## Таблица проверок

| # | Проверка | Команда | Вывод | Итог |
|---|----------|---------|-------|------|
| 1 | Состав диффа карты (не должно быть `src/**`, `Dockerfile`, `.github/**`) | `git diff --name-status origin/main planner/t_c129bb2d-4-6-database_url-app-jobs` | `M deploy/compose.yaml`, `A docs/tasks/t_c129bb2d.md` | ✅ только эти два файла |
| 1b | Файлы «чужих» карт в диффе — следствие старой базы, а не откат/дублирование | `git diff --stat $(git merge-base origin/main HEAD) HEAD` → 19 файлов; `git diff origin/main HEAD` → 2 файла | содержимое совпадает с `main` побайтно (нулевой остаточный дифф) | ✅ конфликта при мерже нет |
| 2 | Манифест стенда валиден (та же команда, что в CI-джобе `stand`) | `podman-compose -f deploy/compose.yaml config -q` | пусто, `exit 0` | ✅ |
| 3 | Развёртывание с нуля: `down` → `up -d` | `podman-compose -f compose.yaml down` (exit 0, `deploy_*` не осталось) → `up -d` | `db`/`redis`/`whisper`/`caldav` Up (healthy), `migrate` **Exited (0)**, `app` и `jobs` Up | ✅ (см. находку 4 про `up -d` без списка сервисов) |
| 3b | Готовность приложения | `GET http://app:8080/readyz` изнутри сети стенда (python3 в контейнере `caldav`; `curl` в этом окружении запрещён политикой) | `/readyz 200 {"status":"ready"}` | ✅ |
| 4 | Очередь разбирается **моей** пробой | `INSERT INTO jobs (kind,payload,scheduled_at) VALUES ('calendar.sync','{"job_id":"probe:rev-t_341c7a46",…}'::jsonb, now()) RETURNING id,kind,status,attempts;` → `id=6, pending, attempts=0`; через 12 с — `SELECT … WHERE payload->>'job_id'='probe:rev-t_341c7a46'` | `6 | calendar.sync | done | 1 |` (`last_error` пуст) | ✅ строка не осталась `pending` |
| 4b | Строка обработки из `podman logs deploy_jobs_1` | `podman logs deploy_jobs_1 | wc -c` | `0` — но и у `db`/`redis`/`caldav` тоже `0`: `LogConfig.Type=journald`, чтение логов через `podman logs` в этом окружении не работает вовсе | ⚠️ находка 2 |
| 5 | Нет буквальных `***` в файле | `grep -n 'planner:\*\*\*' deploy/compose.yaml` | пусто, `exit 1` | ✅ |
| 5b | `DATABASE_URL` у `app` той же формы, что у `migrate` | `podman inspect deploy_app_1/deploy_migrate_1 --format '{{range .Config.Env}}…'` | у обоих `DATABASE_URL=postgres://db:5432/planner?user=planner&password=planner` | ✅ |
| 6 | Единый якорь окружения `app`+`jobs`, ключевые переменные | diff `Config.Env` двух контейнеров | 24 ключа, **дифф пуст** (`app` == `jobs`); есть `DATABASE_URL`, `REDIS_URL`, `S3_ENDPOINT_URL/REGION/BUCKET`, `TELEGRAM_BOT_TOKEN`, `PII_SALT`; секретов нет — только dev-заглушки и `${…}`-подстановки; `ADMIN_TG_ID`/`ADMIN_TELEGRAM_IDS` отсутствуют | ✅ |
| 7 | Повторный цикл идемпотентен | `down` (exit 0) → `up -d app jobs` → `ps` | `migrate` снова **Exited (0)**, `app`/`jobs` снова Up, `/readyz` снова `200 {"status":"ready"}` | ✅ (прогон очереди во втором цикле — см. «чего не смог проверить») |
| 8 | Ужесточение у `jobs` то же, что у `app` | `podman inspect <c> --format 'User=… RO=… CapDrop=… SecOpt=… Tmpfs=…'` | у обоих: `User=1001:1001`, `RO=true`, `SecOpt=[no-new-privileges]`, `Tmpfs=map[/tmp:size=16m,mode=1777,…]`, `Restart=unless-stopped`, `CapDrop=[CAP_CHOWN CAP_DAC_OVERRIDE CAP_FOWNER CAP_FSETID CAP_KILL CAP_NET_BIND_SERVICE CAP_SETFCAP CAP_SETGID CAP_SETPCAP CAP_SETUID CAP_SYS_CHROOT]` | ✅ |
| 8b | Что список `CapDrop` — это и есть `cap_drop: [ALL]` в терминах podman | A/B: `podman create --cap-drop=all …` → `CapDrop=[те же 11]`; без флага → `CapDrop=[]`; `podman exec deploy_jobs_1 grep Cap /proc/1/status` | `CapInh/CapPrm/CapEff/CapBnd = 0000000000000000` — у процесса нет ни одной capability | ✅ эквивалент `[ALL]` доказан, а не заявлен |

## Находки

**1. Отчёт приводит команду, вывод которой не воспроизводится (не блокирующая).**
`docs/tasks/t_c129bb2d.md:113-117` — в разделе «Delta vs merge-base» подставлено
`git diff --stat 4a502fb..HEAD` → «`deploy/compose.yaml | 153 +++`». Фактически **эта** команда даёт 19 файлов
(`git diff --name-status 4a502fb..HEAD`: `.github/workflows/ci.yml`, `Cargo.toml/lock`, `Dockerfile`,
`src/config.rs`, `src/http/mod.rs`, `src/http/static_files.rs`, `web/**`, семь `docs/**`). Верная проверка —
`git diff origin/main..HEAD` (2 файла), и именно она соответствует критерию карты. Там же объяснение перепутано
направлением: «остальные правки в `origin/main..HEAD`» — эти файлы едут в `merge-base..HEAD`, а к текущему
`main` они побайтно равны (проверено: остаточный дифф нулевой). Содержательно вывод отчёта верен, но команда и её
вывод — нет; правка косметическая, годится той же веткой.
Заодно: в отчёте остались чужие куски текста («Гетт CI (`config -q`)Passes exit 0», «промога», «к" БД рабочая»,
обрыв предложения про Telegram API) — при вычитке убрать, иначе приёмка будет спотыкаться.

**2. Пустой `podman logs` — свойство окружения, а не «воркер не логирует» (не блокирующая, важна для приёмки).**
Отчёт (`docs/tasks/t_c129bb2d.md:132-134`) делает вывод «jobs не выводит строки обработки — воркер отработал
без логов». Замер: `podman logs` возвращает **0 байт у всех** контейнеров стенда — `deploy_db_1`,
`deploy_redis_1`, `deploy_caldav_1` (они безусловно пишут в stdout), `deploy_app_1`, `deploy_jobs_1`,
`deploy_migrate_1`. Причина — драйвер логирования: `podman inspect deploy_jobs_1 --format '{{.HostConfig.LogConfig.Type}}'`
→ `journald`, и чтение через `podman logs` в этой среде не отдаёт ничего. Сами строки в образе есть:
`podman cp deploy_jobs_1:/app/jobs /tmp/jobs.bin; grep -ac 'задача выполнена' /tmp/jobs.bin` → `2`
(также `реестр обработчиков пуст` → 2, `дренаж завершён` → 2; код: `src/jobs/worker.rs:252`, `:161`, `:211`).
Следствие: критерий карты «строка про обработку из `podman logs <jobs>`» в этом окружении недостижим по среде,
и приёмщик не должен считать это дефектом исполнителя. Варианты (решение за координатором, механика — за агентом):
(а) в приёмке заменить лог-критерий состоянием строки в БД (как сделано здесь); (б) добавить в compose `logging:
driver: k8s-file` для `app`/`jobs` — тогда `podman logs` заработает, но это ещё одна правка compose и новый раунд.

**3. Критерий `curl -s http://localhost:8080/readyz` на хосте невоспроизводим — и не только «порт занят» (не блокирующая).**
У сервиса `app` **вообще нет** публикации портов (в `deploy/compose.yaml` у `app`/`jobs` нет `ports`;
`podman-compose ps` показывает `8080/tcp` без маппинга), поэтому с хоста `/readyz` приложения недостижим даже
на свободном порту. На `127.0.0.1:8080` сидит чужой сервис (`ss -ltnp` → `python pid=1683`), и проба даёт
`404 NOT FOUND` от SearXNG. Отчёт (`:78-82`) оба факта упоминает, но подаёт их как «порт занят», из-за чего
приёмщик почти наверняка повторит 404. Рекомендация: в отчёте сформулировать прямо — «наружу порт не публикуется
by design; проверка готовности — изнутри сети», и в приёмке использовать ту же форму проверки.

**4. `podman-compose -f deploy/compose.yaml up -d` без списка сервисов не доводит стенд до рабочего состояния в этом окружении (не блокирующая, про среду).**
Дважды: процесс `up -d` доходил до `db`/`redis`/`whisper`/`caldav`/`migrate` и оставлял `app`/`jobs` в статусе
`Created`, не завершаясь (первый прогон — >420 с, второй — >4 мин; `up` пришлось снимать). Добивание
`up -d app jobs` сразу даёт `Up`. Причина — `minio`/`minio-setup`: `podman pull docker.io/minio/minio:latest` →
`requested access to the resource is denied` (в `up`-логе обе попытки), и podman-compose спотыкается на этом
сервисе. Исполнитель это уже описал (`:127-131`) и обошёл списком сервисов. В CI не проявляется: джоба `stand`
гоняет только `config -q`. Заносить в правки не нужно, но приёмке важно повторять ту же форму команды.

**Контекст без находки.** Верхний коммит ветки `1a4b233` — автоснимок сторожа, который добавляет 17 файлов
других карт (следствие старой базы `4a502fb`); против текущего `main` остаточный дифф нулевой (проверка 1b),
к файлам карты они не относятся.

## Чего не смог проверить

- **Строку обработки из `podman logs`** — недостижимо в этом окружении (находка 2).
- **Разбор очереди во втором цикле `down`→`up`** — повторная проба с тем же `job_id` отвергнута констрейнтом
  `jobs_unique_uid (kind, uidemp)`; состояние первой пробы (id=6 → `done`, attempts=1) пережило `down`/`up`,
  готовность и порядок запуска второго цикла подтверждены. Приёмке: взять свежий `job_id`.
- **Джобу `stand` в реальном CI** — `gh` нет, раннер не поднимал; локально прогнал ровно ту же команду (`config -q`).
- **Поведение `app` при реальной записи в S3** — `minio` в стенде не поднимается (registry denies), затронута ли
  этим работоспособность сценариев с аудио — вне объёма карты и не проверялось.
