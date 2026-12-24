//! What the user can choose, and what follows from it.

/// Who does the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ai {
    Gemini,
    Codex,
}

/// A key that only the user can give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Hears, sees, does the task and speaks.
    Gemini,
    /// Hears the user for Codex.
    Deepgram,
    /// Speaks for Codex.
    ElevenLabs,
}

impl Key {
    pub const ALL: [Self; 3] = [Self::Gemini, Self::Deepgram, Self::ElevenLabs];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Gemini => "Gemini",
            Self::Deepgram => "Deepgram",
            Self::ElevenLabs => "ElevenLabs",
        }
    }
}

/// Pages in the browser. Never an address from anywhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// Where the user makes this key.
    Key(Key),
    /// Where the Codex app comes from.
    Codex,
}

impl Link {
    pub fn address(self) -> &'static str {
        match self {
            Self::Key(Key::Gemini) => "https://aistudio.google.com/apikey",
            Self::Key(Key::Deepgram) => "https://console.deepgram.com/",
            Self::Key(Key::ElevenLabs) => "https://elevenlabs.io/app/settings/api-keys",
            Self::Codex => "https://chatgpt.com/codex",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    /// `None` until the user has chosen.
    pub ai: Option<Ai>,
    /// Listens without a click on the cloud.
    pub is_hands_free: bool,
    /// Says the answers aloud.
    pub speaks: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            ai: None,
            is_hands_free: false,
            speaks: true,
        }
    }
}

/// What the start button does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Talk,
    /// Begins with a task that the user has typed.
    Type(String),
}

/// How saving a key ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    Works,
    /// The service gave no clear answer, for example without the internet.
    Unchecked,
}

/// What is there for the AI that the user has chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Has {
    pub gemini: bool,
    pub deepgram: bool,
    pub eleven_labs: bool,
    pub codex: bool,
}

impl Has {
    pub fn key(self, key: Key) -> bool {
        match key {
            Key::Gemini => self.gemini,
            Key::Deepgram => self.deepgram,
            Key::ElevenLabs => self.eleven_labs,
        }
    }

    pub fn set(&mut self, key: Key, is_there: bool) {
        match key {
            Key::Gemini => self.gemini = is_there,
            Key::Deepgram => self.deepgram = is_there,
            Key::ElevenLabs => self.eleven_labs = is_there,
        }
    }

    /// Whether this AI can do anything at all.
    pub fn can_work(self, ai: Ai) -> bool {
        match ai {
            Ai::Gemini => self.gemini,
            Ai::Codex => self.codex,
        }
    }

    /// Whether the user can speak to it. Otherwise only typing is left.
    pub fn can_hear(self, ai: Ai) -> bool {
        self.can_work(ai)
            && match ai {
                Ai::Gemini => true,
                Ai::Codex => self.deepgram,
            }
    }

    /// Whether it can say its answers.
    pub fn can_speak(self, ai: Ai) -> bool {
        match ai {
            Ai::Gemini => true,
            Ai::Codex => self.eleven_labs,
        }
    }
}

/// People copy keys with spaces or a line end. A key never has any inside.
pub(crate) fn clean(words: &str) -> Option<&str> {
    let words = words.trim();
    let is_key = !words.is_empty() && words.chars().all(|letter| letter.is_ascii_graphic());
    is_key.then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_needs_no_key_to_type_and_one_to_speak() {
        let mut has = Has {
            codex: true,
            ..Has::default()
        };
        assert!(has.can_work(Ai::Codex) && !has.can_hear(Ai::Codex));
        has.set(Key::Deepgram, true);
        // Without ElevenLabs the answers are only shown.
        assert!(has.can_hear(Ai::Codex) && !has.can_speak(Ai::Codex));
        has.set(Key::ElevenLabs, true);
        assert!(has.can_speak(Ai::Codex));
        has.codex = false;
        assert!(!has.can_hear(Ai::Codex));
    }

    #[test]
    fn gemini_needs_one_key_for_everything() {
        let mut has = Has::default();
        assert!(!has.can_work(Ai::Gemini) && !has.can_hear(Ai::Gemini));
        has.set(Key::Gemini, true);
        assert!(has.can_hear(Ai::Gemini) && has.can_speak(Ai::Gemini));
    }

    #[test]
    fn a_key_is_one_word() {
        assert_eq!(clean("  made-up\r\n"), Some("made-up"));
        assert_eq!(clean("   "), None);
        // Something else was on the clipboard.
        assert_eq!(clean("my made-up key"), None);
        assert_eq!(clean("clé"), None);
    }

    #[test]
    fn every_page_is_encrypted() {
        let keys = Key::ALL.map(Link::Key);
        for link in keys.into_iter().chain([Link::Codex]) {
            assert!(link.address().starts_with("https://"));
        }
    }
}
