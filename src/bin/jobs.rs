//! Точка входа воркер-процесса: workers для `voice`, `calendar`, `reminder`.
//!
//! P0-Т1: только каркас. Реальная логика (queue, workers, graceful shutdown)
//! добавляется на следующих этапах (P4-T1, P5, P6…).

fn main() {
    // TODO(P0-T5 / P4-T1): поднять jobs-очередь из Postgres, реестр workers,
    // циклclaimed/complete + graceful shutdown.
    println!("jobs scaffold (task/P0-T1): no logic yet");
}
