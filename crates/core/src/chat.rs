use crate::PrivateText;

/// The link that opens a new chat of an AI program in one folder.
///
/// Links of other programs can do anything, so only these fixed forms exist. The
/// user's words are never a part of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatLink {
    scheme: &'static str,
    address: PrivateText,
}

/// The name of the link, and everything before the folder.
///
/// Codex documents its link: <https://learn.chatgpt.com/docs/reference/commands>.
/// Claude documents `claude://code/new` only for folders on another computer.
const FORMS: [(&str, &str); 2] = [
    ("claude", "claude://code/new?folder="),
    ("codex", "codex://threads/new?path="),
];

impl ChatLink {
    /// One for each AI program that we know, the preferred one first.
    pub fn all(folder: &str) -> Vec<Self> {
        let mut path = String::new();
        for byte in folder.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
                path.push(byte.into());
            } else {
                path.push_str(&format!("%{byte:02X}"));
            }
        }
        FORMS
            .map(|(scheme, start)| Self {
                scheme,
                address: PrivateText::new(format!("{start}{path}")),
            })
            .to_vec()
    }

    /// The part before "://". Windows knows which app it belongs to.
    pub fn scheme(&self) -> &'static str {
        self.scheme
    }

    pub fn expose(&self) -> &str {
        self.address.expose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_cannot_change_the_link() {
        let links = ChatLink::all("C:\\my code&q=x#é");
        assert_eq!(
            links[1].expose(),
            "codex://threads/new?path=C%3A%5Cmy%20code%26q%3Dx%23%C3%A9"
        );
        assert!(!format!("{links:?}").contains("my%20code"));
    }
}
