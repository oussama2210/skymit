use crate::PrivateText;

/// The address of a web page. Anything else that Windows could open, such as a
/// file or the link of another program, does not fit in here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAddress(PrivateText);

impl WebAddress {
    /// Accepts what people write, such as `amazon.com`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, rest) = text.split_once("://").unwrap_or(("https", text));
        let scheme = scheme.to_ascii_lowercase();
        let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (host, path) = rest.split_at(host_end);
        // Without "@": "https://amazon.com@evil.example" opens evil.example.
        let is_host = !host.is_empty()
            && host.starts_with(|c: char| c.is_ascii_alphanumeric())
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
            && (host.contains('.') || host.split(':').next() == Some("localhost"));
        let is_plain = path
            .chars()
            .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '\\' | '^' | '`'));
        (matches!(scheme.as_str(), "http" | "https") && is_host && is_plain && text.len() <= 2000)
            .then(|| Self(PrivateText::new(format!("{scheme}://{rest}"))))
    }

    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_are_accepted() {
        for (text, address) in [
            ("amazon.com", "https://amazon.com"),
            (" HTTP://Example.com/a?b=c#d ", "http://Example.com/a?b=c#d"),
            ("localhost:3000/x", "https://localhost:3000/x"),
            ("https://a.example/r%C3%A9", "https://a.example/r%C3%A9"),
        ] {
            let parsed = WebAddress::parse(text).expect("a web page");
            assert_eq!(parsed.expose(), address);
        }
        for text in [
            "",
            "amazon",
            "https://",
            "file:///C:/Windows",
            "ms-settings:display",
            "javascript:alert(1)",
            "C:\\Windows\\notepad.exe",
            "\\\\server\\share.example",
            "https://amazon.com@evil.example",
            "https://amazon.com\\@evil.example",
            "https://a.example/\" --flag",
            "https://a.example/a b",
            "-flag.example",
            "https://аmazon.com",
        ] {
            assert_eq!(WebAddress::parse(text), None, "{text:?}");
        }
    }
}
