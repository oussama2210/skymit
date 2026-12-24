//! Codex as the model, through the ChatGPT plan of the user.
//!
//! We start the Codex program that the user has installed, and talk to it in
//! lines of JSON (<https://learn.chatgpt.com/docs/app-server>). It signs in by
//! itself: its login is never read here. All its own tools are switched off, so
//! it can only answer with text.

use std::collections::VecDeque;
use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use data_encoding::BASE64;
use serde_json::{Value, json};

use crate::mind::{Mind, MindError, Said};

/// For everything but an answer of the model.
const REPLY_LIMIT: Duration = Duration::from_secs(30);
/// The service sometimes hangs for 10 to 40 seconds. In all other cases a word
/// comes within 3. In the same conversation it often keeps hanging, so the
/// question has to be asked in a new one.
const QUIET_LIMIT: Duration = Duration::from_secs(5);
/// It has said that it is thinking, or it did hang several times. A slow
/// connection must not look like a service that hangs for ever.
const PATIENT_LIMIT: Duration = Duration::from_secs(20);
/// Small models sometimes go on with empty lines for ever.
const MOST_EMPTY_LINES: u32 = 10;
/// How long an answer that is not wanted any more may take to end. Breaking it
/// off loses the connection, and the next answer comes 1 to 2 seconds later.
const REST_LIMIT: Duration = Duration::from_secs(1);
/// Then a new conversation begins, because a long one gets slow.
const LONGEST_TALK: u64 = 60_000;
/// How long the same model thinks when it is stuck and there is no stronger one.
const HARD_EFFORT: &str = "high";
/// Makes the first real answer of a conversation quicker.
const WARM_UP: &str = "Nothing to do yet. Answer only with: done Ready.";
/// Everything in Codex that could do something. A version of Codex does not
/// start with a name that it does not know.
const SWITCHED_OFF: [&str; 20] = [
    "apps",
    "browser_use",
    "browser_use_external",
    "computer_use",
    "goals",
    "hooks",
    "image_generation",
    "in_app_browser",
    "memories",
    "multi_agent",
    "multi_agent_v2",
    "plugins",
    "request_permissions_tool",
    "shell_tool",
    "skill_mcp_dependency_install",
    "sleep_tool",
    "standalone_web_search",
    "tool_suggest",
    "unified_exec",
    "view_image",
];
/// What Codex would tell the model about programming. It confuses the model, and
/// makes each answer slower.
const LEFT_OUT: [&str; 7] = [
    "include_apps_instructions=false",
    "include_collaboration_mode_instructions=false",
    "include_environment_context=false",
    "include_permissions_instructions=false",
    "skills.include_instructions=false",
    "project_doc_max_bytes=0",
    "web_search=\"disabled\"",
];
/// What an answer may consist of. Anything else is a tool.
const HARMLESS: [&str; 5] = [
    "userMessage",
    "agentMessage",
    "reasoning",
    "plan",
    "contextCompaction",
];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodexError {
    #[error("Codex cannot be started")]
    NotStarted,
    #[error("the tools of this Codex cannot be switched off, so it is not used. Try to update it")]
    NotSafe,
    #[error("Codex does not offer the model {0}")]
    NoModel(String),
    #[error("Codex is not signed in. Open the Codex app and sign in with ChatGPT")]
    NotSignedIn,
    #[error("Codex wanted to use a tool of its own, which is not allowed")]
    OwnTool,
    #[error("Codex did not answer in time")]
    TooSlow,
    #[error("Codex stopped")]
    Ended,
    /// The answer broke off or hangs. A new conversation may work.
    #[error("OpenAI did not answer")]
    Lost,
    #[error("Codex says: {0}")]
    Refused(String),
}

/// What the model should be like.
#[derive(Debug, Clone)]
pub struct Settings {
    pub model: String,
    /// How long it thinks: `low` is almost not at all.
    pub effort: String,
    /// Takes over when the first one is stuck, if the plan of the user lists it.
    pub stronger: String,
    pub instructions: String,
}

/// A conversation that can go on later.
#[derive(Debug)]
struct Talk {
    thread: String,
    tokens_read: u64,
}

/// A running Codex with one conversation at a time.
#[derive(Debug)]
pub struct Codex {
    wire: Wire,
    settings: Settings,
    folder: PathBuf,
    thread: String,
    turn: Option<Turn>,
    tokens_read: u64,
    /// How long an answer may be quiet. Grows each time that one hangs.
    quiet_limit: Duration,
    /// Goes on after a second look at the work.
    waiting: Option<Talk>,
    /// The plan lists the stronger model.
    has_stronger: bool,
    /// The first model was stuck.
    is_hard: bool,
}

impl Codex {
    /// `folder` should have nothing of the user in it, because Codex works there.
    pub fn start(program: &Path, folder: &Path, settings: Settings) -> Result<Self, CodexError> {
        let (mut wire, has_stronger) = Wire::open(program, folder, &settings)?;
        wire.call(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "skymitt",
                    "title": "Skymitt",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": {"experimentalApi": true},
            }),
        )?;
        wire.send(&json!({"method": "initialized"}))?;
        if wire.call("account/read", json!({}))?["account"].is_null() {
            return Err(CodexError::NotSignedIn);
        }
        let mut codex = Self {
            wire,
            settings,
            folder: folder.to_owned(),
            thread: String::new(),
            turn: None,
            tokens_read: 0,
            quiet_limit: QUIET_LIMIT,
            waiting: None,
            has_stronger,
            is_hard: false,
        };
        codex.forget()?;
        // We switched them off. Codex itself has to say that they are.
        let thread = json!({"threadId": codex.thread});
        if has_tools(&codex.wire.call("mcpServerStatus/list", thread)?) {
            return Err(CodexError::NotSafe);
        }
        Ok(codex)
    }

    /// Begins a new conversation, which knows nothing of the old one.
    pub fn forget(&mut self) -> Result<(), CodexError> {
        let instructions = self.settings.instructions.clone();
        self.begin(&instructions).map(|_| ())
    }

    /// Which model answers, and how long it thinks.
    fn who(&self) -> (&str, &str) {
        let Settings {
            model,
            effort,
            stronger,
            ..
        } = &self.settings;
        match self.is_hard {
            true if self.has_stronger => (stronger, effort),
            true => (model, HARD_EFFORT),
            false => (model, effort),
        }
    }

    /// Begins another conversation. The one before can go on later.
    fn begin(&mut self, instructions: &str) -> Result<Talk, CodexError> {
        self.finish()?;
        let started = self.wire.call(
            "thread/start",
            json!({
                "model": self.who().0,
                "baseInstructions": instructions,
                "cwd": self.folder,
                "sandbox": "read-only",
                "approvalPolicy": "never",
                "ephemeral": true,
            }),
        )?;
        let id = started["thread"]["id"].as_str();
        let thread = id.ok_or(CodexError::Ended)?.to_owned();
        Ok(self.go_back(Talk {
            thread,
            tokens_read: 0,
        }))
    }

    /// Has the model answer something small, so that the next answer is quicker.
    /// Does not wait for it.
    pub fn warm_up(&mut self) -> Result<(), CodexError> {
        self.say(WARM_UP, &[])?;
        self.leave();
        Ok(())
    }

    /// Goes on with another conversation. Returns the one until now.
    fn go_back(&mut self, talk: Talk) -> Talk {
        self.interrupt();
        Talk {
            thread: std::mem::replace(&mut self.thread, talk.thread),
            tokens_read: std::mem::replace(&mut self.tokens_read, talk.tokens_read),
        }
    }

    /// Says something to the model. Then take the answer with [`Self::hear`].
    /// Each picture is a `data:` address with the picture in it.
    pub fn say(&mut self, text: &str, pictures: &[&str]) -> Result<(), CodexError> {
        self.finish()?;
        let mut input = Vec::new();
        for picture in pictures {
            input.push(json!({"type": "image", "url": picture}));
        }
        input.push(json!({"type": "text", "text": text, "text_elements": []}));
        let (model, effort) = self.who();
        let turn =
            json!({"threadId": self.thread, "input": input, "model": model, "effort": effort});
        let begun = self.wire.call("turn/start", turn)?;
        let id = begun["turn"]["id"].as_str().ok_or(CodexError::Ended)?;
        self.turn = Some(Turn::new(id));
        Ok(())
    }

    /// The next line of the answer. Waits no longer than `wait`.
    pub fn hear(&mut self, wait: Duration) -> Result<Said, CodexError> {
        let end = Instant::now() + wait;
        loop {
            let Some(turn) = &mut self.turn else {
                return Ok(Said::End);
            };
            if turn.is_left() {
                return Ok(Said::End);
            }
            if let Some(line) = turn.take_line() {
                self.quiet_limit = QUIET_LIMIT;
                return Ok(Said::Line(line));
            }
            if std::mem::take(&mut turn.has_pause) {
                return Ok(Said::Pause);
            }
            if turn.is_over {
                self.turn = None;
                return Ok(Said::End);
            }
            let quiet_until = turn.heard_at
                + if turn.is_thinking {
                    PATIENT_LIMIT
                } else {
                    self.quiet_limit
                };
            if self.take_message(end.min(quiet_until))? {
                continue;
            }
            if Instant::now() < quiet_until {
                return Ok(Said::Nothing);
            }
            self.interrupt();
            self.quiet_limit = (self.quiet_limit * 2).min(PATIENT_LIMIT);
            return Err(CodexError::Lost);
        }
    }

    /// Takes one message of Codex. `false` if none came until `end`.
    fn take_message(&mut self, end: Instant) -> Result<bool, CodexError> {
        let Some(message) = self.wire.receive(end)? else {
            return Ok(false);
        };
        if message.get("id").is_some() {
            // It asks for a tool or a permission.
            self.wire.refuse(&message["id"])?;
            self.interrupt();
            return Err(CodexError::OwnTool);
        }
        let params = &message["params"];
        if params["threadId"].as_str() != Some(&self.thread) {
            return Ok(true);
        }
        if let Some(read) = params["tokenUsage"]["last"]["inputTokens"].as_u64() {
            self.tokens_read = read;
        }
        if let Some(turn) = &mut self.turn
            && let Err(why) = turn.note(&message)
        {
            self.interrupt();
            return Err(why);
        }
        Ok(true)
    }

    /// The rest of the answer is not wanted, but it may end by itself.
    pub fn leave(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.left_at.get_or_insert_with(Instant::now);
        }
    }

    /// Waits a moment for an answer that was left, and breaks it off if it does
    /// not end. Returns whether the model wrote more lines that nobody took.
    pub fn finish(&mut self) -> Result<bool, CodexError> {
        let Some(left_at) = self.turn.as_ref().and_then(|turn| turn.left_at) else {
            self.interrupt();
            return Ok(false);
        };
        let end = left_at + REST_LIMIT;
        while self.turn.as_ref().is_some_and(|turn| !turn.is_over) {
            match self.take_message(end) {
                Ok(true) => {}
                Ok(false) => break,
                // Its end does not matter any more, only what it tried to do.
                Err(CodexError::Refused(_) | CodexError::Lost) => break,
                Err(why) => return Err(why),
            }
        }
        let has_rest = self
            .turn
            .as_ref()
            .is_some_and(|turn| !turn.text.trim().is_empty());
        self.interrupt();
        Ok(has_rest)
    }

    /// Ends an answer that is not wanted any more.
    pub fn interrupt(&mut self) {
        if let Some(turn) = self.turn.take().filter(|turn| !turn.is_over) {
            let ids = json!({"threadId": self.thread, "turnId": turn.id});
            // If it is over by now, that is just as good.
            let _ = self.wire.call("turn/interrupt", ids);
        }
    }
}

impl Mind for Codex {
    fn ask(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), MindError> {
        let pictures: Vec<_> = pictures.iter().map(|picture| address(picture)).collect();
        let pictures: Vec<_> = pictures.iter().map(String::as_str).collect();
        Ok(self.say(text, &pictures)?)
    }

    fn tell(&mut self, text: &str, pictures: &[&[u8]]) -> Result<(), MindError> {
        self.ask(text, pictures)
    }

    fn hear(&mut self, wait: Duration) -> Result<Said, MindError> {
        Ok(Self::hear(self, wait)?)
    }

    fn leave(&mut self) {
        Self::leave(self);
    }

    fn finish(&mut self) -> Result<bool, MindError> {
        Ok(Self::finish(self)?)
    }

    fn interrupt(&mut self) {
        Self::interrupt(self);
    }

    fn forget(&mut self) -> Result<(), MindError> {
        Ok(Self::forget(self)?)
    }

    fn try_harder(&mut self) -> Result<bool, MindError> {
        if std::mem::replace(&mut self.is_hard, true) {
            return Ok(false);
        }
        Self::forget(self)?;
        Ok(true)
    }

    fn relax(&mut self) {
        self.is_hard = false;
    }

    fn is_worn(&mut self) -> bool {
        self.tokens_read > LONGEST_TALK
    }

    fn turn_away(&mut self, instructions: &str) -> Result<(), MindError> {
        self.waiting = Some(self.begin(instructions)?);
        Ok(())
    }

    fn turn_back(&mut self) {
        if let Some(talk) = self.waiting.take() {
            self.go_back(talk);
        }
    }
}

/// A picture as Codex takes it.
fn address(jpeg: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", BASE64.encode(jpeg))
}

/// An answer that is being written.
#[derive(Debug)]
struct Turn {
    id: String,
    text: String,
    has_lines: bool,
    has_pause: bool,
    is_over: bool,
    is_thinking: bool,
    empty_lines: u32,
    /// When the last sign of life came.
    heard_at: Instant,
    left_at: Option<Instant>,
}

impl Turn {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            text: String::new(),
            has_lines: false,
            has_pause: false,
            is_over: false,
            is_thinking: false,
            empty_lines: 0,
            heard_at: Instant::now(),
            left_at: None,
        }
    }

    fn is_left(&self) -> bool {
        self.left_at.is_some()
    }

    fn note(&mut self, message: &Value) -> Result<(), CodexError> {
        let params = &message["params"];
        // Something late from an answer that was interrupted.
        let turn = params["turnId"].as_str().or(params["turn"]["id"].as_str());
        if turn.is_some_and(|turn| turn != self.id) {
            return Ok(());
        }
        self.heard_at = Instant::now();
        match message["method"].as_str().unwrap_or_default() {
            "item/started" => {
                let kind = params["item"]["type"].as_str().unwrap_or_default();
                if !HARMLESS.contains(&kind) {
                    return Err(CodexError::OwnTool);
                }
                self.is_thinking = kind == "reasoning";
            }
            "item/completed" if params["item"]["type"] == "agentMessage" => {
                self.text.push('\n');
                self.has_pause = true;
            }
            "item/agentMessage/delta" => {
                self.text
                    .push_str(params["delta"].as_str().unwrap_or_default());
            }
            "error" => {
                // After a line, it could write the same one again, and that one
                // is done already.
                if params["willRetry"] != true {
                    return Err(refusal(&params["error"]));
                }
                if self.has_lines {
                    return Err(CodexError::Lost);
                }
                self.text.clear();
            }
            "turn/completed" => {
                if params["turn"]["status"] != "completed" {
                    return Err(refusal(&params["turn"]["error"]));
                }
                self.is_over = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn take_line(&mut self) -> Option<String> {
        loop {
            let end = match self.text.find('\n') {
                Some(end) => end + 1,
                None if self.is_over && !self.text.is_empty() => self.text.len(),
                None => return None,
            };
            let line: String = self.text.drain(..end).collect();
            let line = line.trim();
            self.empty_lines = if line.is_empty() {
                self.empty_lines + 1
            } else {
                0
            };
            if self.empty_lines == MOST_EMPTY_LINES {
                self.has_pause = true;
                return None;
            }
            // Some models put their answer in a box.
            if !line.is_empty() && !line.starts_with("```") {
                self.has_lines = true;
                return Some(line.to_owned());
            }
        }
    }
}

fn refusal(error: &Value) -> CodexError {
    let why = error["message"].as_str().unwrap_or("something went wrong");
    CodexError::Refused(why.chars().take(300).collect())
}

/// The program and the lines to and from it.
struct Wire {
    /// Tests have none.
    child: Option<Child>,
    input: Box<dyn Write + Send>,
    messages: Receiver<Value>,
    /// Came while we waited for a reply.
    waiting: VecDeque<Value>,
    last_id: u64,
}

impl Drop for Wire {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            // It may be gone already.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl fmt::Debug for Wire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The messages have text from the screen in them.
        f.debug_struct("Wire").finish_non_exhaustive()
    }
}

impl Wire {
    /// Also returns whether the stronger model can be used.
    fn open(
        program: &Path,
        folder: &Path,
        settings: &Settings,
    ) -> Result<(Self, bool), CodexError> {
        let (arguments, has_stronger) = arguments(program, folder, settings)?;
        let mut child = command(program, folder)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| CodexError::NotStarted)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(CodexError::NotStarted);
        };
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str(&line)
                    && sender.send(message).is_err()
                {
                    break;
                }
            }
        });
        let wire = Self {
            child: Some(child),
            input: Box::new(input),
            messages,
            waiting: VecDeque::new(),
            last_id: 0,
        };
        Ok((wire, has_stronger))
    }

    fn send(&mut self, message: &Value) -> Result<(), CodexError> {
        writeln!(self.input, "{message}")
            .and_then(|()| self.input.flush())
            .map_err(|_| CodexError::Ended)
    }

    /// The next message that is not a reply. `None` if there is none until `end`.
    fn receive(&mut self, end: Instant) -> Result<Option<Value>, CodexError> {
        if let Some(message) = self.waiting.pop_front() {
            return Ok(Some(message));
        }
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left) {
                Ok(message) if message.get("method").is_some() => return Ok(Some(message)),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => return Err(CodexError::Ended),
            }
        }
    }

    fn refuse(&mut self, id: &Value) -> Result<(), CodexError> {
        let error = json!({"code": -32601, "message": "not supported"});
        self.send(&json!({"id": id, "error": error}))
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, CodexError> {
        self.last_id += 1;
        let id = self.last_id;
        self.send(&json!({"id": id, "method": method, "params": params}))?;
        let end = Instant::now() + REPLY_LIMIT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let mut message = self.messages.recv_timeout(left).map_err(|why| match why {
                RecvTimeoutError::Timeout => CodexError::TooSlow,
                RecvTimeoutError::Disconnected => CodexError::Ended,
            })?;
            if message.get("method").is_some() {
                self.waiting.push_back(message);
            } else if message["id"] == id {
                if message.get("error").is_some() {
                    return Err(refusal(&message["error"]));
                }
                return Ok(message["result"].take());
            }
        }
    }
}

fn command(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(folder)
        // The plan of the user is used, never a key that costs extra.
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Switches off everything that could do something. If that cannot be made
/// sure, Codex is not used.
fn arguments(
    program: &Path,
    folder: &Path,
    settings: &Settings,
) -> Result<(Vec<String>, bool), CodexError> {
    let ask = |arguments: &[String]| -> Result<String, CodexError> {
        let output = command(program, folder)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .map_err(|_| CodexError::NotStarted)?;
        if !output.status.success() {
            return Err(CodexError::NotSafe);
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    };
    // Each question starts Codex once, so two of them run at the same time.
    let (features, models) = thread::scope(|scope| {
        let models = scope.spawn(|| ask(&["debug".to_owned(), "models".to_owned()]));
        let features = ask(&["features".to_owned(), "list".to_owned()]);
        (
            features,
            models.join().unwrap_or(Err(CodexError::NotStarted)),
        )
    });
    let (features, models) = (features?, models?);
    let known: Vec<&str> = features
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    if !known.contains(&"shell_tool") {
        return Err(CodexError::NotSafe);
    }
    let off: Vec<String> = SWITCHED_OFF
        .iter()
        .filter(|name| known.contains(name))
        .flat_map(|name| ["--disable".to_owned(), (*name).to_owned()])
        .collect();
    let list = ["mcp", "list", "--json"].map(str::to_owned);
    let servers = ask(&[&off[..], &list[..]].concat())?;
    let file = folder.join("model.json");
    let (models, has_stronger) = without_tools(&models, &settings.model, &settings.stronger)?;
    fs::write(&file, models).map_err(|_| CodexError::NotStarted)?;

    let mut all = vec!["app-server".to_owned()];
    all.extend(off);
    all.extend(without_servers(&servers)?);
    let file = json!(file.to_string_lossy());
    let settings = LEFT_OUT.map(str::to_owned).into_iter();
    for setting in settings.chain([format!("model_catalog_json={file}")]) {
        all.extend(["-c".to_owned(), setting]);
    }
    Ok((all, has_stronger))
}

/// What Codex knows about the model, but without the tools that the model gets
/// from it, such as one that runs programs. The same for the stronger one, if
/// Codex offers it to the user.
fn without_tools(models: &str, name: &str, stronger: &str) -> Result<(String, bool), CodexError> {
    let mut models: Value = serde_json::from_str(models).map_err(|_| CodexError::NotSafe)?;
    let all = models["models"].as_array_mut().ok_or(CodexError::NotSafe)?;
    let is_offered = |model: &Value| model["slug"] == stronger && model["visibility"] == "list";
    all.retain(|model| model["slug"] == name || is_offered(model));
    if !all.iter().any(|model| model["slug"] == name) {
        return Err(CodexError::NoModel(name.to_owned()));
    }
    let has_stronger = stronger != name && all.iter().any(is_offered);
    for model in all {
        for (key, value) in [
            ("tool_mode", Value::Null),
            ("multi_agent_version", Value::Null),
            ("apply_patch_tool_type", Value::Null),
            ("experimental_supported_tools", json!([])),
            ("supports_search_tool", json!(false)),
            ("shell_type", json!("disabled")),
            ("model_messages", Value::Null),
            ("base_instructions", json!("")),
        ] {
            // Other versions of Codex have other keys.
            if let Some(old) = model.get_mut(key) {
                *old = value;
            }
        }
    }
    Ok((models.to_string(), has_stronger))
}

/// Tools that the user has connected to Codex. One of them may be skymitt.
fn without_servers(list: &str) -> Result<Vec<String>, CodexError> {
    let list: Vec<Value> = serde_json::from_str(list).map_err(|_| CodexError::NotSafe)?;
    let mut arguments = Vec::new();
    for server in &list {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        let name = server["name"]
            .as_str()
            .filter(|name| !name.is_empty() && name.chars().all(is_plain))
            .ok_or(CodexError::NotSafe)?;
        arguments.push("-c".to_owned());
        arguments.push(format!("mcp_servers.{name}.enabled=false"));
    }
    Ok(arguments)
}

/// Whether a connected program still offers a tool. Without a clear answer, yes.
fn has_tools(status: &Value) -> bool {
    let is_empty = |server: &Value| server["tools"].as_object().is_some_and(|t| t.is_empty());
    let servers = status["data"].as_array();
    !servers.is_some_and(|servers| servers.iter().all(is_empty))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A pretend Codex. Each question gets the next answer of the list.
    struct Pretend {
        answers: VecDeque<Vec<Value>>,
        output: Sender<Value>,
        line: Vec<u8>,
        /// The methods that were called, and what was said.
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Write for Pretend {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            for byte in bytes {
                self.line.push(*byte);
                if *byte == b'\n' {
                    let line: Value = serde_json::from_slice(&self.line)?;
                    self.line.clear();
                    let method = line["method"].as_str().unwrap_or_default();
                    let said = line["params"]["input"][0]["text"].as_str();
                    self.calls
                        .lock()
                        .expect("no test fails here")
                        .push(said.unwrap_or(method).to_owned());
                    let result = json!({"turn": {"id": "t"}, "thread": {"id": "talk"}});
                    let reply = json!({"id": line["id"], "result": result});
                    let answer = match method {
                        "turn/start" => self.answers.pop_front().unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    for mut message in [reply].into_iter().chain(answer) {
                        if message.get("params").is_some() {
                            message["params"]["threadId"] = json!("talk");
                        }
                        self.output.send(message).map_err(io::Error::other)?;
                    }
                }
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn pretend(answers: Vec<Vec<Value>>) -> (Codex, Arc<Mutex<Vec<String>>>) {
        let (output, messages) = mpsc::channel();
        let calls = Arc::default();
        let input = Pretend {
            answers: answers.into(),
            output,
            line: Vec::new(),
            calls: Arc::clone(&calls),
        };
        let codex = Codex {
            wire: Wire {
                child: None,
                input: Box::new(input),
                messages,
                waiting: VecDeque::new(),
                last_id: 0,
            },
            settings: Settings {
                model: "small".to_owned(),
                effort: "low".to_owned(),
                instructions: String::new(),
                stronger: "large".to_owned(),
            },
            folder: PathBuf::new(),
            thread: "talk".to_owned(),
            turn: None,
            tokens_read: 0,
            quiet_limit: QUIET_LIMIT,
            waiting: None,
            has_stronger: false,
            is_hard: false,
        };
        (codex, calls)
    }

    /// As if nothing had come for so long.
    fn wait_for(codex: &mut Codex, time: Duration) {
        let turn = codex.turn.as_mut().expect("there is an answer");
        turn.heard_at -= time;
        turn.left_at = turn.left_at.map(|at| at - time);
    }

    const NOW: Duration = Duration::ZERO;

    #[test]
    fn an_answer_that_is_left_ends_by_itself() {
        let whole = vec![delta("see\n"), message_over(), completed("completed")];
        let more = vec![delta("see\nclick Save\n"), message_over()];
        let (mut codex, calls) = pretend(vec![whole, more, Vec::new()]);
        codex.say("one", &[]).expect("fine");
        assert_eq!(codex.hear(NOW), Ok(Said::Line("see".to_owned())));
        codex.leave();
        assert_eq!(codex.hear(NOW), Ok(Said::End));
        assert_eq!(codex.finish(), Ok(false));
        // This one goes on writing, so it is broken off in the end.
        codex.say("two", &[]).expect("fine");
        assert_eq!(codex.hear(NOW), Ok(Said::Line("see".to_owned())));
        codex.leave();
        wait_for(&mut codex, REST_LIMIT);
        assert_eq!(codex.finish(), Ok(true));
        codex.say("three", &[]).expect("fine");
        let calls = calls.lock().expect("fine");
        assert_eq!(*calls, ["one", "two", "turn/interrupt", "three"]);
    }

    #[test]
    fn it_notices_an_answer_that_hangs() {
        let lines = vec![delta("click Save\nclick Sa")];
        let (mut codex, calls) = pretend(vec![vec![delta("click Sa")], Vec::new(), lines]);
        codex.say("one", &[]).expect("fine");
        assert_eq!(codex.hear(NOW), Ok(Said::Nothing));
        wait_for(&mut codex, QUIET_LIMIT);
        // Half a line is never used.
        assert_eq!(codex.hear(NOW), Err(CodexError::Lost));
        // It gets more time now, because the connection may be slow.
        codex.say("two", &[]).expect("fine");
        wait_for(&mut codex, QUIET_LIMIT);
        assert_eq!(codex.hear(NOW), Ok(Said::Nothing));
        wait_for(&mut codex, QUIET_LIMIT);
        assert_eq!(codex.hear(NOW), Err(CodexError::Lost));
        // With the first line, all is well again.
        codex.say("three", &[]).expect("fine");
        assert_eq!(codex.hear(NOW), Ok(Said::Line("click Save".to_owned())));
        assert_eq!(codex.hear(NOW), Ok(Said::Nothing));
        wait_for(&mut codex, QUIET_LIMIT);
        assert_eq!(codex.hear(NOW), Err(CodexError::Lost));
        let stop = "turn/interrupt";
        let calls = calls.lock().expect("fine");
        assert_eq!(*calls, ["one", stop, "two", stop, "three", stop]);
    }

    #[test]
    fn empty_lines_for_ever_are_the_end() {
        let mut turn = Turn::new("t");
        turn.note(&delta("press enter\n \n\n \n")).expect("fine");
        assert_eq!(turn.take_line().as_deref(), Some("press enter"));
        assert_eq!(turn.take_line(), None);
        assert!(!turn.has_pause);
        turn.note(&delta(&" \n".repeat(20))).expect("fine");
        assert_eq!(turn.take_line(), None);
        assert!(turn.has_pause);
    }

    #[test]
    fn thinking_is_not_hanging() {
        let (mut codex, calls) = pretend(vec![vec![started("reasoning")]]);
        codex.say("one", &[]).expect("fine");
        assert_eq!(codex.hear(NOW), Ok(Said::Nothing));
        wait_for(&mut codex, QUIET_LIMIT);
        assert_eq!(codex.hear(NOW), Ok(Said::Nothing));
        assert_eq!(*calls.lock().expect("fine"), ["one"]);
    }

    /// Compares breaking an answer off with letting it end. Uses made-up windows
    /// only, and the ChatGPT plan of whoever runs it.
    #[test]
    #[ignore = "asks the real Codex, whose path is in SKYMITT_CODEX"]
    fn how_fast_the_next_answer_comes() {
        let program = std::env::var("SKYMITT_CODEX").expect("the path of codex.exe");
        let folder = std::env::temp_dir().join("skymitt-codex-test");
        fs::create_dir_all(&folder).expect("a folder");
        let settings = Settings {
            model: "gpt-6-luna".to_owned(),
            effort: "low".to_owned(),
            stronger: String::new(),
            instructions: "You control a computer. Answer only with steps, one on each line, such \
as: click Save"
                .to_owned(),
        };
        let mut codex = Codex::start(Path::new(&program), &folder, settings).expect("it starts");
        let mut times = [Vec::new(), Vec::new()];
        for round in 0..4 {
            let is_new = round % 2 == 1;
            codex.forget().expect("a new conversation");
            for number in 0..8 {
                let row = |i| format!("#{i} Button \"Row {}\"\n", number * 100 + i);
                let window: String = (1..60).map(row).collect();
                let begin = Instant::now();
                let question = format!("{window}\nClick Row {}.", number * 100 + 30);
                codex.say(&question, &[]).expect("it takes the question");
                let first = loop {
                    match codex.hear(Duration::from_millis(100)) {
                        Ok(Said::Line(_) | Said::Aloud(_)) => {
                            break Some(begin.elapsed().as_millis());
                        }
                        Ok(Said::Nothing | Said::Pause | Said::User(_)) => {}
                        Ok(Said::End) | Err(CodexError::Lost) => break None,
                        Err(why) => panic!("{why}"),
                    }
                };
                match first {
                    // The first one is always slower.
                    Some(first) if number > 0 => times[usize::from(is_new)].push(first),
                    Some(_) => {}
                    None => {
                        println!("no answer after {:?}", begin.elapsed());
                        codex.forget().expect("a new conversation");
                        continue;
                    }
                }
                if is_new {
                    codex.leave();
                } else {
                    codex.interrupt();
                }
                // As long as skymitt needs to look at the window.
                thread::sleep(Duration::from_millis(400));
            }
        }
        for (name, times) in ["broken off", "left alone"].iter().zip(&mut times) {
            times.sort_unstable();
            println!("{name}: {:?} of {times:?} ms", times.get(times.len() / 2));
        }
    }

    #[test]
    fn a_tool_is_noticed_even_after_the_answer_was_left() {
        let (mut codex, _) = pretend(vec![vec![delta("see\n"), started("commandExecution")]]);
        codex.say("one", &[]).expect("fine");
        assert_eq!(codex.hear(NOW), Ok(Said::Line("see".to_owned())));
        codex.leave();
        assert_eq!(codex.finish(), Err(CodexError::OwnTool));
    }

    fn delta(text: &str) -> Value {
        json!({"method": "item/agentMessage/delta", "params": {"turnId": "t", "delta": text}})
    }

    fn started(kind: &str) -> Value {
        json!({"method": "item/started", "params": {"turnId": "t", "item": {"type": kind}}})
    }

    fn message_over() -> Value {
        json!({"method": "item/completed", "params": {"turnId": "t", "item": {"type": "agentMessage"}}})
    }

    fn completed(status: &str) -> Value {
        let turn = json!({"id": "t", "status": status, "error": {"message": "no"}});
        json!({"method": "turn/completed", "params": {"turn": turn}})
    }

    #[test]
    fn a_line_comes_as_soon_as_it_is_complete() {
        let mut turn = Turn::new("t");
        turn.note(&started("agentMessage")).expect("fine");
        turn.note(&delta("click Sa")).expect("fine");
        assert_eq!(turn.take_line(), None);
        turn.note(&delta("ve\n\n```\ntype hel")).expect("fine");
        assert_eq!(turn.take_line().as_deref(), Some("click Save"));
        assert_eq!(turn.take_line(), None);
        // Another message, and the last line without an end.
        assert!(!turn.has_pause);
        turn.note(&message_over()).expect("fine");
        assert!(turn.has_pause);
        turn.note(&started("agentMessage")).expect("fine");
        turn.note(&delta("press enter")).expect("fine");
        assert_eq!(turn.take_line().as_deref(), Some("type hel"));
        assert_eq!(turn.take_line(), None);
        turn.note(&completed("completed")).expect("fine");
        assert_eq!(turn.take_line().as_deref(), Some("press enter"));
        assert_eq!(turn.take_line(), None);
        assert!(turn.is_over);
    }

    #[test]
    fn a_tool_of_its_own_ends_the_answer() {
        for kind in ["commandExecution", "mcpToolCall", "webSearch", "", "new"] {
            let result = Turn::new("t").note(&started(kind));
            assert_eq!(result, Err(CodexError::OwnTool), "{kind}");
        }
        assert_eq!(Turn::new("t").note(&started("reasoning")), Ok(()));
    }

    #[test]
    fn no_line_comes_twice_after_a_problem() {
        let retry = json!({"method": "error", "params": {
            "turnId": "t", "willRetry": true, "error": {"message": "lost"},
        }});
        let mut turn = Turn::new("t");
        turn.note(&delta("click Sa")).expect("fine");
        turn.note(&retry).expect("nothing was done yet");
        turn.note(&delta("click Save\n")).expect("fine");
        assert_eq!(turn.take_line().as_deref(), Some("click Save"));
        assert_eq!(turn.note(&retry), Err(CodexError::Lost));

        // What belongs to an older answer is ignored.
        let mut turn = Turn::new("new");
        turn.note(&delta("click Old\n")).expect("ignored");
        turn.note(&completed("interrupted")).expect("ignored");
        assert_eq!(turn.take_line(), None);
        assert!(!turn.is_over);
        assert!(Turn::new("t").note(&completed("failed")).is_err());
    }

    #[test]
    fn a_stronger_one_takes_over_only_for_a_while() {
        let (mut codex, _calls) = pretend(Vec::new());
        assert_eq!(codex.who(), ("small", "low"));
        assert_eq!(codex.try_harder(), Ok(true));
        assert_eq!(codex.who(), ("small", HARD_EFFORT));
        assert_eq!(codex.try_harder(), Ok(false), "there is nothing better");
        codex.has_stronger = true;
        assert_eq!(codex.who(), ("large", "low"));
        codex.relax();
        assert_eq!(codex.who(), ("small", "low"));
    }

    #[test]
    fn the_model_gets_no_tools() {
        let models = json!({"models": [
            {"slug": "other", "tool_mode": "code_mode_only"},
            {"slug": "secret", "tool_mode": "code_mode_only", "visibility": "hide"},
            {"slug": "strong", "tool_mode": "code_mode_only", "visibility": "list"},
            {"slug": "small", "tool_mode": "code_mode_only", "shell_type": "unified_exec", "context": 9},
        ]});
        let plain = |stronger| {
            let plain = without_tools(&models.to_string(), "small", stronger);
            let (plain, has_stronger) = plain.expect("it is there");
            let plain: Value = serde_json::from_str(&plain).expect("json");
            (plain, has_stronger)
        };
        let model =
            json!({"slug": "small", "tool_mode": null, "shell_type": "disabled", "context": 9});
        // Only what the plan of the user lists.
        for stronger in ["large", "secret", "small"] {
            assert_eq!(plain(stronger), (json!({"models": [model]}), false));
        }
        let strong = json!({"slug": "strong", "tool_mode": null, "visibility": "list"});
        let both = json!({"models": [strong, model]});
        assert_eq!(plain("strong"), (both, true));
        let missing = without_tools(&models.to_string(), "large", "strong");
        assert_eq!(missing, Err(CodexError::NoModel("large".to_owned())));
        assert_eq!(without_tools("{}", "small", ""), Err(CodexError::NotSafe));
    }

    #[test]
    fn it_notices_a_tool_that_is_still_there() {
        assert!(!has_tools(&json!({"data": []})));
        assert!(!has_tools(&json!({"data": [{"name": "a", "tools": {}}]})));
        assert!(has_tools(
            &json!({"data": [{"tools": {}}, {"tools": {"js": {}}}]})
        ));
        assert!(has_tools(&json!({"data": [{"name": "a"}]})));
        assert!(has_tools(&json!({})));
    }

    #[test]
    fn all_connected_tools_are_switched_off() {
        let off = without_servers(r#"[{"name": "skymitt"}, {"name": "a-b_1", "enabled": true}]"#);
        let off = off.expect("plain names");
        assert_eq!(off[1], "mcp_servers.skymitt.enabled=false");
        assert_eq!(off[3], "mcp_servers.a-b_1.enabled=false");
        assert_eq!(without_servers("[]"), Ok(Vec::new()));
        for bad in [
            "",
            "{}",
            "[{}]",
            r#"[{"name": "a.b"}]"#,
            r#"[{"name": ""}]"#,
        ] {
            assert_eq!(without_servers(bad), Err(CodexError::NotSafe), "{bad}");
        }
    }
}
