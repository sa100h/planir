# t_d9ce48a4 — перепроверка правок `70888b6` (статика Mini App, ревьюер)

**Предмет.** Ветка `planner/t_602d3a3b-1-mini-app-web-dist`, коммит `70888b6` — правки координатора
по обеим находкам ревью `t_0cf6af12`, сделанные после вердикта «НЕ ПРИНЯТО» карты приёмки
`t_01d16aba` на `0bb84509`.

**Метод.** Не чтение кода, а живые прогоны: A/B-воспроизведение блокирующей находки в раскладке
контейнера, сборка образа `podman build` из проверяемого коммита, живой HTTP-прогон сервера,
**вынутого из собранного образа**, плюс гейты `fmt`/`clippy`/`test`/`npm`.
Рабочая площадка — отдельный детач-worktree проверяемого коммита (`.worktrees/t_602d3a3b` не трогался).

```console
$ git log --oneline -1 origin/planner/t_602d3a3b-1-mini-app-web-dist
70888b6 t_602d3a3b: правки по ревью t_0cf6af12 — web-builder собирает фронт (--prefix web), /api и /webhook не подменяются SPA, CI требует ровно 401/403

$ git show --stat 70888b6
 .github/workflows/ci.yml |  9 ++++++---
 Dockerfile               |  6 +++++-
 src/http/static_files.rs | 41 ++++++++++++++++++++++++++++++++++++++++-
 3 files changed, 51 insertions(+), 5 deletions(-)
```

Локальная ветка и `origin` совпадают по HEAD: проверялось именно то, что лежит на remote.

## 1. Находка 1 (блокирующая, `Dockerfile:51`) — воспроизведена и закрыта

Скрипт A/B (вложение `dockerfile-ab.sh`) повторяет раскладку стадии `web-builder`: `WORKDIR /app`,
`package.json`/`package-lock.json` от `web` скопированы в `/app`, исходники — в `/app/web`,
`npm ci`, затем две команды в **одном и том же** контейнере `node:22-alpine`:

```console
$ bash dockerfile-ab.sh "$PWD/rev-70888b6/web"
=== A) npm run build (cwd=/app), как в 0bb8450 ===
> plannir-miniapp@0.1.0 build
> vite build
vite v8.3.4 building client environment for production...
transforming...
✓ 1 modules transformed.
✗ Build failed in 36ms
error during build:
Build failed with 1 error:

[UNRESOLVED_ENTRY] Cannot resolve entry module index.html.
    at aggregateBindingErrorsIntoJsError (file:///app/node_modules/rolldown/dist/shared/error-Dsqzw0Oa.mjs:49:18)
    ...
exit=1
total 16
drwxr-xr-x    3 root     root          4096 Oct 15 12:49 .
drwxr-xr-x    6 root     root          4096 Oct 15 12:50 ..
(web/dist/assets — пусто: сборки нет)

=== B) npm --prefix web run build, как в 70888b6 ===
> plannir-miniapp@0.1.0 build
> vite build
vite v8.3.4 building client environment for production...
✓ 157 modules transformed.
rendering chunks...
computing gzip size...
dist/index.html                  1.41 kB │ gzip:  0.85 kB
dist/assets/index-BNn6JcAe.css   4.69 kB │ gzip:  1.49 kB
dist/assets/index-2Qvz7Kwp.js   98.09 kB │ gzip: 29.28 kB

✓ built in 712ms
exit=0
/app/web/dist:
-rw-r--r--    1 root     root          1419 Oct 15 12:50 index.html
/app/web/dist/assets: (index-2Qvz7Kwp.js, index-BNn6JcAe.css)
```

То есть старая команда валится ровно с `[UNRESOLVED_ENTRY]` (причина — `WORKDIR /app`, а vite считает
корнем cwd), новая собирает 157 модулей и создаёт `web/dist`. Находка 1 закрыта: причина названа
верно, правка — то, что лечит.

## 2. Живая сборка образа из `70888b6` (`podman build`)

```console
$ podman build --tag planner-rev:70888b6 .
[2/4] STEP 6/6: RUN npm --prefix web run build

> plannir-miniapp@0.1.0 build
> vite build
✓ 157 modules transformed.
dist/index.html                  1.41 kB │ gzip:  0.85 kB
dist/assets/index-BNn6JcAe.css   4.69 kB │ gzip:  1.49 kB
dist/assets/index-2Qvz7Kwp.js   98.09 kB │ gzip: 29.28 kB
✓ built in 750ms
--> a8ba1526ead9
[4/4] STEP 6/12: COPY --from=web-builder /app/web/dist ./web/dist
--> 337e861b2ec0
[4/4] STEP 7/12: RUN set -e; v="$(/app/server --version)"; case "$v" in ...
бинарник живой: plannir 0.1.0; server 31641968 Б, jobs 28429472 Б
[4/4] STEP 12/12: ENTRYPOINT ["/app/server"]
[4/4] COMMIT planner-rev:70888b6
Successfully tagged localhost/planner-rev:70888b6
6915377ae2e2254303c092221655f275f39f9597a243285c52646cba6960e1f1
```

Сборка прошла целиком (код 0), стадия `web-builder` зелёная, страховка `cargo-chef` из образа не
сработала: `/app/server` — настоящий бинарник `plannir 0.1.0` на 31.6 МБ.

## 3. Пункт 6 прошлой приёмки: `web/dist` действительно в образе

```console
$ podman run --rm --entrypoint /bin/sh planner-rev:70888b6 -c 'ls -laR /app/web/dist; sha256sum /app/web/dist/index.html /app/web/dist/assets/*'
/app/web/dist:
-rw-r--r-- 1 root root 1419 Oct 15 12:27 index.html
/app/web/dist/assets:
-rw-r--r-- 1 root root 98094 Oct 15 12:27 index-2Qvz7Kwp.js
-rw-r--r-- 1 root root  4696 Oct 15 12:27 index-BNn6JcAe.css
c9f2b6e296626cd4976c3b36e6aa6624ae8a4c7bf4df5e114f4279c1318bc87a  /app/web/dist/index.html
bf7a1ed020de9a709c0159ae9ed0a8a79d55a1d88b3015f6e7f08cbdababd9ba  /app/web/dist/assets/index-2Qvz7Kwp.js
92e18a3d6b2a1f1663e4d6d4d02de5412c146e0d6675e2b1d42d471c98fd8483  /app/web/dist/assets/index-BNn6JcAe.css

$ sha256sum rev-70888b6/web/dist/index.html rev-70888b6/web/dist/assets/*      # локальная сборка тех же исходников
c9f2b6e296626cd4976c3b36e6aa6624ae8a4c7bf4df5e114f4279c1318bc87a  …/web/dist/index.html
bf7a1ed020de9a709c0159ae9ed0a8a79d55a1d88b3015f6e7f08cbdababd9ba  …/web/dist/assets/index-2Qvz7Kwp.js
92e18a3d6b2a1f1663e4d6d4d02de5412c146e0d6675e2b1d42d471c98fd8483  …/web/dist/assets/index-BNn6JcAe.css
```

Хэши совпали до байта: в образе лежит та же сборка Vite, что получается из исходников ветки, а не
пустой каталог и не чужая статика. `id="app"` в `index.html` есть (проверка шага CI).

## 4. Находки 3 и 4 — живой HTTP на бинарнике ИЗ ОБРАЗА

Бинарник и статика вынуты из собранного образа (`podman cp`), запущены на хосте
(`DATABASE_URL`/`REDIS_URL`/`TELEGRAM_BOT_TOKEN` — как в env джобы `stand`, `BIND_ADDR=127.0.0.1:18081`).
`curl` на этой машине запрещён, поэтому запросы — через `http.client` (`probe_static.py`, вложение).

```console
$ python3 probe_static.py ./img/server "$PWD/img/web-dist" "$PWD/probe"
бинарник: ./img/server
=== ЗАПУСК 1: STATIC_DIR=…/img/web-dist ===
  сервер поднялся (pid 530692)
  OK   GET /: получено 200, ожидалось 200
  OK   GET /some/route (SPA, без расширения): получено 200, ожидалось 200
  OK   GET /нет-такого.js: получено 404, ожидалось 404
  OK   GET /api/v1/me без подписи: получено 401, ожидалось 401/403
  OK   GET /api/v1/нет-такой-ручки (неразобранный путь API): получено 404, ожидалось 404
  OK   GET /api (сам префикс): получено 404, ожидалось 404
  OK   GET /api/ (префикс со слэшем): получено 404, ожидалось 404
  OK   GET /webhook/0123456789ab (webhook не смонтирован): получено 404, ожидалось 404
  OK   GET /webhook (сам префикс): получено 404, ожидалось 404
  OK   GET /webhookish (граница префикса — экран): получено 200, ожидалось 200
  OK   GET /api-docs (граница префикса — экран): получено 200, ожидалось 200
  OK   GET /assets/index-2Qvz7Kwp.js: получено 200, ожидалось 200
  OK   Content-Type бандла: 'text/javascript' (ожидалось *javascript*)
  OK   POST /неразобранный-путь: получено 404, ожидалось 404
=== ЗАПУСК 2: STATIC_DIR=/nonexistent ===
  сервер поднялся (pid 530703)
  OK   GET / с пустым каталогом статики: получено 404, ожидалось 404
  OK   GET /healthz с пустым каталогом статики: получено 200, ожидалось 200
  OK   WARN в логе о ненайденном каталоге:
      {"level":"warn","message":"static: каталог статики не найден — `/` и пути Mini App отдадут 404","static_dir":"/nonexistent","target":"plannir::http::static_files","timestamp":"2026-10-15T12:42:25.154821257+00:00"}
=== ИТОГ ===
все проверки прошли
probe exit=0
```

Что это доказывает по пунктам:

- находки 3 и 4 закрыты: неразобранный путь под `/api` (`/api/v1/нет-такой-ручки`, `/api`, `/api/`)
  и под `/webhook` (`/webhook/0123456789ab`, `/webhook`) теперь отдают `404`, а не `200 text/html`
  с `index.html`. Проверено на четырёх формах пути, включая точный префикс и слэш на конце;
- границы префикса работают: `/webhookish` и `/api-docs` остаются экранами (`200`, `index.html`),
  то есть `is_server_owned` не съедает соседние имена;
- прежние критерии не сломаны: `/` и `/some/route` — `200` с `index.html`, `/нет-такого.js` — `404`
  без подмены, бандл — `text/javascript`, `POST` на неразобранный путь — `404` (не `405`),
  пустой `STATIC_DIR` — `404` + один WARN, сервер при этом поднимается.

## 5. Находка 5 — шаг CI требует ровно `401|403`

```console
$ python3 -c "import yaml; d=yaml.safe_load(open('.github/workflows/ci.yml')); print('YAML ok, jobs:', list(d['jobs']))"
YAML ok, jobs: ['fmt', 'clippy', 'test', 'audit', 'deny', 'web', 'build-release', 'stand']
```

Логика самого блока (строки 321–327 в `70888b6`) прогнана отдельно от GitHub с подставными кодами
(вложение `ci-api-case-dryrun.sh`):

```console
$ bash ci-api-case-dryrun.sh
Ожидаемые успешные коды:
  GET /api/v1/me без подписи: HTTP 401 -> принято
  GET /api/v1/me без подписи: HTTP 403 -> принято
  итог по 401/403: FAILED=0
Коды, которые шаг обязан отвергнуть:
  ФЕЙЛ: GET /api/v1/me без подписи вернул 200, ожидались 401/403
  ФЕЙЛ: GET /api/v1/me без подписи вернул 302, ожидались 401/403
  ФЕЙЛ: GET /api/v1/me без подписи вернул 404, ожидались 401/403
  ФЕЙЛ: GET /api/v1/me без подписи вернул 500, ожидались 401/403
```

Живой код на бинарнике из образа — `401` (см. §4), то есть шаг на этом стенде зелёный по существу.
Оговорка: сам GitHub-прогон CI на `70888b6` **не зелёный**, и причина не в коде —

```console
$ sed -n '1490,1520p' ~/actions-runner/_diag/Worker_20261015-061116-utc.log
ERR  ActionManager] /usr/bin/tar: …/src: Cannot mkdir: No space left on device
ERR  JobRunner] Job initialize failed.
     …  System.IO.IOException: No space left on device : '/home/dev/actions-runner/_diag/Worker_20261015-061116-utc.log'
```

Прогон 06:08–06:11 UTC на `70888b6`: `clippy` и две джобы `security.yml` завершились `Succeeded`,
а `fmt`, `audit`, `web`, `deny` вообще не стартовали («Job initialize failed», диск был забит под
ноль). Перезапуск CI на ветке — за координатором (диск с тех пор освобождён).

## 6. Гейты

```console
$ cargo fmt --check
fmt exit=0

$ CARGO_TARGET_DIR=/home/dev/projects/planner/target cargo clippy --all-targets --locked -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 43.44s
warning: the following packages contain code that will be rejected by a future version of Rust: proc-macro-error2 v2.0.1
clippy exit=0

$ CARGO_TARGET_DIR=/home/dev/projects/planner/target DATABASE_URL="postgres:///planner?host=/var/run/postgresql&user=planner" REDIS_URL="redis://127.0.0.1:6379" cargo test --workspace --locked
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.64s   # tests/webhook_security.rs
   Doc-tests plannir
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
TEST_EXIT=0
$ # суммы по журналу прогона: наборов 33 + doc-tests, тестов пройдено 453, провалов 0, ignored 0, «[пропуск]» 0

$ npm --prefix web ci --prefer-offline --no-fund --no-audit
added 34 packages in 2s
$ npm --prefix web test
ℹ tests 38
ℹ pass 38
ℹ fail 0
$ npm --prefix web run build
✓ 157 modules transformed.
dist/index.html                  1.41 kB │ gzip:  0.85 kB
dist/assets/index-BNn6JcAe.css   4.69 kB │ gzip:  1.49 kB
dist/assets/index-2Qvz7Kwp.js   98.09 kB │ gzip: 29.28 kB
✓ built in 810ms
exit=0
```

Отдельно отмечу: `tests/webhook_security.rs` (11 тестов, среди них
`webhook_is_not_mounted_without_configuration` и `only_the_hidden_path_is_accepted`) — зелёный,
то есть правка `is_server_owned` не вернула регрессию `405` вместо `404`, которую ловили на прошлой
приёмке.

## 7. Вердикт

**Правки `70888b6` подтверждены по всем трём пунктам, каждый — живым прогоном, а не чтением диффы:**

| Пункт | Проверка | Итог |
| --- | --- | --- |
| 1. `Dockerfile:51` → `npm --prefix web run build` | A/B в раскладке контейнера + полная сборка образа | закрыт: старая команда `[UNRESOLVED_ENTRY]` exit 1, новая — 157 модулей, `dist` собран |
| 2. SPA-фолбэк не подменяет `/api…` и `/webhook…` | прогон §4 на бинарнике из образа | закрыт: 4 формы серверных путей → `404`, границы (`/webhookish`, `/api-docs`) → `200` |
| 3. шаг CI требует ровно `401/403` | YAML + изолированный прогон блока + живой `401` | закрыт логически и по существу; зелёный CI-прогон на ветке — отдельное действие |
| Пункт 6 прошлой приёмки (`web/dist` в образе) | `ls`/`sha256` из собранного образа | закрыт: хэши совпали с локальной сборкой ветки |

**Что осталось человеку (не блокирует правки, но должно быть в вердикте):**

- **Находка 2 ревью `t_0cf6af12` открыта.** CSP и гигиенические заголовки на статике Mini App
  по-прежнему не отдаёт никто: в `deploy/Caddyfile` директивы `header` нет (файл — только
  `reverse_proxy app:8080`, 16 строк), заголовки объявлены лишь в dev-сервере
  (`web/vite.config.js:54-56`) и описаны в `web/CSP.md:26-27,65`. Решение (заголовки в роутере или
  в Caddy) — за человеком, как и указано в карте.
- **Комментарий `src/config.rs:117`** («ту же статику отдаёт Caddy в проде, deploy/Caddyfile»)
  остался неточным — он ждёт того же решения.
- **CI на ветке надо перезапустить**: прогон 06:08–06:11 UTC красный из-за `No space left on device`,
  четыре джобы не стартовали вовсе. Диск с тех пор освобождён (на момент проверки свободно 14–25 ГБ).

## 8. Ограничения проверки

- **Контейнер как HTTP-сервис не запускался.** Итоговый образ — `USER planner`, а локальный PostgreSQL
  слушает сокет с peer-аутентификацией; роль `planner` в кластере не заведена, пароля для `host`-доступа
  нет. Чтобы не менять настройки общей базы, живой прогон сделан на бинарнике и статике, **вынутых из
  собранного образа** (glibc хоста 2.43 ≥ trixie 2.41, бинарник запускается родным). То есть проверены
  именно артефакты образа, но не запуск `podman run` под непривилегированным пользователем.
- **Часть находки про подмену проверена на живом сервере, но не на GitHub-раннере**: прогон CI на
  ветке красный по инфраструктурной причине (см. §5), поэтому шаг «Статика Mini App отдаётся сервером»
  пока не имеет зелёной отметки именно в Actions.
- Прогон CI другого проекта на раннере шёл параллельно (ветка `t_fccc9a51`), нагрузка на ноду была
  общей — на вердикт это не влияет, гейты выше сняты с `exit=0`.

## 9. Как воспроизвести

Вложения карты: `probe_static.py` (живой прогон), `dockerfile-ab.sh` (A/B находки 1),
`ci-api-case-dryrun.sh` (логика шага CI), `probe-run.log` (полный вывод пробы).
Полные сырые журналы (`podman-build.log` 29 КБ, `cargo-test.log` 53 КБ) лежат в scratch-каталоге
прогона и после его уборки не сохранятся — их ключевые фрагменты приведены выше дословно, включая
строку `Successfully tagged`, строку страховки `бинарник живой: plannir 0.1.0`, `TEST_EXIT=0`
и нулевое число `[пропуск]`.

```bash
git worktree add --detach /tmp/rev-70888b6 70888b6 && cd /tmp/rev-70888b6
podman build --tag planner-rev:70888b6 .
podman create --name rev7 planner-rev:70888b6
podman cp rev7:/app/server /tmp/img/server && podman cp rev7:/app/web/dist /tmp/img/web-dist
podman rm rev7
BASE_ENV='DATABASE_URL=postgres:///planner?host=/var/run/postgresql&user=planner REDIS_URL=redis://127.0.0.1:6379 TELEGRAM_BOT_TOKEN=123456:TEST-FIXTURE-TOKEN'
env $BASE_ENV python3 probe_static.py /tmp/img/server /tmp/img/web-dist /tmp/probe
CARGO_TARGET_DIR=/home/dev/projects/planner/target cargo test --workspace --locked
```
