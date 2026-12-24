//! `skymitt talk`: the user speaks, and Codex or Gemini does it (`run.rs`).
//! Gemini hears the user itself, for Codex Deepgram does. With `--to` the words go to an AI program as if the user had typed them.
//!
//! The microphone is open only in a conversation, which begins and ends with a
//! click on the cloud. While the model works, no sound leaves `microphone.rs`
//! until somebody speaks (`overhear.rs`). With `--hands-free` it is like that
//! all the time. While another AI uses the computer, the microphone is closed.

use std::error::Error;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_brain::{ElevenLabs, End, Limits, Message, MindError, Patience, VOICE_RATE, drive};
use skymitt_core::{ChatLink, Fit, InstalledApp, Open, find_apps};
use skymitt_platform_win::{
    InputWatch, Look, Microphone, Mood, Noticed, Overlay, Shown, Sign, Speaker, app_of_link,
    installed_apps, open_windows,
};
use skymitt_safety::{is_goodbye, is_stop};

use crate::ahead::Ahead;
use crate::desk::{CLIPBOARD_NOTICE, Desk};
use crate::feed::Feed;
use crate::listen::Service;
use crate::overhear::Ear;
use crate::run::{Brain, GOODBYE_WORDS, Model, Starting};
use crate::say::Voice;
use crate::session::{self, Answer, Sessions};
use crate::{apps, listen, steps, window, windows_list};

/// How long to wait for the first words.
const FIRST_SILENCE: Duration = Duration::from_secs(20);
/// After a message, the user first reads the answer.
const LATER_SILENCE: Duration = Duration::from_secs(60);
/// The service finds the end of a sentence. This is only for the case that it
/// never does, such as in a loud room.
const LONGEST_SENTENCE: Duration = Duration::from_secs(5 * 60);
/// How often to look for a click or for an AI that begins to work.
const GLANCE: Duration = Duration::from_millis(200);
/// How long a problem stays on the screen.
const READING_TIME: Duration = Duration::from_secs(8);
/// How long "Goodbye" stays.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// How long the window with the start button may take to close.
const CLOSING_TIME: Duration = Duration::from_secs(3);
/// How long an answer stays before the microphone opens again.
const LONGEST_READING: Duration = Duration::from_secs(6);

#[derive(clap::Args)]
#[command(after_help = "\
Click the cloud, then speak. Codex does what you say, with your ChatGPT plan.
With --with gemini, Gemini Live hears you and does it, with your Gemini key.
With --to, or without the Codex app, each sentence is typed into an AI app and sent.
Click the cloud again, or say \"stop\", to end the conversation. Say \"close yourself\" to end the program.
With --hands-free there is no click: just speak. A click on the cloud turns the microphone off.
Ctrl+C in this terminal ends the program.")]
pub struct Args {
    /// Types your words into this app, such as Codex or Claude.
    #[arg(long, conflicts_with = "with")]
    to: Option<String>,
    /// Where a new session in that app begins. Without it, the folder of the
    /// source code.
    #[arg(long, requires = "to")]
    folder: Option<PathBuf>,
    /// Uses this text instead of listening, and ends. Needs no Deepgram key.
    /// Repeat it for a talk with several sentences.
    #[arg(long)]
    say: Vec<String>,
    /// Listens all the time, without a click. The sound stays on this computer
    /// until somebody speaks.
    #[arg(long, conflicts_with = "to")]
    hands_free: bool,
    /// Only shows the answers. Without it, Gemini also says them, and for Codex
    /// ElevenLabs does, if you have saved a key for it.
    #[arg(long)]
    no_voice: bool,
    /// Another voice of your ElevenLabs account, by its id.
    #[arg(long, value_name = "ID", conflicts_with_all = ["to", "no_voice"])]
    voice: Option<String>,
    /// Begins with a task that comes through the standard input. It is not an
    /// argument, because every program can read those.
    #[arg(long, hide = true, conflicts_with_all = ["to", "say"])]
    typed: bool,
    #[command(flatten)]
    model: Model,
}

pub fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    if Sign::Talk.is_shown() {
        return Err("skymitt talk is running already".into());
    }
    let _sign = Sign::Talk.show();
    args.model.check()?;
    let can_hear = args.model.can_hear() || listen::key(Service::Deepgram).is_ok();
    if args.say.is_empty() && !args.typed && !can_hear {
        listen::key(Service::Deepgram)?;
    }
    let task = if args.typed { typed()? } else { None };
    let mut line = Line::open(args)?;
    if args.typed && line.helper.is_none() {
        return Err("the Codex app is not on this computer".into());
    }
    line.is_mute = !can_hear;
    line.obey_the_window();
    let _ready = Sign::Ready.show();
    if line.helper.is_some() {
        println!("{}", args.model.notice());
        if !args.no_voice {
            println!("{}", line.about_the_voice());
        }
    } else if args.hands_free {
        // An AI app would get every word that is said in the room.
        return Err("--hands-free needs the Codex app, or --with gemini".into());
    }
    println!("{CLIPBOARD_NOTICE}");
    if !args.say.is_empty() {
        line.get_ready()?;
        for words in &args.say {
            while line.is_working() {
                thread::sleep(GLANCE);
            }
            println!("You: {words}");
            line.send(words)?;
            println!("Skymitt: {}", line.mood.1);
            if line.is_over() {
                break;
            }
        }
        return Ok(());
    }
    println!(
        "{}",
        if args.hands_free {
            HANDS_FREE_NOTICE
        } else {
            "Click the cloud at the top of the screen, then speak. Ctrl+C ends this."
        }
    );
    if line.helper.is_some() {
        println!("{WHILE_IT_WORKS}");
    }
    if let Some(task) = task {
        line.do_typed(&task)?;
        if !can_hear {
            return line.wait_for_the_next();
        }
    }
    while !line.is_leaving() {
        line.talk()?;
    }
    println!("{GOODBYE_WORDS}");
    line.show(Mood::Speaking, GOODBYE_WORDS);
    thread::sleep(LAST_WORDS);
    Ok(())
}

/// The task that the user typed in the window.
fn typed() -> Result<Option<String>, Box<dyn Error>> {
    let mut words = String::new();
    io::stdin().read_to_string(&mut words)?;
    let words = words.trim();
    Ok((!words.is_empty()).then(|| words.to_owned()))
}

const READY: &str = "Click to talk";
/// Nobody can hear the user, so the click opens the window.
const READY_TO_TYPE: &str = "Click to type";
const LISTENING: &str = "Listening";
const HANDS_FREE_NOTICE: &str = "\
Just speak. The microphone stays open, but its sound stays on this computer until somebody speaks. Then \
that sentence is sent, and Gemini also gets the text of the window in front, even if you were talking to \
another person. While the computer plays sound, or while the screen is locked, it hears nothing.
Click the cloud to turn the microphone off. Ctrl+C ends this.";

const WHILE_IT_WORKS: &str = "\
While it works you can go on speaking, such as \"no, the other one\" or \"stop\". What you say while it asks \
you about deleting is not used: answer with a click.";

/// What came out of listening.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Heard {
    Words(String),
    Silence,
    /// An AI began to work, so the microphone was closed.
    Interrupted,
}

/// What a conversation needs. Tests use a made-up one.
trait Room {
    /// The user clicked the cloud again or pressed stop.
    fn is_over(&mut self) -> bool;
    /// An AI uses the computer.
    fn is_working(&mut self) -> bool;
    fn hear(&mut self, silence: Duration) -> Result<Heard, Box<dyn Error>>;
    fn send(&mut self, words: &str) -> Result<(), Box<dyn Error>>;
    fn wait(&mut self);
    /// The user wants the program to close.
    fn leave(&mut self);
}

fn converse(room: &mut impl Room) -> Result<(), Box<dyn Error>> {
    let mut silence = FIRST_SILENCE;
    let mut unsent: Option<String> = None;
    while !room.is_over() {
        if room.is_working() {
            silence = LATER_SILENCE;
            room.wait();
            continue;
        }
        // The user may have spoken just as the AI began.
        if let Some(words) = unsent.take() {
            room.send(&words)?;
            silence = LATER_SILENCE;
            continue;
        }
        match room.hear(silence)? {
            Heard::Words(words) if is_goodbye(&words) => {
                room.leave();
                return Ok(());
            }
            Heard::Words(words) if is_stop(&words) => return Ok(()),
            Heard::Words(words) => unsent = Some(words),
            Heard::Silence => return Ok(()),
            Heard::Interrupted => {}
        }
    }
    Ok(())
}

/// The model that does it. One conversation with the user is one with the model,
/// so "and now the second one" is understood.
struct Helper {
    model: Model,
    sessions: Sessions,
    starting: Option<Starting>,
    brain: Option<Brain>,
    /// What the model knows about the screen.
    feed: Feed,
    /// What happened without the model since its last answer.
    unheard: Vec<String>,
    /// The model heard the last words itself, and has begun to answer.
    has_heard: bool,
    /// It got something to do in this conversation.
    has_worked: bool,
    is_hands_free: bool,
    /// Plays the answers. `None` if nobody can say them.
    speaker: Option<Arc<Speaker>>,
    /// Says them for a model without a voice.
    voice: Option<Voice>,
    note: fn(&str),
}

/// How a task of the helper ended.
enum Ended {
    /// What the user should know, also if it did not work.
    Words(String),
    Stopped,
}

impl Helper {
    /// The model starts while the user speaks.
    fn warm_up(&mut self) -> Result<(), Box<dyn Error>> {
        if self.brain.is_none() && self.starting.is_none() {
            self.feed = Feed::default();
            self.unheard.clear();
            self.starting = Some(self.model.start(true, self.speaker.clone())?);
        }
        Ok(())
    }

    fn forget(&mut self) {
        self.brain = None;
        self.starting = None;
        (self.has_heard, self.has_worked) = (false, false);
    }

    /// The model, as soon as it is ready.
    fn brain(&mut self) -> Result<&mut Brain, MindError> {
        if let Some(starting) = self.starting.take() {
            let mut brain = starting.wait()?;
            (brain.is_spoken, brain.note) = (true, self.note);
            brain.is_always_open = self.is_hands_free;
            self.brain = Some(brain);
        }
        self.brain.as_mut().ok_or(MindError::NotStarted)
    }

    /// Lets the model hear the user. As soon as somebody speaks, it also gets
    /// the window in front, because it begins to answer right after the sentence.
    fn listen(
        &mut self,
        microphone: &Microphone,
        patience: Patience,
        go_on: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<String>, Box<dyn Error>> {
        let allowed = apps::allowed()?;
        let mut ahead = Ahead::default();
        if microphone.is_speaking() {
            ahead.begin(&allowed);
        }
        self.warm_up()?;
        if self.brain()?.refresh()? {
            self.feed = Feed::default();
        }
        let brain = self.brain.as_mut().ok_or(MindError::NotStarted)?;
        let feed = &mut self.feed;
        let mut context = || {
            if microphone.is_speaking() {
                ahead.begin(&allowed);
            }
            let seen = ahead.take();
            seen.map(|seen| seen.and_then(|seen| session::in_front(feed, seen)))
        };
        let words = brain.listen(&mut context, microphone.sound(), patience, go_on)?;
        self.has_heard = words.is_some();
        Ok(words)
    }

    /// With an `ear`, the user can say more in the meantime.
    fn work(
        &mut self,
        desk: Desk,
        words: &str,
        ear: Option<&mut Ear>,
    ) -> Result<Ended, Box<dyn Error>> {
        self.warm_up()?;
        self.has_worked = true;
        let windows = match self
            .sessions
            .start_under(desk, std::mem::take(&mut self.feed))
        {
            Ok(windows) => windows,
            Err(why) => {
                self.forget();
                self.sessions.leave();
                return Err(why);
            }
        };
        let result = self.answer(words, windows, ear);
        let is_stopped = !self.sessions.is_live();
        self.feed = self.sessions.leave();
        match result {
            _ if is_stopped => Ok(Ended::Stopped),
            Ok(words) => {
                if words.is_empty() {
                    // The model began anew, and knows no window.
                    self.feed = Feed::default();
                }
                Ok(Ended::Words(words))
            }
            // Without a model there is no talk. Everything else can be said again.
            Err(why) if why.is::<MindError>() => {
                self.forget();
                Err(why)
            }
            Err(_) => Ok(Ended::Words("I could not finish this.".to_owned())),
        }
    }

    fn answer(
        &mut self,
        words: &str,
        windows: String,
        ear: Option<&mut Ear>,
    ) -> Result<String, Box<dyn Error>> {
        let has_heard = std::mem::take(&mut self.has_heard);
        // If the model heard it, it is doing it already.
        if !has_heard
            && let Some(step) = as_step(words, self.sessions.apps())
            && self.sessions.check(std::slice::from_ref(&step)).is_ok()
        {
            (self.note)(&format!("at once: {step}"));
            match self.sessions.step(&step) {
                Ok(_) => {
                    self.unheard
                        .push(format!("The user said “{words}”, and it was done."));
                    return Ok("Done.".to_owned());
                }
                Err(why) if self.sessions.is_live() => {
                    self.unheard.push(format!("I tried “{step}”, but: {why}"));
                }
                Err(why) => return Err(why),
            }
        }
        self.brain()?;
        self.unheard.push(windows);
        // Its first steps are on their way, and it sees the window after them.
        let window = if has_heard {
            None
        } else {
            self.sessions.in_front()
        };
        let window = window.unwrap_or_else(|| String::new().into());
        self.unheard.push(window.text);
        let now = Answer {
            text: std::mem::take(&mut self.unheard).join("\n\n"),
            ..window
        };
        let brain = self.brain.as_mut().ok_or(MindError::NotStarted)?;
        brain.work(&mut self.sessions, words, now, ear)
    }
}

/// What the user says is sometimes a step already, such as "Open Chrome." Then
/// no model is needed. It goes through the same gate.
fn as_step(words: &str, apps: &[InstalledApp]) -> Option<String> {
    let words = words.trim().trim_end_matches(['.', '!', '?']);
    let (verb, rest) = words.split_once(' ')?;
    let verb = verb.to_lowercase();
    let is_clear = match verb.as_str() {
        "scroll" | "press" => true,
        // A name that is only similar may be something else.
        "open" => !matches!(
            find_apps(apps, rest).first(),
            None | Some((Fit::Similar(_), _))
        ),
        _ => false,
    };
    is_clear.then(|| format!("{verb} {}", rest.trim()))
}

/// Where the words go.
#[derive(Debug, Clone)]
struct Target {
    app: InstalledApp,
    /// Only for the first message, if the app is not open.
    link: Option<ChatLink>,
}

/// The real room: the cloud, the microphone and the AI program.
struct Line {
    installed: Vec<InstalledApp>,
    to: Option<InstalledApp>,
    links: Vec<ChatLink>,
    target: Option<Target>,
    /// Does what the user says. Without it, the words are typed into an app.
    helper: Option<Helper>,
    /// Gone while an AI works, because the AI has a cloud of its own.
    overlay: Option<Arc<Overlay>>,
    mood: (Mood, String),
    clicks: Receiver<()>,
    clicked: mpsc::Sender<()>,
    is_stopped: Arc<AtomicBool>,
    watch: Arc<Mutex<Weak<InputWatch>>>,
    is_hands_free: bool,
    /// Nobody can hear the user, who types in the window instead.
    is_mute: bool,
    /// The user turned the microphone off.
    is_off: bool,
    /// The user told it to close.
    is_leaving: bool,
    /// The user pressed Stop in the window.
    is_told: Arc<AtomicBool>,
    /// Somebody speaks already, and the next sentence is in it.
    microphone: Option<Microphone>,
    /// One that nobody listens to now. It stays open in a conversation, and it
    /// knows how loud the room is.
    resting: Option<Microphone>,
    /// The user said this at the end of a task, and it is the next one.
    late: Option<String>,
    /// An answer stays on the cloud until then.
    read_until: Instant,
    /// How long it takes to read the last answer, if it was to be said.
    to_read: Option<Duration>,
    /// What a held microphone hears instead, one sentence after another.
    #[cfg(test)]
    pretend: std::collections::VecDeque<Vec<Vec<u8>>>,
}

/// Who says the answers, and what plays them.
fn voices(args: &Args) -> (Option<Arc<Speaker>>, Option<Voice>) {
    let speaker = || Arc::new(Speaker::new(VOICE_RATE));
    if args.model.can_hear() {
        return (Some(speaker()), None);
    }
    let Ok(key) = listen::key(Service::ElevenLabs) else {
        return (None, None);
    };
    let speaker = speaker();
    let service = ElevenLabs::new(key, args.voice.clone());
    let voice = Voice::start(service, speaker.clone());
    (Some(speaker), Some(voice))
}

/// How waiting for a voice ended.
enum Waited {
    Voice(Microphone),
    Click,
    Silence,
    Interrupted,
}

impl Line {
    fn open(args: &Args) -> Result<Self, Box<dyn Error>> {
        let installed = installed_apps()?;
        let to = match &args.to {
            Some(name) => {
                let fits = find_apps(&installed, name);
                let (_, app) = fits.first().ok_or("no installed app has this name")?;
                Some((*app).clone())
            }
            None => None,
        };
        let folder = match &args.folder {
            Some(folder) => std::path::absolute(folder)?,
            None => source_folder()?,
        };
        if !folder.is_dir() {
            return Err("this folder does not exist".into());
        }
        let folder = folder
            .to_str()
            .ok_or("the folder has a name I cannot use")?;
        let is_helped = args.to.is_none() && args.model.is_there();
        let mut sessions = Sessions::with_apps(installed.clone());
        sessions.places = args.model.places();
        let (speaker, voice) = if is_helped && !args.no_voice {
            voices(args)
        } else {
            (None, None)
        };
        let helper = is_helped.then(|| Helper {
            model: args.model.clone(),
            sessions,
            starting: None,
            brain: None,
            feed: Feed::default(),
            unheard: Vec::new(),
            has_heard: false,
            has_worked: false,
            is_hands_free: args.hands_free,
            speaker,
            voice,
            note: if args.say.is_empty() {
                |_| {}
            } else {
                |line| println!("{line}")
            },
        });
        let (clicked, clicks) = mpsc::channel();
        let mut line = Self {
            installed,
            to,
            links: ChatLink::all(folder),
            target: None,
            helper,
            overlay: None,
            mood: (Mood::Ready, READY.to_owned()),
            clicks,
            clicked,
            is_stopped: Arc::default(),
            watch: Arc::default(),
            is_hands_free: args.hands_free,
            is_mute: false,
            is_off: false,
            is_leaving: false,
            is_told: Arc::default(),
            microphone: None,
            resting: None,
            late: None,
            read_until: Instant::now(),
            to_read: None,
            #[cfg(test)]
            pretend: Default::default(),
        };
        line.follow_the_ai()?;
        Ok(line)
    }

    /// The window can end the talk, also in the middle of a task.
    fn obey_the_window(&self) {
        let (is_told, is_stopped) = (self.is_told.clone(), self.is_stopped.clone());
        let watch = self.watch.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(GLANCE);
                if Sign::Leave.is_shown() {
                    is_told.store(true, Ordering::SeqCst);
                }
                // Again and again, because a task could be just beginning.
                if is_told.load(Ordering::SeqCst) {
                    is_stopped.store(true, Ordering::SeqCst);
                    let watch = watch.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(watch) = watch.upgrade() {
                        watch.stop();
                    }
                }
            }
        });
    }

    fn is_leaving(&self) -> bool {
        self.is_leaving || self.is_told.load(Ordering::SeqCst)
    }

    /// Does the task that the user typed in the window.
    fn do_typed(&mut self, task: &str) -> Result<(), Box<dyn Error>> {
        self.get_ready()?;
        // The task is about what is behind the window.
        let end = Instant::now() + CLOSING_TIME;
        while Sign::Window.is_shown() && Instant::now() < end {
            thread::sleep(GLANCE);
        }
        if let Err(why) = self.send(task) {
            self.complain(&why.to_string())?;
        }
        Ok(())
    }

    /// The answer stays until the user clicks. Then the window opens for the next
    /// task.
    fn wait_for_the_next(&mut self) -> Result<(), Box<dyn Error>> {
        while !self.is_leaving() {
            self.follow_the_ai()?;
            if self.mood.0 == Mood::Stopped {
                thread::sleep(LAST_WORDS);
                self.show(Mood::Ready, self.ready());
            }
            match self.clicks.recv_timeout(GLANCE) {
                Ok(()) => return window::open(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the cloud is gone".into()),
            }
        }
        Ok(())
    }

    fn get_ready(&mut self) -> Result<(), Box<dyn Error>> {
        match &mut self.helper {
            Some(helper) => helper.warm_up(),
            None => {
                self.target = Some(self.find_target()?);
                Ok(())
            }
        }
    }

    /// Lets the model do it, under the same cloud.
    fn work(&mut self, words: &str) -> Result<(), Box<dyn Error>> {
        let sign = self.take_the_keyboard()?;
        let desk = self.desk()?;
        let mut ear = self.ear();
        let helper = self.helper.as_mut().ok_or("nobody can do this")?;
        if let Some(voice) = &helper.voice {
            voice.get_ready();
        }
        let ended = helper.work(desk, words, ear.as_mut());
        self.is_leaving |= helper.brain.as_ref().is_some_and(|brain| brain.is_leaving);
        drop(sign);
        if let Ok(Ended::Words(words)) = &ended
            && !words.is_empty()
        {
            self.show(Mood::Speaking, words);
            self.say(words);
        }
        self.end_ear(ear, !matches!(ended, Ok(Ended::Words(_))));
        match ended? {
            Ended::Stopped => {
                self.be_quiet();
                self.is_stopped.store(true, Ordering::SeqCst);
                self.show(Mood::Stopped, "Stopped");
            }
            // It was said to someone else.
            Ended::Words(words) if words.is_empty() => self.show(Mood::Ready, LISTENING),
            Ended::Words(words) => {
                // Whoever hears it does not have to read it.
                let time = time_to_read(&words);
                if self.is_speaking() {
                    self.to_read = Some(time);
                } else {
                    self.read_until = Instant::now() + time;
                }
                // The user can also speak while the answer stays. The microphone
                // must not hear the answer.
                while !self.is_hands_free
                    && self.keeps_answer()
                    && !self.is_spoken_to()
                    && !self.is_over()
                {
                    thread::sleep(GLANCE);
                }
            }
        }
        Ok(())
    }

    fn speaker(&self) -> Option<&Speaker> {
        self.helper.as_ref()?.speaker.as_deref()
    }

    fn voice(&self) -> Option<&Voice> {
        self.helper.as_ref()?.voice.as_ref()
    }

    /// Where the voice comes from, and how to get one.
    fn about_the_voice(&self) -> &'static str {
        match &self.helper {
            Some(Helper { voice: Some(_), .. }) => {
                "ElevenLabs says the answers, so their text goes there. --no-voice turns this off."
            }
            Some(Helper { speaker: None, .. }) => {
                "The answers are only shown. To hear them, save an ElevenLabs key: skymitt set-key elevenlabs. \
Or use --with gemini, which has a voice."
            }
            _ => "Gemini says the answers aloud. --no-voice turns this off.",
        }
    }

    /// For a model that cannot speak itself.
    fn say(&self, words: &str) {
        if let Some(voice) = self.voice() {
            voice.say(words);
        }
    }

    /// Whether the microphone could hear the model now or in a moment.
    fn is_speaking(&self) -> bool {
        self.speaker().is_some_and(Speaker::is_heard) || self.voice().is_some_and(Voice::is_busy)
    }

    /// Whether the answer must still be on the cloud.
    fn keeps_answer(&mut self) -> bool {
        if self.is_speaking() {
            return true;
        }
        if let Some(time) = self.to_read.take()
            && self.voice().is_some_and(Voice::has_failed)
        {
            self.read_until = Instant::now() + time;
        }
        Instant::now() < self.read_until
    }

    fn hush(&self) {
        if let Some(voice) = self.voice() {
            voice.stop();
        }
        if let Some(speaker) = self.speaker() {
            speaker.hush();
        }
    }

    fn be_quiet(&self) {
        if let Some(voice) = self.voice() {
            voice.stop();
        }
        if let Some(speaker) = self.speaker() {
            speaker.stop();
        }
    }

    /// Hears the user while the model works. Without it, a click still stops it.
    fn ear(&mut self) -> Option<Ear> {
        let helper = self.helper.as_ref()?;
        let resting = self.resting.take();
        let microphone = resting.filter(|microphone| microphone.noticed().is_ok())?;
        let questions = self.overlay.as_ref()?.questions();
        if helper.model.can_hear() {
            return Some(Ear::of_the_model(microphone, questions));
        }
        let terms = windows_list::app_names(&self.installed);
        let transcribe = listen::transcriber(terms).ok()?;
        let watch = self.watch.clone();
        let stop = move || {
            let watch = watch.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(watch) = watch.upgrade() {
                watch.stop();
            }
        };
        Some(Ear::of_a_service(microphone, questions, transcribe, stop))
    }

    /// Keeps what the user said too late for the task.
    fn end_ear(&mut self, ear: Option<Ear>, is_cut: bool) {
        let Some(left) = ear.map(|ear| ear.end(is_cut)) else {
            return;
        };
        if left.is_speaking() {
            self.microphone = left.microphone;
        } else {
            self.resting = left.microphone;
        }
        self.late = left.words;
    }

    /// Whether the next sentence has begun.
    fn is_spoken_to(&self) -> bool {
        let is_heard = |m: &Microphone| m.noticed() == Ok(Noticed::Voice);
        self.late.is_some()
            || self.microphone.is_some()
            || self.resting.as_ref().is_some_and(is_heard)
    }

    /// Everything to act with, under the cloud that is there. Its stop button
    /// works from now on.
    fn desk(&self) -> Result<Desk, Box<dyn Error>> {
        let overlay = self.overlay.clone().ok_or("the cloud is gone")?;
        let desk = Desk::under(overlay, self.is_stopped.clone(), apps::allowed()?)?;
        *self.watch.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(&desk.watch);
        Ok(desk)
    }

    fn show(&mut self, mood: Mood, words: &str) {
        self.mood = (mood, words.to_owned());
        if let Some(overlay) = &self.overlay {
            overlay.show(mood, words);
        }
    }

    /// Hides the cloud while an AI works, and brings it back afterwards. Returns
    /// whether an AI works.
    fn follow_the_ai(&mut self) -> Result<bool, Box<dyn Error>> {
        let is_working = Sign::Task.is_shown();
        if is_working {
            self.overlay = None;
            (self.microphone, self.resting) = (None, None);
        } else if self.overlay.is_none() {
            let (watch, is_stopped) = (self.watch.clone(), self.is_stopped.clone());
            let clicked = self.clicked.clone();
            let overlay = Overlay::start_with_talk(
                Look::default(),
                move || {
                    is_stopped.store(true, Ordering::SeqCst);
                    let watch = watch.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(watch) = watch.upgrade() {
                        watch.stop();
                    }
                },
                move || {
                    // Fails only when the program ends.
                    let _ = clicked.send(());
                },
            )?;
            overlay.show(self.mood.0, &self.mood.1);
            self.overlay = Some(Arc::new(overlay));
        }
        Ok(is_working)
    }

    /// Waits until the user wants to talk, and then has one conversation.
    fn talk(&mut self) -> Result<(), Box<dyn Error>> {
        if !self.wait_for_start()? {
            return Ok(());
        }
        let end = self.get_ready().and_then(|()| converse(self));
        (self.microphone, self.late) = (None, None);
        if !self.is_hands_free || self.is_off {
            self.resting = None;
        }
        if let Some(helper) = &mut self.helper
            // After a noise, Codex can stay. A connection to Gemini would end.
            && (!self.is_hands_free || helper.has_worked || helper.model.can_hear())
        {
            helper.forget();
        }
        match end {
            Ok(()) => self.show(Mood::Ready, self.ready()),
            Err(why) => self.complain(&why.to_string())?,
        }
        Ok(())
    }

    /// What the cloud says when nothing happens. A click does what it says, or
    /// turns the microphone off.
    fn ready(&self) -> &'static str {
        if self.is_mute {
            READY_TO_TYPE
        } else if self.is_hands_free && !self.is_off {
            LISTENING
        } else {
            READY
        }
    }

    /// Until the user wants to talk. Returns whether there will be a talk at all.
    fn wait_for_start(&mut self) -> Result<bool, Box<dyn Error>> {
        while self.is_hands_free && !self.is_off {
            if self.is_leaving() {
                return Ok(false);
            }
            self.clicks.try_iter().for_each(drop);
            self.is_stopped.store(false, Ordering::SeqCst);
            match self.wait_for_voice(None) {
                Ok(Waited::Voice(microphone)) => {
                    self.microphone = Some(microphone);
                    return Ok(true);
                }
                Ok(Waited::Click) => self.is_off = true,
                Ok(Waited::Silence | Waited::Interrupted) => thread::sleep(GLANCE),
                Err(why) => {
                    self.is_off = true;
                    self.complain(&why.to_string())?;
                }
            }
        }
        self.show(Mood::Ready, READY);
        if !self.wait_for_click()? {
            return Ok(false);
        }
        self.is_off = false;
        self.microphone = Some(self.open_microphone()?);
        Ok(true)
    }

    /// After a click the user means it, however quiet the voice is.
    fn open_microphone(&mut self) -> Result<Microphone, Box<dyn Error>> {
        let microphone = self.held_microphone()?;
        // An open microphone hears everything, also the model.
        self.hush();
        microphone.let_in();
        Ok(microphone)
    }

    /// Listens, but only on this computer. Without `patience`, it never gives up.
    fn wait_for_voice(&mut self, patience: Option<Duration>) -> Result<Waited, Box<dyn Error>> {
        let begin = Instant::now();
        // The microphone is never open while an AI works.
        if self.follow_the_ai()? {
            return Ok(Waited::Interrupted);
        }
        let microphone = self.held_microphone()?;
        let mut shown = "";
        loop {
            if self.follow_the_ai()? {
                return Ok(Waited::Interrupted);
            }
            let noticed = microphone.noticed()?;
            if noticed == Noticed::Voice {
                return Ok(Waited::Voice(microphone));
            }
            if patience.is_some_and(|patience| begin.elapsed() > patience) {
                return Ok(Waited::Silence);
            }
            if !self.keeps_answer() {
                let is_covered = noticed == Noticed::Covered;
                let words = if is_covered { READY } else { LISTENING };
                if words != shown {
                    self.show(Mood::Ready, words);
                    shown = words;
                }
            }
            match self.clicks.recv_timeout(GLANCE) {
                Ok(()) if noticed == Noticed::Covered => {
                    self.hush();
                    microphone.let_in();
                    return Ok(Waited::Voice(microphone));
                }
                Ok(()) => return Ok(Waited::Click),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the cloud is gone".into()),
            }
            if self.is_stopped.load(Ordering::SeqCst) {
                return Ok(Waited::Interrupted);
            }
        }
    }

    /// Lets the service hear one sentence.
    fn hear_sentence(
        &mut self,
        microphone: &Microphone,
        silence: Duration,
    ) -> Result<Heard, Box<dyn Error>> {
        let Some(overlay) = self.overlay.clone() else {
            return Ok(Heard::Interrupted);
        };
        let terms = windows_list::app_names(&self.installed);
        let patience = Patience {
            silence,
            total: silence + LONGEST_SENTENCE,
        };
        let hears = |helper: &mut Helper| helper.model.can_hear();
        let mut helper = self.helper.take_if(hears);
        let mut is_interrupted = false;
        let mut go_on = |words: &str| {
            // A sentence that has begun is heard to its end and sent later.
            is_interrupted = words.is_empty() && Sign::Task.is_shown();
            !is_interrupted && !self.is_over()
        };
        let heard = match &mut helper {
            // The microphone is open before the model is ready, so nothing that
            // the user says is lost.
            Some(helper) => listen::with_sound(&overlay, microphone, &mut go_on, |_, go_on| {
                helper.listen(microphone, patience, go_on)
            }),
            None => listen::sentence(&overlay, microphone, &terms, patience, &mut go_on),
        };
        if helper.is_some() {
            self.helper = helper;
        }
        let heard = heard?;
        Ok(match heard {
            Some(words) => Heard::Words(words),
            None if is_interrupted => Heard::Interrupted,
            None => Heard::Silence,
        })
    }

    fn held_microphone(&mut self) -> Result<Microphone, Box<dyn Error>> {
        let resting = self.resting.take();
        if let Some(microphone) = resting.filter(|m| m.noticed().is_ok()) {
            return Ok(microphone);
        }
        #[cfg(test)]
        if let Some(pieces) = self.pretend.pop_front() {
            return Ok(Microphone::pretend(pieces));
        }
        Ok(Microphone::open_held()?)
    }

    /// Returns `false` if the program should close instead.
    fn wait_for_click(&mut self) -> Result<bool, Box<dyn Error>> {
        // Old clicks belong to the last conversation.
        self.clicks.try_iter().for_each(drop);
        self.is_stopped.store(false, Ordering::SeqCst);
        loop {
            self.follow_the_ai()?;
            match self.clicks.recv_timeout(GLANCE) {
                Ok(()) => return Ok(true),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the cloud is gone".into()),
            }
            if self.is_leaving() {
                return Ok(false);
            }
            // Nothing else can press stop now.
            if self.is_stopped.load(Ordering::SeqCst) {
                return Err("the cloud cannot be shown any more".into());
            }
        }
    }

    fn complain(&mut self, why: &str) -> Result<(), Box<dyn Error>> {
        self.show(Mood::Speaking, why);
        let end = Instant::now() + READING_TIME;
        while Instant::now() < end && !self.is_leaving() && !self.follow_the_ai()? {
            thread::sleep(GLANCE);
        }
        self.show(Mood::Ready, self.ready());
        Ok(())
    }

    /// Never any other window: in a terminal, a sentence would be a command.
    fn find_target(&self) -> Result<Target, Box<dyn Error>> {
        let links: Vec<_> = self
            .links
            .iter()
            .filter_map(|link| Some((app_of_link(link.scheme(), &self.installed)?, link)))
            .collect();
        let windows = open_windows(&self.installed, &skymitt_core::Apps::Only(Vec::new()));
        let is_open =
            |app: &InstalledApp| windows.iter().any(|w| w.app.as_ref() == Some(&app.name));
        if let Some(app) = &self.to {
            let link = links.iter().find(|(owner, _)| owner == app);
            return Ok(Target {
                app: app.clone(),
                link: link
                    .filter(|_| !is_open(app))
                    .map(|(_, link)| (*link).clone()),
            });
        }
        let mut open: Vec<_> = windows
            .iter()
            .filter_map(|w| {
                Some((
                    w,
                    links
                        .iter()
                        .find(|(a, _)| w.app.as_ref() == Some(&a.name))?,
                ))
            })
            .collect();
        open.sort_by_key(|(window, _)| (!window.is_in_front, window.is_minimised));
        if let Some((_, (app, _))) = open.first() {
            return Ok(Target {
                app: app.clone(),
                link: None,
            });
        }
        let (app, link) = links.into_iter().next().ok_or(
            "I found neither the Claude app nor the Codex app. Name the app that gets your words: skymitt talk --to <app>",
        )?;
        Ok(Target {
            app,
            link: Some(link.clone()),
        })
    }

    /// The sign keeps an AI from starting between the check and the typing.
    fn take_the_keyboard(&mut self) -> Result<Option<Shown>, Box<dyn Error>> {
        loop {
            let sign = Sign::Typing.show();
            if !self.follow_the_ai()? {
                return Ok(sign);
            }
            drop(sign);
            if self.is_over() {
                return Err("stopped".into());
            }
            thread::sleep(GLANCE);
        }
    }
}

impl Room for Line {
    fn is_over(&mut self) -> bool {
        if self.clicks.try_iter().next().is_some() {
            self.is_stopped.store(true, Ordering::SeqCst);
        }
        let is_over = self.is_leaving() || self.is_stopped.load(Ordering::SeqCst);
        if is_over {
            self.be_quiet();
        }
        is_over
    }

    fn is_working(&mut self) -> bool {
        // Without a cloud, the user could not see that the microphone is open.
        self.follow_the_ai().unwrap_or(true)
    }

    fn hear(&mut self, silence: Duration) -> Result<Heard, Box<dyn Error>> {
        if let Some(words) = self.late.take() {
            return Ok(Heard::Words(words));
        }
        let end = Instant::now() + silence;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let microphone = match self.microphone.take() {
                Some(microphone) => microphone,
                None if self.is_hands_free => match self.wait_for_voice(Some(left))? {
                    Waited::Voice(microphone) => microphone,
                    Waited::Click => {
                        self.is_off = true;
                        return Ok(Heard::Silence);
                    }
                    Waited::Silence => return Ok(Heard::Silence),
                    Waited::Interrupted => return Ok(Heard::Interrupted),
                },
                None => self.open_microphone()?,
            };
            let heard = self.hear_sentence(&microphone, silence)?;
            // A noise does not end the conversation.
            if heard == Heard::Silence && microphone.quiet_for().is_some() && !self.is_over() {
                microphone.hold();
                self.resting = Some(microphone);
                continue;
            }
            // The model works now, and the user can go on speaking.
            if self.helper.is_some() && matches!(heard, Heard::Words(_)) {
                microphone.hold();
                self.resting = Some(microphone);
            }
            return Ok(heard);
        }
    }

    fn send(&mut self, words: &str) -> Result<(), Box<dyn Error>> {
        if self.helper.is_some() {
            return self.work(words);
        }
        let target = self.target.clone().ok_or("nobody gets your words")?;
        let sign = self.take_the_keyboard()?;
        let mut desk = self.desk()?;
        // It never holds names or words.
        desk.note = |line| println!("{line}");
        let mut gate = desk.begin()?;
        let open = match target.link {
            Some(link) => Open::Chat(target.app.clone(), link),
            None => Open::App(target.app.clone()),
        };
        let mut message = Message::new(words, Some(open));
        let end = drive(&mut gate, &mut message, &mut desk, Limits::default());
        desk.watch.release_all();
        drop((gate, desk, sign));
        // From now on it is open.
        if let Some(target) = &mut self.target {
            target.link = None;
        }
        self.show(Mood::Waiting, "Sent");
        match end {
            End::Done(_) => Ok(()),
            End::GaveUp(why) => Err(why.into()),
            End::No(no) => Err(steps::in_words(no).into()),
        }
    }

    fn wait(&mut self) {
        thread::sleep(GLANCE);
    }

    fn leave(&mut self) {
        self.is_leaving = true;
        self.be_quiet();
    }
}

/// The microphone opens after this, and then the cloud shows other words.
fn time_to_read(words: &str) -> Duration {
    let letters = u32::try_from(words.chars().count()).unwrap_or(u32::MAX);
    (Duration::from_millis(800) + Duration::from_millis(40) * letters.min(200)).min(LONGEST_READING)
}

/// People build the program in the folder that they cloned. A copy of it still
/// knows that folder.
fn source_folder() -> Result<PathBuf, Box<dyn Error>> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    match source.filter(|folder| folder.is_dir()) {
        Some(folder) => Ok(folder.to_owned()),
        None => Ok(std::env::current_dir()?),
    }
}

#[cfg(test)]
mod tests {
    use clap::{Args as _, FromArgMatches as _};

    use super::*;

    /// Everything after the click on the cloud, which only a person can do.
    #[test]
    #[ignore = "opens the microphone and does steps, for a pretend Gemini at the port in SKYMITT_PRETEND"]
    fn a_whole_talk_with_a_model_that_hears() {
        let port = std::env::var("SKYMITT_PRETEND").expect("a port");
        let command = Args::augment_args(clap::Command::new("talk"));
        let words = ["talk", "--with", "gemini", "--pretend", &port];
        let args = Args::from_arg_matches(&command.get_matches_from(words)).expect("arguments");
        let mut line = Line::open(&args).expect("a cloud");
        line.get_ready().expect("a model");
        converse(&mut line).expect("a talk");
    }

    /// The user says something in the middle of a task. The words are made up,
    /// all steps are `wait`, and no window can be read, so nothing of the user
    /// goes to OpenAI.
    #[test]
    #[ignore = "shows the cloud, and asks the real Codex"]
    fn codex_listens_while_it_works() {
        use crate::overhear::tests::{silence, voice};

        let command = Args::augment_args(clap::Command::new("talk"));
        let args = Args::from_arg_matches(&command.get_matches_from(["talk"])).expect("arguments");
        let mut line = Line::open(&args).expect("a cloud");
        let overlay = line.overlay.clone().expect("a cloud");
        let mut helper = line.helper.take().expect("Codex");
        helper.note = |step| println!("{step}");
        helper.warm_up().expect("Codex");
        helper.brain().expect("Codex");
        for (words, is_stop) in [("My favourite colour is green.", false), ("Stop.", true)] {
            let nothing = skymitt_core::Apps::Only(Vec::new());
            let desk = Desk::under(overlay.clone(), Arc::default(), nothing).expect("a desk");
            let watch = Arc::downgrade(&desk.watch);
            helper
                .sessions
                .start_under(desk, Feed::default())
                .expect("a task");
            let sound = [silence(4.0), voice(1.0), silence(60.0)].concat();
            let transcribe = Box::new(
                move |microphone: &Microphone, _: &mut dyn FnMut() -> bool| {
                    while microphone.quiet_for() < Some(Duration::from_millis(600)) {
                        thread::sleep(Duration::from_millis(20));
                    }
                    println!("       ({words})");
                    Some(words.to_owned())
                },
            );
            let mut ear = Ear::of_a_service(
                Microphone::pretend(sound),
                overlay.questions(),
                transcribe,
                move || {
                    if let Some(watch) = watch.upgrade() {
                        watch.stop();
                    }
                },
            );
            let task = "Do the step wait 1 eight times, each on a line of its own. Then tell me my \
favourite colour. You cannot see any window, and you do not need one.";
            let brain = helper.brain.as_mut().expect("Codex");
            let now = String::new().into();
            let end = brain.work(&mut helper.sessions, task, now, Some(&mut ear));
            println!("{end:?}");
            assert_eq!(helper.sessions.is_live(), !is_stop);
            assert_eq!(end.is_ok_and(|end| end.contains("green")), !is_stop);
            helper.sessions.leave();
            ear.end(true);
        }
    }

    /// Without a click: the recordings are heard instead of the microphone. Each
    /// is the sound after one answer. Nothing is done on the computer if the
    /// pretend Gemini gives no steps.
    #[test]
    #[ignore = "shows the cloud, for a pretend Gemini at the port in SKYMITT_PRETEND and recordings in SKYMITT_SOUND"]
    fn a_talk_without_a_click() {
        let port = std::env::var("SKYMITT_PRETEND").expect("a port");
        let sounds = std::env::var("SKYMITT_SOUND").expect("recordings, with ; between them");
        let command = Args::augment_args(clap::Command::new("talk"));
        let words = [
            "talk",
            "--hands-free",
            "--with",
            "gemini",
            "--pretend",
            &port,
        ];
        let args = Args::from_arg_matches(&command.get_matches_from(words)).expect("arguments");
        let mut line = Line::open(&args).expect("a cloud");
        if let Some(helper) = &mut line.helper {
            helper.note = |step| println!("{step}");
        }
        for path in sounds.split(';') {
            let sound = std::fs::read(path).expect("a recording");
            let pieces = sound[44..].chunks(2_560).map(<[u8]>::to_vec).collect();
            line.pretend.push_back(pieces);
        }
        // Then silence, and never the real microphone.
        line.pretend.extend(vec![Vec::new(); 20]);
        // Later, a click turns the microphone off.
        let (clicked, begin) = (line.clicked.clone(), Instant::now());
        let click_after = std::env::var("SKYMITT_CLICK_AFTER").map(|s| s.parse().expect("seconds"));
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(click_after.unwrap_or(40)));
            clicked.send(())
        });
        while !line.is_off {
            line.is_hands_free = true;
            match line.wait_for_voice(None).expect("a microphone") {
                Waited::Voice(microphone) => line.microphone = Some(microphone),
                _ => break,
            }
            println!("{:5.1} s somebody speaks", begin.elapsed().as_secs_f32());
            line.get_ready().expect("a model");
            converse(&mut line).expect("a talk");
            println!("{:5.1} s the talk is over", begin.elapsed().as_secs_f32());
        }
        println!("{:5.1} s off", begin.elapsed().as_secs_f32());
    }

    /// Says these things one after another, then nothing.
    struct Script {
        heard: Vec<Heard>,
        works_for: u32,
        /// The AI begins to work after this many sentences.
        begins_after: Option<usize>,
        ends_at: Option<u32>,
        waits: u32,
        silences: Vec<Duration>,
        sent: Vec<String>,
        has_left: bool,
    }

    impl Script {
        fn new(heard: &[Heard]) -> Self {
            Self {
                heard: heard.iter().rev().cloned().collect(),
                works_for: 0,
                begins_after: None,
                ends_at: None,
                waits: 0,
                silences: Vec::new(),
                sent: Vec::new(),
                has_left: false,
            }
        }
    }

    impl Room for Script {
        fn is_over(&mut self) -> bool {
            self.ends_at.is_some_and(|end| self.waits >= end)
        }

        fn is_working(&mut self) -> bool {
            let begins = self.begins_after == Some(self.silences.len());
            begins && self.waits < self.works_for
        }

        fn hear(&mut self, silence: Duration) -> Result<Heard, Box<dyn Error>> {
            assert!(!self.is_working(), "the microphone must be closed");
            self.silences.push(silence);
            Ok(self.heard.pop().unwrap_or(Heard::Silence))
        }

        fn send(&mut self, words: &str) -> Result<(), Box<dyn Error>> {
            assert!(!self.is_working(), "the AI needs the keyboard");
            self.sent.push(words.to_owned());
            Ok(())
        }

        fn wait(&mut self) {
            self.waits += 1;
        }

        fn leave(&mut self) {
            self.has_left = true;
        }
    }

    fn words(text: &str) -> Heard {
        Heard::Words(text.to_owned())
    }

    #[test]
    fn every_sentence_is_sent_until_nobody_speaks() {
        let mut room = Script::new(&[words("Open Chrome."), words("Now Spotify.")]);
        converse(&mut room).expect("no problem");
        assert_eq!(room.sent, ["Open Chrome.", "Now Spotify."]);
        assert_eq!(room.silences, [FIRST_SILENCE, LATER_SILENCE, LATER_SILENCE]);
    }

    #[test]
    fn a_sentence_that_is_a_step_needs_no_model() {
        let apps = [InstalledApp {
            id: "id".to_owned(),
            name: "Google Chrome".to_owned(),
            program: None,
        }];
        let step = |words: &str| as_step(words, &apps);
        assert_eq!(step("Open Chrome."), Some("open Chrome".to_owned()));
        assert_eq!(step("Scroll down"), Some("scroll down".to_owned()));
        assert_eq!(step("Open my last document"), None);
        assert_eq!(step("Open crome"), None);
        assert_eq!(step("Play some jazz."), None);
        assert_eq!(step("Stop"), None);
    }

    #[test]
    fn stop_ends_it_and_is_not_sent() {
        let mut room = Script::new(&[words("Hello."), words("Stop."), words("Not this.")]);
        converse(&mut room).expect("no problem");
        assert_eq!(
            (room.sent, room.has_left),
            (vec!["Hello.".to_owned()], false)
        );
    }

    #[test]
    fn it_closes_when_the_user_says_so() {
        let mut room = Script::new(&[words("Hello."), words("Close yourself, please.")]);
        converse(&mut room).expect("no problem");
        assert_eq!(
            (room.sent, room.has_left),
            (vec!["Hello.".to_owned()], true)
        );
    }

    #[test]
    fn words_wait_while_the_ai_uses_the_computer() {
        let mut room = Script::new(&[Heard::Interrupted, words("And then?")]);
        (room.begins_after, room.works_for) = (Some(2), 5);
        converse(&mut room).expect("no problem");
        assert_eq!((room.waits, room.sent), (5, vec!["And then?".to_owned()]));
    }

    #[test]
    fn a_click_ends_it_and_drops_what_was_not_sent() {
        let mut room = Script::new(&[words("Never mind.")]);
        (room.begins_after, room.works_for, room.ends_at) = (Some(1), 9, Some(3));
        converse(&mut room).expect("no problem");
        assert!(room.sent.is_empty());
    }
}
