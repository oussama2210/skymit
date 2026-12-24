//! Gemini Live as the model. One connection stays open: it takes the
//! voice of the user, texts and pictures, and gives back steps.
//!
//! The protocol is described at <https://ai.google.dev/api/live>. The model
//! gives its steps through a tool, because everything else it says is sound.

use std::collections::VecDeque;
use std::fmt;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::task::Poll;
use std::thread;
use std::time::{Duration, Instant};

use data_encoding::BASE64;
use serde_json::{Value, json};
use skymitt_core::PrivateText;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderValue, StatusCode};
use tungstenite::protocol::CloseFrame;

use crate::hear::Patience;
use crate::mind::{Mind, MindError, Said, Used, VOICE_RATE};
use crate::script::Script;
use crate::socket::{self, NoSocket, Socket};

const SERVER: &str = "wss://generativelanguage.googleapis.com";
const PATH: &str = "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
/// From the first message until the model is ready.
const SETUP_LIMIT: Duration = Duration::from_secs(10);
/// For a message with a picture on a slow connection.
const SEND_LIMIT: Duration = Duration::from_secs(10);
/// How often to look for a message.
const GLANCE: Duration = Duration::from_millis(5);
/// How long the model may be quiet, as for Codex. Grows after each time.
const QUIET_LIMIT: Duration = Duration::from_secs(5);
const PATIENT_LIMIT: Duration = Duration::from_secs(20);
/// An empty end can belong to the answer before. Then more comes soon.
const EMPTY_LIMIT: Duration = Duration::from_secs(1);
/// The words of the user can come a little later than the steps.
const WORDS_LIMIT: Duration = Duration::from_millis(150);
/// Then a sentence of the user is over. "Stop" could go on with "the music".
const WORDS_END: Duration = Duration::from_millis(600);
/// Older words have nothing to do with the next answer.
const WORDS_LAST: Duration = Duration::from_secs(3);
/// How long the user has to be quiet until the sentence counts as over. People
/// stop to think, and what they say after it is not heard.
const END_OF_SPEECH_MS: u32 = 600;
/// Longer conversations get slow and expensive.
const LONGEST_TALK: u64 = 60_000;
/// A minute. Without somebody who plays it, it would grow.
const MOST_VOICE: usize = VOICE_RATE as usize * 2 * 60;
/// More lines than this in one answer are nonsense.
const MOST_LINES: usize = 40;
/// This model counts places from 0 to this on both sides of every picture,
/// whatever its size is.
pub const LIVE_PLACES: u32 = 1000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    #[error("Google cannot be reached")]
    NoConnection,
    #[error("Google did not accept the key. Save it again: skymitt set-key gemini")]
    WrongKey,
    #[error(
        "this key has reached its limit at Google. A free key has only a few requests a day, and a paid one needs credit"
    )]
    NoQuota,
    #[error("Google ended the connection")]
    Ended,
    /// A new conversation may work.
    #[error("Google did not answer")]
    Lost,
    #[error("the microphone stopped")]
    NoSound,
    #[error("Google says: {0}")]
    Refused(String),
}

/// How the model gives its answer.
#[derive(Debug)]
struct Tool {
    name: &'static str,
    about: &'static str,
    lines: &'static str,
    /// Whether [`DONE`] exists as well.
    has_end: bool,
}

const STEPS: Tool = Tool {
    name: "do",
    about: "Does steps on the user's computer, in this order. The result says what changed on the \
screen.",
    lines: "steps",
    has_end: true,
};

/// For a talk: the user hears how the task ended.
const SPOKEN_STEPS: Tool = Tool {
    has_end: false,
    ..STEPS
};

/// How a task ends. With only one tool, the real one says its last words aloud,
/// and they arrive as slowly as it speaks: 12 s for a long sentence.
const DONE: &str = "done";

const ANSWER: Tool = Tool {
    name: "answer",
    about: "Gives your answer. Use it once, and say nothing aloud.",
    lines: "lines",
    has_end: false,
};

/// Gemini Live with one conversation at a time.
#[derive(Debug)]
pub struct Live {
    key: PrivateText,
    server: String,
    model: String,
    instructions: String,
    steps: &'static Tool,
    talk: Talk,
    /// Goes on after a second look at the work.
    waiting: Option<Talk>,
    quiet_limit: Duration,
    /// By conversations that are over.
    used: Used,
}

impl Live {
    /// With `is_aloud`, the last words of a task come as [`Said::Aloud`], with a
    /// voice. Else they are written, which is faster.
    pub fn start(
        key: PrivateText,
        model: &str,
        instructions: &str,
        is_aloud: bool,
    ) -> Result<Self, LiveError> {
        Self::connect(SERVER.to_owned(), key, model, instructions, is_aloud)
    }

    /// Talks to a pretend service on this computer, for tests without a key.
    pub fn pretend(
        port: u16,
        model: &str,
        instructions: &str,
        is_aloud: bool,
    ) -> Result<Self, LiveError> {
        let server = format!("ws://127.0.0.1:{port}");
        let key = PrivateText::new("pretend");
        Self::connect(server, key, model, instructions, is_aloud)
    }

    fn connect(
        server: String,
        key: PrivateText,
        model: &str,
        instructions: &str,
        is_aloud: bool,
    ) -> Result<Self, LiveError> {
        let steps = if is_aloud { &SPOKEN_STEPS } else { &STEPS };
        let talk = Talk::open(&server, &key, model, instructions, steps)?;
        Ok(Self {
            key,
            server,
            model: model.to_owned(),
            instructions: instructions.to_owned(),
            steps,
            talk,
            waiting: None,
            quiet_limit: QUIET_LIMIT,
            used: Used::default(),
        })
    }

    fn open(&self, instructions: &str, tool: &'static Tool) -> Result<Talk, LiveError> {
        Talk::open(&self.server, &self.key, &self.model, instructions, tool)
    }

    /// Ends the conversation until now and goes on with `talk`.
    fn go_on_with(&mut self, talk: Talk) {
        let old = std::mem::replace(&mut self.talk, talk);
        self.used.read += old.used.read;
        self.used.written += old.used.written;
    }

    fn next(&mut self, wait: Duration) -> Result<Said, LiveError> {
        let end = Instant::now() + wait;
        loop {
            if let Some(words) = self.talk.correction.take() {
                return Ok(Said::User(words));
            }
            if let Some(line) = self.talk.lines.pop_front() {
                self.quiet_limit = QUIET_LIMIT;
                return Ok(line);
            }
            if let Some(why) = self.talk.problem.take() {
                return Err(why);
            }
            if self.talk.is_over() {
                return Ok(Said::End);
            }
            let quiet_until = self.talk.heard_at + self.quiet_limit;
            if self.talk.receive(end.min(quiet_until))? {
                continue;
            }
            if Instant::now() < quiet_until {
                return Ok(Said::Nothing);
            }
            self.quiet_limit = (self.quiet_limit * 2).min(PATIENT_LIMIT);
            return Err(LiveError::Lost);
        }
    }

    /// The conversation in which the user is heard.
    fn main(&mut self) -> &mut Talk {
        self.waiting.as_mut().unwrap_or(&mut self.talk)
    }

    /// Sends the sound until the model begins to answer.
    fn take_sound(
        &mut self,
        context: &mut dyn FnMut() -> Poll<Option<String>>,
        sound: &Receiver<Vec<u8>>,
        patience: Patience,
        go_on: &mut dyn FnMut(&str) -> bool,
    ) -> Result<bool, LiveError> {
        let start = Instant::now();
        let talk = &mut self.talk;
        loop {
            if !go_on(&talk.heard) || (talk.heard.is_empty() && start.elapsed() > patience.silence)
            {
                return Ok(false);
            }
            if start.elapsed() > patience.total {
                // The end of the sound is the end of the sentence.
                return Ok(true);
            }
            match context() {
                Poll::Pending => {
                    thread::sleep(GLANCE);
                    continue;
                }
                // It is only added. The end of the sentence starts the answer.
                Poll::Ready(Some(text)) => talk.post(&json!({"clientContent": {
                    "turns": [{"role": "user", "parts": [{"text": text}]}],
                    "turnComplete": false,
                }}))?,
                Poll::Ready(None) => {}
            }
            match sound.recv_timeout(GLANCE * 4) {
                Ok(first) => {
                    for piece in std::iter::once(first).chain(sound.try_iter()) {
                        talk.post(&audio(&piece))?;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(LiveError::NoSound),
            }
            while talk.receive(Instant::now())? {}
            // It may be speaking for a while.
            if !talk.lines.is_empty() || !talk.aloud.trim().is_empty() {
                return Ok(true);
            }
            if talk.is_over() {
                // It was only a noise, or nothing that the model should answer.
                talk.begin_answer();
            }
        }
    }
}

impl Mind for Live {
    fn ask(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), MindError> {
        // A new task is no result of the last one.
        let talk = &mut self.talk;
        let sent = talk
            .close_calls("This is over.")
            .and_then(|()| talk.say(text, pictures));
        talk.problem = sent.err();
        Ok(())
    }

    fn tell(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), MindError> {
        let talk = &mut self.talk;
        let sent = if talk.calls.is_empty() {
            talk.say(text, pictures)
        } else {
            talk.begin_answer();
            talk.answer_calls(text, pictures, false)
        };
        talk.problem = sent.err();
        Ok(())
    }

    fn hear(&mut self, wait: Duration) -> Result<Said, MindError> {
        Ok(self.next(wait)?)
    }

    fn leave(&mut self) {
        self.talk.drop_rest();
    }

    fn finish(&mut self) -> Result<bool, MindError> {
        // If the connection is gone, the next question will show it.
        while matches!(self.talk.receive(Instant::now()), Ok(true)) {}
        self.talk.drop_rest();
        Ok(std::mem::take(&mut self.talk.has_rest))
    }

    fn interrupt(&mut self) {
        self.talk.correction = None;
        self.talk.drop_rest();
        self.talk.has_rest = false;
    }

    fn forget(&mut self) -> Result<(), MindError> {
        let talk = self.open(&self.instructions, self.steps)?;
        self.go_on_with(talk);
        Ok(())
    }

    fn is_worn(&mut self) -> bool {
        // It may have ended while nobody asked anything.
        while matches!(self.talk.receive(Instant::now()), Ok(true)) {}
        self.talk.is_gone || self.talk.is_ending || self.talk.length > LONGEST_TALK
    }

    fn turn_away(&mut self, instructions: &str) -> Result<(), MindError> {
        let talk = self.open(instructions, &ANSWER)?;
        self.waiting = Some(std::mem::replace(&mut self.talk, talk));
        Ok(())
    }

    fn turn_back(&mut self) {
        if let Some(talk) = self.waiting.take() {
            self.go_on_with(talk);
        }
    }

    fn overhear(&mut self, sound: Vec<Vec<u8>>, is_over: bool) -> Result<(), MindError> {
        let talk = self.main();
        for piece in &sound {
            talk.post(&audio(piece))?;
        }
        if !sound.is_empty() {
            (talk.is_spoken_to, talk.is_quiet) = (true, false);
            // While the user speaks, the model has a reason to be quiet.
            talk.heard_at = Instant::now();
        }
        if is_over {
            talk.is_quiet = true;
            talk.post(&json!({"realtimeInput": {"audioStreamEnd": true}}))?;
        }
        while talk.receive(Instant::now())? {}
        Ok(())
    }

    fn overheard(&self) -> &str {
        let talk = self.waiting.as_ref().unwrap_or(&self.talk);
        if !talk.is_quiet && talk.spoken_at.elapsed() < WORDS_END {
            return "";
        }
        talk.spoken.trim()
    }

    fn is_ahead(&mut self) -> bool {
        let talk = self.main();
        // If the connection is gone, the next question will show it.
        while matches!(talk.receive(Instant::now()), Ok(true)) {}
        talk.correction.is_some()
    }

    fn listen(
        &mut self,
        context: &mut dyn FnMut() -> Poll<Option<String>>,
        sound: &Receiver<Vec<u8>>,
        patience: Patience,
        go_on: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<String>, MindError> {
        if self.is_ahead() {
            // It answers already to what the user said at the end of the task.
            self.talk.heard_at = Instant::now();
            return Ok(self.talk.correction.take());
        }
        self.talk.close_calls("It is done. The user speaks next.")?;
        // The sentence may have begun during the last task.
        let begun = std::mem::take(&mut self.talk.spoken);
        self.talk.begin_answer();
        self.talk.heard = begun;
        let has_spoken = self.take_sound(context, sound, patience, go_on)?;
        let talk = &mut self.talk;
        talk.post(&json!({"realtimeInput": {"audioStreamEnd": true}}))?;
        if !has_spoken {
            talk.drop_rest();
            return Ok(None);
        }
        let end = Instant::now() + WORDS_LIMIT;
        while talk.heard.trim().is_empty() && talk.receive(end)? {}
        talk.heard_at = Instant::now();
        Ok(Some(talk.heard.trim().to_owned()))
    }

    fn voice(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.talk.voice)
    }

    fn saying(&self) -> &str {
        &self.talk.aloud
    }

    fn used(&self) -> Option<Used> {
        let all = [Some(&self.talk), self.waiting.as_ref()];
        let mut used = self.used;
        for talk in all.into_iter().flatten() {
            used.read += talk.used.read;
            used.written += talk.used.written;
        }
        Some(used)
    }
}

/// Steps that wait for a result.
struct Call {
    id: Value,
    name: Value,
}

/// One conversation and its connection.
struct Talk {
    socket: Socket,
    tool: &'static Tool,
    is_ready: bool,
    calls: Vec<Call>,
    lines: VecDeque<Said>,
    /// The sound of `aloud` that nobody has taken yet.
    voice: Vec<u8>,
    /// What the model says aloud in this answer.
    aloud: String,
    /// What the user said.
    heard: String,
    /// What the user says while the model works, and when the last word came.
    spoken: String,
    spoken_at: Instant,
    /// Sound of the user was sent since the last question.
    is_spoken_to: bool,
    /// The user has stopped speaking.
    is_quiet: bool,
    /// These words of the user are answered by `lines`.
    correction: Option<String>,
    /// The answer is complete.
    is_complete: bool,
    /// The service has not said yet that the last answer is over.
    owes_end: bool,
    empty_at: Option<Instant>,
    /// There were lines that nobody took.
    has_rest: bool,
    /// When the last part of an answer came.
    heard_at: Instant,
    /// The last question could not be sent.
    problem: Option<LiveError>,
    /// The service said that it will close the connection.
    is_ending: bool,
    is_gone: bool,
    /// How much the model has to read for each answer, in tokens.
    length: u64,
    used: Used,
}

impl fmt::Debug for Talk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // It has words of the user and text from the screen in it.
        f.debug_struct("Talk").finish_non_exhaustive()
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        // Politeness only. Closing the connection ends it too.
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

impl Talk {
    fn open(
        server: &str,
        key: &PrivateText,
        model: &str,
        instructions: &str,
        tool: &'static Tool,
    ) -> Result<Self, LiveError> {
        let mut request = format!("{server}{PATH}")
            .into_client_request()
            .map_err(|_| LiveError::NoConnection)?;
        // Never in the address, because addresses end up in messages and logs.
        let mut key = HeaderValue::from_str(key.expose()).map_err(|_| LiveError::WrongKey)?;
        key.set_sensitive(true);
        request.headers_mut().insert("x-goog-api-key", key);
        let socket = socket::open(request).map_err(|why| match why {
            NoSocket::Unreachable => LiveError::NoConnection,
            NoSocket::Refused(StatusCode::TOO_MANY_REQUESTS | StatusCode::PAYMENT_REQUIRED) => {
                LiveError::NoQuota
            }
            NoSocket::Refused(
                StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN,
            ) => LiveError::WrongKey,
            NoSocket::Refused(status) => LiveError::Refused(status.to_string()),
        })?;
        let mut talk = Self {
            socket,
            tool,
            is_ready: false,
            calls: Vec::new(),
            lines: VecDeque::new(),
            voice: Vec::new(),
            aloud: String::new(),
            heard: String::new(),
            spoken: String::new(),
            spoken_at: Instant::now(),
            is_spoken_to: false,
            is_quiet: true,
            correction: None,
            is_complete: true,
            owes_end: false,
            empty_at: None,
            has_rest: false,
            heard_at: Instant::now(),
            problem: None,
            is_ending: false,
            is_gone: false,
            length: 0,
            used: Used::default(),
        };
        talk.send(&setup(model, instructions, tool))?;
        let end = Instant::now() + SETUP_LIMIT;
        while !talk.is_ready {
            if !talk.receive(end)? {
                return Err(LiveError::NoConnection);
            }
        }
        Ok(talk)
    }

    /// Sends without waiting. What does not fit now goes out with the next call.
    fn post(&mut self, message: &Value) -> Result<(), LiveError> {
        match self.socket.send(Message::text(message.to_string())) {
            Err(error) if !socket::is_not_now(&error) => Err(self.gone()),
            _ => Ok(()),
        }
    }

    /// Sends and waits until everything is on its way.
    fn send(&mut self, message: &Value) -> Result<(), LiveError> {
        self.post(message)?;
        let end = Instant::now() + SEND_LIMIT;
        while let Err(error) = self.socket.flush() {
            if !socket::is_not_now(&error) || Instant::now() > end {
                return Err(self.gone());
            }
            thread::sleep(GLANCE);
        }
        Ok(())
    }

    fn gone(&mut self) -> LiveError {
        self.is_gone = true;
        LiveError::Ended
    }

    /// Takes one message. `false` if none came until `end`.
    fn receive(&mut self, end: Instant) -> Result<bool, LiveError> {
        loop {
            // The service sends its text as bytes.
            let message = match self.socket.read() {
                Ok(Message::Text(text)) => serde_json::from_str(&text),
                Ok(Message::Binary(bytes)) => serde_json::from_slice(&bytes),
                Ok(Message::Close(frame)) => {
                    self.is_gone = true;
                    return Err(farewell(frame.as_ref()));
                }
                Ok(_) => continue,
                Err(error) if socket::is_not_now(&error) => {
                    if Instant::now() >= end {
                        return Ok(false);
                    }
                    thread::sleep(GLANCE);
                    continue;
                }
                Err(_) => return Err(self.gone()),
            };
            if let Ok(message) = message {
                self.note(&message);
                return Ok(true);
            }
        }
    }

    fn note(&mut self, message: &Value) {
        if message.get("setupComplete").is_some() {
            self.is_ready = true;
        }
        if message.get("goAway").is_some() {
            self.is_ending = true;
        }
        let count = |name: &str| message["usageMetadata"][name].as_u64().unwrap_or(0);
        let length = count("promptTokenCount");
        if length > 0 {
            self.length = length;
        }
        self.used.read += length;
        self.used.written += count("responseTokenCount") + count("thoughtsTokenCount");

        if let Some(ids) = message["toolCallCancellation"]["ids"].as_array() {
            self.calls.retain(|call| !ids.contains(&call.id));
        }
        // Before the calls, because a message can have both.
        self.note_content(&message["serverContent"]);
        if let Some(calls) = message["toolCall"]["functionCalls"].as_array() {
            for call in calls {
                self.note_call(call);
            }
        }
    }

    fn note_content(&mut self, content: &Value) {
        if content.is_null() {
            return;
        }
        self.heard_at = Instant::now();
        let text = |name: &str| content[name]["text"].as_str().unwrap_or_default();
        let words = text("inputTranscription");
        if self.is_spoken_to && !words.is_empty() {
            self.spoken.push_str(words);
            self.spoken_at = Instant::now();
        } else {
            self.heard.push_str(words);
        }
        // The end of the answer that was broken off still comes.
        self.owes_end |= content["interrupted"] == true && !self.is_complete;
        if content["interrupted"] == true {
            self.voice.clear();
        }
        if !self.is_complete {
            self.aloud.push_str(text("outputTranscription"));
            let parts = content["modelTurn"]["parts"].as_array();
            for part in parts.into_iter().flatten() {
                let sound = part["inlineData"]["data"].as_str().unwrap_or_default();
                let sound = BASE64.decode(sound.as_bytes()).unwrap_or_default();
                if self.voice.len() < MOST_VOICE {
                    self.voice.extend(sound);
                }
            }
        }
        let is_ending = content["generationComplete"] == true;
        // With thinking, one answer has several turns.
        let is_end = content["turnComplete"] == true
            && content["interactionStatus"].as_str() != Some("IN_PROGRESS");
        if (is_ending || is_end) && !self.is_complete && !self.aloud.trim().is_empty() {
            // It only talked. The end can come much later, after the time that
            // the sound would take.
            let words = self.aloud.split_whitespace().collect::<Vec<_>>().join(" ");
            self.lines.push_back(Said::Aloud(words));
            self.aloud.clear();
            self.is_complete = true;
            self.owes_end = !is_end;
        } else if is_end && !std::mem::take(&mut self.owes_end) && !self.is_complete {
            self.empty_at = Some(Instant::now());
        }
    }

    fn note_call(&mut self, call: &Value) {
        self.heard_at = Instant::now();
        // Nobody asked for this answer but the user.
        let is_unasked = self.is_spoken_to && self.is_complete;
        if is_unasked || !self.spoken.trim().is_empty() {
            self.lines.clear();
            let words = std::mem::take(&mut self.spoken);
            self.correction = Some(words.trim().to_owned());
            self.is_spoken_to = false;
        }
        self.calls.push(Call {
            id: call["id"].clone(),
            name: call["name"].clone(),
        });
        let last_words = call["args"]["words"]
            .as_str()
            .filter(|_| call["name"] == DONE);
        let last_words = last_words.map(|words| {
            let words = words.trim();
            // It may write the step as well.
            let words = words.strip_prefix("done ").unwrap_or(words);
            format!(
                "{DONE} {}",
                words.split_whitespace().collect::<Vec<_>>().join(" ")
            )
        });
        let lines = &call["args"][self.tool.lines];
        let lines = match lines.as_array() {
            _ if last_words.is_some() => last_words.as_deref().into_iter().collect(),
            Some(lines) => lines.iter().filter_map(Value::as_str).collect(),
            None => lines.as_str().into_iter().collect::<Vec<_>>(),
        };
        let lines = lines.into_iter().flat_map(steps_in).map(str::trim);
        let room = MOST_LINES.saturating_sub(self.lines.len());
        let lines = lines.filter(|line| !line.is_empty());
        let lines = lines.map(|line| Said::Line(with_line_breaks(line)));
        self.lines.extend(lines.take(room));
        // What it says before its steps is only politeness.
        self.aloud.clear();
        self.empty_at = None;
        self.is_complete = true;
        self.owes_end = true;
    }

    fn is_over(&self) -> bool {
        self.is_complete || self.empty_at.is_some_and(|at| at.elapsed() > EMPTY_LIMIT)
    }

    fn begin_answer(&mut self) {
        self.lines.clear();
        self.aloud.clear();
        self.voice.clear();
        self.heard.clear();
        self.is_complete = false;
        self.empty_at = None;
        self.has_rest = false;
        self.heard_at = Instant::now();
        self.correction = None;
        self.is_spoken_to = false;
        if self.spoken_at.elapsed() > WORDS_LAST {
            self.spoken.clear();
        }
    }

    fn drop_rest(&mut self) {
        if self.correction.is_some() {
            // These lines are newer than what is not wanted any more.
            return;
        }
        self.has_rest |= !self.lines.is_empty();
        self.lines.clear();
        self.is_complete = true;
    }

    fn say(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), LiveError> {
        self.begin_answer();
        let mut parts: Vec<_> = pictures.iter().map(|picture| inline(picture)).collect();
        parts.push(json!({"text": text}));
        self.send(&json!({"clientContent": {
            "turns": [{"role": "user", "parts": parts}],
            "turnComplete": true,
        }}))
    }

    /// Answers calls that nobody needs an answer to, so that the model does not
    /// wait for it.
    fn close_calls(&mut self, text: &str) -> Result<(), LiveError> {
        if self.calls.is_empty() {
            return Ok(());
        }
        self.answer_calls(text, &[], true)
    }

    fn answer_calls(
        &mut self,
        text: &str,
        pictures: &[&[u8]],
        is_silent: bool,
    ) -> Result<(), LiveError> {
        let calls = std::mem::take(&mut self.calls);
        let last = calls.len().saturating_sub(1);
        let answers = calls.into_iter().enumerate().map(|(at, call)| {
            // One of several has the whole result.
            let is_quiet = is_silent || at < last;
            let mut answer = json!({
                "id": call.id,
                "name": call.name,
                "response": {"result": if at < last { "See the last result." } else { text }},
                "scheduling": if is_quiet { "SILENT" } else { "INTERRUPT" },
            });
            if at == last && !pictures.is_empty() {
                answer["parts"] = pictures.iter().map(|picture| inline(picture)).collect();
            }
            answer
        });
        let answers: Vec<_> = answers.collect();
        self.send(&json!({"toolResponse": {"functionResponses": answers}}))
    }
}

fn audio(piece: &[u8]) -> Value {
    json!({"realtimeInput": {"audio": {
        "mimeType": "audio/pcm;rate=16000",
        "data": BASE64.encode(piece),
    }}})
}

fn inline(jpeg: &[u8]) -> Value {
    json!({"inlineData": {"mimeType": "image/jpeg", "data": BASE64.encode(jpeg)}})
}

/// The steps in one text. A text to type can have several lines itself.
fn steps_in(text: &str) -> Vec<&str> {
    let verb = text.split_whitespace().next().unwrap_or_default();
    let has_text = ["type", "write", "script", "done"]
        .iter()
        .any(|with_text| verb.eq_ignore_ascii_case(with_text));
    let mut lines = text.lines();
    lines.next();
    // Several steps in one text, such as "type Hello" and "press enter".
    let is_step = |line: &str| Script::parse(&[line], &[]).is_ok_and(|_| !line.trim().is_empty());
    let mut rest = lines.filter(|line| !line.trim().is_empty()).peekable();
    if has_text && rest.peek().is_some() && !rest.all(is_step) {
        vec![text]
    } else {
        text.lines().collect()
    }
}

/// The real one often writes the two signs \n where it means a new line. In a
/// path, such as C:\new, and in the quotes of a program they mean themselves.
fn with_line_breaks(step: &str) -> String {
    let has_text = step.starts_with("type ") || step.starts_with("write ");
    if !has_text || step.contains('\n') || step.contains(":\\") || step.contains("\\\\") {
        return step.to_owned();
    }
    let mut result = String::with_capacity(step.len());
    let mut is_quoted = false;
    for (at, part) in step.split("\\n").enumerate() {
        if at > 0 {
            let is_code = is_quoted || part.starts_with(['"', '\'', '`']);
            result.push_str(if is_code { "\\n" } else { "\n" });
        }
        is_quoted ^= part.matches('"').count() % 2 == 1;
        result.push_str(part);
    }
    result
}

/// Without a thinking level, the model answers as fast as it can.
fn setup(model: &str, instructions: &str, tool: &Tool) -> Value {
    // Else a call that nobody answers would block the conversation.
    let behavior = "NON_BLOCKING";
    let mut tools = vec![json!({
        "name": tool.name,
        "description": tool.about,
        "parameters": {
            "type": "OBJECT",
            "properties": {tool.lines: {"type": "ARRAY", "items": {"type": "STRING"}}},
            "required": [tool.lines],
        },
        "behavior": behavior,
    })];
    if tool.has_end {
        tools.push(json!({
            "name": DONE,
            "description": "Ends the task and shows your words to the user. This is the only way to \
answer the user, who cannot hear you.",
            "parameters": {
                "type": "OBJECT",
                "properties": {"words": {"type": "STRING"}},
                "required": ["words"],
            },
            "behavior": behavior,
        }));
    }
    json!({"setup": {
        "model": format!("models/{model}"),
        // It has no other way to talk.
        "generationConfig": {"responseModalities": ["AUDIO"]},
        "systemInstruction": {"parts": [{"text": instructions}]},
        "tools": [{"functionDeclarations": tools}],
        "inputAudioTranscription": {},
        "outputAudioTranscription": {},
        "realtimeInputConfig": {"automaticActivityDetection": {
            // A door or a keyboard is no speech.
            "startOfSpeechSensitivity": "START_SENSITIVITY_LOW",
            "silenceDurationMs": END_OF_SPEECH_MS,
        }},
        // Without it, a conversation with pictures ends after 2 minutes.
        "contextWindowCompression": {"slidingWindow": {}},
    }})
}

/// The service says why it closes the connection, but only in words.
fn farewell(frame: Option<&CloseFrame>) -> LiveError {
    let Some(frame) = frame else {
        return LiveError::Ended;
    };
    let reason = frame.reason.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| reason.contains(word));
    if says(&["api key", "api_key", "unauthenticated", "credential"]) {
        LiveError::WrongKey
    } else if says(&["quota", "billing", "rate limit", "exhausted", "credit"]) {
        LiveError::NoQuota
    } else if reason.is_empty() || says(&["inactivity"]) || u16::from(frame.code) < 1002 {
        LiveError::Ended
    } else {
        LiveError::Refused(frame.reason.chars().take(200).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tungstenite::protocol::frame::coding::CloseCode;

    use super::*;

    const WAIT: Duration = Duration::from_secs(3);
    const PATIENCE: Patience = Patience {
        silence: Duration::from_millis(700),
        total: Duration::from_secs(4),
    };

    /// Plays Google on this computer. `answer` gets each message and gives what
    /// comes back. Every message can be read afterwards.
    fn service(
        answer: impl FnMut(&Value) -> Vec<Value> + Send + 'static,
    ) -> (String, Receiver<Value>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("a port").port();
        let answer = Arc::new(Mutex::new(answer));
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (answer, sender) = (answer.clone(), sender.clone());
                thread::spawn(move || {
                    let check = |request: &Request, yes: Response| {
                        assert_eq!(request.uri().path(), PATH);
                        assert!(request.uri().query().is_none(), "no key in the address");
                        if request.headers()["x-goog-api-key"] == "right" {
                            return Ok(yes);
                        }
                        let mut no = ErrorResponse::new(None);
                        *no.status_mut() = StatusCode::FORBIDDEN;
                        Err(no)
                    };
                    let Ok(mut socket) = tungstenite::accept_hdr(stream.expect("a call"), check)
                    else {
                        return;
                    };
                    while let Ok(Message::Text(text)) = socket.read() {
                        let message: Value = serde_json::from_str(&text).expect("JSON");
                        let answers = (*answer.lock().expect("no panic"))(&message);
                        // The test may be over.
                        let _ = sender.send(message);
                        for answer in answers {
                            if let Some(why) = answer["close"].as_str() {
                                let _ = socket.close(Some(CloseFrame {
                                    code: CloseCode::Policy,
                                    reason: why.into(),
                                }));
                                break;
                            }
                            // As the real one, which sends its text as bytes.
                            let bytes = answer.to_string().into_bytes();
                            if socket.send(Message::binary(bytes)).is_err() {
                                break;
                            }
                        }
                    }
                });
            }
        });
        (format!("ws://127.0.0.1:{port}"), messages)
    }

    #[test]
    fn it_ends_a_task_in_writing() {
        for words in ["It is 408.", " done It is\n408. "] {
            let (server, _messages) = service(move |message| {
                if message.get("setup").is_some() {
                    return vec![json!({"setupComplete": {}})];
                }
                vec![json!({"toolCall": {"functionCalls": [
                    {"id": "1", "name": "done", "args": {"words": words}}
                ]}})]
            });
            let mut live = live(&server, "right").expect("a connection");
            live.ask("12 times 34?", &[]).expect("sent");
            assert_eq!(all(&mut live), ["done It is 408."]);
        }
    }

    #[test]
    fn the_user_can_hear_the_end_of_a_task() {
        let (server, messages) = service(|message| {
            if message.get("setup").is_some() {
                return vec![json!({"setupComplete": {}})];
            }
            let sound = |piece: &[u8]| {
                let data = BASE64.encode(piece);
                let part =
                    json!({"inlineData": {"mimeType": "audio/pcm;rate=24000", "data": data}});
                json!({"serverContent": {"modelTurn": {"parts": [part]}}})
            };
            vec![
                aloud("It is"),
                sound(&[1, 2]),
                aloud(" 408."),
                sound(&[3, 4]),
                json!({"serverContent": {"generationComplete": true}}),
                // After the end, nobody wants it.
                sound(&[5, 6]),
                aloud("Bye."),
                json!({"serverContent": {"turnComplete": true}}),
            ]
        });
        let key = PrivateText::new("right");
        let live = Live::connect(server, key, "test-model", "Be good.", true);
        let mut live = live.expect("a connection");
        live.ask("12 times 34?", &[]).expect("sent");
        let said = live.next(WAIT).expect("an answer");
        assert_eq!(said, Said::Aloud("It is 408.".to_owned()));
        assert_eq!(live.next(WAIT), Ok(Said::End));
        assert_eq!(live.voice(), [1, 2, 3, 4]);
        assert!(live.voice().is_empty() && live.saying().is_empty());
        // It must have no other way to end a task.
        let tools = &messages.recv().expect("a message")["setup"]["tools"];
        let tools = tools[0]["functionDeclarations"].as_array();
        assert_eq!(tools.expect("tools").len(), 1);
    }

    #[test]
    fn two_signs_can_be_a_new_line() {
        for (step, text) in [
            (
                r"type The sea\nis blue\n\nThe end",
                "type The sea\nis blue\n\nThe end",
            ),
            (r"write Text = a\nb", "write Text = a\nb"),
            (
                r#"type print("a\nb")\nprint(1)"#,
                "type print(\"a\\nb\")\nprint(1)",
            ),
            (r"type x = '\n'", r"type x = '\n'"),
            (
                r"write Name = C:\new\notes.txt",
                r"write Name = C:\new\notes.txt",
            ),
            (r"type \\server\new", r"type \\server\new"),
            (r"click a\nb", r"click a\nb"),
        ] {
            assert_eq!(with_line_breaks(step), text);
        }
    }

    #[test]
    fn a_text_to_type_keeps_its_lines() {
        for (text, count) in [
            ("type The sea\nis blue", 1),
            ("type The sea\n\nOpen your eyes\nand look", 1),
            ("done It is saved.\nThe name is a.txt.", 1),
            ("type Hello\npress enter", 2),
            ("click File\nclick Save", 2),
            ("see", 1),
            ("", 0),
        ] {
            assert_eq!(steps_in(text).len(), count, "{text}");
        }
    }

    fn live(server: &str, key: &str) -> Result<Live, LiveError> {
        Live::connect(
            server.to_owned(),
            PrivateText::new(key),
            "test-model",
            "Be good.",
            false,
        )
    }

    fn call(id: &str, steps: &[&str]) -> Value {
        json!({"toolCall": {"functionCalls": [{"id": id, "name": "do", "args": {"steps": steps}}]}})
    }

    fn end() -> Value {
        json!({"serverContent": {"turnComplete": true}})
    }

    fn aloud(text: &str) -> Value {
        json!({"serverContent": {"outputTranscription": {"text": text}}})
    }

    fn heard(text: &str) -> Value {
        json!({"serverContent": {"inputTranscription": {"text": text}}})
    }

    fn ready(message: &Value) -> Option<Vec<Value>> {
        (!message["setup"].is_null()).then(|| vec![json!({"setupComplete": {}})])
    }

    fn all(live: &mut Live) -> Vec<String> {
        let mut lines = Vec::new();
        loop {
            match live.next(WAIT).expect("an answer") {
                Said::Line(line) | Said::Aloud(line) => lines.push(line),
                Said::End => return lines,
                said => panic!("{said:?}"),
            }
        }
    }

    #[test]
    fn steps_come_from_a_call_and_the_result_goes_back_to_it() {
        let (server, messages) = service(|message| {
            if let Some(ready) = ready(message) {
                return ready;
            }
            if message.get("clientContent").is_some() {
                // The end of this turn comes late, after the result.
                return vec![
                    aloud("Sure, I open it."),
                    call("1", &["open calculator\ntype 12*34 ", ""]),
                ];
            }
            vec![
                end(),
                json!({"usageMetadata": {"promptTokenCount": 900, "responseTokenCount": 7}}),
                aloud("It is "),
                aloud("408."),
                json!({"serverContent": {"generationComplete": true}}),
            ]
        });
        let mut live = live(&server, "right").expect("a connection");
        live.ask("12 times 34?", &[]).expect("sent");
        assert_eq!(all(&mut live), ["open calculator", "type 12*34"]);
        assert_eq!(live.finish(), Ok(false));
        live.tell("+ 408", &[b"picture"]).expect("sent");
        assert_eq!(all(&mut live), ["It is 408."]);
        let used = Used {
            read: 900,
            written: 7,
        };
        assert_eq!(live.used(), Some(used));

        let setup = &messages.recv().expect("a message")["setup"];
        assert_eq!(setup["model"], "models/test-model");
        assert_eq!(setup["systemInstruction"]["parts"][0]["text"], "Be good.");
        let asked = &messages.recv().expect("a message")["clientContent"];
        assert_eq!(asked["turns"][0]["parts"][0]["text"], "12 times 34?");
        assert_eq!(asked["turnComplete"], true);
        let told = messages.recv().expect("a message");
        let told = &told["toolResponse"]["functionResponses"][0];
        assert_eq!((&told["id"], &told["name"]), (&json!("1"), &json!("do")));
        assert_eq!(told["response"]["result"], "+ 408");
        assert_eq!(told["scheduling"], "INTERRUPT");
        let picture = &told["parts"][0]["inlineData"]["data"];
        assert_eq!(picture, &json!(BASE64.encode(b"picture")));
    }

    #[test]
    fn it_hears_the_user_and_then_begins() {
        let mut sounds = 0;
        let (server, messages) = service(move |message| {
            if let Some(ready) = ready(message) {
                return ready;
            }
            if message["realtimeInput"].get("audio").is_none() {
                return Vec::new();
            }
            sounds += 1;
            match sounds {
                // A noise, which is no reason to answer.
                1 => vec![end()],
                2 => vec![heard("Open")],
                3 => vec![
                    heard(" Paint."),
                    call("7", &["open paint", "done It is open."]),
                ],
                5 => vec![call("8", &["done Yes."]), heard("Thanks.")],
                _ => Vec::new(),
            }
        });
        let mut live = live(&server, "right").expect("a connection");
        let (microphone, sound) = mpsc::channel();
        let speak = |times| {
            for _ in 0..times {
                microphone.send(vec![1; 2560]).expect("sent");
            }
        };
        speak(3);
        let mut seen = Vec::new();
        let words = live.listen(&mut || Poll::Ready(None), &sound, PATIENCE, &mut |words| {
            seen.push(words.to_owned());
            true
        });
        assert_eq!(words, Ok(Some("Open Paint.".to_owned())));
        assert_eq!(seen[0], "");
        assert_eq!(all(&mut live), ["open paint", "done It is open."]);
        live.leave();

        // The words come after the steps, and the old call is closed.
        speak(2);
        let words = live.listen(&mut || Poll::Ready(None), &sound, PATIENCE, &mut |_| true);
        assert_eq!(words, Ok(Some("Thanks.".to_owned())));
        assert_eq!(all(&mut live), ["done Yes."]);

        assert_eq!(
            live.listen(&mut || Poll::Ready(None), &sound, PATIENCE, &mut |_| true),
            Ok(None)
        );
        assert_eq!(
            live.listen(&mut || Poll::Ready(None), &sound, PATIENCE, &mut |_| false),
            Ok(None)
        );

        // The last message may still be on its way.
        let wait = Duration::from_millis(300);
        let sent: Vec<_> = std::iter::from_fn(|| messages.recv_timeout(wait).ok()).collect();
        let ends = |m: &&Value| m["realtimeInput"]["audioStreamEnd"] == true;
        assert_eq!(sent.iter().filter(ends).count(), 4);
        let closed: Vec<_> = sent
            .iter()
            .map(|m| &m["toolResponse"]["functionResponses"][0])
            .filter(|answer| !answer.is_null())
            .map(|answer| (&answer["id"], &answer["scheduling"]))
            .collect();
        let silent = json!("SILENT");
        assert_eq!(closed, [(&json!("7"), &silent), (&json!("8"), &silent)]);
    }

    /// Takes the answer, with the words of the user in between.
    fn said(live: &mut Live) -> Vec<Said> {
        let mut all = Vec::new();
        while all.last() != Some(&Said::End) && all.len() < 9 {
            match live.hear(WAIT).expect("an answer") {
                Said::Nothing => break,
                said => all.push(said),
            }
        }
        all
    }

    #[test]
    fn it_learns_what_is_on_the_screen_before_it_hears_the_user() {
        let mut order = Vec::new();
        let (told, tells) = mpsc::channel();
        let (server, _messages) = service(move |message| {
            if let Some(ready) = ready(message) {
                return ready;
            }
            if let Some(text) = message["clientContent"]["turns"][0]["parts"][0]["text"].as_str() {
                assert_eq!(message["clientContent"]["turnComplete"], false);
                order.push(text.to_owned());
            }
            if message["realtimeInput"].get("audio").is_some() {
                order.push("sound".to_owned());
            }
            if order.len() < 3 {
                return Vec::new();
            }
            let _ = told.send(std::mem::take(&mut order));
            vec![heard("Close it."), call("1", &["press alt+f4"])]
        });
        let mut live = live(&server, "right").expect("a connection");
        let (microphone, sound) = mpsc::channel();
        for _ in 0..2 {
            microphone.send(vec![1; 2560]).expect("sent");
        }
        let mut answers = vec![
            Poll::Ready(Some("A window.".to_owned())),
            Poll::Pending,
            Poll::Pending,
        ];
        let mut context = || answers.pop().unwrap_or(Poll::Ready(None));
        let words = live.listen(&mut context, &sound, PATIENCE, &mut |_| true);
        assert_eq!(words, Ok(Some("Close it.".to_owned())));
        assert_eq!(
            tells.recv(),
            Ok(["A window.", "sound", "sound"].map(str::to_owned).to_vec())
        );
    }

    #[test]
    fn the_user_can_change_the_task_while_it_works() {
        let mut sounds = 0;
        let (server, messages) = service(move |message| {
            if let Some(ready) = ready(message) {
                return ready;
            }
            if !message["clientContent"].is_null() {
                return vec![call("1", &["click First", "press enter"])];
            }
            if !message["toolResponse"].is_null() {
                return vec![call("3", &["done It is the second one."])];
            }
            if message["realtimeInput"].get("audio").is_none() {
                return Vec::new();
            }
            sounds += 1;
            match sounds {
                1 => vec![heard("No, the")],
                2 => vec![heard(" other one."), call("2", &["click Second"])],
                // Somebody talks to somebody else, and it is quiet.
                3 => vec![heard("Lunch is ready."), end()],
                _ => Vec::new(),
            }
        });
        let mut live = live(&server, "right").expect("a connection");
        let line = |text: &str| Said::Line(text.to_owned());
        live.ask("Click one.", &[]).expect("sent");
        assert_eq!(live.hear(WAIT), Ok(line("click First")));
        live.overhear(vec![vec![1; 2560]], false).expect("sent");
        live.overhear(vec![vec![1; 2560]], true).expect("sent");
        let end = Instant::now() + WAIT;
        while !live.is_ahead() && Instant::now() < end {
            thread::sleep(GLANCE);
        }
        // The steps for the old wish are gone, also if somebody says "leave".
        live.leave();
        let words = Said::User("No, the other one.".to_owned());
        assert_eq!(said(&mut live), [words, line("click Second"), Said::End]);
        assert!(!live.is_ahead());
        // One result for both, and from then on all is as before.
        live.tell("It is open.", &[]).expect("sent");
        let done = line("done It is the second one.");
        assert_eq!(said(&mut live), [done, Said::End]);
        // Talk that nobody answers changes nothing.
        live.overhear(vec![vec![1; 2560]], false).expect("sent");
        thread::sleep(WORDS_END / 2);
        live.overhear(Vec::new(), false).expect("fine");
        assert_eq!(live.overheard(), "", "more words may come");
        live.overhear(Vec::new(), true).expect("fine");
        assert_eq!(live.overheard(), "Lunch is ready.");
        assert!(!live.is_ahead());
        assert_eq!(said(&mut live), [Said::End]);

        let sent: Vec<_> = messages.try_iter().collect();
        let result = sent.iter().find(|m| !m["toolResponse"].is_null());
        let answers = &result.expect("a result")["toolResponse"]["functionResponses"];
        assert_eq!(
            (&answers[0]["id"], &answers[1]["id"]),
            (&json!("1"), &json!("2"))
        );
    }

    #[test]
    fn a_new_conversation_helps_when_it_hangs_or_breaks_off() {
        let mut questions = 0;
        let (server, _messages) = service(move |message| {
            if let Some(ready) = ready(message) {
                return ready;
            }
            questions += 1;
            match questions {
                1 => Vec::new(),
                2 => vec![json!({"close": "Session closed due to client inactivity."})],
                _ => vec![call("1", &["see"])],
            }
        });
        let mut live = live(&server, "right").expect("a connection");
        live.quiet_limit = Duration::from_millis(200);
        for problem in [LiveError::Lost, LiveError::Ended] {
            live.ask("Go on.", &[]).expect("sent");
            let why = live.next(WAIT).expect_err("nothing comes");
            assert_eq!(why, problem);
            assert!(MindError::from(why).is_lost());
            live.forget().expect("a new connection");
        }
        // After a pause, listening finds out by itself.
        live.ask("Go on.", &[]).expect("sent");
        assert_eq!(all(&mut live), ["see"]);
    }

    #[test]
    fn lines_that_nobody_took_are_reported_once() {
        let (server, _messages) = service(|message| {
            ready(message).unwrap_or_else(|| vec![call("1", &["see", "click Save"]), end()])
        });
        let mut live = live(&server, "right").expect("a connection");
        live.ask("Save it.", &[]).expect("sent");
        assert_eq!(live.next(WAIT), Ok(Said::Line("see".to_owned())));
        live.leave();
        assert_eq!(live.next(WAIT), Ok(Said::End));
        assert_eq!(live.finish(), Ok(true));
        assert_eq!(live.finish(), Ok(false));
    }

    #[test]
    fn a_second_look_is_another_conversation() {
        let (server, messages) = service(|message| {
            ready(message).unwrap_or_else(|| {
                let lines = json!({"lines": ["after: a tree", "verdict: yes"]});
                vec![json!({"toolCall": {"functionCalls": [
                    {"id": "1", "name": "answer", "args": lines},
                ]}})]
            })
        });
        let mut live = live(&server, "right").expect("a connection");
        live.turn_away("Check it.").expect("another one");
        live.ask("Is it right?", &[b"a", b"b"]).expect("sent");
        assert_eq!(all(&mut live), ["after: a tree", "verdict: yes"]);
        live.turn_back();
        assert!(live.talk.calls.is_empty(), "the first one had no call");

        let tools = |setup: &Value| {
            let tools = &setup["setup"]["tools"][0]["functionDeclarations"];
            tools[0]["name"].as_str().map(str::to_owned)
        };
        let names: Vec<_> = messages.try_iter().filter_map(|m| tools(&m)).collect();
        assert_eq!(names, ["do", "answer"]);
    }

    #[test]
    #[ignore = "asks the real Google, with a key that is not real"]
    fn google_can_be_reached_and_refuses_a_wrong_key() {
        let key = PrivateText::new("not-a-real-key");
        let begin = Instant::now();
        let why = Live::start(key, "gemini-live-1", "Say nothing.", false).err();
        println!("{why:?} after {:?}", begin.elapsed());
        assert_eq!(why, Some(LiveError::WrongKey));
    }

    #[test]
    fn it_says_why_there_is_no_connection() {
        let (server, _messages) = service(|_| vec![json!({"close": "API key not valid."})]);
        assert_eq!(live(&server, "right").err(), Some(LiveError::WrongKey));
        assert_eq!(live(&server, "wrong").err(), Some(LiveError::WrongKey));
        let (server, _messages) = service(|_| vec![json!({"close": "You exceeded your quota."})]);
        assert_eq!(live(&server, "right").err(), Some(LiveError::NoQuota));
        let (server, _messages) = service(|_| vec![json!({"close": "No such model."})]);
        let why = Some(LiveError::Refused("No such model.".to_owned()));
        assert_eq!(live(&server, "right").err(), why);

        let (server, _messages) = service(|message| ready(message).unwrap_or_default());
        let live = live(&server, "right").expect("a connection");
        assert!(!format!("{live:?}").contains("right"), "never show the key");
    }
}
