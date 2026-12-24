use skymitt_core::{Assessment, Risk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    French,
}

/// Why an action does not simply run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Delete,
    /// A password or bank card field, recognised by its name.
    Secret,
    /// A script that does not stay in its program, or that hides what it does.
    Outside,
}

impl Kind {
    pub(crate) fn assessment(self) -> Assessment {
        match self {
            Kind::Delete => Assessment::new(Risk::Confirm, "this may delete something"),
            Kind::Outside => Assessment::new(
                Risk::Refuse,
                "a script may only work inside its program: no commands for Windows, no network, no other script files and no hidden code. Write it plainly, and use the other steps for the rest",
            ),
            Kind::Secret => Assessment::new(
                Risk::Refuse,
                "this field is for a password or a bank card, and bank and password data is not allowed",
            ),
        }
    }
}

/// Fixed sentences only. They never contain text from the screen, so they
/// cannot read anything private aloud or say what a web page wants. It also
/// means each one is recorded once and replayed.
pub(crate) fn question_for(kind: Option<Kind>, language: Language) -> &'static str {
    match (kind, language) {
        (Some(Kind::Delete), Language::English) => "This may delete something. Are you sure?",
        (Some(Kind::Delete), Language::French) => {
            "Cela peut supprimer quelque chose. Tu confirmes ?"
        }
        (_, Language::English) => "I need your approval for this. Are you sure?",
        (_, Language::French) => "J'ai besoin de ton accord. Tu confirmes ?",
    }
}
