//! Точка входа HTTP-сервиса: вебхук-обработчик teloxide + REST для Mini App.
//!
//! P0-Т1: только каркас. Реальная логика (webhook, route-ы, graceful shutdown)
//! добавляется на следующих этапах (P1, P3, P4…).

fn main() {
    // TODO(P0-T5 / P3-T1): поднять teloxide webhooks + axum-сервер,
    // register route-ы, установить webhook, graceful shutdown.
    println!("server scaffold (task/P0-T1): no logic yet");
}
