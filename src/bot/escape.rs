//! Экранирование HTML для сообщений бота (0.8.0-1).
//!
//! Пользовательский текст в Telegram-сообщениях с `parse_mode=HTML`
//! экранируется: `<`, `>`, `&` заменяются на HTML-сущности.

/// Экранирование пользовательского текста для HTML-сообщения.
///
/// Заменяет спецсимволы HTML на сущности:
/// - `&` → `&amp;`
/// - `<` → `&lt;`
/// - `>` → `&gt;`
pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_html_replaces_all_special_chars() {
        assert_eq!(escape_html("<script>"), "&lt;script&gt;");
        assert_eq!(escape_html("a & b"), "a &amp; b");
        assert_eq!(escape_html("тест & <b>"), "тест &amp; &lt;b&gt;");
    }

    #[test]
    fn escape_html_empty_string() {
        assert_eq!(escape_html(""), "");
    }

    #[test]
    fn escape_html_no_special_chars() {
        assert_eq!(escape_html("обычный текст"), "обычный текст");
    }
}
