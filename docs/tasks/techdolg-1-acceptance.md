# Приёмка техдолг-1 · статика Mini App (карта `t_01d16aba`, третья роль — приёмщик)

**ВЕРДИКТ: НЕ ПРИНЯТО.** Из восьми пунктов задания полностью выполнены 4 (пункты 2, 3, 5, 8),
частично — 3 (пункт 1: дефект «до» подтвердил по коду, а не измерением; пункт 4: `GET` по
незамонтированному webhook-пути отдаёт `200`, а не `404`; пункт 7: в диффе есть файл вне
объявленного списка), не выполнен 1 (пункт 6).
Блокирующий дефект один: `Dockerfile:51` — стадия `web-builder` не собирает фронт, поэтому
**образ не собирается**, `web/dist` в него не попадает, а джоба `stand` в CI падает на шаге
«Build plansrv image (no push, podman)». Правка — одна строка.

- Принимаемый HEAD: `0bb84509a1002a9f7f4cbfa2ea58378be2842726`
  (`planner/t_602d3a3b-1-mini-app-web-dist`, совпадает с `origin/...`, ahead 0).
- Свежий worktree приёмщика: `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/acc-techdolg1`,
  detached на `0bb8450`. Код исполнителя не правился, в его ветку ничего не пушилось.
- Ни отчёту исполнителя (`docs/tasks/t_602d3a3b.md`), ни отчёту ревьюера
  (`docs/reviews/techdolg-1-review.md`, ветка `planner/t_0cf6af12-1-mini-app @ 41c3fd4`) как
  доказательствам не доверял: все выводы ниже — мой прогон, команды и вывод дословно.

## Таблица: действие → команда → вывод → итог

### Пункт 1. Дефект был и закрыт

| # | Действие | Команда | Вывод | Итог |
|---|---|---|---|---|
| 1.1 | Раздачи статики на `origin/main` нет — по коду | `git show origin/main:src/http/mod.rs \| grep -n "fallback\|static\|ServeDir"` | пусто (ни фолбэка, ни монтирования статики) | OK |
| 1.2 | На `main` нет `STATIC_DIR` | `git show origin/main:src/config.rs \| grep -n "STATIC_DIR\|static_dir"` | пусто | OK |
| 1.3 | На `main` нет стадии сборки фронта и `COPY web/dist` | `git show origin/main:Dockerfile \| grep -n "web-builder\|web/dist\|npm"` | пусто | OK |
| 1.4 | На `main` нет и шага CI про статику | `git show origin/main:.github/workflows/ci.yml \| grep -n "Статика"` | одна строка: `Статика без инлайновых скриптов и dev-ветки` (предсуществующий шаг, не про раздачу) | OK |
| 1.5 | В ветке карты раздача есть | `grep -n "fallback_service\|static_files" src/http/mod.rs` (0bb8450) | `22:pub mod static_files;` и `77:app = app.fallback_service(static_files::route(&state));` | OK |
| 1.6 | На 0bb8450 `GET /` действительно 200 | проба живого сервера (см. 3.1) | `код=200; ct=text/html; id="app"=да` | OK |

**Как подтвердил и чем не подтвердил.** Живую сборку версии «до» не делал: диск ноды 100 %
(на входе свободно 2.4 МБ), а сборка `main` в общий `target/` — это пересборка всех
зависимостей (десятки ГБ). Подтверждение дефекта — по коду, ровно как допускает пункт 1
задания: на `origin/main` нет ни маршрута/фолбэка для `/`, ни `STATIC_DIR`, ни стадии
`web-builder` в `Dockerfile`, ни шага раздачи в CI, поэтому неразобранный путь `GET /`
отдаёт 404 (в `src/http/mod.rs` на `main` нет `fallback_service` — значит, работает
штатный 404 axum). Скажу прямо: это вывод из кода, а не измерение кода «до».

### Пункт 2. Гейты — свой прогон

| # | Действие | Команда | Вывод | Итог |
|---|---|---|---|---|
| 2.1 | Формат | `cargo fmt --check` | `fmt_exit=0` | OK |
| 2.2 | Линты | `cargo clippy --all-targets -- -D warnings` | `clippy_exit=0` | OK |
| 2.3 | Испытания | `cargo test --workspace` | `test_exit=0`, 34 набора: `passed=452 failed=0 ignored=0` | OK — «[пропуск]» ноль |
| 2.4 | Правила зависимостей | `cargo deny check` | `deny_exit=0` | OK |
| 2.5 | Уязвимости | `cargo audit` | `audit_exit=0` | OK |
| 2.6 | Бинарник | `cargo build --bins` | `build_exit=0`; `target/debug/server` 131 637 984 Б (свежий `cargo` подтвердил актуальность — `Finished dev profile in 13.65s`, пересборки не было) | OK |
| 2.7 | Фронт: установка по lock | `npm ci --prefer-offline --no-fund --no-audit` | `npmci_exit=0` | OK |
| 2.8 | Фронт: испытания | `npm test` | `npmtest_exit=0`; `pass 38`, `fail 0`, `cancelled 0`, `skipped 0`, `duration_ms 332` | OK |
| 2.9 | Фронт: сборка | `npm run build` | `npmbuild_exit=0`; `✓ 157 modules transformed`, `✓ built in 311ms`; `dist/index.html` 1419 Б, `dist/assets/index-2Qvz7Kwp.js` 98 094 Б, `index-BNn6JcAe.css` 4696 Б | OK |

Прогон гейтов Rust: `gates/summary.log` (`head=0bb84509a1…`, `date=2026-10-15T06:09:36Z`),
логи шагов — `gates/{fmt,clippy,test,deny,audit,build}.log`. Гейты npm выполнены в `/tmp`
(диск ноды 100 %, `web/node_modules` в рабочей площадке не поместился: `npm ci` там упал с
`npmci_exit=1` по месту, не по коду) — `web/` распакован из `git archive HEAD`, кэш npm
вынесен в `/tmp/npm-cache`; логи `/tmp/acc-npm-{ci,test,build}.log`.

### Пункт 3. Раздача статики своими руками (`STATIC_DIR=web/dist`, порт 18091)

| # | Действие | Команда | Вывод | Итог |
|---|---|---|---|---|
| 3.1 | `GET /` | проба | `код=200; ct=text/html; id="app"=да` (1419 Б) | OK |
| 3.2 | SPA-путь `GET /some/route` | проба | `код=200; id="app"=да` | OK |
| 3.3 | `GET /assets/index-2Qvz7Kwp.js` | проба | `код=200; ct=text/javascript` | OK |
| 3.4 | `GET /%D0%BD%D0%B5%D1%82-…js` (процентное кодирование) | проба | `код=404; id="app"=нет; bytes=0` | OK |
| 3.5 | То же **сырым** UTF-8 путём — ровно как `curl` в CI-шаге | сокет, `GET /<байты UTF-8>.js HTTP/1.1` | `HTTP/1.1 404 Not Found` (и `200 OK` на существующий бандл, `200` на `/<кириллица>` как SPA-путь) | OK — CI-шаг не валится на кодировке пути |

### Пункт 4. API не подменён статикой

| # | Действие | Команда | Вывод | Итог |
|---|---|---|---|---|
| 4.1 | `GET /api/v1/me` без `x-telegram-init-data` | проба | `код=401; id="app"=нет; bytes=93` (JSON `{"error":…"unauthorized"}`) | OK |
| 4.2 | `GET /healthz` | проба | `код=200` | OK |
| 4.3 | `GET /privacy-policy` | проба | `код=200; id="app"=нет; bytes=10674; content-security-policy=ЕСТЬ; x-content-type-options=ЕСТЬ` | OK — страница политики, не `index.html` |
| 4.4 | `POST /webhook` без `WEBHOOK_*` | проба | `код=404; id="app"=нет; bytes=0` | OK |
| 4.5 | `GET /webhook` без `WEBHOOK_*` | проба | `код=200; ct=text/html; id="app"=да; bytes=1419` | **расхождение** — см. находку 4 ревьюера (здесь подтверждена) |

### Пункт 5. Деградация без статики (`STATIC_DIR=/nonexistent`, порт 18092)

| # | Действие | Команда | Вывод | Итог |
|---|---|---|---|---|
| 5.1 | Сервер поднимается | проба | `/healthz` → `200`, `/api/v1/me` → `401` (то есть процесс жив и маршруты работают) | OK |
| 5.2 | `GET /` | проба | `код=404; ct=; id="app"=нет` | OK |
| 5.3 | Предупреждение в логе | `cat acc-log-empty.log` | `{"level":"warn","message":"static: каталог статики не найден — \`/\` и пути Mini App отдадут 404","static_dir":"/nonexistent","target":"plannir::http::static_files"}` | OK |

Полная проба: `acc-probe-full.out`, `acc-log-full.log`; пустой каталог: `acc-log-empty.log`.

### Пункт 6. В образе есть сборка — **НЕ ВЫПОЛНЕН**

| # | Действие | Команда | Вывод | Итог |
|---|---|---|---|---|
| 6.1 | `podman build -t plansrv:acc . --file Dockerfile` | — | **не запускал**: `df -h /` → `/dev/sda1 77G 77G 0 100% /`. Сборка образа — гигабайты слоёв; на 0 байт свободного места она падает с `no space left on device` ещё до конца `cargo chef cook` (тот же эффект уже описан в самом `ci.yml`, шаг «Build plansrv image»). Заменил проверкой условий, по которым падает шаг CI — как и разрешает пункт 6 задания | — |
| 6.2 | Стадия `web-builder` из `Dockerfile:44-51` воспроизведена дословно (`WORKDIR /app`, `COPY web/package.json web/package-lock.json ./`, `COPY web/ ./web/`, затем `RUN npm run build`) | `bash acc-webrepro.sh` (раскладка `/tmp/acc-webrepro2/app`, `node_modules` — из установки по тому же `package-lock.json`, `vite v8.3.4`) | см. ниже | **ФЕЙЛ** |
| 6.3 | Контроль: одна строка правки в той же раскладке | `npm --prefix web run build` | `✓ 157 modules transformed`, `✓ built in 284ms`; появился `/app/web/dist` с `index.html` 1419 Б и `index-2Qvz7Kwp.js` / `index-BNn6JcAe.css` (те же хеши, что в CI-сборке) — `fix_exit=0` | правка подтверждена |
| 6.4 | Шаг CI, который покраснеет | `sed -n '344,375p' .github/workflows/ci.yml` | `- name: Build plansrv image (no push, podman)` → `podman build -t plansrv:ci . --file Dockerfile` (с одним повтором после `podman image prune -f`) | ФЕЙЛ — повод не место, а сама стадия |

Дословный вывод 6.2 (сокращено до сути, полностью — `acc-webrepro.out`):

```
=== раскладка /app (после COPY web/package.json и COPY web/ ./web/) ===
.  ..  node_modules  package-lock.json  package.json  web
--- /app/web ---
.  ..  index.html  privacy.html  src  test  vite.config.js

=== RUN npm run build   (WORKDIR /app) ===
> vite build
vite v8.3.4 building client environment for production...
✓ 1 modules transformed.
✗ Build failed in 25ms
error during build:
Build failed with 1 error:
[UNRESOLVED_ENTRY] Cannot resolve entry module index.html.
build_exit=1
--- /app/dist ---            ls: cannot access 'dist': No such file or directory
--- /app/web/dist ---        ls: cannot access 'web/dist': No such file or directory
```

Почему падает: `web/package.json` объявляет `"build": "vite build"` без корневого каталога,
`WORKDIR /app` (`Dockerfile:45`), а `index.html` и `vite.config.js` лежат в `/app/web/`
(`Dockerfile:50`). Vite считает корнем `cwd=/app`, там точки входа нет. Следствие —
`Dockerfile:115` `COPY --from=web-builder /app/web/dist ./web/dist` не найдёт каталог, и
**образ не соберётся вообще**. Критерий «в образе действительно есть `web/dist`» не выполнен.
Правка: `Dockerfile:51` → `RUN npm --prefix web run build` (контроль 6.3 это подтверждает).

### Пункт 7. Состав диффа

`git diff --name-status origin/main...0bb8450`:

```
M  .github/workflows/ci.yml      M  Cargo.lock        M  Cargo.toml        M  Dockerfile
A  docs/tasks/t_602d3a3b.md      M  src/config.rs     M  src/http/mod.rs
A  src/http/static_files.rs
```

- В списке карты (`src/config.rs`, `src/http/mod.rs`, `Cargo.toml`, `Cargo.lock`, `Dockerfile`,
  `.github/workflows/ci.yml`, отчёт) — 7 из 8 файлов. **Восьмой файл вне списка:**
  `src/http/static_files.rs` (новый модуль, 145 строк; подключён строкой `pub mod static_files;`
  в `src/http/mod.rs:22`). У исполнителя он объявлен в отчёте (`docs/tasks/t_602d3a3b.md`),
  но в списке пункта 7 его нет — фиксирую расхождение буквы пункта, по существу безвредное
  (новый модуль в том же каталоге `src/http/`, своих новых зависимостей не тянет).
  Вывод ревьюера «правок вне объявленного списка нет» не подтверждаю: файл есть.
- `Cargo.toml`: ровно одна строка — `+ "fs"` в фичах `tower-http`, новых прямых зависимостей нет:
  `tower-http = { version = "0.6", features = ["timeout", "trace", "limit", "cors", "fs"] }`.
- `docs/tasks/t_602d3a3b.md` — отчёт карты; 4 коммита «WIP сторожа коммитов» (`fc8af6e`,
  `ec46e7c`, `0359ca5`, `34aff8a`) в итоговый дифф против `main` лишних файлов не добавляют.

### Пункт 8. Находки ревьюера — подтверждаю/не подтверждаю

| Находка ревьюера | Вердикт | Чем проверено |
|---|---|---|
| 1 (блокирующая): `Dockerfile:51` — стадия `web-builder` не собирает фронт | **Подтверждаю** | 6.2: `[UNRESOLVED_ENTRY] Cannot resolve entry module index.html`, `build_exit=1`, `/app/web/dist` не создан; 6.3 контроль правки |
| 2: статика уезжает без CSP и гигиенических заголовков; `deploy/Caddyfile` тоже без `header`; комментарий `src/config.rs:117` неточен | **Подтверждаю** | 2.1: `GET /` → `content-security-policy=НЕТ; x-content-type-options=НЕТ; referrer-policy=НЕТ`, при этом `/privacy-policy` отдаёт оба заголовка; `cat deploy/Caddyfile` — только `reverse_proxy app:8080`, директивы `header` нет; `src/config.rs:117` дословно: «ту же статику отдаёт Caddy в проде, deploy/Caddyfile» |
| 3: любой неразобранный путь под `/api/` → `200 text/html` | **Подтверждаю** | `GET /api/v1/no-such-handler` → `200; ct=text/html; id="app"=да`; `GET /api/%D0%BD%D0%B5%D1%82` → `200 text/html`. Причина в коде: `src/http/static_files.rs:87` проверяет только расширение, префикс `/api/` не исключён |
| 4: `GET` по незамонтированному webhook-пути → `200`, а не `404` | **Подтверждаю** | 4.4/4.5: `POST /webhook` → `404`, `GET /webhook` → `200 text/html` с `index.html` |
| 5: утверждение CI-шага про `/api/v1/me` слабее требования карты | **Подтверждаю** | `.github/workflows/ci.yml:323`: `if [ "${API}" = "200" ]; then fail "…"` — строка требует лишь «не 200», а карта просит `401/403`; живое поведение верное (`401`, 4.1) |
| 6 (не находка): «нет инлайновых `<script>`» — предсуществующий шаг CI, в собранном `index.html` инлайнов нет | **Подтверждаю как факт** | `cat web/dist/index.html`: один `<script type="module" crossorigin src="./assets/index-2Qvz7Kwp.js">`, инлайновых нет; шаг есть и на `origin/main` (1.4) |

Итого: **6 из 6** утверждений ревьюера воспроизведены; ни одного опровергнуть не удалось.

## Расхождения с отчётами исполнителя и ревьюера

1. **Исполнитель** (`docs/tasks/t_602d3a3b.md`): «в образе есть `web/dist`», «стадия
   `web-builder` собирает фронт», «джоба `stand` сверяет коды». Коды ответов проверены мной и
   совпали, но **сборка образа не проходит** — утверждение про `web/dist` в образе неверно
   (пункт 6.2).
2. **Ревьюер**: «Состав диффа — правок вне объявленного списка нет». Не подтверждаю: в диффе
   есть `src/http/static_files.rs` (новый файл), которого в списке нет (пункт 7).
3. **Ревьюер**: «Остальные находки — 5, ни одна не блокирует мерж». Согласен по существу, но
   находка 2 и находка 3 меняют поведение относительно требований ТЗ §11 (CSP) — это решение
   приёмки/координатора, не моё (я приёмщик, код не правлю).

## Чего не смог проверить

- **`podman build` / `podman run` и содержимое собранного образа** — диск ноды 100 % (свободно
  было 0–2.4 МБ на момент проверки; `podman system df` показывает 7.5 ГБ «reclaimable», но это
  общие слои живых образов, `podman image prune -f` освободил 0.4 МБ). Заменил дословным
  воспроизведением стадии `web-builder` (6.2) — она падает по существу, на своей же команде,
  а не из-за места.
- **Живой стенд с Caddy** (`--profile https`, порт 8443) — вывод про отсутствие CSP на площадке
  сделан по `deploy/Caddyfile` и по заголовкам ответа сервера, а не по `curl -I` через HTTPS
  внутреннего CA.
- **Реальный Telegram/webview и прод-раскатка** — вне этой карты (P9-T1).
- **Живой прогон версии «до»** (`origin/main`) — см. пункт 1: подтвердил по коду, не измерением.
- **Испытания, требующие PostgreSQL/Redis/MinIO**: гейты `cargo test --workspace` прошли без
  пропусков (452/0/0), то есть в ветке нет «отложенных» испытаний; стенд для живых
  интеграционных сценариев не поднимал (диск).

## Последствия прогона для ноды (честно)

Диск ноды был заполнен на 100 % (свободно 0–2.4 МБ), при таком запасе не пишется ни отчёт, ни
`state.db` Hermes. Освободил: `npm cache clean --force` (~35 МБ, `~/.npm` 127 МБ → 91 МБ) и
`podman image prune -f` (4 висячих образа, 0.4 МБ). Исходники, ветки, общий
`/home/dev/projects/planner/target` и образы стенда не тронуты; личные кэши
(`~/.cache/trivy`, `huggingface`, `camoufox`) не удалял — это решение пользователя. Следующий
`npm ci` на ноде прогреет кэш заново.

## Как воспроизвести

```
WT=/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/acc-techdolg1
git worktree add --detach "$WT" 0bb84509a1002a9f7f4cbfa2ea58378be2842726
export CARGO_TARGET_DIR=/home/dev/projects/planner/target
bash <scratch>/acc-gates.sh "$WT"                 # гейты Rust + бинарник (gates/summary.log)
bash <scratch>/acc-npm.sh                         # гейты npm в /tmp (диск ноды 100 %)
bash <scratch>/acc-run.sh 18091 web/dist /tmp/a.log   # проба: раздача статики (acc-probe-full.out)
bash <scratch>/acc-run.sh 18092 /nonexistent /tmp/b.log  # деградация + WARN
bash <scratch>/acc-webrepro.sh                    # стадия web-builder: находка 1 (acc-webrepro.out)
```

(`<scratch>` = `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch`; пробы, скрипты и
логи лежат там и в `/tmp`, в репозиторий добавлен только этот отчёт.)

## Приложение. Вывод команд дословно

`acc-probe-full.out` (проба живого сервера, порт 18091, `STATIC_DIR=web/dist`; строка про
сырой UTF-8 путь — баг моей пробы, а не сервера: `http.client` не принимает `bytes` в пути;
тот же запрос отдельно выполнен сокетом, вывод в пункте 3.5 — `404`):

```
проверка       запрос                             измерено
--------------------------------------------------------------------------------------------------------------
к3 GET /       GET /                              код=200 (ждали 200); ct=text/html; id="app"=да OK
к3 SPA-путь    GET /some/route                    код=200 (ждали 200); id="app"=да           OK
к3 бандл js    GET /assets/index-2Qvz7Kwp.js      код=200 (ждали 200); ct=text/javascript    OK
к3 нет-такого.js GET /%D0%BD%D0%B5%D1%82-%D1%82%D0%B0%D0%BA%D0%BE%D0%B3%D0%BE.js код=404 (ждали 404); id="app"=нет; bytes=0 OK
к3 нет-такого.js (сырой UTF-8) GET /нет-такого.js                 EXC cannot use a string pattern on a bytes-like object FAIL
к4 GET /api/v1/me без подписи GET /api/v1/me                     код=401 (ждали 401/403); id="app"=нет; bytes=93 OK
к4 GET /healthz GET /healthz                       код=200 (ждали 200)                        OK
к4 GET /privacy-policy GET /privacy-policy                код=200 (ждали 200); id="app"=нет; bytes=10674; content-security-policy=ЕСТЬ; x-content-type-options=ЕСТЬ OK
к4 POST /webhook без конфигурации POST /webhook                      код=404 (ждали 404); id="app"=нет; bytes=0 OK
н2 GET / заголовки CSP/nosniff GET /                              код=200 (ждали 200); content-security-policy=НЕТ; x-content-type-options=НЕТ; referrer-policy=НЕТ OK
н3 GET /api/v1/no-such-handler GET /api/v1/no-such-handler        код=200 (ждали 404); id="app"=да; bytes=1419 FAIL
н3 GET /api/нет GET /api/%D0%BD%D0%B5%D1%82        код=200 (ждали 404); id="app"=да; bytes=1419 FAIL
н4 GET /webhook GET /webhook                       код=200 (ждали 404); id="app"=да; bytes=1419 FAIL
--------------------------------------------------------------------------------------------------------------
провалов: 4 из 13
```

`gates/summary.log` (гейты Rust, мой прогон; `npm ci`/`npm run build` в рабочей площадке упали
по месту — диск ноды 0 байт, см. раздел про гейты npm; их прогон в `/tmp` — все три exit 0):

```
host=ci-host date=2026-10-15T06:09:36+00:00 head=0bb84509a1002a9f7f4cbfa2ea58378be2842726 branch=HEAD
CARGO_TARGET_DIR=/home/dev/projects/planner/target
=== cargo fmt --check ===
fmt_exit=0
=== cargo clippy --all-targets -- -D warnings ===
clippy_exit=0
=== cargo test --workspace ===
test_exit=0
passed=452 failed=0 ignored=0
=== cargo deny check ===
deny_exit=0
=== cargo audit ===
audit_exit=0
=== cargo build --bins ===
build_exit=0
-rwxrwxr-x 2 dev dev 131637984 Oct 15 00:53 /home/dev/projects/planner/target/debug/server
=== npm ci ===
npmci_exit=1
=== npm test ===
npmtest_exit=0
=== npm run build ===
npmbuild_exit=228
=== df ===
/dev/sda1        77G   77G     0 100% /
DONE_GATES
```

`/tmp/acc-npm-test.log` (гейты npm в `/tmp`, свежий кэш): `ℹ pass 38`, `ℹ fail 0`, `ℹ cancelled 0`,
`ℹ skipped 0`, `ℹ duration_ms 332.200069`; `/tmp/acc-npm-build.log`: `✓ 157 modules transformed`,
`✓ built in 311ms`, `dist/index.html 1.41 kB`, `dist/assets/index-BNn6JcAe.css 4.69 kB`,
`dist/assets/index-2Qvz7Kwp.js 98.09 kB`.

Проверка сырым UTF-8 путём (сокет, порт 18093, тот же `STATIC_DIR=web/dist`):

```
сырой UTF-8 путь (как curl в CI): HTTP/1.1 404 Not Found
процентное кодирование          : HTTP/1.1 404 Not Found
существующий бандл              : HTTP/1.1 200 OK
Cyrillic SPA-путь /нет          : HTTP/1.1 200 OK
```

`acc-log-empty.log` (`STATIC_DIR=/nonexistent`) — предупреждение целиком:

```
{"level":"warn","message":"static: каталог статики не найден — `/` и пути Mini App отдадут 404","static_dir":"/nonexistent","target":"plannir::http::static_files","timestamp":"2026-10-15T06:07:21.209300155+00:00"}
```

