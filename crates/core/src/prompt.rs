use crate::PrivateText;

/// The words of one approval question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// A fixed sentence, never text from the screen.
    pub question: &'static str,
    /// What exactly will happen.
    pub details: Vec<Detail>,
    pub yes: &'static str,
    pub no: &'static str,
    /// Stands on the yes button while there is more text to read.
    pub more: &'static str,
    /// Which keys answer.
    pub hint: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub name: &'static str,
    /// May come from an app or a web page, so it must look different from our
    /// own words.
    pub value: PrivateText,
}
