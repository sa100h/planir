# Техдолг-4/6 · стенд и `jobs`: приёмка работы (приёмщик) — карта `t_e7f52d82`

**ВЕРДИКТ: ПРИНЯТО.** Критериев карты — 9/9 (п. 4 в логовой части — контрольным
контейнером с читаемым драйвером, см. «Расхождения» № 3). Находок ревьюера
`t_341c7a46` подтверждено — 4/4; блокирующих нет. Блокирующих находок приёмки нет.

Принимаемый HEAD — `1a4b2338c3d9033c5c42cbbf8d24040f2df4b989` (ветка
`planner/t_c129bb2d-4-6-database_url-app-jobs`, вершина ветки на origin та же).
Ни исполнителю (`t_c129bb2d`), ни ревьюеру (`t_341c7a46`) не верил: стенд снесён и поднят
мной, все пробы — мои, выводы ниже — из моих команд.

## Условия прогона

| Что | Значение |
|---|---|
| Свежий worktree приёмки | `/tmp/acc-techdolg4` — `git worktree add --detach /tmp/acc-techdolg4 1a4b233` (код ветки исполнителя не правился) |
| Файл стенда под приёмкой | `deploy/compose.yaml`, `sha256=8a28ccd4cdbdbe5fe9b3751a0bcc5165c10126c967574c4f4c548df91ef03b32` (побайтно равен блобу ветки: `git diff --stat HEAD -- deploy/compose.yaml` — пусто) |
| Стенд | `podman-compose 1.5.0` / `podman 5.7.0`, rootless, проект `deploy` |
| Своя проба очереди | `INSERT … job_id='probe:acc-t_e7f52d82'`, `'probe:acc-cycle2'`, `'probe:acc-log-1..3'` — в БД стенда через `podman exec deploy_db_1 psql` |
| Правки в main | не делал; отчёт лежит в ветке карты приёмки `planner/t_e7f52d82-4-6-jobs` |

## Критерии: действие → команда → вывод → итог

| # | Действие | Команда | Вывод | Итог |
|---|----------|---------|-------|------|
| 1а | Дефект БЫЛ в `main` | `git show origin/main:deploy/compose.yaml \| sed -n '28p'` | `DATABASE_URL: postgres://planner:***@db:5432/planner` | ✅ дефект был |
| 1б | Сервиса `jobs` в `main` НЕ было | `git show origin/main:deploy/compose.yaml \| grep -n '^  jobs:'` | пусто (exit 1) | ✅ дефект был |
| 1в | Обе проверки на ветке карты дают обратное | `grep -n 'planner:\*\*\*' deploy/compose.yaml` → пусто; `grep -n '^  jobs:' deploy/compose.yaml` → `139:  jobs:`; `podman-compose … config --services` → `app migrate jobs db redis minio minio-setup whisper caldav` | буквальных `***` в значениях нет (только в комментариях строк 13 и 126), сервис `jobs` есть | ✅ дефект закрыт |
| 2 | Манифест стенда валиден | `podman-compose -f deploy/compose.yaml config -q` | вывод пуст, `exit 0` | ✅ |
| 3а | Своё развёртывание: `down` (без `-v`) | `timeout 150 podman-compose -f deploy/compose.yaml down` | `exit 0`; контейнеров `deploy_*` не осталось (`podman ps -a \| grep '^deploy_'` → пусто); тома сохранены: `deploy_pgdata`, `deploy_whisper-data`, `deploy_caldav-data` | ✅ |
| 3б | Своё развёртывание: `up -d` | `timeout 180 podman-compose -f deploy/compose.yaml up -d` | **`Command exited with non-zero status 124`, `ELAPSED=180.07s`**; `app`/`jobs` остались `Created`, `migrate` `Exited (0)`; в логе — `Error: unable to copy from source docker://minio/minio:latest … requested access to the resource is denied` (и то же для `minio/mc`) | ⚠️ расхождение № 1 (среда) |
| 3в | То же, рабочей формой | `timeout 240 podman-compose -f deploy/compose.yaml up -d app jobs` | `ELAPSED=1.50s`, `exit 0`; `podman-compose ps`: `db`,`redis`,`whisper` Up (healthy), `migrate` **Exited (0)**, `app` и `jobs` **Up** | ✅ п. 3 выполнен |
| 3г | Готовность | `curl` политикой запрещён, порт наружу не публикуется → `GET http://app:8080/readyz` изнутри сети (`python3` в контейнере `caldav`) | `status_code 200`, `body {"status":"ready"}` | ✅ (расхождение № 2) |
| 4а | Очередь разбирается **моей** пробой | `INSERT INTO jobs … '{"job_id":"probe:acc-t_e7f52d82",…}'` → `id=10, pending, attempts=0`; через 15 с `SELECT … WHERE payload->>'job_id'='probe:acc-t_e7f52d82'` | `10 \| calendar.sync \| done \| 1 \| -` (`last_error` пуст) — строка не осталась `pending` | ✅ |
| 4б | Строка обработки из `podman logs <jobs>` | `podman logs deploy_jobs_1 \| wc -c` | `0` — и у `app`, `db`, `redis`, `whisper`, `caldav` тоже `0`; `LogConfig.Type=journald` у всех | ⚠️ расхождение № 3 (среда) |
| 4в | Лог всё же проверен — контрольным контейнером | `podman run -d --name acc-jobs-log --network deploy_planner-net --log-driver k8s-file --user 1001:1001 --entrypoint /app/jobs --env-file <env jobs> <image-id plansrv:local>`; затем 3 свежих пробы `probe:acc-log-1..3` | в `podman logs acc-jobs-log` три строки `{"job_id":"12","kind":"calendar.sync","target":"plannir::jobs::worker","message":"jobs: задача выполнена"}` (для id 12/13/14); в БД те же три строки `done`, `attempts=1`; контрольный контейнер снят (`podman rm -f`) | ✅ строка обработки существует, отсутствие её в логе стенда — свойство драйвера, не воркера |
| 5 | Окружение `jobs` то же, что у `app` | `podman inspect <c> --format '{{range .Config.Env}}{{println .}}{{end}}' \| sort` для обоих + `diff` | 26 ключей у каждого, `diff` пуст (идентичны). В наборе: `DATABASE_URL=postgres://db:5432/planner?user=planner&password=planner`, `REDIS_URL=redis://redis:6379`, `TELEGRAM_BOT_TOKEN=0:localdevtoken`, `PII_SALT=localdev-pii-salt` | ✅ |
| 5б | Секретов в файле нет | `grep -nE '(password\|TOKEN\|SALT\|SECRET)' deploy/compose.yaml`; `git diff --name-only origin/main..HEAD` | только dev-заглушки (`planner/planner`, `planner123456`, `0:localdevtoken`, `0123456789ab`, `localdev-pii-salt`, `localdev-webhook-secret`) и подстановки `${PII_SALT:-…}`, `${STT_API_KEY:-…}`; дифф карты — ровно 2 файла: `deploy/compose.yaml`, `docs/tasks/t_c129bb2d.md` | ✅ |
| 6 | Ужесточение `jobs` не слабее `app` | `podman inspect <c> --format 'User={{.Config.User}} RO={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecOpt={{.HostConfig.SecurityOpt}} Tmpfs={{.HostConfig.Tmpfs}} Restart={{.HostConfig.RestartPolicy.Name}}'` | у обоих одинаково: `User=1001:1001`, `RO=true`, `SecOpt=[no-new-privileges]`, `Tmpfs=map[/tmp:size=16m,mode=1777,…]`, `Restart=unless-stopped`, `CapDrop=[CAP_CHOWN CAP_DAC_OVERRIDE CAP_FOWNER CAP_FSETID CAP_KILL CAP_NET_BIND_SERVICE CAP_SETFCAP CAP_SETGID CAP_SETPCAP CAP_SETUID CAP_SYS_CHROOT]`; различие только целевое: `Entrypoint=[/app/server]` у `app` и `[/app/jobs]` у `jobs` | ✅ |
| 6б | `cap_drop: [ALL]` действительно пуст, а не «в терминах podman» | `podman exec <c> grep Cap /proc/1/status` | у обоих `CapInh/CapPrm/CapEff/CapBnd = 0000000000000000`; `podman exec <c> readlink /proc/1/exe` → `/app/server` и `/app/jobs` | ✅ ни одной capability, воркер — именно `/app/jobs` |
| 7 | Повторный цикл | `down` → `up -d app jobs` → `ps` | `down` exit 0; `up` exit 0; `migrate` снова **Exited (0)**, `app`/`jobs` снова **Up**; `/readyz` снова `200 {"status":"ready"}` | ✅ |
| 7б | Очередь во втором цикле (ревьюер не проверил) | свежий `job_id='probe:acc-cycle2'` после `down`/`up`: `id=16, pending, attempts=0` → через 15 с | `16 \| calendar.sync \| done \| 1 \| -` | ✅ очередь живёт после перезапуска |
| 8 | Состав диффа | `git diff --stat origin/main..1a4b233` | `deploy/compose.yaml \| 153 ++++--`, `docs/tasks/t_c129bb2d.md \| 158 +++`, `2 files changed, 260 insertions(+), 51 deletions(-)` — ровно два файла | ✅ |
| 9 | Находки ревьюера | см. следующий раздел | 4/4 подтверждены | ✅ |

## Расхождения (среда и форма команд — не дефекты исполнителя)

1. **`up -d` без списка сервисов не доводит стенд до рабочего состояния.** Воспроизвёл сам:
   `timeout 180 … up -d` → `exit 124` (`ELAPSED=180.07s`), `app`/`jobs` в `Created`; причина в логе —
   `podman pull docker.io/minio/minio:latest` → `requested access to the resource is denied`
   (образ `minio/mc` — то же). Рабочая форма из критерия 3 в этом окружении —
   `up -d app jobs` (`1.50s`, сразу `Up`). В CI это не проявляется: джоба стенда гоняет только `config -q`.
2. **`curl -s http://localhost:8080/readyz` с хоста недостижим by design.** У `app` и `jobs` нет
   секции `ports` (`podman-compose ps` — `8080/tcp` без маппинга), а `127.0.0.1:8080` на хосте
   держит чужой процесс: `ss -ltnp` → `users:(("python",pid=1683,fd=12))`. Готовность проверена
   изнутри сети стенда (`http://app:8080/readyz` → `200 {"status":"ready"}`), `curl` не использовал —
   запрещён политикой окружения.
3. **`podman logs` пуст у всех контейнеров стенда** (`0` байт у `app`, `jobs`, `db`, `redis`,
   `whisper`, `caldav`; `LogConfig.Type=journald`), поэтому буквальный лог-критерий карты (п. 4)
   в стенде недостижим. Проверено двумя независимыми способами: строки в бинаре образа
   (`podman cp deploy_jobs_1:/app/jobs /tmp/acc_jobs.bin`; `grep -ac 'задача выполнена'` → `2`,
   `'реестр обработчиков пуст'` → `2`, `'дренаж завершён'` → `2`; код — `src/jobs/worker.rs:252`,
   `:161`, `:211`) и живым контрольным контейнером с драйвером `k8s-file` (п. 4в таблицы), в логе
   которого три строки `jobs: задача выполнена` по моим пробам. Вывод отчёта исполнителя
   («воркер отработал без логов») неверен — логирует, лог просто не читается в этой среде.
4. **`down` + `up -d app jobs` не возвращает `caldav`.** После второго цикла `podman ps -a` показал
   `db`, `redis`, `whisper`, `migrate`, `jobs`, `app` — без `caldav` (он не `depends_on` для
   `app`/`jobs`). Добрал `up -d app jobs caldav` (exit 0). Итоговое состояние стенда ниже.
   Приёмке на будущее: либо полный список сервисов, либо отдельный `up -d caldav`.
5. **Дифф карты к main чист, а к `merge-base` — 19 файлов.** `git diff --stat 4a502fb..1a4b233` →
   `19 files changed, 2635 insertions(+), 66 deletions(-)`; к текущему `main` — 2 файла. Это следствие
   старой базы `4a502fb`, а не откат: файлы `src/**`, `Dockerfile`, `web/**`, `docs/**` в дереве ветки
   побайтно равны `main` (остаточный дифф нулевой), конфликта при мерже нет. Находкой не считаю —
   совпадает с областью приемлемого от координатора.

## Находки ревьюера `t_341c7a46`: подтверждение по каждой

| # | Находка | Подтверждаю? | Чем проверено |
|---|---------|--------------|----------------|
| 1 | Отчёт исполнителя приводит невоспроизводимую команду `git diff --stat 4a502fb..HEAD` → «только `deploy/compose.yaml`»; в отчёте мусорные куски текста | **Да** | `docs/tasks/t_c129bb2d.md:114-117` против фактического вывода той же команды у меня: `19 files changed, 2635 insertions(+), 66 deletions(-)`. Мусор в отчёте есть: `:54` «Гетт CI (`config -q`)Passes exit 0», `:75` «DATABASE接続 к БД рабочая», `:18` «файл промога», `:108` «живые `retention.sweep` из других кард». Косметика отчёта, принята координатором как отдельная правка — вердикт не меняет |
| 2 | Пустой `podman logs` — свойство окружения (`journald`), а не «воркер молчит» | **Да** | `podman logs` = 0 байт у всех 6 контейнеров + `LogConfig.Type=journald`; строки обработчика в бинаре (`grep -ac` → 2); живой контрольный контейнер с `k8s-file` печатает `jobs: задача выполнена` по моим 3 пробам |
| 3 | `curl -s http://localhost:8080/readyz` с хоста невоспроизводим: у `app` нет публикации портов, на `127.0.0.1:8080` — чужой сервис (`python pid=1683`) | **Да** | `podman-compose ps` (`8080/tcp` без маппинга), `ss -ltnp \| grep :8080` → `python pid=1683`; готовность получена изнутри сети → `200 {"status":"ready"}` |
| 4 | `up -d` без списка сервисов не доводит стенд до рабочего состояния из-за `minio`/`minio-setup` (registry denies) | **Да** | Мой прогон: `exit 124` на `timeout 180`, `app`/`jobs` в `Created`, в логе `minio/minio:latest … requested access to the resource is denied` и то же для `minio/mc`; `up -d app jobs` → `1.50s`, `Up` |

## Чего не смог проверить

- **Джобу стенда в реальном CI** — `gh` в окружении нет, раннер не поднимал; локально прогнал ровно
  ту же команду, что в джобе (`config -q`, exit 0), но это не CI.
- **Сценарии с MinIO/S3** — `minio` и `minio-setup` в этом окружении не поднимаются (pull denied),
  поэтому живая запись в S3 не проверялась; карта её и не заявляет.
- **Идемпотентность `migrate` на непустой истории** — проверил только «повторный `down`/`up` даёт
  `Exited (0)`» (два цикла). Прогон по схеме с частично применёнными миграциями не делал.
- **Приёмку на «чистом» стенде без остатков чужих карт** — в `jobs` моего стенда лежат строки
  прошлых проб (`probe:rev-t_341c7a46`, `probe:t_c129bb2d`, `retention:*`); свои выводы я привязывал
  к `payload->>'job_id'` своих проб, поэтому на вердикт это не влияет.

## Состояние стенда после приёмки

`podman-compose -f deploy/compose.yaml ps`: `db` Up (healthy), `redis` Up (healthy),
`whisper` Up (healthy), `caldav` Up, `app` Up, `jobs` Up, `migrate` Exited (0). Тома
`deploy_pgdata` / `deploy_whisper-data` / `deploy_caldav-data` сохранены (`down` без `-v`).
Контрольный контейнер `acc-jobs-log` снят. Деструктивных операций (`down -v`, `system prune`) не делал.
Worktree приёмки `/tmp/acc-techdolg4` оставлен для перепроверки (`git worktree remove /tmp/acc-techdolg4` — по желанию).
