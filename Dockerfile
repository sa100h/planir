# syntax=docker/dockerfile:1

# ─────────────────────────────────────────────────────────────
# Multi-stage build — «Планир» (plannir).
#
# Единый тулчейн со всем проектом: cargo build в rust:1.85
# (в CI используется 1.99, см. rust-toolchain.toml; 1.85 —
# база, на которой проверена сборка, выбор из §4/Д5).
#
# ─ STAGE 1: chef — план зависимостей (кэш слоем) ──────────────
#   cargo-chef парсит Cargo.toml/Cargo.lock и готовит "рецепт",
#   после которого слой зависимостей кэшивается в Docker-слой,
#   пока не меняются manifest/lock.
#
# ─ STAGE 2: builder — релизная сборка ─────────────────────────
#   Отдельный stage, чтобы Rust-тулчейн не попал в runtime-образ.
#
# ─ STAGE 3: runtime — минимальный пользовательский образ ──────
#   debian:bookworm-slim, unprivileged-пользователь.
# ─────────────────────────────────────────────────────────────

# ══ STAGE 1: chef — план зависимостей (кэш слоем) ══════════════
#   cargo-chef парсит Cargo.toml/Cargo.lock и готовит "рецепт",
#   после которого слой зависимостей кэшивается в Docker-слой,
#   пока не меняются manifest/lock.
#
# ─ STAGE 2: builder — релизная сборка ─────────────────────────
#   Отдельный stage, чтобы Rust-тулчейн не попал в runtime-образ.
#
# ─ STAGE 3: runtime — минимальный пользовательский образ ──────
#   debian:bookworm-slim, unprivileged-пользователь.
# ─────────────────────────────────────────────────────────────

# ══ STAGE 1: chef — план зависимостей (кэш слоем) ══════════════
FROM rust:1.85 AS chef
RUN cargo install cargo-chef --version 0.1.67 --locked
WORKDIR /app

# Готовим рецепт из manifest/lock, не касаясь исходников.
# Никаких --offline: chef prepare только парсит, сеть не нужна.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && echo 'fn main() {}' > src/main.rs  \
    && cargo chef prepare

# ══ STAGE 2: builder — релизная сборка ════════════════════════
FROM rust:1.85 AS builder
WORKDIR /app

# Рецепт из chef (путь /app/recipe.json) + manifest/lock.
COPY --from=chef /app/recipe.json ./recipe.json
COPY Cargo.toml Cargo.lock ./

# Реальные исходники (в chef их не было — там только manifest).
COPY src ./src

# Кешируем зависимости отдельным слоем — чтобы при основном
# `cargo build` (ниже) зависимости уже были в кэше Docker-слоя.
RUN cargo chef cook --release --recipe-path /app/recipe.json

# Релизная сборка двух бинарников: server (webhook + Mini App API)
# и jobs (фоновые workers). LTO включено по умолчанию (Д5).
RUN cargo build --release \
        --bin server --bin jobs \
    && ls -1 target/release/

# ══ STAGE 3: runtime — минимальный пользовательский образ ════
FROM debian:bookworm-slim AS runtime

# Пользователь без прав root.
RUN useradd --system --uid 1001 --home /nonexistent planner \
    && mkdir -p /app/data && chown planner:planner /app/data

WORKDIR /app
COPY --from=builder /app/target/release/server /app/server
COPY --from=builder /app/target/release/jobs  /app/jobs
# Убираем отладковую информацию из бинарников.
RUN strip -s /app/server /app/jobs

USER planner

# Порт: сервер принимает webhook и отдаёт Mini App API
# (значение PORT подставляется из .env).
ENV PORT=8080
EXPOSE ${PORT}

# Имя хоста для webhook-конфига (см. deploy/Caddyfile).
ENV HOSTNAME=plannir

ENTRYPOINT ["/app/server"]
