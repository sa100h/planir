//! P6-T1 · напоминания: планирование и отмена.
//!
//! Напоминание — это задача очереди `reminder.send` с ключом идемпотентности
//! `{задача}:{момент}`. Ключ считает планирование ([`schedule`]), отправку —
//! диспетчер (отдельная карта): здесь только то, что должно быть верно в момент
//! изменения задачи, — что напоминание поставлено ровно на нужный момент и что
//! после `done`/`canceled`/удаления его не осталось.
//!
//! Почему ключ содержит момент, а не только задачу: перенос срока — это другое
//! напоминание, а не «то же самое пораньше». Смена `due_at` даёт новую строку
//! очереди, а старая снимается тем же вызовом — иначе пользователь получил бы
//! напоминание по старому сроку.

pub mod dispatch;
pub mod schedule;

pub use dispatch::{
    DEPTH_ALERT_THRESHOLD, DEPTH_TICK_SECS, DISPATCH_JITTER_SECS, DepthReport, DispatchOutcome,
    ReminderDispatchHandler, SkipReason, check_depth, dispatch_jitter, reminder_depth,
    reminder_text,
};
pub use schedule::{
    REMINDER_JOB_KIND, ReminderOutcome, cancel, cancel_logged, remind_at_for, reminder_key,
    reschedule, reschedule_logged,
};
