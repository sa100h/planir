# Justfile — «Планир» (P0-T1 scaffold).
# Сообщения — на русском, флаги повторяют критерии приёмки.

## Показать справку по всем рецептам
@default:
	just --list

## Отформатировать код
fmt:
	cargo fmt

## Проверить форматирование (без правок) — используется в CI и AC
fmt-check:
	cargo fmt --check

## Клонировать линтеры (clippy) со всеми предупреждениями
lint:
	cargo clippy --all-targets -- -D warnings

## Проверить проект — cargo check по всему workspace
check:
	cargo check --workspace

## Прогон тестов (только те, что без внешних сервисов)
test:
	cargo test --workspace

## Живая приёмка STT на реальной русской речи (нужен поднятый whisper стенда)
stt-live:
	STT_LIVE_BASE_URL=$${STT_LIVE_BASE_URL:-http://127.0.0.1:8081/v1} cargo test --test stt_live -- --nocapture

## Собрать Cargo.lock (версии зафиксированы в Cargo.toml)
lock:
	cargo generate-lockfile
