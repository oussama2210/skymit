use std::fmt;

/// Text that must never reach a log: typed text, element names, window titles.
///
/// `Debug` hides the content and there is no `Display`, so it cannot be printed
/// by accident. Use [`PrivateText::expose`] only to act on it or to show it to
/// the user.
#[derive(Clone, PartialEq, Eq)]
pub struct PrivateText(String);

impl PrivateText {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PrivateText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[private]")
    }
}
