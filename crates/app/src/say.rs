//! Says the answers of a model that has no voice of its own.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use skymitt_brain::ElevenLabs;
use skymitt_platform_win::Speaker;
use skymitt_safety::shows_secret;

/// Nobody wants to hear more, and each character counts.
const LONGEST: usize = 500;

enum Order {
    GetReady,
    Say(String, u64),
}

#[derive(Debug, Default)]
struct Notes {
    /// The number of the words that are wanted now. 0 for none. Held while a piece
    /// goes to the speaker, so that none comes after [`Voice::stop`].
    wanted: Mutex<u64>,
    waiting: AtomicU32,
    has_failed: AtomicBool,
}

impl Notes {
    fn wanted(&self) -> MutexGuard<'_, u64> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Voice {
    orders: Sender<Order>,
    notes: Arc<Notes>,
    count: AtomicU64,
}

impl Voice {
    pub fn start(service: ElevenLabs, speaker: Arc<Speaker>) -> Self {
        let (orders, inbox) = mpsc::channel();
        let notes = Arc::<Notes>::default();
        let theirs = notes.clone();
        // It ends with the last sender.
        thread::spawn(move || run(service, &speaker, &inbox, &theirs));
        Self {
            orders,
            notes,
            count: AtomicU64::new(0),
        }
    }

    /// There will be something to say soon.
    pub fn get_ready(&self) {
        let _ = self.orders.send(Order::GetReady);
    }

    /// Returns at once. Something that looks like a password is not said, because
    /// it would leave the computer once more.
    pub fn say(&self, words: &str) {
        if words.trim().is_empty() || shows_secret(words) {
            return;
        }
        let number = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        *self.notes.wanted() = number;
        self.notes.has_failed.store(false, Ordering::SeqCst);
        self.notes.waiting.fetch_add(1, Ordering::SeqCst);
        let order = Order::Say(shortened(words).to_owned(), number);
        if self.orders.send(order).is_err() {
            self.notes.waiting.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Says nothing more. The speaker has to be stopped as well.
    pub fn stop(&self) {
        *self.notes.wanted() = 0;
    }

    /// Whether more sound can come.
    pub fn is_busy(&self) -> bool {
        *self.notes.wanted() > 0 && self.notes.waiting.load(Ordering::SeqCst) > 0
    }

    /// Whether the last words were not said, so the user has to read them.
    pub fn has_failed(&self) -> bool {
        self.notes.has_failed.load(Ordering::SeqCst)
    }
}

fn run(mut service: ElevenLabs, speaker: &Speaker, inbox: &Receiver<Order>, notes: &Notes) {
    let mut told = None;
    for order in inbox {
        let (words, number) = match order {
            // If it does not work now, `say` tries again and reports it.
            Order::GetReady => {
                let _ = service.get_ready();
                continue;
            }
            Order::Say(words, number) => (words, number),
        };
        let result = service.say(&words, &mut |sound| {
            let wanted = notes.wanted();
            if *wanted == number {
                speaker.play(sound);
            }
            *wanted == number
        });
        if let Err(why) = result {
            notes.has_failed.store(true, Ordering::SeqCst);
            if told != Some(why) {
                println!("I could not say the answer: {why}.");
                told = Some(why);
            }
        }
        notes.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Ends with a whole sentence if there is one.
fn shortened(words: &str) -> &str {
    let Some((end, _)) = words.char_indices().nth(LONGEST) else {
        return words;
    };
    let start = &words[..end];
    let sentence = start.rfind(['.', '!', '?']).map(|at| at + 1);
    &start[..sentence.or_else(|| start.rfind(' ')).unwrap_or(end)]
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Start a pretend service at this port, or leave it out for a voice that
    /// cannot be reached.
    #[test]
    #[ignore = "says a sentence, if there is a pretend service"]
    fn it_says_an_answer() {
        let port = std::env::var("SKYMITT_PRETEND").ok();
        let port = port.and_then(|port| port.parse().ok()).unwrap_or(9);
        let speaker = Arc::new(Speaker::new(skymitt_brain::VOICE_RATE));
        let voice = Voice::start(ElevenLabs::pretend(port), speaker.clone());
        voice.get_ready();
        let is_there = || voice.is_busy() || speaker.is_heard();
        let begin = Instant::now();
        voice.say("The first answer, which nobody wants to hear to the end.");
        assert!(is_there());
        while is_there() {
            assert!(begin.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(20));
        }
        println!("{:?}, failed: {}", begin.elapsed(), voice.has_failed());
        assert_eq!(voice.has_failed(), port == 9);

        voice.say("The second one.");
        thread::sleep(Duration::from_millis(900));
        voice.stop();
        speaker.hush();
        assert!(!is_there(), "it goes on");
    }

    #[test]
    fn a_password_is_never_said() {
        let speaker = Arc::new(Speaker::new(skymitt_brain::VOICE_RATE));
        let voice = Voice::start(ElevenLabs::pretend(9), speaker);
        voice.say("The password is: Tr0ub4dor&3");
        assert!(!voice.is_busy());
    }

    #[test]
    fn a_long_answer_ends_with_a_sentence() {
        assert_eq!(shortened("It is 408."), "It is 408.");
        let long = "Voilà une phrase entière. ".repeat(40);
        let short = shortened(&long);
        assert!(short.ends_with("entière.") && short.chars().count() <= LONGEST);
        assert_eq!(shortened(&"é".repeat(900)).chars().count(), LONGEST);
    }
}
