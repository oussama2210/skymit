//! Hears the user while a task runs, so that "stop" and "no, the other
//! one" need no click.
//!
//! The microphone is a held one: without a voice, no sound leaves
//! `microphone.rs`. What is said while a question about deleting is open is
//! thrown away. It can only be an answer, and an answer never goes to the model.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use skymitt_brain::{Mind, MindError};
use skymitt_platform_win::{Microphone, Noticed};
use skymitt_safety::{is_goodbye, is_stop};

/// When nobody has spoken for so long, the sentence is over.
const PAUSE: Duration = Duration::from_secs(1);
const GLANCE: Duration = Duration::from_millis(100);

/// Turns one sentence into words, as long as the second one says yes.
pub type Transcribe =
    Box<dyn FnMut(&Microphone, &mut dyn FnMut() -> bool) -> Option<String> + Send>;

pub enum Ear {
    /// The model hears the user itself.
    Model(Direct),
    /// A service turns it into words, in the background.
    Service(Attendant),
}

pub struct Direct {
    microphone: Microphone,
    questions: Arc<AtomicU32>,
    /// How many there were when it listened last.
    asked: u32,
    /// Somebody speaks.
    is_open: bool,
}

pub struct Attendant {
    thread: JoinHandle<Microphone>,
    words: Receiver<String>,
    wishes: Arc<Wishes>,
}

#[derive(Default)]
struct Wishes {
    /// No new sentence is wanted.
    is_over: AtomicBool,
    /// Also not the end of this one.
    is_cut: AtomicBool,
}

/// What is there when the task is over.
pub struct Left {
    /// `None` if it went away.
    pub microphone: Option<Microphone>,
    /// Somebody is in the middle of a sentence, and the microphone has its rest.
    is_speaking: bool,
    /// They came too late for the task.
    pub words: Option<String>,
}

impl Left {
    pub fn is_speaking(&self) -> bool {
        self.is_speaking
    }
}

impl Ear {
    /// `questions` is odd while a question to the user is open.
    pub fn of_the_model(microphone: Microphone, questions: Arc<AtomicU32>) -> Self {
        let asked = questions.load(Ordering::SeqCst);
        Self::Model(Direct {
            microphone,
            questions,
            asked,
            is_open: false,
        })
    }

    /// `stop` runs at once when the user says stop, also in the middle of a step.
    pub fn of_a_service(
        microphone: Microphone,
        questions: Arc<AtomicU32>,
        mut transcribe: Transcribe,
        stop: impl Fn() + Send + 'static,
    ) -> Self {
        let (sender, words) = mpsc::channel();
        let wishes = Arc::<Wishes>::default();
        let theirs = wishes.clone();
        let thread = thread::spawn(move || {
            attend(
                &microphone,
                &questions,
                &theirs,
                &mut transcribe,
                &|words| {
                    if is_stop(&words) || is_goodbye(&words) {
                        stop();
                    }
                    // Fails only if the program ends.
                    let _ = sender.send(words);
                },
            );
            microphone
        });
        Self::Service(Attendant {
            thread,
            words,
            wishes,
        })
    }

    /// What the user said since the last time. A model that hears it itself
    /// answers by itself, so this returns only "stop" or "close yourself" then.
    /// Call it often.
    pub fn hear(&mut self, mind: &mut dyn Mind) -> Result<Option<String>, MindError> {
        match self {
            Self::Model(ear) => ear.hear(mind),
            Self::Service(ear) => Ok(ear.words.try_recv().ok()),
        }
    }

    /// Whether the model hears the user at this moment. Then nothing may come
    /// out of the speakers, or it would hear itself.
    pub fn is_hearing(&self) -> bool {
        matches!(self, Self::Model(ear) if ear.is_open)
    }

    /// The task is over. Waits for the end of a sentence, unless `is_cut`.
    pub fn end(self, is_cut: bool) -> Left {
        match self {
            Self::Model(ear) => {
                let is_speaking = !is_cut && ear.is_open;
                if !is_speaking {
                    ear.microphone.hold();
                }
                Left {
                    microphone: Some(ear.microphone),
                    is_speaking,
                    words: None,
                }
            }
            Self::Service(ear) => {
                ear.wishes.is_over.store(true, Ordering::SeqCst);
                ear.wishes.is_cut.store(is_cut, Ordering::SeqCst);
                let microphone = ear.thread.join().ok();
                let words: Vec<_> = ear.words.try_iter().collect();
                Left {
                    microphone,
                    is_speaking: false,
                    words: (!is_cut && !words.is_empty()).then(|| words.join(" ")),
                }
            }
        }
    }
}

impl Direct {
    fn hear(&mut self, mind: &mut dyn Mind) -> Result<Option<String>, MindError> {
        let asked = self.questions.load(Ordering::SeqCst);
        if asked != self.asked {
            self.asked = asked;
            self.microphone.hold();
            mind.overhear(Vec::new(), std::mem::take(&mut self.is_open))?;
            return Ok(None);
        }
        let is_voice = self.microphone.noticed() == Ok(Noticed::Voice);
        self.is_open |= is_voice;
        let sound = if is_voice {
            self.microphone.sound().try_iter().collect()
        } else {
            Vec::new()
        };
        let is_quiet = self
            .microphone
            .quiet_for()
            .is_none_or(|quiet| quiet > PAUSE);
        let is_over = self.is_open && is_quiet;
        if is_over {
            self.microphone.hold();
            self.is_open = false;
        }
        mind.overhear(sound, is_over)?;
        let words = mind.overheard();
        Ok((is_stop(words) || is_goodbye(words)).then(|| words.to_owned()))
    }
}

/// Listens until the task is over.
fn attend(
    microphone: &Microphone,
    questions: &AtomicU32,
    wishes: &Wishes,
    transcribe: &mut Transcribe,
    say: &dyn Fn(String),
) {
    let asked = || questions.load(Ordering::SeqCst);
    while !wishes.is_over.load(Ordering::SeqCst) {
        match microphone.noticed() {
            // Then the user can still click.
            Err(_) => return,
            Ok(Noticed::Voice) => {}
            Ok(_) => {
                thread::sleep(GLANCE);
                continue;
            }
        }
        let before = asked();
        let words = transcribe(microphone, &mut || !wishes.is_cut.load(Ordering::SeqCst));
        microphone.hold();
        let is_answer = before % 2 == 1 || asked() != before;
        if let Some(words) = words.filter(|_| !is_answer) {
            say(words);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::f32::consts::TAU;
    use std::time::Instant;

    use skymitt_brain::Said;

    use super::*;

    /// Syllables with many tones on top of each other, as in a throat.
    pub fn voice(seconds: f32) -> Vec<Vec<u8>> {
        let samples: Vec<u8> = (0..(seconds * 16_000.0) as usize)
            .flat_map(|at| {
                let time = at as f32 / 16_000.0;
                let shape = ((time % 0.25 / 0.18).min(1.0) * TAU / 2.0).sin();
                let tone = |n: i32| (TAU * 130.0 * n as f32 * time).sin() / n as f32;
                let tones: f32 = (1..12).map(tone).sum();
                ((tones * shape * 2_000.0) as i16).to_le_bytes()
            })
            .collect();
        samples.chunks(2_560).map(<[u8]>::to_vec).collect()
    }

    pub fn silence(seconds: f32) -> Vec<Vec<u8>> {
        vec![vec![0; 2_560]; (seconds / 0.08) as usize]
    }

    /// Only notes what it hears.
    #[derive(Default)]
    struct Pretend {
        pieces: usize,
        ends: usize,
        words: &'static str,
    }

    impl Mind for Pretend {
        fn ask(&mut self, _: &str, _: &[&[u8]]) -> Result<(), MindError> {
            Ok(())
        }
        fn tell(&mut self, _: &str, _: &[&[u8]]) -> Result<(), MindError> {
            Ok(())
        }
        fn hear(&mut self, _: Duration) -> Result<Said, MindError> {
            Ok(Said::End)
        }
        fn leave(&mut self) {}
        fn finish(&mut self) -> Result<bool, MindError> {
            Ok(false)
        }
        fn interrupt(&mut self) {}
        fn forget(&mut self) -> Result<(), MindError> {
            Ok(())
        }
        fn is_worn(&mut self) -> bool {
            false
        }
        fn turn_away(&mut self, _: &str) -> Result<(), MindError> {
            Ok(())
        }
        fn turn_back(&mut self) {}
        fn overhear(&mut self, sound: Vec<Vec<u8>>, is_over: bool) -> Result<(), MindError> {
            self.pieces += sound.len();
            self.ends += usize::from(is_over);
            Ok(())
        }
        fn overheard(&self) -> &str {
            self.words
        }
    }

    /// Listens for so long. Returns what was said.
    fn listen(ear: &mut Ear, mind: &mut Pretend, seconds: f32) -> Vec<String> {
        let begin = Instant::now();
        let mut said = Vec::new();
        while begin.elapsed().as_secs_f32() < seconds {
            said.extend(ear.hear(mind).expect("fine"));
            thread::sleep(Duration::from_millis(20));
        }
        said
    }

    #[test]
    fn the_model_gets_only_sound_with_a_voice() {
        let sound = [silence(1.0), voice(0.8), silence(9.0)].concat();
        let questions = Arc::<AtomicU32>::default();
        let mut ear = Ear::of_the_model(Microphone::pretend(sound), questions.clone());
        let mut mind = Pretend::default();
        assert!(listen(&mut ear, &mut mind, 0.8).is_empty());
        assert_eq!((mind.pieces, mind.ends), (0, 0));
        assert!(listen(&mut ear, &mut mind, 3.0).is_empty());
        // The voice, a little from before it, and the second after it.
        assert!((18..=36).contains(&mind.pieces), "{} pieces", mind.pieces);
        assert_eq!(mind.ends, 1);
        mind.words = "stop the music";
        assert!(listen(&mut ear, &mut mind, 0.1).is_empty());
        mind.words = "Stop.";
        assert_eq!(listen(&mut ear, &mut mind, 0.01), ["Stop."]);
        let left = ear.end(false);
        assert!(left.microphone.is_some() && !left.is_speaking && left.words.is_none());
    }

    #[test]
    fn nothing_that_is_said_to_a_question_reaches_the_model() {
        let sound = [silence(0.4), voice(1.0), silence(9.0)].concat();
        let questions = Arc::<AtomicU32>::default();
        let mut ear = Ear::of_the_model(Microphone::pretend(sound), questions.clone());
        let mut mind = Pretend::default();
        // While it is open, the step that asks keeps this thread busy.
        questions.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(1_700));
        questions.fetch_add(1, Ordering::SeqCst);
        listen(&mut ear, &mut mind, 1.0);
        assert_eq!(mind.pieces, 0);
    }

    /// Two sentences and a service that understands each.
    fn attended(questions: &Arc<AtomicU32>, words: &'static [&str]) -> (Ear, Receiver<()>) {
        let (stopped, stops) = mpsc::channel();
        let mut words = words.iter();
        let transcribe: Transcribe = Box::new(move |microphone, go_on| {
            while microphone
                .quiet_for()
                .is_some_and(|quiet| quiet < PAUSE / 2)
            {
                if !go_on() {
                    return None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            words.next().map(|&words| words.to_owned())
        });
        let sound = [
            silence(0.4),
            voice(0.6),
            silence(1.2),
            voice(0.6),
            silence(9.0),
        ]
        .concat();
        let microphone = Microphone::pretend(sound);
        let ear = Ear::of_a_service(microphone, questions.clone(), transcribe, move || {
            let _ = stopped.send(());
        });
        (ear, stops)
    }

    #[test]
    fn a_service_gives_the_words_and_stop_works_at_once() {
        let questions = Arc::<AtomicU32>::default();
        let (mut ear, stops) = attended(&questions, &["No, the other one.", "Stop."]);
        let mut mind = Pretend::default();
        assert_eq!(listen(&mut ear, &mut mind, 1.9), ["No, the other one."]);
        assert!(stops.try_recv().is_err());
        // Nobody asks the ear, as in the middle of a step.
        assert!(stops.recv_timeout(Duration::from_secs(3)).is_ok());
        assert_eq!(listen(&mut ear, &mut mind, 0.1), ["Stop."]);
        assert!(ear.end(true).words.is_none());
    }

    #[test]
    fn the_last_sentence_is_kept_and_an_answer_is_not() {
        let questions = Arc::<AtomicU32>::default();
        let (mut ear, _stops) = attended(&questions, &["Yes, do it.", "And close it."]);
        thread::sleep(Duration::from_millis(500));
        questions.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(1_200));
        questions.fetch_add(1, Ordering::SeqCst);
        let said = listen(&mut ear, &mut Pretend::default(), 0.9);
        assert!(said.is_empty(), "{said:?} was an answer");
        // The task ends in the middle of the second sentence.
        let left = ear.end(false);
        assert_eq!(left.words.as_deref(), Some("And close it."));
        assert!(left.microphone.is_some());
    }
}
