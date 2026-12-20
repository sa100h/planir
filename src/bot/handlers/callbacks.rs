//! Кодек `callback_data` инлайн-кнопок бота (P3-T2).
//!
//! Реализация вынесена в [`crate::bot::callback_data`], чтобы ломать
//! цикл импортов `handlers::callbacks → handlers::mod → feedback::notify →
//! handlers::callbacks`. Здесь — реэкспорт для сохранения публичной
//! поверхности: ни один внешний импорт и тест не меняется.

pub use crate::bot::callback_data::*;
