# Техдолг-1 · статика Mini App — отчёт-ревью (карта t_0cf6af12, код `t_602d3a3b`)

**ВЕРДИКТ: НУЖНЫ ПРАВКИ.** Блокирующая находка 1 — стадия `web-builder` в `Dockerfile`
не собирается, поэтому в образ `web/dist` не попадает: критерий карты «в образе
действительно есть `web/dist`» **не выполнен**, а джоба `stand` в CI (шаг «Build plansrv
image») покраснеет. Проверка выполнена воспроизведением стадии (podman на ноде не
поднять — 100 % диска, см. «Чего не смог проверить»). Остальные находки — 5, ни одна
не блокирует мерж, но две требуют решения приёмки.

- Ревьюируемое: `planner/t_602d3a3b-1-mini-app-web-dist`, HEAD на origin
  `0bb84509a1002a9f7f4cbfa2ea58378be2842726`; локальная копия исполнителя —
  тот же SHA, `ahead 0` (отчёт карты запушен, в отличие от прошлой карты T4c-2).
- Свежий worktree ревьюера: `/tmp/rev-techdolg1`, detached на `0bb8450`.
- Гейты моего прогона: `fmt` чисто, `clippy --all-targets -- -D warnings` зелёный,
  `cargo test --workspace` — 452 пройдено, 0 провалов, 0 пропущено, `deny`/`audit` — ok,
  `npm ci`/`test` (38/38) `/build` (157 модулей) — зелёные.
- Живая проба: 24 проверки, 5 провалов — все 5 разобраны ниже; все обязательные
  коды карты (пп. 3–5 задания) совпали.

## Таблица: проверка → команда → вывод → итог

| # | Проверка | Команда | Вывод | Итог |
|---|---|---|---|---|
| 1 | Ветка на origin | `git ls-remote --heads origin 'planner/t_602d3a3b-*'` | `0bb84509a1… refs/heads/planner/t_602d3a3b-1-mini-app-web-dist` | OK |
| 2 | Отчёт карты запушен | `git -C .worktrees/t_602d3a3b status -sb` | `## planner/t_602d3a3b-…...origin/…` (ahead 0), `docs/tasks/t_602d3a3b.md` есть в ветке | OK |
| 3 | Состав диффа | `git diff --name-status 4a502fb..HEAD` | 8 файлов: `ci.yml`, `Cargo.lock`, `Cargo.toml`, `Dockerfile`, `docs/tasks/t_602d3a3b.md`, `src/config.rs`, `src/http/mod.rs`, `src/http/static_files.rs` | OK — правок вне объявленного списка нет |
| 4 | Снапшоты сторожа коммитов | `git log --name-status 4a502fb..HEAD` | 4 коммита «WIP сторожа»; их файлы ⊆ тех же 8, мусора в итоговом диффе нет | OK |
| 5 | `Cargo.toml` — только строка `tower-http` | `git diff 4a502fb..HEAD -- Cargo.toml` | одна строка: `+ "fs"` в списке фич | OK |
| 6 | `Cargo.lock` | `git diff 4a502fb..HEAD -- Cargo.lock` | `+http-range-header`, у `tower-http` `+futures-core/httpdate/mime/mime_guess/percent-encoding/tokio-util` | OK — транзитивные от уже разрешённого крейта, новых прямых зависимостей нет |
| 7 | `cargo fmt --check` | — | `fmt_exit=0` | OK |
| 8 | `cargo clippy --all-targets -- -D warnings` | — | `Finished dev profile in 13.17s`, `clippy_exit=0` | OK |
| 9 | `cargo test --workspace` | — | 34 набора, `passed=452 failed=0 ignored=0`, `test_exit=0` | OK — «пропущенных» ноль |
| 10 | `cargo deny check` | — | `advisories ok, bans ok, licenses ok, sources ok`, `deny_exit=0` | OK |
| 11 | `cargo audit` | — | `1 allowed warning`, RUSTSEC-2026-0173 (`proc-macro-error2`, разрешён в `deny.toml`), `audit_exit=0` | OK |
| 12 | `npm --prefix web ci --prefer-offline --no-fund --no-audit` | — | `ci_exit=0` | OK |
| 13 | `npm --prefix web test` | — | `pass 38`, `fail 0`, `test_exit=0` | OK |
| 14 | `npm --prefix web run build` | — | `vite v8.3.4`, `✓ 157 modules transformed`, `✓ built in 209ms`; `web/dist/index.html` (1419 Б) + `assets/index-2Qvz7Kwp.js` (98094 Б), `assets/index-BNn6JcAe.css` | OK |
| 15 | `GET /` | проба на 18099, `STATIC_DIR=web/dist` | `HTTP 200`, в теле `id="app"` (1419 Б), `content-type: text/html` | OK |
| 16 | `GET /assets/index-2Qvz7Kwp.js` | — | `HTTP 200`, `content-type: text/javascript`, 98094 Б | OK |
| 17 | `GET /api/v1/me` без `x-telegram-init-data` | — | `HTTP 401`, тело — JSON `{"error":{"code":"unauthorized"…}}`, не HTML | OK — API не подменён статикой |
| 18 | `GET /healthz` | — | `HTTP 200` | OK |
| 19 | `GET /нет-такого.js` | — | `HTTP 404`, тело 0 Б, `id="app"` в теле нет | OK |
| 20 | то же **сырым** UTF-8 путём (ровно как `curl` в CI-шаге) | сокет, `GET /<байты UTF-8>.js HTTP/1.1` | `HTTP/1.1 404 Not Found` (и 404 же при процентном кодировании) | OK — CI-шаг не валится на кодировке пути |
| 21 | `GET /some/route` (SPA) | — | `HTTP 200`, отдан `index.html` | OK |
| 22 | `GET /privacy-policy` | — | `HTTP 200`, страница политики (в теле нет `id="app"`), `content-security-policy: default-src 'none'…`, `x-content-type-options: nosniff` | OK — регрессии нет |
| 23 | `POST /webhook` и `POST /webhook/not-configured-path` без `WEBHOOK_*` | — | `HTTP 404` оба | OK — регрессия 405 починена |
| 24 | `GET /webhook` без `WEBHOOK_*` | — | `HTTP 200`, `text/html`, в теле `index.html` | **находка 4** |
| 25 | `GET /` заголовки статики | — | ровно `{"content-type": "text/html", "content-length": "1419"}` | **находка 2** — CSP и гигиены нет |
| 26 | `GET /api/v1/нет-такой-ручки` | — | `HTTP 200`, `content-type: text/html`, в теле `index.html` | **находка 3** |
| 27 | `STATIC_DIR=/nonexistent` | второй запуск сервера | `GET /healthz` → 200 (сервер поднялся), `GET /` → 404, в логе `warn: static: каталог статики не найден — / и пути Mini App отдадут 404` | OK |
| 28 | Логика CI-шага может упасть | чтение `.github/workflows/ci.yml:276-343` + разбор YAML | каждый код сравнивается `[ "$(code …)" = "…" ] \|\| fail …`, `id="app"` проверяется `grep -q … \|\| fail`, `fail()` делает `exit 1` | OK — это не печать, пропуск неотличим от успеха |
| 29 | `ci.yml` разбирается парсером | `python3 -c "yaml.safe_load(...)"` | 8 джоб; в `stand` 7 шагов, новый — пятый, отступы соседних не сломаны | OK (исполнитель этого не проверял — PyYAML на ноде есть) |
| 30 | Проверка «нет инлайновых `<script>`» | `.github/workflows/ci.yml:149-170` (шаг **предсуществующий**) + `web/dist/index.html` | шаг валит сборку при `inline !== 0`; в собранном `index.html` — один `<script type="module" crossorigin src=…>`, инлайновых нет | OK |
| 31 | Стадия `web-builder` собирается | воспроизведение раскладки `/app` (`/tmp/webrev-repro.sh`) | `[UNRESOLVED_ENTRY] Cannot resolve entry module index.html`, `build_exit=1`; `/app/web/dist` не создан | **находка 1 — блокирующая** |
| 32 | Контроль правки (одна строка) | в той же раскладке `npm --prefix web run build` | `✓ built in 175ms`, появились `/app/web/dist/index.html` и `assets/index-2Qvz7Kwp.js` | OK — правка подтверждена |

## Находки

### 1. БЛОКИРУЮЩАЯ. `Dockerfile:51` — стадия `web-builder` не собирает фронт, в образ `web/dist` не попадает

`Dockerfile:45` задаёт `WORKDIR /app`, `Dockerfile:46` кладёт `web/package.json` в
`/app/package.json`, `Dockerfile:50` копирует исходники в `/app/web/`, а `Dockerfile:51`
делает `RUN npm run build`. Скрипт в `web/package.json:12` — просто `vite build` без
корневого каталога, поэтому vite запускается с `cwd=/app` и считает корнем `/app`. В
`/app` нет ни `vite.config.js` (он в `/app/web/`), ни `index.html` (тоже в `/app/web/`).

Измерено воспроизведением той же раскладки (`/tmp/webrev-repro.sh`; `npm ci` заменён
готовым `node_modules`, сеть и podman не нужны):

```
=== RUN npm run build   (WORKDIR /app, ровно как в Dockerfile) ===
> vite build
✓ 1 modules transformed.
✗ Build failed in 29ms
error during build:
[UNRESOLVED_ENTRY] Cannot resolve entry module index.html.
build_exit=1
-- /app/dist --      ls: cannot access 'dist': No such file or directory
-- /app/web/dist --  ls: cannot access 'web/dist': No such file or directory
```

Следствия: `Dockerfile:115` (`COPY --from=web-builder /app/web/dist ./web/dist`) упадёт
на отсутствующем каталоге — **образ не соберётся вообще**, и джоба `stand` (шаг «Build
plansrv image (no push, podman)», `.github/workflows/ci.yml`, последний из семи) станет
красной. Критерий карты «в образе действительно есть `web/dist`» не выполнен.

Почему это прошло мимо всех гейтов: и `npm ci`, и `npm run build` в CI идут с
`working-directory: web` (`.github/workflows/ci.yml:143-147`), где `cwd` совпадает с
корнем vite, поэтому и локальный прогон исполнителя, и джоба `web` зелёные — они
проверяют не ту команду, что стоит в Dockerfile.

**Что сделать (одна строка):** `Dockerfile:51` → `RUN npm --prefix web run build`
(либо поставить `WORKDIR /app/web` перед этой строкой). Контроль подтверждён в той же
раскладке:

```
=== контроль: npm --prefix web run build (WORKDIR /app) ===
dist/index.html                  1.41 kB │ gzip:  0.85 kB
dist/assets/index-BNn6JcAe.css   4.69 kB │ gzip:  1.49 kB
dist/assets/index-2Qvz7Kwp.js   98.09 kB │ gzip: 29.28 kB
✓ built in 175ms
-- /app/web/dist --  index.html, assets/index-2Qvz7Kwp.js
```

`npm ci` в стадии можно оставить как есть — он разрешает пакеты из `/app/package.json`,
а `npm --prefix web run build` находит `vite` через `node_modules/.bin` родителя.

### 2. Статика уезжает без CSP и без гигиенических заголовков — ни от сервера, ни от площадки

Измерено: ответ `GET /` содержит **ровно** `content-type: text/html` и `content-length`,
ответ на бандл — `content-type: text/javascript`. Ни `Content-Security-Policy`, ни
`X-Content-Type-Options`, ни `Referrer-Policy`, ни `Permissions-Policy`. Разница видна
на соседнем маршруте: `/privacy-policy` отдаёт `content-security-policy: default-src
'none'…`, `x-content-type-options: nosniff`, `cache-control: public, max-age=3600`
(`src/http/routes/privacy.rs:92`). `ServeDir` в `src/http/static_files.rs:66` заголовков
не добавляет — это и есть весь ответ.

`web/CSP.md:59-65` обещает заголовки на трёх стендах: dev/preview — из
`vite.config.js`, прод — «заголовком HTTP от площадки: Caddy — `header {
Content-Security-Policy "…" }`». Но `deploy/Caddyfile` (вся площадка стенда, 16 строк)
это только `reverse_proxy app:8080` — директивы `header` там нет, а сам Caddy статику
не отдаёт: её теперь отдаёт `/app/server`. Итог: HTML Mini App приезжает в webview
**без CSP** — требование ТЗ §11 («No inline scripts» + CSP) не обеспечивается ни одним
слоем стенда.

Одновременно неточен комментарий, добавленный этой картой, `src/config.rs:113-117`
(строка 117 — «ту же статику отдаёт Caddy в проде, `deploy/Caddyfile`»): `Caddyfile` не
отдаёт статику и заголовков не ставит.

**Что сделать (решение за приёмкой, не мерж-блокер):** либо одна директива `header` в
`deploy/Caddyfile`, либо CSP и гигиена прямо в роутере статики — тогда единственный
источник значения — константы `CSP`/`SECURITY_HEADERS` из `web/vite.config.js:37-55`
(одно место, а не копия в трёх). До P9-T1 стенд остаётся без CSP; фиксирую как открытый
пункт, а не как «всё хорошо».

### 3. Любой неразобранный путь под `/api/` отдаёт `200 text/html` вместо 404

Измерено: `GET /api/v1/нет-такой-ручки` → `HTTP 200`, `content-type: text/html`, в теле
— `index.html` («html-подмена=да»). До этой правки такой путь давал `404`. Причина —
терминальный фолбэк `src/http/static_files.rs:76-108`: он не различает `/api/` и
клиентские пути.

Эффект для клиента: `web/src/api.js` считает 200 успехом и падает на `JSON.parse`
HTML-страницы, то есть опечатка в пути ручки превращается из внятного `ApiError(404)` в
непонятную ошибку парсинга. Исполнитель сам записал это в «остаточный риск» и оставил
решение приёмке (`docs/tasks/t_602d3a3b.md:140-145`) — подтверждаю измерением.
**Что сделать (одна строка, меняет поведение сверх критериев карты — поэтому вопрос
приёмке):** в фолбэке `src/http/static_files.rs:83` вернуть `404`, если
`path.starts_with("/api/")`.

### 4. `GET` по незамонтированному webhook-пути теперь `200`, а не `404`

Пункт 4 задания требует, чтобы webhook-путь при незаданных
`WEBHOOK_PATH_TOKEN`/`WEBHOOK_SECRET_TOKEN` «по-прежнему 404». Измерено:
`POST /webhook` → `404` и `POST /webhook/not-configured-path` → `404` (это то, что
шлёт Telegram, — регрессия 405 починена правильно), но `GET /webhook` → `200
text/html` с `index.html`: путь без расширения уходит в SPA-фолбэк.

Утечки нет: 200 отдаёт **любой** путь без расширения, скрытый токен из этого не
вычисляется. Но буквальное требование карты для `GET` не выполняется — поведение
изменилось с 404 на 200. Замечание, не блокирующее мерж; закрывается тем же условием
`starts_with`, что и находка 3, если приёмка решит ограничить фолбэк.

### 5. Утверждение CI-шага про `/api/v1/me` слабее требования карты

`.github/workflows/ci.yml:323` (`if [ "${API}" = "200" ]; then fail …`): шаг
требует лишь «не 200», пропуская `404`, `302`, `500`. Карта просит `401/403`. Живая
проба даёт `401`, то есть нынешнее поведение верное, а проверка поймает подмену API
статикой (это и было целью). Не блокирую, но строгий вариант — `case "${API}" in
401|403) ;; *) fail …` — точнее и не дороже.

### 6. Ссылка на «джобу `web`» в комментарии `Dockerfile:42-43` — про предсуществующий шаг

Комментарий «Проверку „нет инлайновых `<script>`“ (CI-джоба web) доверяем веб-сборке»
корректен: шаг `.github/workflows/ci.yml:149-170` существует, в дифф этой карты не
входит и валит сборку при `inline !== 0`; в моём `web/dist/index.html` инлайновых
`<script>` нет (только `<script type="module" crossorigin src=…>`). Находки нет,
фиксирую как воспроизведённый факт под пункт 8 задания.

## Чего проверить не удалось

- **`podman build` / `podman run` целиком не запускал.** Причина — диск ноды: на входе
  100 %, свободно 80 МБ (тот же диск уронил предыдущий прогон этой карты:
  «Hermes couldn't save this conversation to disk»). Уборка оборванных образов подмана
  (`podman image prune -f`) дала всего 54 МБ — печатаемая «reclaimable» сумма 7.5 ГБ
  считает общие слои; `npm cache clean --force` дал ещё 680 МБ, итого 550 МБ, чего
  сборке образа (гигабайты слоёв) не хватает. **Заменил воспроизведением стадии
  `web-builder` в каталоге с той же раскладкой** — и именно так нашёл находку 1.
  Это не «упало из-за места»: стадия падает по существу, на своей же команде.
- **Не проверял `podman run` и содержимое собранного образа** — по находке 1 собирать
  его нечего: `COPY --from=web-builder /app/web/dist` не найдёт каталог. После правки
  образ собирает CI (джоба `stand`).
- **Не проверял живой стенд с Caddy** (профиль `https` не поднимал, HTTPS-сертификат
  внутреннего CA) — CSP-вывод выше сделан по `deploy/Caddyfile` и измеренным
  заголовкам, а не по живому `curl -I` через 8443.
- **Не проверял реальный Telegram/webview** и прод-раскатку (P9-T1) — вне этой карты.
- **Не проверял `src/http/static_files.rs` на path traversal** отдельно: отдачу файлов
  целиком делает `tower-http` (`ServeDir`), своего разбора пути в коде карты нет, кроме
  `has_extension` (юнит-тест `extension_is_read_from_the_last_segment_only` зелёный в
  общем прогоне).

## Последствия моего прогона для ноды (честно)

Диск ноды исполнителя был заполнен на 100 % (свободно 80 МБ) — при этом условии не
пишется ни `state.db` Hermes, ни отчёт. Я освободил место:
`podman image prune -f` (оборванные, без тегов, образы; освободило 54 МБ, снесло кэш
слоёв сборки образа) и `npm cache clean --force` (~680 МБ; первый `npm ci` на раннере
после этого прогреет кэш заново). Исходники, ветки и общий `target/` не тронуты;
код исполнителя не правился, в его ветку ничего не пушилось.

## Как воспроизвести

```
git fetch origin
git worktree add --detach /tmp/rev-techdolg1 0bb84509a1002a9f7f4cbfa2ea58378be2842726
cd /tmp/rev-techdolg1
export CARGO_TARGET_DIR=/home/dev/projects/planner/target
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --workspace
cargo deny check && cargo audit
npm --prefix web ci --prefer-offline --no-fund --no-audit && npm --prefix web test && npm --prefix web run build

python3 /tmp/probe-techdolg1.py /tmp/rev-techdolg1/web/dist   # 24 проверки, 5 провалов (находки 2-5)
python3 /tmp/probe-raw.py                                    # сырой UTF-8 путь = как curl в CI, 404
bash /tmp/webrev-repro.sh                                    # стадия web-builder: находка 1
bash /tmp/run-npm.sh; bash /tmp/run-deny.sh                  # логи в /tmp/gates-npm.log, /tmp/gates-deny.log
```

Пробы и логи лежат в `/tmp` (вне репозитория): `probe-techdolg1.py`, `probe-raw.py`,
`webrev-repro.sh`, `run-npm.sh`, `run-deny.sh`, `gates-rust.log`, `gates-npm.log`,
`gates-deny.log`. Ветка исполнителя не изменена и не запушена; в репозиторий добавлен
только этот отчёт.
