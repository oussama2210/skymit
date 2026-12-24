use crate::{Action, Element, WindowInfo};

/// Ordered from harmless to forbidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Low,
    Normal,
    /// Ask the user first.
    Confirm,
    /// Never run, even if the user would agree.
    Refuse,
}

/// A risk level and why. The reason is fixed text from our own code, so it
/// never holds screen content and is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub risk: Risk,
    pub reason: &'static str,
}

impl Assessment {
    pub const fn new(risk: Risk, reason: &'static str) -> Self {
        Self { risk, reason }
    }

    /// The stricter of the two. On a tie, keeps `self`.
    pub(crate) fn stricter(self, other: Self) -> Self {
        if other.risk > self.risk { other } else { self }
    }
}

/// Extra rules on top of the fixed floor, such as word lists for "Send" and
/// "Supprimer". It can make the gate stricter but never weaker.
pub trait RiskClassifier: Send + Sync {
    /// `target` is the element that is clicked, or the one with the focus for
    /// typing and keys. It is `None` when nothing is known to have the focus.
    /// `window` is `None` for opening something, which needs no window.
    fn classify(
        &self,
        action: &Action,
        target: Option<&Element>,
        window: Option<&WindowInfo>,
    ) -> Assessment;
}
