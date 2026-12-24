//! The microphone and the speech service together.

use std::error::Error;
use std::ffi::OsString;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use clap::ValueEnum;
use skymitt_brain::{Deepgram, Ears, KeyCheck, KeyOf, Patience, check_key};
use skymitt_core::PrivateText;
use skymitt_platform_win::{
    Microphone, Mood, Overlay, SoundSource, delete_secret, installed_apps, load_secret,
    read_hidden_line, save_secret,
};

use crate::overhear::Transcribe;
use crate::windows_list;

/// A service that needs a key of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Service {
    /// Turns speech into text.
    Deepgram,
    /// Hears, sees and does the task: Gemini Live.
    Gemini,
    /// Turns text into speech, for a model without a voice.
    #[value(name = "elevenlabs", alias = "eleven-labs")]
    ElevenLabs,
}

impl Service {
    /// Its name in the Windows Credential Manager.
    fn place(self) -> &'static str {
        match self {
            Self::Deepgram => "deepgram",
            Self::Gemini => "gemini",
            Self::ElevenLabs => "elevenlabs",
        }
    }

    fn at_the_provider(self) -> KeyOf {
        match self {
            Self::Deepgram => KeyOf::Deepgram,
            Self::Gemini => KeyOf::Gemini,
            Self::ElevenLabs => KeyOf::ElevenLabs,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Deepgram => "Deepgram",
            Self::Gemini => "Gemini",
            Self::ElevenLabs => "ElevenLabs",
        }
    }
}

/// Saves a key that the user gave in the window, but not if the service says that
/// it is wrong. Returns whether the service said that it is right.
pub fn check_and_save(service: Service, key: &PrivateText) -> Result<bool, Box<dyn Error>> {
    let check = check_key(service.at_the_provider(), key);
    if check == KeyCheck::Wrong {
        let name = service.name();
        return Err(
            format!("{name} does not know this key. Copy it again, and paste it here.").into(),
        );
    }
    save_secret(service.place(), key)?;
    Ok(check == KeyCheck::Works)
}

pub fn forget_key(service: Service) -> Result<(), Box<dyn Error>> {
    Ok(delete_secret(service.place())?)
}

/// The service takes about 100 names.
const MOST_TERMS: usize = 40;

/// Short enough for an AI program that waits only 60 seconds for a tool.
pub const PATIENCE: Patience = Patience {
    silence: Duration::from_secs(20),
    total: Duration::from_secs(40),
};

/// The service that the words after `set-key` name, and whether there is more,
/// such as a key. Never shows the words.
fn service_in(words: &[OsString]) -> Result<(Service, bool), &'static str> {
    let Some(first) = words.first() else {
        return Ok((Service::Deepgram, false));
    };
    let service = first
        .to_str()
        .and_then(|word| Service::from_str(word, true).ok())
        .ok_or(
            "write only the name of the service: set-key deepgram, set-key elevenlabs or set-key gemini. Then I ask for the key",
        )?;
    Ok((service, words.len() > 1))
}

pub fn save_key(words: &[OsString]) -> Result<(), Box<dyn Error>> {
    let (service, has_more) = service_in(words)?;
    if has_more {
        println!(
            "The key does not belong in the command, because the terminal remembers commands. I did not
use it. Paste it below instead."
        );
    }
    if service == Service::Gemini {
        println!(
            "A key without billing works too, but only for a few requests a day. Then Google may use what
you send to improve its products, and people may read it."
        );
    }
    if service == Service::ElevenLabs {
        println!(
            "With it, \"skymitt talk\" says the answers of Codex aloud. Their text then goes to ElevenLabs."
        );
    }
    let name = service.name();
    println!("Now paste your {name} key here and press Enter. Nothing shows while you paste.");
    let key = read_hidden_line().map_err(|_| "run this in a terminal window")?;
    if key.expose().is_empty() {
        return Err("no key was given, so nothing changed".into());
    }
    save_secret(service.place(), &key)?;
    let next = match service {
        Service::Deepgram => "skymitt listen",
        Service::Gemini => "skymitt talk --with gemini",
        Service::ElevenLabs => "skymitt talk",
    };
    println!("Saved in the Windows Credential Manager. Try it with: {next}");
    Ok(())
}

/// Tries the microphone. Performs nothing.
pub fn run() -> Result<(), Box<dyn Error>> {
    let overlay = Overlay::start(skymitt_platform_win::Look::default(), || {})?;
    let terms = windows_list::app_names(&installed_apps()?);
    println!("Say something.");
    let microphone = Microphone::open(SoundSource::Microphone)?;
    match sentence(&overlay, &microphone, &terms, PATIENCE, &mut |_| true)? {
        Some(words) => println!("I heard: {words}"),
        None => println!("I heard nothing."),
    }
    Ok(())
}

pub fn key(service: Service) -> Result<PrivateText, Box<dyn Error>> {
    Ok(load_secret(service.place())?.ok_or(match service {
        Service::Deepgram => "There is no Deepgram key yet, so I cannot hear anything. The user has to run this in a terminal: skymitt set-key",
        Service::Gemini => "There is no Gemini key yet. The user has to run this in a terminal: skymitt set-key gemini",
        Service::ElevenLabs => "There is no ElevenLabs key yet. The user has to run this in a terminal: skymitt set-key elevenlabs",
    })?)
}

/// It was only a noise.
const NOISE: Duration = Duration::from_secs(4);
/// There were words, but nobody answers them, so they were for someone else.
const NO_ANSWER: Duration = Duration::from_secs(8);

/// Listens until one sentence is over, and not longer. `go_on` gets the words
/// so far.
pub fn sentence(
    overlay: &Overlay,
    microphone: &Microphone,
    terms: &[String],
    patience: Patience,
    go_on: &mut dyn FnMut(&str) -> bool,
) -> Result<Option<String>, Box<dyn Error>> {
    let ears = Deepgram::new(key(Service::Deepgram)?);
    let terms = &terms[..terms.len().min(MOST_TERMS)];
    with_sound(overlay, microphone, go_on, |sound, go_on| {
        Ok(ears.hear(sound, terms, patience, go_on)?)
    })
}

/// Gives the sound to `hear` and shows what it understands. If the microphone
/// is a held one, this ends soon after the voice.
pub fn with_sound(
    overlay: &Overlay,
    microphone: &Microphone,
    go_on: &mut dyn FnMut(&str) -> bool,
    hear: impl FnOnce(
        &Receiver<Vec<u8>>,
        &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<String>, Box<dyn Error>>,
) -> Result<Option<String>, Box<dyn Error>> {
    // The user must see that the sound of the computer is heard.
    let what = match microphone.source() {
        SoundSource::Microphone => "Listening",
        SoundSource::Computer => "Listening to the computer",
    };
    overlay.show(Mood::Waiting, what);
    let mut shown = String::new();
    let mut hope = Hope::default();
    hear(microphone.sound(), &mut |words| {
        if words != shown {
            words.clone_into(&mut shown);
            if microphone.source() == SoundSource::Microphone {
                overlay.show(Mood::Waiting, words);
            }
        }
        hope.is_left(microphone, words) && go_on(words)
    })
}

/// Whether there may still be a sentence for the AI in what a held microphone
/// hears.
#[derive(Default)]
struct Hope {
    /// The service gets the first words late if the model had to start.
    begin: Option<Instant>,
}

impl Hope {
    fn is_left(&mut self, microphone: &Microphone, words: &str) -> bool {
        let begin = self.begin.get_or_insert_with(Instant::now);
        let limit = if words.is_empty() { NOISE } else { NO_ANSWER };
        let quiet = microphone.quiet_for().unwrap_or_default();
        quiet.min(begin.elapsed()) < limit
    }
}

/// Turns one sentence into words without showing anything, for while a task runs.
pub fn transcriber(mut terms: Vec<String>) -> Result<Transcribe, Box<dyn Error>> {
    let ears = Deepgram::new(key(Service::Deepgram)?);
    terms.truncate(MOST_TERMS);
    Ok(Box::new(move |microphone, go_on| {
        let mut hope = Hope::default();
        let heard = ears.hear(microphone.sound(), &terms, PATIENCE, &mut |words| {
            hope.is_left(microphone, words) && go_on()
        });
        // The task does not need it, so a problem here must not end it.
        heard.ok().flatten()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_in_the_command_is_never_used_or_shown() {
        let read = |words: &[&str]| {
            let words: Vec<OsString> = words.iter().map(OsString::from).collect();
            service_in(&words)
        };
        assert_eq!(read(&[]), Ok((Service::Deepgram, false)));
        assert_eq!(read(&["Gemini"]), Ok((Service::Gemini, false)));
        assert_eq!(read(&["gemini", "made-up"]), Ok((Service::Gemini, true)));
        assert!(!read(&["made-up"]).unwrap_err().contains("made-up"));
    }
}
