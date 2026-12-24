//! The pages: the first choice, the keys, the start page and the explanation.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    Align, CentralPanel, Context, Frame, Id, Key as Press, Layout, Margin, Panel, Rect, RichText,
    ScrollArea, Sense, Spinner, Ui, Vec2, ViewportCommand, vec2,
};

use crate::look::{Colours, TURN, mark, strong};
use crate::parts::{
    bold, button, card, choice, field, link, main_button, one_of, quiet, setting, small, state,
    title,
};
use crate::state::{Has, clean};
use crate::{Ai, Choices, Host, Key, Link, Order, Saved};

/// How often to look whether the cloud is still there.
const GLANCE: Duration = Duration::from_millis(500);
/// How long the mark waves when the window opens.
const WAVE: f32 = 1.6;

const EXAMPLES: [&str; 3] = [
    "Open Spotify and play some jazz",
    "Find a simple pasta recipe",
    "Work out 17 percent of 2340",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The first start: which AI.
    Welcome,
    /// The first start: what this AI needs.
    Connect,
    Home,
    Keys,
    Help,
}

/// How something that takes time ended.
enum End {
    Key(Key, Result<Saved, String>),
    Started(Result<(), String>),
    Stopped(Result<(), String>),
}

/// Something that takes time, on a thread of its own.
struct Work {
    /// What the user reads in the meantime.
    words: String,
    /// The key that is being checked.
    key: Option<Key>,
    end: Receiver<End>,
}

/// What is known about the key in one box.
#[derive(Default)]
struct KeyBox {
    words: String,
    is_changing: bool,
    /// Whether it is good news, and the news.
    note: Option<(bool, String)>,
}

pub struct Window {
    host: Arc<dyn Host>,
    page: Page,
    choices: Choices,
    has: Has,
    boxes: [KeyBox; 3],
    /// A task that the user types.
    words: String,
    problem: Option<String>,
    work: Option<Work>,
    is_running: bool,
    looked: Instant,
}

impl Window {
    pub fn new(host: Arc<dyn Host>) -> Self {
        let choices = host.choices();
        let mut has = Has {
            codex: host.has_codex(),
            ..Has::default()
        };
        for key in Key::ALL {
            has.set(key, host.has_key(key));
        }
        Self {
            page: first_page(&choices, has),
            choices,
            has,
            boxes: Default::default(),
            words: String::new(),
            problem: None,
            work: None,
            is_running: host.is_running(),
            looked: Instant::now(),
            host,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.finish(ui.ctx());
        if self.looked.elapsed() >= GLANCE {
            self.looked = Instant::now();
            self.is_running = self.host.is_running();
        }
        ui.ctx().request_repaint_after(GLANCE);
        match self.page {
            Page::Welcome => page(ui, |ui| self.welcome(ui)),
            Page::Connect => page(ui, |ui| self.connect(ui)),
            Page::Home | Page::Keys | Page::Help => {
                self.menu(ui);
                page(ui, |ui| match self.page {
                    Page::Keys => self.keys(ui),
                    Page::Help => self.help(ui),
                    _ => self.home(ui),
                });
            }
        }
    }

    /// Starts something that takes time. The window stays alive meanwhile.
    fn begin(
        &mut self,
        ctx: &Context,
        words: String,
        key: Option<Key>,
        job: impl FnOnce(&dyn Host) -> End + Send + 'static,
    ) {
        let (send, end) = mpsc::channel();
        let (host, ctx) = (self.host.clone(), ctx.clone());
        self.problem = None;
        self.work = Some(Work { words, key, end });
        thread::spawn(move || {
            // Fails only if the window is closed.
            let _ = send.send(job(host.as_ref()));
            ctx.request_repaint();
        });
    }

    fn finish(&mut self, ctx: &Context) {
        let Some(work) = &self.work else {
            return;
        };
        let end = match work.end.try_recv() {
            Ok(end) => end,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.work = None;
                self.problem = Some("Something went wrong. Please try again.".to_owned());
                return;
            }
        };
        self.work = None;
        match end {
            End::Key(key, Ok(saved)) => {
                self.has.set(key, true);
                self.empty(ctx, key);
                self.boxes[key as usize].note = Some(match saved {
                    Saved::Works => (true, format!("It works. {} is ready.", key.name())),
                    Saved::Unchecked => (
                        false,
                        format!("Saved, but I could not reach {} to check it.", key.name()),
                    ),
                });
            }
            End::Key(key, Err(why)) => self.boxes[key as usize].note = Some((false, why)),
            // From now on only the cloud and the pointer are there.
            End::Started(Ok(())) => ctx.send_viewport_cmd(ViewportCommand::Close),
            End::Started(Err(why)) | End::Stopped(Err(why)) => self.problem = Some(why),
            End::Stopped(Ok(())) => self.is_running = false,
        }
    }

    /// Forgets what the user typed, also for Ctrl+Z.
    fn empty(&mut self, ctx: &Context, key: Key) {
        self.boxes[key as usize] = KeyBox::default();
        ctx.data_mut(|data| data.remove::<TextEditState>(field_of(key)));
    }

    fn keep(&mut self) {
        if let Err(why) = self.host.keep(&self.choices) {
            self.problem = Some(why);
        }
    }

    fn choose(&mut self, ai: Ai) {
        self.choices.ai = Some(ai);
        self.has.codex = self.host.has_codex();
        self.keep();
    }

    // ---- The first start ----

    fn welcome(&mut self, ui: &mut Ui) {
        const CARD: Vec2 = vec2(330.0, 214.0);
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            let since = ui.input(|input| input.time) as f32;
            logo(ui, 116.0, wave(since));
            if since < WAVE {
                ui.ctx().request_repaint();
            }
            title(ui, "Hi, I am Skymitt");
            quiet(ui, "Tell me what you want, and I do it on your computer.");
        });
        ui.add_space(22.0);
        ui.vertical_centered(|ui| bold(ui, "Which AI should do the thinking?", 17.0));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x + 6.0;
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space(((ui.available_width() - 2.0 * CARD.x - gap) / 2.0).max(0.0));
            let gemini = choice(ui, "Use Gemini", CARD, |ui| {
                bold(ui, "Gemini", 21.0);
                quiet(ui, "Hears you and answers aloud, all by itself.");
                ui.add_space(6.0);
                state(ui, true, "One key from Google, free to begin");
                state(ui, true, "Quickest to set up");
            });
            let codex = choice(ui, "Use Codex", CARD, |ui| {
                bold(ui, "Codex", 21.0);
                quiet(ui, "Works with your ChatGPT plan, through the Codex app.");
                ui.add_space(6.0);
                if self.has.codex {
                    state(ui, true, "The Codex app is on this computer");
                } else {
                    state(ui, false, "Needs the Codex app");
                }
                state(ui, false, "To speak, it also needs a Deepgram key");
            });
            for (clicked, ai) in [(gemini, Ai::Gemini), (codex, Ai::Codex)] {
                if clicked.clicked() {
                    self.choose(ai);
                    self.page = Page::Connect;
                }
            }
        });
        self.trouble(ui);
    }

    fn connect(&mut self, ui: &mut Ui) {
        let Some(ai) = self.choices.ai else {
            self.page = Page::Welcome;
            return;
        };
        title(
            ui,
            match ai {
                Ai::Gemini => "Connect Gemini",
                Ai::Codex => "Connect Codex",
            },
        );
        self.needs(ui, ai);
        self.trouble(ui);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if button(ui, "Back").clicked() {
                self.page = Page::Welcome;
            }
            let can_go_on = self.has.can_work(ai) && self.work.is_none();
            ui.add_enabled_ui(can_go_on, |ui| {
                if main_button(ui, "Continue", vec2(140.0, 36.0)).clicked() {
                    self.page = Page::Home;
                }
            });
        });
    }

    // ---- Keys ----

    fn keys(&mut self, ui: &mut Ui) {
        title(ui, "AI and keys");
        let ai = self.choices.ai.unwrap_or(Ai::Gemini);
        if let Some(ai) = one_of(ui, ai, &[(Ai::Gemini, "Gemini"), (Ai::Codex, "Codex")]) {
            self.choose(ai);
        }
        self.needs(ui, ai);
        self.trouble(ui);
    }

    /// Everything that this AI needs from the user.
    fn needs(&mut self, ui: &mut Ui, ai: Ai) {
        match ai {
            Ai::Gemini => {
                quiet(
                    ui,
                    "With one key from Google, Gemini hears you, sees the window that you use, and answers aloud.",
                );
                self.key_box(ui, Key::Gemini, "Gemini key", "Makes everything work.");
            }
            Ai::Codex => {
                quiet(
                    ui,
                    "Codex does the work with your ChatGPT plan. To hear and to speak, it gets help from two other services.",
                );
                self.codex_box(ui);
                self.key_box(
                    ui,
                    Key::Deepgram,
                    "Deepgram key: hears you",
                    "Needed to speak. Without it, you type your tasks.",
                );
                self.key_box(
                    ui,
                    Key::ElevenLabs,
                    "ElevenLabs key: speaks to you",
                    "Optional. Without it, you read the answers on the cloud.",
                );
            }
        }
        ui.add_space(2.0);
        small(ui, about_the_data(ai));
        small(
            ui,
            "Keys are saved in the Windows Credential Manager on this computer, and nowhere else.",
        );
    }

    fn codex_box(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            setting(
                ui,
                "The Codex app",
                "Install it and sign in there with your ChatGPT account.",
                |ui| {
                    if self.has.codex {
                        state(ui, true, "Found");
                    } else {
                        if button(ui, "Look again").clicked() {
                            self.has.codex = self.host.has_codex();
                        }
                        if link(ui, "Get it").clicked() {
                            self.host.open(Link::Codex);
                        }
                    }
                },
            );
        });
    }

    fn key_box(&mut self, ui: &mut Ui, key: Key, name: &str, about: &str) {
        let has_key = self.has.key(key);
        let is_open = !has_key || self.boxes[key as usize].is_changing;
        card(ui, |ui| {
            setting(ui, name, about, |ui| {
                if !has_key {
                    if link(ui, "Get a key").clicked() {
                        self.host.open(Link::Key(key));
                    }
                } else if is_open {
                    if button(ui, "Keep the old one").clicked() {
                        self.empty(ui.ctx(), key);
                    }
                } else {
                    if button(ui, "Remove").clicked() {
                        self.remove(key);
                    }
                    if button(ui, "Change").clicked() {
                        self.boxes[key as usize].is_changing = true;
                    }
                    state(ui, true, "Saved");
                }
            });
            if is_open {
                self.key_field(ui, key);
            }
            if let Some((is_good, note)) = &self.boxes[key as usize].note {
                let colours = Colours::of(ui.ctx());
                let colour = if *is_good { colours.good } else { colours.bad };
                ui.label(RichText::new(note).small().color(colour));
            }
        });
    }

    fn key_field(&mut self, ui: &mut Ui, key: Key) {
        let is_checking = self.work.as_ref().is_some_and(|work| work.key == Some(key));
        ui.horizontal(|ui| {
            let mut is_sent = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.work.is_none(), |ui| {
                    is_sent = main_button(ui, "Save", vec2(84.0, 38.0)).clicked();
                });
                if is_checking {
                    ui.add(Spinner::new().size(18.0));
                }
                let words = &mut self.boxes[key as usize].words;
                let line = field(ui, field_of(key), words, "Paste your key here", true);
                is_sent |= line.lost_focus() && ui.input(|input| input.key_pressed(Press::Enter));
            });
            if is_sent && self.work.is_none() {
                self.save(ui.ctx(), key);
            }
        });
    }

    fn save(&mut self, ctx: &Context, key: Key) {
        let place = &mut self.boxes[key as usize];
        let Some(words) = clean(&place.words).map(str::to_owned) else {
            place.note = Some((
                false,
                "This is not a key. Copy it again, and paste it here.".to_owned(),
            ));
            return;
        };
        place.note = None;
        let about = format!("Asking {}", key.name());
        self.begin(ctx, about, Some(key), move |host| {
            End::Key(key, host.save_key(key, &words))
        });
    }

    fn remove(&mut self, key: Key) {
        self.boxes[key as usize].note = match self.host.forget_key(key) {
            Ok(()) => {
                self.has.set(key, self.host.has_key(key));
                Some((true, "Removed from this computer.".to_owned()))
            }
            Err(why) => Some((false, why)),
        };
    }

    // ---- The start page ----

    fn menu(&mut self, ui: &mut Ui) {
        let colours = Colours::of(ui.ctx());
        let frame = Frame::new()
            .fill(colours.soft)
            .inner_margin(Margin::same(16));
        Panel::left("menu")
            .exact_size(196.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    logo(ui, 40.0, TURN);
                    bold(ui, "Skymitt", 20.0);
                });
                ui.add_space(14.0);
                for (page, name) in [
                    (Page::Home, "Start"),
                    (Page::Keys, "AI and keys"),
                    (Page::Help, "How it works"),
                ] {
                    if entry(ui, name, self.page == page).clicked() {
                        self.page = page;
                        self.problem = None;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    small(ui, concat!("Version ", env!("CARGO_PKG_VERSION")));
                });
            });
    }

    fn home(&mut self, ui: &mut Ui) {
        let ai = self.choices.ai.unwrap_or(Ai::Gemini);
        if self.is_running {
            title(ui, "Skymitt is on your screen");
            quiet(
                ui,
                if self.has.can_hear(ai) {
                    "Its cloud is at the top. Say “close yourself”, or press Stop here, and it leaves."
                } else {
                    "Its cloud is at the top. Press Stop here, and it leaves."
                },
            );
            ui.add_space(6.0);
            self.while_busy(ui, |window, ui| {
                if main_button(ui, "Stop", vec2(190.0, 54.0)).clicked() {
                    window.begin(ui.ctx(), "Stopping".to_owned(), None, |host| {
                        End::Stopped(host.stop())
                    });
                }
            });
        } else if !self.has.can_work(ai) {
            title(ui, "Almost ready");
            quiet(
                ui,
                match ai {
                    Ai::Gemini => "Gemini needs its key first.",
                    Ai::Codex => "The Codex app is not on this computer yet.",
                },
            );
            ui.add_space(6.0);
            if main_button(ui, "Set it up", vec2(190.0, 54.0)).clicked() {
                self.page = Page::Keys;
            }
        } else {
            title(ui, "What should I do?");
            self.start(ui, ai);
        }
        self.trouble(ui);
        ui.add_space(10.0);
        card(ui, |ui| self.settings(ui, ai));
        ui.add_space(2.0);
        small(
            ui,
            "Ctrl+C stops it at any time. It asks before it deletes something.",
        );
    }

    fn start(&mut self, ui: &mut Ui, ai: Ai) {
        let can_hear = self.has.can_hear(ai);
        if can_hear {
            quiet(
                ui,
                if self.choices.is_hands_free {
                    "Press Start, and then just speak. This window closes, and only the cloud and the pointer stay."
                } else {
                    "Press Start, click the cloud, and speak. This window closes, and only the cloud and the pointer stay."
                },
            );
            ui.add_space(6.0);
        } else {
            quiet(
                ui,
                "This window closes, and only the cloud and the pointer stay. Click the cloud for the next task.",
            );
            ui.add_space(6.0);
        }
        self.while_busy(ui, |window, ui| {
            if can_hear {
                if main_button(ui, "Start", vec2(190.0, 54.0)).clicked() {
                    window.go(ui.ctx(), Order::Talk);
                }
                ui.add_space(6.0);
            }
            small(
                ui,
                if can_hear {
                    "Or type a task"
                } else {
                    "Type a task"
                },
            );
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let is_clicked = main_button(ui, "Do it", vec2(84.0, 38.0)).clicked();
                    let hint = "Open Calculator and work out 23 times 19";
                    let line = field(ui, Id::unique("task"), &mut window.words, hint, false);
                    let is_entered =
                        line.lost_focus() && ui.input(|input| input.key_pressed(Press::Enter));
                    let words = window.words.trim();
                    if (is_clicked || is_entered) && !words.is_empty() {
                        let words = words.to_owned();
                        window.go(ui.ctx(), Order::Type(words));
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for example in EXAMPLES {
                    if link(ui, example).clicked() {
                        example.clone_into(&mut window.words);
                    }
                }
            });
            if !can_hear && link(ui, "Speak instead: add a Deepgram key").clicked() {
                window.page = Page::Keys;
            }
        });
    }

    fn go(&mut self, ctx: &Context, order: Order) {
        let choices = self.choices.clone();
        self.begin(ctx, "Starting".to_owned(), None, move |host| {
            End::Started(host.start(&choices, order))
        });
    }

    fn settings(&mut self, ui: &mut Ui, ai: Ai) {
        let mut choices = self.choices.clone();
        let name = "AI";
        let new = setting(ui, name, "Who does the thinking.", |ui| {
            one_of(ui, ai, &[(Ai::Gemini, "Gemini"), (Ai::Codex, "Codex")])
        });
        if let Some(ai) = new {
            self.choose(ai);
            return;
        }
        if self.has.can_hear(ai) {
            let about = if choices.is_hands_free {
                "Hears everybody near the computer, and sends what they say."
            } else {
                "Closed until you click the cloud."
            };
            let all = [(false, "After a click"), (true, "Always on")];
            if let Some(new) = setting(ui, "Microphone", about, |ui| {
                one_of(ui, choices.is_hands_free, &all)
            }) {
                choices.is_hands_free = new;
            }
        }
        if self.has.can_speak(ai) {
            let all = [(true, "Aloud"), (false, "Only written")];
            if let Some(new) = setting(ui, "Answers", "They are always on the cloud too.", |ui| {
                one_of(ui, choices.speaks, &all)
            }) {
                choices.speaks = new;
            }
        }
        if choices != self.choices {
            self.choices = choices;
            self.keep();
        }
    }

    /// Shows what is going on instead of the buttons that would start it again.
    fn while_busy(&mut self, ui: &mut Ui, free: impl FnOnce(&mut Self, &mut Ui)) {
        match &self.work {
            Some(work) => {
                ui.horizontal(|ui| {
                    ui.set_min_height(54.0);
                    ui.add(Spinner::new().size(22.0));
                    bold(ui, &work.words, 17.0);
                });
            }
            None => free(self, ui),
        }
    }

    fn trouble(&mut self, ui: &mut Ui) {
        if let Some(why) = &self.problem {
            let colour = Colours::of(ui.ctx()).bad;
            ui.label(RichText::new(why).color(colour));
        }
    }

    // ---- The explanation ----

    fn help(&mut self, ui: &mut Ui) {
        title(ui, "How it works");
        let ai = self.choices.ai.unwrap_or(Ai::Gemini);
        for (name, words) in [
            (
                "Speak to it",
                "Say what you want, as to a person. While it works you can say “stop” or “no, the other one”. Say “close yourself”, and it leaves.",
            ),
            (
                "Stop it",
                "Press Ctrl+C or the stop button next to the cloud. Moving your mouse or typing also stops it.",
            ),
            (
                "It asks before it deletes",
                "Only then. It does not ask before it sends, pays, installs or closes something, so say clearly what you want.",
            ),
            (
                "Bank and passwords",
                "It does not write into password and card fields. Please do these parts yourself.",
            ),
            ("Where your data goes", about_the_data(ai)),
            (
                "Your clipboard",
                "It writes text through the clipboard and gives back what was there. Something special, such as a part of a table, may be lost.",
            ),
        ] {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                bold(ui, name, 16.0);
                quiet(ui, words);
            });
            ui.add_space(4.0);
        }
    }
}

fn first_page(choices: &Choices, has: Has) -> Page {
    match choices.ai {
        None => Page::Welcome,
        Some(ai) if has.can_work(ai) => Page::Home,
        Some(_) => Page::Connect,
    }
}

/// What people have to know before the first task.
fn about_the_data(ai: Ai) -> &'static str {
    match ai {
        Ai::Gemini => {
            "What you say, the text of the windows that a task needs, and sometimes pictures of them go to Google with your key. With billing, each use costs money. Without billing, Google may use what it gets to improve its products, and people may read it."
        }
        Ai::Codex => {
            "The text of the windows that a task needs, and sometimes pictures of them, go to OpenAI through your ChatGPT plan. In ChatGPT you can switch off “Improve the model for everyone”. Your voice goes to Deepgram, and spoken answers go to ElevenLabs."
        }
    }
}

fn field_of(key: Key) -> Id {
    Id::unique(("key", key.name()))
}

fn page(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let frame = Frame::new()
        .fill(Colours::of(ui.ctx()).page)
        .inner_margin(Margin::symmetric(34, 24));
    CentralPanel::no_frame().frame(frame).show(ui, |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, contents);
    });
}

fn logo(ui: &mut Ui, size: f32, turn: f32) {
    let (place, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    mark(ui.painter(), place, turn, false);
}

/// The mitten waves twice, and then rests.
fn wave(seconds: f32) -> f32 {
    let left = (1.0 - seconds / WAVE).clamp(0.0, 1.0);
    TURN + 0.35 * left * (seconds / WAVE * 2.0 * std::f32::consts::TAU).sin()
}

/// A line of the menu.
fn entry(ui: &mut Ui, name: &str, is_here: bool) -> eframe::egui::Response {
    let colours = Colours::of(ui.ctx());
    let size = vec2(ui.available_width(), 38.0);
    let (place, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if is_here || response.has_focus() {
        colours.chosen
    } else if response.hovered() {
        colours.card
    } else {
        colours.soft
    };
    ui.painter().rect_filled(place, 12.0, fill);
    let colour = if is_here { colours.text } else { colours.quiet };
    let words = ui
        .painter()
        .layout_no_wrap(name.to_owned(), strong(15.0), colour);
    let at = Rect::from_center_size(place.center(), words.size()).min;
    ui.painter()
        .galley(eframe::egui::pos2(place.left() + 14.0, at.y), words, colour);
    response.widget_info(|| {
        eframe::egui::WidgetInfo::selected(eframe::egui::Role::Tab, true, is_here, name)
    });
    response
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use eframe::egui::{ColorImage, Theme, ViewportBuilder};

    use super::*;

    /// Pretends that everything works.
    struct Pretend {
        choices: Mutex<Choices>,
        has: Has,
        is_running: bool,
    }

    impl Host for Pretend {
        fn choices(&self) -> Choices {
            self.choices.lock().expect("no panic").clone()
        }

        fn keep(&self, choices: &Choices) -> Result<(), String> {
            *self.choices.lock().expect("no panic") = choices.clone();
            Ok(())
        }

        fn has_key(&self, key: Key) -> bool {
            self.has.key(key)
        }

        fn save_key(&self, _: Key, words: &str) -> Result<Saved, String> {
            match words {
                "wrong" => Err("This key does not work.".to_owned()),
                _ => Ok(Saved::Works),
            }
        }

        fn forget_key(&self, _: Key) -> Result<(), String> {
            Ok(())
        }

        fn has_codex(&self) -> bool {
            self.has.codex
        }

        fn is_running(&self) -> bool {
            self.is_running
        }

        fn start(&self, _: &Choices, _: Order) -> Result<(), String> {
            Ok(())
        }

        fn stop(&self) -> Result<(), String> {
            Ok(())
        }

        fn open(&self, _: Link) {}
    }

    fn window(ai: Option<Ai>, has: Has) -> Window {
        let choices = Choices {
            ai,
            ..Choices::default()
        };
        Window::new(Arc::new(Pretend {
            choices: Mutex::new(choices),
            has,
            is_running: false,
        }))
    }

    /// Waits for the thread, as the window does.
    fn finish(window: &mut Window) {
        let end = Instant::now() + Duration::from_secs(5);
        while window.work.is_some() && Instant::now() < end {
            window.finish(&Context::default());
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_first_page_is_what_is_missing() {
        let everything = Has {
            gemini: true,
            codex: true,
            ..Has::default()
        };
        assert_eq!(window(None, everything).page, Page::Welcome);
        assert_eq!(window(Some(Ai::Gemini), Has::default()).page, Page::Connect);
        assert_eq!(window(Some(Ai::Gemini), everything).page, Page::Home);
        // Codex works without any key.
        assert_eq!(window(Some(Ai::Codex), everything).page, Page::Home);
    }

    #[test]
    fn a_key_leaves_the_window_as_soon_as_it_is_saved() {
        let mut window = window(Some(Ai::Gemini), Has::default());
        window.boxes[Key::Gemini as usize].words = " made-up\n".to_owned();
        window.save(&Context::default(), Key::Gemini);
        finish(&mut window);
        assert!(window.has.gemini);
        assert_eq!(window.boxes[Key::Gemini as usize].words, "");
    }

    #[test]
    fn a_wrong_key_stays_so_that_it_can_be_corrected() {
        let mut window = window(Some(Ai::Gemini), Has::default());
        for words in ["wrong", "two words"] {
            window.boxes[Key::Gemini as usize].words = words.to_owned();
            window.save(&Context::default(), Key::Gemini);
            finish(&mut window);
            assert!(!window.has.gemini);
            assert_eq!(window.boxes[Key::Gemini as usize].words, words);
            assert!(matches!(&window.boxes[0].note, Some((false, _))));
        }
    }

    /// Goes through all pages and saves a picture of each.
    struct Album {
        window: Window,
        pages: Vec<(String, Theme, Page, Window)>,
        folder: std::path::PathBuf,
        frames: u32,
        name: String,
        picture: Arc<Mutex<Option<Arc<ColorImage>>>>,
    }

    impl Album {
        fn keep(&self, image: &ColorImage) {
            let [width, height] = image.resolution();
            let mut file = format!("P6 {width} {height} 255\n").into_bytes();
            for pixel in image.pixels() {
                file.extend([pixel.r(), pixel.g(), pixel.b()]);
            }
            let path = self.folder.join(format!("{}.ppm", self.name));
            std::fs::write(path, file).expect("a picture");
        }
    }

    impl eframe::App for Album {
        fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
            let ctx = ui.ctx().clone();
            let picture = self.picture.lock().expect("no panic").take();
            if let Some(image) = picture {
                self.keep(&image);
                self.frames = 0;
                match self.pages.pop() {
                    Some((name, theme, page, window)) => {
                        (self.name, self.window) = (name, window);
                        self.window.page = page;
                        ctx.set_theme(theme);
                    }
                    None => ctx.send_viewport_cmd(ViewportCommand::Close),
                }
            }
            self.window.show(ui);
            self.frames += 1;
            if self.frames == 4 {
                let picture = self.picture.clone();
                ctx.request_screenshot(move |image| {
                    *picture.lock().expect("no panic") = Some(image);
                });
            }
            ctx.request_repaint();
        }
    }

    #[test]
    #[ignore = "opens a window for some seconds, and saves pictures of every page in the folder SKYMITT_PICTURES"]
    fn pictures_of_every_page() {
        use winit::platform::windows::EventLoopBuilderExtWindows;

        let folder = std::env::var_os("SKYMITT_PICTURES")
            .expect("a folder")
            .into();
        let none = Has::default();
        let gemini = Has {
            gemini: true,
            ..none
        };
        let codex = Has {
            codex: true,
            ..none
        };
        let mut pages = Vec::new();
        for theme in [Theme::Light, Theme::Dark] {
            for (name, page, ai, has) in [
                ("1-welcome", Page::Welcome, None, codex),
                ("2-gemini", Page::Connect, Some(Ai::Gemini), none),
                ("3-codex", Page::Connect, Some(Ai::Codex), codex),
                ("4-home", Page::Home, Some(Ai::Gemini), gemini),
                ("5-home-codex", Page::Home, Some(Ai::Codex), codex),
                ("6-keys", Page::Keys, Some(Ai::Gemini), gemini),
                ("7-help", Page::Help, Some(Ai::Gemini), gemini),
            ] {
                pages.push((format!("{name}-{theme:?}"), theme, page, window(ai, has)));
            }
        }
        let (name, theme, page, mut first) = pages.pop().expect("a page");
        first.page = page;
        let options = eframe::NativeOptions {
            viewport: ViewportBuilder::default().with_inner_size([900.0, 600.0]),
            event_loop_builder: Some(Box::new(|builder| {
                builder.with_any_thread(true);
            })),
            persist_window: false,
            ..Default::default()
        };
        eframe::run_native(
            "skymitt test",
            options,
            Box::new(move |start| {
                crate::look::apply(&start.egui_ctx, crate::look::fonts()?);
                start.egui_ctx.set_theme(theme);
                Ok(Box::new(Album {
                    window: first,
                    pages,
                    folder,
                    frames: 0,
                    name,
                    picture: Arc::default(),
                }))
            }),
        )
        .expect("a window");
    }
}
