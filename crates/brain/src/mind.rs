//! What every model in the cloud can do: it answers with steps, line by line.

use std::sync::mpsc::Receiver;
use std::task::Poll;
use std::time::Duration;

use crate::codex::CodexError;
use crate::hear::Patience;
use crate::live::LiveError;

/// What comes back while the model answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// A complete line. There may be more.
    Line(String),
    /// The words that the model has just said aloud, instead of steps.
    Aloud(String),
    /// The user said this while the model worked. The lines after it are the
    /// answer to it, and the ones before it are not wanted any more. Empty if
    /// the words are not known.
    User(String),
    /// The message is over. The model may write another one, often the same
    /// again, unless it is interrupted.
    Pause,
    /// Nothing new yet.
    Nothing,
    /// The answer is over.
    End,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MindError {
    #[error("the model could not be started")]
    NotStarted,
    /// It wrote only nonsense, or a line that never ended.
    #[error("the model did not answer")]
    Lost,
    #[error(transparent)]
    Codex(#[from] CodexError),
    #[error(transparent)]
    Live(#[from] LiveError),
}

impl MindError {
    /// Whether a new conversation may work.
    pub fn is_lost(&self) -> bool {
        matches!(
            self,
            Self::Lost
                | Self::Codex(CodexError::Lost)
                | Self::Live(LiveError::Lost | LiveError::Ended)
        )
    }
}

/// How fast the voice of a model is played.
pub const VOICE_RATE: u32 = 24_000;

/// How much a model read and wrote, in tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    pub read: u64,
    pub written: u64,
}

/// A model with one conversation at a time. Every picture is a JPEG.
pub trait Mind: Send {
    /// Asks something new. Then take the answer with [`Self::hear`].
    fn ask(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), MindError>;

    /// Tells it what its last steps led to, and waits for more.
    fn tell(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), MindError>;

    /// The next line of the answer. Waits no longer than `wait`.
    fn hear(&mut self, wait: Duration) -> Result<Said, MindError>;

    /// The rest of the answer is not wanted.
    fn leave(&mut self);

    /// Makes sure that an answer that was left is over. Returns whether there
    /// were more lines that nobody took.
    fn finish(&mut self) -> Result<bool, MindError>;

    /// Ends an answer at once.
    fn interrupt(&mut self);

    /// Begins a new conversation, which knows nothing of the old one.
    fn forget(&mut self) -> Result<(), MindError>;

    /// Whether a new conversation should begin, because this one got long and
    /// slow or will end soon.
    fn is_worn(&mut self) -> bool;

    /// Begins a new conversation with a stronger model, or with more thinking,
    /// until [`Self::relax`]. Returns whether there is such a thing.
    fn try_harder(&mut self) -> Result<bool, MindError> {
        Ok(false)
    }

    /// The next questions are easy again.
    fn relax(&mut self) {}

    /// Begins another conversation for a while, until [`Self::turn_back`].
    fn turn_away(&mut self, instructions: &str) -> Result<(), MindError>;

    fn turn_back(&mut self);

    /// Hears the user itself, and begins to answer: then go on with
    /// [`Self::hear`]. Returns the words, as far as it knows them, or `None` if
    /// nobody spoke or if `go_on` said no.
    ///
    /// `context` is asked again and again for what the model should know before
    /// it hears the user. While it is pending, the sound waits.
    ///
    /// Only a model that has ears can do this.
    fn listen(
        &mut self,
        _context: &mut dyn FnMut() -> Poll<Option<String>>,
        _sound: &Receiver<Vec<u8>>,
        _patience: Patience,
        _go_on: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<String>, MindError> {
        Ok(None)
    }

    /// Hears the user while it works. `is_over` means that nobody speaks any
    /// more. Call this often, also without sound. Only for a model with ears.
    fn overhear(&mut self, _sound: Vec<Vec<u8>>, _is_over: bool) -> Result<(), MindError> {
        Ok(())
    }

    /// What the user has said while it works, once nobody speaks any more.
    fn overheard(&self) -> &str {
        ""
    }

    /// Whether it has answered already to what the user said while it worked.
    /// Then do not ask it anything before that is done.
    fn is_ahead(&mut self) -> bool {
        false
    }

    /// What the model has said aloud since the last call, as [`VOICE_RATE`]
    /// samples a second of 16 bits. It comes about as fast as it is spoken.
    fn voice(&mut self) -> Vec<u8> {
        Vec::new()
    }

    /// The words that belong to the voice, as far as they are known now.
    fn saying(&self) -> &str {
        ""
    }

    /// What was used until now, if every use costs money.
    fn used(&self) -> Option<Used> {
        None
    }
}
