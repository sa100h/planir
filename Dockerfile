# syntax=docker/dockerfile:1

# ─────────────────────────────────────────────────────────────
# Multi-stage build — «Планир» (plannir).
#
# Единый тулчейн со всем проектом: rust:1.99.0, как в CI
# (rust-toolchain.toml — 1.99.0; зависимости проекта требуют rustc ≥1.88,
# поэтому 1.85 тут не собрался бы, выбор из §4/Д5).
#
# ─ STAGE 1: chef — план зависимостей (кэш слоем) ──────────────
#   cargo-chef парсит Cargo.toml/Cargo.lock и готовит "рецепт",
#   после которого слой зависимостей кэшивается в Docker-слой,
#   пока не меняются manifest/lock.
#
# ─ STAGE 1.5: web-builder — сборка статики Mini App ───────────
#   npm ci (по lock) → npm run build → /app/web/dist. Копируется в runtime,
#   поэтому GET / отдаёт index.html (SPA), а не 404.
#
# ─ STAGE 2: builder — релизная сборка ─────────────────────────
#   Отдельный stage, чтобы Rust-тулчейн не попал в runtime-образ.
#
# ─ STAGE 3: runtime — минимальный пользовательский образ ──────
#   debian:trixie-slim (glibc 2.41 — как в rust:1.99.0), unprivileged-пользователь.
# ─────────────────────────────────────────────────────────────

# ══ STAGE 1: chef — план зависимостей (кэш слоем) ══════════════
FROM rust:1.99.0 AS chef
RUN cargo install cargo-chef --version 0.1.74 --locked
WORKDIR /app

# Готовим рецепт из manifest/lock, не касаясь исходников.
# Никаких --offline: chef prepare только парсит, сеть не нужна.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && echo 'fn main() {}' > src/main.rs  \
    && cargo chef prepare

# ══ STAGE 1.5: web-builder — сборка статики Mini App ═══════════
# Node и npm на хосте раннера уже стоят, но здесь — изолированная стадия,
# чтобы node-тулчейн не попал в runtime-образ. npm ci (по lock) берёт пакеты
# из кэша ~/.npm (buildkit-монтаж), npm run build собирает /app/web/dist.
# web/dist в .gitignore (отработанный release/npm-dev — карта P7-T1), в образ
# его нужно скопировать из web-builder. Проверку «нет инлайновых <script>»
# (CI-джоба web) доверяем веб-сборке: в runtime её повторять не нужно.
FROM node:22-alpine AS web-builder
WORKDIR /app
COPY web/package.json web/package-lock.json ./
# Кэш пакетов между прогонами Docker: `npm ci` читает зависимости из кэша.
RUN --mount=type=cache,target=/root/.npm npm ci --prefer-offline --no-fund --no-audit
# `web/vite.config.js` подставляет `__APP_VERSION__` из `../Cargo.toml`
# (автоконтекст заявок обратной связи). Без этого файла сборка молча уходила
# с фолбэком `0.0.0`, поэтому манифест обязан лежать на /app/Cargo.toml.
COPY Cargo.toml ./Cargo.toml
# Настоящие исходники статики — поверх package-lock (npm ci уже прочитал lock).
COPY web/ ./web/
# `--prefix web` обязателен: cwd этой строки — /app, а vite считает корнем
# именно cwd, поэтому голый `npm run build` искал index.html/vite.config.js
# в /app и падал с UNRESOLVED_ENTRY (блокирующая находка 1 ревью t_0cf6af12),
# из-за чего COPY --from=web-builder /app/web/dist не находил каталог.
# Проверка версии в бандле ловит регресс «Cargo.toml не попал в стадию».
RUN npm --prefix web run build \
    && version="$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' Cargo.toml | head -n1)" \
    && test -n "$version" \
    && if ! grep -qF "${version}" web/dist/assets/*.js; then \
         echo "в web/dist нет версии ${version}: __APP_VERSION__ ушёл фолбэком 0.0.0"; \
         exit 1; \
       fi

# ══ STAGE 2: builder — релизная сборка ════════════════════════
FROM rust:1.99.0 AS builder
WORKDIR /app

# Рецепт из chef (путь /app/recipe.json) + manifest/lock.
COPY --from=chef /app/recipe.json ./recipe.json
COPY --from=chef /usr/local/cargo/bin/cargo-chef /usr/local/cargo/bin/cargo-chef
COPY Cargo.toml Cargo.lock ./

# ── Память о грабле (карта P8-T2) ──────────────────────────────
# `cargo chef cook` разворачивает в рабочем каталоге СВОЙ рецепт: манифест с
# нормализованной версией (0.0.1) и заглушки исходников (`fn main() {}`).
# Поэтому настоящие исходники копируются **только после** cook. Если скопировать
# их раньше (так было с карты P0-T4), cook затирает их заглушками, а следующий
# `cargo build` считает заглушки готовыми — и в образ уезжает «сервер», который
# молча выходит с кодом 0 и весит 437 КБ вместо 30 МБ. Сборка при этом
# «успешна»: ни `podman build`, ни джоба `stand` в CI такого не заметят.
# Порядок строк здесь важнее их содержания.

# Зависимости — отдельным слоем: пока не менялись manifest/lock, слой берётся
# из кэша, а в рабочем каталоге остаются заглушки рецепта.
RUN export PATH="$PATH:/usr/local/cargo/bin" && cargo chef cook --release --recipe-path /app/recipe.json

# Настоящие манифест и исходники — поверх заглушек рецепта. `Cargo.toml` тоже
# копируется заново: после cook в каталоге лежит манифест рецепта с
# нормализованной версией (0.0.1), и бинарник представлялся бы этой версией
# (`/app/server --version` → `plannir 0.0.1` вместо версии из репозитория).
COPY Cargo.toml Cargo.lock ./
COPY src ./src
# sqlx::migrate! считывает этот каталог на этапе компиляции (build.rs-макро).
COPY migrations ./migrations
# Страница политики обработки ПДн вшивается в бинарник (`include_str!` в
# src/http/routes/privacy.rs) — файл обязан лежать в контексте сборки: без этой
# строки образ не соберётся (`couldn't read …/web/privacy.html`), тихого
# пропуска страницы быть не может — `include_str!` требует файл на компиляции.
COPY web/privacy.html ./web/privacy.html

# Релизная сборка двух бинарников: server (webhook + Mini App API)
# и jobs (фоновые workers). LTO включено по умолчанию (Д5).
# `ls -l` печатает размеры: заглушка рецепта видна здесь сразу (сотни килобайт).
RUN cargo build --release \
        --bin server --bin jobs \
    && ls -l target/release/server target/release/jobs

# ══ STAGE 3: runtime — минимальный пользовательский образ ════
# База обязана совпадать по glibc со сборочной стадией: `rust:1.99.0` — это
# Debian 13 (trixie, glibc 2.41), поэтому `bookworm-slim` (Debian 12, glibc 2.36)
# бинарник не запускает: `/app/server: /lib/.../libc.so.6: version 'GLIBC_2.38'
# not found`. Проверка ниже ловит такой рассинхрон на сборке, а не на стенде.
FROM debian:trixie-slim AS runtime

# Корневые CA-сертификаты: S3 (https://s3.regru.cloud) и https-STT
# ходят по TLS и без пакета ca-certificates падают с
# `no native root CA certificates found!` (P10-T2). Ставим здесь, в runtime, —
# образ раньше ждал хост-монтажа /etc/ssl/certs/ca-certificates.crt в юнитах;
# теперь хост-монтаж не нужен.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Российские УЦ Минцифры (P10-T3): root и sub сертификаты, на которые подписаны
# российские TLS-эндпоинты (например s3.regcloud / regru.cloud). Источник —
# gu-st.ru/content/lending/; см. deploy/README.md.
COPY deploy/certs/*.crt /usr/local/share/ca-certificates/
RUN update-ca-certificates

# Пользователь без прав root.
RUN useradd --system --uid 1001 --home /nonexistent planner \
    && mkdir -p /app/data && chown planner:planner /app/data

WORKDIR /app
COPY --from=builder /app/target/release/server /app/server
COPY --from=builder /app/target/release/jobs  /app/jobs
# Статика Mini App (карта t_602d3a3b): buildkit-версия web-builder стейдж.
# `/app/server` отдаёт её через `ServeDir` fallback (STATIC_DIR=web/dist),
# поэтому GET / → index.html. web/dist в .gitignore — в образе его нет без
# этой строки.
COPY --from=web-builder /app/web/dist ./web/dist
# Релизная сборка уже оптимизирована (--release + LTO); strip не нужен
# (в slim-образах его нет — это пакет binutils).

# Страховка от заглушки рецепта cargo-chef (карта P8-T2). Настоящий `server`
# печатает `plannir <версия>` и весит десятки мегабайт; заглушка `fn main() {}`
# весит 437 КБ и молча выходит с кодом 0. Молчаливый образ опаснее падения
# сборки: стенд и прод стартовали бы «успешно», отвечая 502 на всё. Поэтому
# проверка стоит в образе, а не в чьей-то голове.
RUN set -e; \
    v="$(/app/server --version)"; \
    case "$v" in \
      "plannir 0.0.1") echo "в образе манифест рецепта cargo-chef (версия 0.0.1): '$v'"; exit 1 ;; \
      plannir*) echo "бинарник живой: $v; server $(stat -c%s /app/server) Б, jobs $(stat -c%s /app/jobs) Б" ;; \
      *) echo "в образ попала заглушка вместо server: '$v'"; exit 1 ;; \
    esac; \
    test "$(stat -c%s /app/server)" -gt 5000000

USER planner

# Адрес прослушивания: сервер принимает webhook и отдаёт Mini App API.
# Единственный источник — переменная BIND_ADDR (код: src/config.rs::bind_addr,
# дефолт `0.0.0.0:8080`). `EXPOSE` — статическая декларация порта образа,
# численно совпадает с портом в BIND_ADDR.
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080

# Имя хоста для webhook-конфига (см. deploy/Caddyfile).
ENV HOSTNAME=plannir

ENTRYPOINT ["/app/server"]
