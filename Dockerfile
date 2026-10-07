# syntax=docker/dockerfile:1

# ─────────────────────────────────────────────────────────────
# Multi-stage build — «Планир» (plannir).
#
# Единый тулчейн со всем проектом: cargo build в rust:1.85
# (в CI используется 1.99, см. rust-toolchain.toml; 1.85 —
# база, на которой проверена сборка, выбор из §4/Д5).
#
# ─ STAGE 1: chef — план зависимостей (кэш слоем) ──────────────
#   cargo-chef смотрит на Cargo.toml/Cargo.lock и строит план
#   сборки так, чтобы слой зависимостей кэшивался, пока не меняются
#   manifest/lock.
#
# ─ STAGE 2: builder — релизная сборка ─────────────────────────
#   Отдельный stage, чтобы Rust-тулчейн не попала в runtime-образ.
#
# ─ STAGE 3: runtime — минимальный пользовательский образ ──────
#   debian:bookworm-slim, unprivileged-пользователь.
# ─────────────────────────────────────────────────────────────

# ══ STAGE 1: chef — план зависимостей (кэш слоем) ══════════════
FROM rust:1.85 AS chef
WORKDIR /app

# Собираем план по manifest/lock, не касаясь исходников.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && echo 'fn main() {}' > src/main.rs \
 && cargo build --release --offline \
 && cargo chef prepare --workspace-layout

# ══ STAGE 2: builder — релизная сборка ════════════════════════
FROM rust:1.85 AS builder
WORKDIR /app

# Источник — целиком (паттерн поверх manifest-only из chef).
COPY src ./src
# План зависимостей + кэш сборки из stage chef.
COPY --from=chef /app/target ./target
RUN mkdir -p target/debug

# Релизная сборка двух бинарников: server (webhook + Mini App API)
# и jobs (фоновые workers). LTO включено по умолчанию (Д5).
RUN cargo build --release \
        --bin server --bin jobs \
    && ls -1 target/release/

# ══ STAGE 3: runtime — минимальный пользовательский образ ════
FROM debian:bookworm-slim AS runtime

# Пользователь без прав superuser.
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
