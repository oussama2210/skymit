//! Steps that the user writes, for using the agent without a model.

use std::time::{Duration, Instant};

use skymitt_core::{
    Action, Button, Click, Direction, Element, ElementId, Expected, InstalledApp, Key, KeyCombo,
    Modifiers, Open, Outcome, Play, PrivateText, Role, ScreenPoint, Spot, UiSnapshot, View,
    WebAddress, find_apps,
};

use crate::marks::between;
use crate::moves::{self, Moves, Named, Reflex, seconds};
use crate::{Happened, Next, Planner, Seek, Seeking, Step};

/// How long `wait for` waits, such as for a download.
const WAIT_LIMIT: Duration = Duration::from_secs(60);
/// A page or a dialog comes sooner. Something that takes longer usually shows
/// some progress, and the AI can wait for it again.
const NO_PROGRESS_LIMIT: Duration = Duration::from_secs(10);
/// More than [`Seek`] needs to give up by itself.
const PARTIAL_LIMIT: Duration = Duration::from_secs(20);
/// Something that is missing in a window that stands still for so long will not
/// come any more. A web page may need a moment before its first change.
const STILL_LIMIT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("“{step}”: {help}")]
pub struct BadStep {
    step: String,
    help: String,
}

impl BadStep {
    /// Whether the line is not a step at all, but maybe a sentence.
    pub fn is_no_step(&self) -> bool {
        self.help == HELP
    }

    pub(crate) fn new(step: &str, help: &str) -> Self {
        Self {
            step: step.to_owned(),
            help: help.to_owned(),
        }
    }
}

const TYPED_WRONG: &str = "the field does not show what was typed. Look at it before you type again. write #1 = text replaces everything in field #1";

const HELP: &str = "use open, go, click, double-click, right-click, write, type, press, scroll, wait, hover, drag, draw, hold, play, react or script";

/// An element is named by the text that the user sees on it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wish {
    Click(Click, String),
    Write(String, PrivateText),
    Type(PrivateText),
    Press(KeyCombo),
    Scroll(Direction, u8, Option<String>),
    ScrollTo(String, Seek),
    Wait(Duration),
    WaitFor(String),
    Hover(String),
    Drag(String, String),
    /// These use places in the last picture.
    ClickAt(Click, Named),
    HoverAt((u32, u32)),
    Stroke(Button, Vec<(u32, u32)>, Option<PrivateText>),
    Play(Moves),
    React(Reflex),
    Script(PrivateText),
    Open(Open),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    wish: Wish,
    expected: Option<Expected>,
}

/// A list of steps, done in order.
///
/// ```text
/// open chrome                 any app in the Start menu
/// go amazon.com               in the browser chosen in Windows
/// click File -> see Save as
/// double-click Report
/// right-click Report
/// write Search = flights      replaces what the field holds
/// type hello                  types where the cursor is
/// press ctrl+s -> title Notes
/// press playpause            also nexttrack, prevtrack, volumeup, volumedown, mute
/// scroll down 3 in Results    or only: scroll down
/// scroll to History           until it can be seen; also: scroll up to History
/// wait for Finished           for at most a minute
/// wait 3                      seconds
/// hover Products
/// drag Report onto Archive
/// click at 300,200 = Play     a place in the last picture, and what is there
/// hover at 300,200
/// draw 10,10 90,10 90,90      holds the mouse button along the way, also to drag
/// draw middle 10,10 90,10     with another button; at the end, = Trash says where it lands
/// hold w+shift for 1.5        seconds; also: hold left-mouse at 300,200 = Fire for 1
/// play w 1; w+space 0.2; turn 300,0 0.5; left-mouse
/// react for 20 when 250,300 to 270,320 changes: space
/// script app.documents.length JavaScript inside the program in front
/// ```
///
/// After `->`, a step says what to expect: `see <name>`, `title <text>`,
/// `gone`, `on` or `off`. Without it, a click cannot be checked.
#[derive(Debug, Clone)]
pub struct Script {
    lines: Vec<Line>,
    position: usize,
    /// The numbers of the steps that nobody could check.
    unchecked: Vec<usize>,
    problem: Option<String>,
    waits_since: Option<Instant>,
    /// The last look, and since when nothing changed.
    still: Option<(UiSnapshot, Instant)>,
    known: Option<UiSnapshot>,
    view: Option<View>,
}

/// How a script ends if every step was seen to work.
pub const ALL_CHECKED: &str = "Done.";

impl Script {
    /// `apps` is where `open` looks.
    pub fn parse<S: AsRef<str>>(steps: &[S], apps: &[InstalledApp]) -> Result<Self, BadStep> {
        let lines: Result<_, _> = steps.iter().map(|s| line(s.as_ref(), apps)).collect();
        Ok(Self {
            lines: lines?,
            position: 0,
            unchecked: Vec::new(),
            problem: None,
            waits_since: None,
            still: None,
            known: None,
            view: None,
        })
    }

    /// Lets steps say `#12` for an element of this snapshot. The window may have
    /// changed since, so the element is looked up again before it is used.
    pub fn with_numbers(mut self, known: Option<UiSnapshot>) -> Self {
        self.known = known;
        self
    }

    /// Lets steps name places in this picture.
    pub fn with_view(mut self, view: Option<View>) -> Self {
        self.view = view;
        self
    }
}

impl Script {
    /// The step is done without acting, so the next one can begin at once.
    fn go_on(&mut self, seen: Option<&UiSnapshot>) -> Next {
        self.position += 1;
        self.waits_since = None;
        self.next(seen)
    }

    /// How long the window has been complete and the same.
    fn stands_still_for(&mut self, seen: &UiSnapshot) -> Duration {
        let is_same = |(last, _): &&(UiSnapshot, Instant)| {
            let is_equal = |(a, b): (&Element, &Element)| a.role == b.role && a.name == b.name;
            !seen.truncated
                && last.window == seen.window
                && last.elements.len() == seen.elements.len()
                && last.elements.iter().zip(&seen.elements).all(is_equal)
        };
        if let Some((_, since)) = self.still.as_ref().filter(is_same) {
            return since.elapsed();
        }
        self.still = Some((seen.clone(), Instant::now()));
        Duration::ZERO
    }
}

impl Planner for Script {
    fn next(&mut self, seen: Option<&UiSnapshot>) -> Next {
        if let Some(why) = &self.problem {
            return Next::GiveUp(format!("Step {}: {why}", self.position + 1));
        }
        let number = self.position + 1;
        let Some(line) = self.lines.get_mut(self.position) else {
            return Next::Done(match self.unchecked.as_slice() {
                [] => ALL_CHECKED.to_owned(),
                [step] => format!("Finished, but I could not check step {step}."),
                steps => {
                    let steps: Vec<_> = steps.iter().map(usize::to_string).collect();
                    format!(
                        "Finished, but I could not check steps {}.",
                        steps.join(", ")
                    )
                }
            });
        };
        if let Wish::Open(what) = &line.wish {
            return Next::Act(Step {
                action: Action::Open(what.clone()),
                expected: line.expected.clone(),
            });
        }
        if let Wish::Wait(time) = line.wish {
            let since = *self.waits_since.get_or_insert_with(Instant::now);
            if since.elapsed() < time {
                // Looking takes time too, so a short wait needs some more.
                return Next::WaitUpTo(time + PARTIAL_LIMIT, "waiting".to_owned());
            }
            return self.go_on(seen);
        }
        let Some(seen) = seen else {
            return Next::LookAgain("the window cannot be read".to_owned());
        };
        match &mut line.wish {
            Wish::ScrollTo(name, seek) => {
                return match seek.next(seen) {
                    Seeking::Found => self.go_on(Some(seen)),
                    Seeking::Scroll(action) => Next::Act(Step {
                        action,
                        expected: None,
                    }),
                    Seeking::LookAgain => Next::WaitUpTo(
                        PARTIAL_LIMIT,
                        format!("Step {number}: I cannot read the whole window"),
                    ),
                    Seeking::Unsure => Next::GiveUp(format!(
                        "Step {number}: I cannot read the whole window, so I do not know if “{name}” is there"
                    )),
                    Seeking::End => Next::GiveUp(format!(
                        "Step {number}: I reached the end and did not see “{name}”. It may be in the other direction (scroll up to, scroll to), or have another name"
                    )),
                };
            }
            Wish::WaitFor(name) => {
                let (name, wanted) = (name.clone(), name.to_lowercase());
                let has_it = |e: &Element| e.name.expose().to_lowercase().contains(&wanted);
                if !seen.elements.iter().any(has_it) {
                    let why = format!("Step {number}: “{name}” did not appear");
                    if self.stands_still_for(seen) >= NO_PROGRESS_LIMIT {
                        return Next::GiveUp(format!("{why}, and nothing else changes"));
                    }
                    return Next::WaitUpTo(WAIT_LIMIT, why);
                }
                return self.go_on(Some(seen));
            }
            _ => {}
        }
        let known = self.known.as_ref();
        let view = self.view.as_ref();
        let place = |(x, y): (u32, u32)| -> Result<ScreenPoint, String> {
            let view = view.ok_or("take a picture with see first")?;
            // Another window has something else in this place.
            if view.app != seen.window.app {
                return Err("another app is in use now, so take a new picture with see".to_owned());
            }
            view.on_screen(x, y)
                .ok_or_else(|| format!("{x},{y} is outside of the picture"))
        };
        let find = |seen: &UiSnapshot, name: &str, fits: fn(&Element) -> bool| match numbered(name)
        {
            Some(number) => find_again(seen, known, number),
            None => find(seen, name, fits),
        };
        let spot = |named: &Named| -> Result<Spot, String> {
            Ok(Spot {
                point: place(named.at)?,
                label: named.label.clone(),
            })
        };
        let play = |moves: &Moves| -> Result<Play, String> {
            Ok(Play {
                at: moves.at.as_ref().map(spot).transpose()?,
                beats: moves.beats.clone(),
            })
        };
        let action = match &line.wish {
            Wish::Click(click, name) => {
                find(seen, name, |_| true).map(|id| Action::ClickElement { id, click: *click })
            }
            Wish::Write(name, text) => find(seen, name, is_field).map(|id| Action::SetText {
                id,
                text: text.clone(),
            }),
            Wish::Type(text) => Ok(Action::TypeText { text: text.clone() }),
            Wish::Press(combo) => Ok(Action::Press(*combo)),
            Wish::Scroll(direction, steps, over) => over
                .as_ref()
                .map(|name| find(seen, name, |_| true))
                .transpose()
                .map(|at| Action::Scroll {
                    at,
                    direction: *direction,
                    steps: *steps,
                }),
            Wish::Hover(name) => find(seen, name, |_| true).map(|id| Action::Hover { id }),
            Wish::Drag(name, onto) => find(seen, name, |_| true)
                .and_then(|id| find(seen, onto, |_| true).map(|onto| Action::Drag { id, onto })),
            Wish::ClickAt(click, at) => spot(at).map(|spot| Action::ClickAt {
                spot,
                click: *click,
            }),
            Wish::HoverAt(at) => place(*at).map(|point| Action::HoverAt { point }),
            Wish::Stroke(button, path, label) => path
                .iter()
                .map(|at| place(*at))
                .collect::<Result<_, _>>()
                .map(|path| Action::Stroke {
                    path,
                    button: *button,
                    label: label.clone(),
                }),
            Wish::Play(moves) => play(moves).map(Action::Play),
            Wish::React(reflex) => place(reflex.from).and_then(|from| {
                Ok(Action::React {
                    area: between(from, place(reflex.to)?),
                    when: reflex.when,
                    reply: play(&reflex.reply)?,
                    time: reflex.time,
                    once: reflex.once,
                })
            }),
            Wish::Script(code) => Ok(Action::RunScript(code.clone())),
            Wish::Open(what) => Ok(Action::Open(what.clone())),
            Wish::ScrollTo(..) | Wish::Wait(_) | Wish::WaitFor(_) => {
                unreachable!("handled above")
            }
        };
        match action {
            Ok(action) => Next::Act(Step {
                action,
                expected: line.expected.clone(),
            }),
            Err(why) => {
                let why = format!("Step {}: {why}", self.position + 1);
                if self.stands_still_for(seen) >= STILL_LIMIT {
                    Next::GiveUp(why)
                } else {
                    Next::LookAgain(why)
                }
            }
        }
    }

    /// Only after another key, because a click or a new window may move the
    /// focus later. A script does not care where it is.
    fn needs_only_focus(&self) -> bool {
        let uses_keys = |line: &Line| matches!(line.wish, Wish::Type(_) | Wish::Press(_));
        let before = self.position.checked_sub(1).and_then(|i| self.lines.get(i));
        self.lines.get(self.position).is_some_and(|line| {
            let is_ready = matches!(line.wish, Wish::Script(_))
                || (uses_keys(line) && before.is_some_and(uses_keys));
            is_ready && !matches!(line.expected, Some(Expected::Appears(_)))
        })
    }

    fn learn(&mut self, happened: &Happened) {
        let is_seeking = matches!(
            self.lines.get(self.position),
            Some(Line {
                wish: Wish::ScrollTo(..),
                ..
            })
        );
        match happened {
            // The next look decides whether it is there.
            Happened::Performed(_) if is_seeking => {}
            Happened::Performed(Outcome::Confirmed) => self.position += 1,
            Happened::Performed(Outcome::NotConfirmed) => {
                self.position += 1;
                self.unchecked.push(self.position);
            }
            Happened::Performed(Outcome::Contradicted) => {
                let is_typing = matches!(
                    self.lines.get(self.position),
                    Some(Line {
                        wish: Wish::Type(_),
                        expected: None,
                        ..
                    })
                );
                self.problem = Some(
                    if is_typing {
                        TYPED_WRONG
                    } else {
                        "it did not work"
                    }
                    .into(),
                );
            }
            // Nothing happened, so the same step may be tried again.
            Happened::Failed(slip) if !slip.may_have_acted => {}
            Happened::Failed(slip) => self.problem = Some(slip.why.clone()),
            Happened::Refused(why) => self.problem = Some((*why).to_owned()),
        }
    }
}

fn is_field(element: &Element) -> bool {
    matches!(element.role, Role::Edit | Role::Document | Role::ComboBox)
}

fn numbered(name: &str) -> Option<u32> {
    name.strip_prefix('#')?.parse().ok()
}

/// Finds an element of an older snapshot in this one. Several can have the same
/// name, so its place among them counts, as long as there are as many as before.
fn find_again(
    seen: &UiSnapshot,
    known: Option<&UiSnapshot>,
    number: u32,
) -> Result<ElementId, String> {
    let gone = || {
        format!(
            "#{number} is not there any more, because the window has changed. A menu or list closes after each choice, so open it again if you need it"
        )
    };
    let known = known.ok_or_else(gone)?;
    let wanted = known
        .elements
        .iter()
        .find(|e| e.id.0 == number)
        .ok_or_else(|| format!("#{number} is not in the window that you saw last"))?;
    let same = |snapshot: &UiSnapshot| -> Vec<ElementId> {
        let is_same = |e: &&Element| e.role == wanted.role && e.name == wanted.name;
        snapshot
            .elements
            .iter()
            .filter(is_same)
            .map(|e| e.id)
            .collect()
    };
    let (before, now) = (same(known), same(seen));
    let place = before.iter().position(|id| *id == wanted.id);
    if known.window.app != seen.window.app || before.len() != now.len() {
        return Err(gone());
    }
    place.map(|place| now[place]).ok_or_else(gone)
}

/// Finds something that the AI names, in the snapshot that the AI knows.
pub(crate) fn element_called(seen: &UiSnapshot, name: &str) -> Result<ElementId, String> {
    match numbered(name.trim()) {
        Some(number) => find_again(seen, Some(seen), number),
        None => find(seen, name.trim(), |_| true),
    }
}

/// A place in a picture, such as `300,200`.
pub(crate) fn parse_point(text: &str) -> Option<(u32, u32)> {
    let (x, y) = text.trim().split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

pub(crate) fn parse_modifier<'a>(name: &str, modifiers: &'a mut Modifiers) -> Option<&'a mut bool> {
    Some(match name {
        "ctrl" => &mut modifiers.ctrl,
        "alt" => &mut modifiers.alt,
        "shift" => &mut modifiers.shift,
        "win" => &mut modifiers.win,
        _ => return None,
    })
}

/// Small models add the name to a number, as in `222 = Brown`, or copy a whole
/// line of the list, as in `#39 Tab "News"`. The number says enough, and the
/// real name comes from Windows.
fn without_label(name: &str) -> String {
    let number = |at: &str| at.trim().trim_start_matches('#').parse::<u32>().ok();
    let labelled = name.split_once(" = ").and_then(|(at, _)| number(at));
    // A name can begin with a number too, such as "#39 New button".
    let is_line = name.starts_with('#') && name.ends_with('"') && name.contains(" \"");
    let copied = name.split_once(' ').filter(|_| is_line);
    match labelled.or(copied.and_then(|(at, _)| number(at))) {
        Some(number) => format!("#{number}"),
        None => without_quotes(name).to_owned(),
    }
}

/// The text in quotes, if there is nothing else. The real Gemini writes names
/// like that, although it is told not to.
fn without_quotes(name: &str) -> &str {
    [('"', '"'), ('“', '”'), ('«', '»')]
        .into_iter()
        .find_map(|(open, close)| name.strip_prefix(open)?.strip_suffix(close))
        .map(str::trim)
        .filter(|inside| !inside.is_empty() && !inside.contains(['"', '“', '«']))
        .unwrap_or(name)
}

/// Never guesses between two elements with the same name.
fn find(
    seen: &UiSnapshot,
    name: &str,
    fits: impl Fn(&Element) -> bool,
) -> Result<ElementId, String> {
    let wanted = name.to_lowercase();
    let mut found: Vec<&Element> = seen
        .elements
        .iter()
        .filter(|e| fits(e) && e.name.expose().trim().to_lowercase() == wanted)
        .collect();
    // A label next to a button often has the same name.
    if found.iter().any(|e| e.role != Role::Other) {
        found.retain(|e| e.role != Role::Other);
    }
    match found[..] {
        [] => Err(format!("there is nothing called “{name}”")),
        [element] => Ok(element.id),
        // One thing in another with the same name, such as an entry and its text.
        [first, ..] => {
            let is_in = |a: &Element, b: &Element| a.bounds.within(b.bounds) == a.bounds;
            let inner = |a, b| if is_in(b, a) { b } else { a };
            let innermost = found.iter().copied().fold(first, inner);
            if found.iter().all(|outer| is_in(innermost, outer)) {
                return Ok(innermost.id);
            }
            Err(format!("{} things are called “{name}”", found.len()))
        }
    }
}

/// Takes an app only if one fits better than all others. A model would get the
/// whole list and choose.
fn choose(apps: &[InstalledApp], name: &str) -> Result<InstalledApp, String> {
    // Models often know only the name of the file.
    let name = name.strip_suffix(".exe").unwrap_or(name);
    match find_apps(apps, name)[..] {
        [] => Err("no installed app has a name like this".to_owned()),
        [(_, app)] => Ok(app.clone()),
        [(best, app), (next, _), ..] if best < next => Ok(app.clone()),
        [(best, _), ..] => {
            let names: Vec<_> = find_apps(apps, name)
                .into_iter()
                .filter(|(fit, _)| *fit == best)
                .map(|(_, app)| app.name.clone())
                .take(5)
                .collect();
            Err(format!("which one? {}", names.join(", ")))
        }
    }
}

/// The code of a script. It can hold a `->` of its own, as in `while (i --> 0)`,
/// so only one that says what to expect ends it.
fn script(step: &str) -> Option<Line> {
    let (verb, code) = step.trim().split_once(char::is_whitespace)?;
    if !verb.eq_ignore_ascii_case("script") {
        return None;
    }
    let is_checkable =
        |expected: &Expected| matches!(expected, Expected::Appears(_) | Expected::WindowTitle(_));
    let ending = code.rsplit_once("->").and_then(|(code, expected)| {
        let expected = parse_expected(expected.trim()).filter(is_checkable)?;
        Some((code, expected))
    });
    let (code, expected) = match ending {
        Some((code, expected)) => (code, Some(expected)),
        None => (code, None),
    };
    Some(Line {
        wish: Wish::Script(PrivateText::new(code.trim())),
        expected,
    })
}

fn line(step: &str, apps: &[InstalledApp]) -> Result<Line, BadStep> {
    if let Some(line) = script(step) {
        return Ok(line);
    }
    let bad = |help: &str| BadStep::new(step, help);
    let (wish, expected) = match step.rsplit_once("->") {
        Some((wish, expected)) => {
            let expected = parse_expected(expected.trim())
                .ok_or_else(|| bad("after ->, use see, title, gone, on or off"))?;
            (wish, Some(expected))
        }
        None => (step, None),
    };
    let (verb, rest) = wish.trim().split_once(' ').ok_or_else(|| bad(HELP))?;
    let name = rest.trim();
    if name.is_empty() {
        return Err(bad(HELP));
    }
    // Only numbers are a place. "at" can also be part of a name.
    // Small models leave out "at", but then only with a label it is surely one.
    let has_place = |(at, _): (&str, &str)| parse_point(at).is_some();
    let place = if name.split_once(" = ").is_some_and(has_place) {
        moves::named(&format!("at {name}"))
    } else {
        moves::named(name)
    };
    let click = |click| match place.clone() {
        Some(place) => Wish::ClickAt(click, place),
        None => Wish::Click(click, without_label(name)),
    };
    let wish = match verb.to_lowercase().as_str() {
        "click" => click(Click::Single),
        "double-click" => click(Click::Double),
        "right-click" => click(Click::Right),
        "write" => {
            let (field, text) = rest
                .split_once('=')
                .ok_or_else(|| bad("write looks like this: write Search = flights"))?;
            Wish::Write(field.trim().to_owned(), PrivateText::new(text.trim()))
        }
        "type" => Wish::Type(PrivateText::new(name)),
        "press" => Wish::Press(
            parse_keys(name).ok_or_else(|| {
                bad(match name.to_lowercase().as_str() {
                    "win" | "windows" => {
                        "to start or show a program, write open and its name, such as: open notepad"
                    }
                    _ => "keys look like this: ctrl+s, enter or f5",
                })
            })?,
        ),
        "wait" => match name.split_once(' ') {
            Some(("for", what)) => Wish::WaitFor(what.trim().to_owned()),
            _ => seconds(name)
                .filter(|time| !time.is_zero() && *time <= WAIT_LIMIT)
                .map(Wish::Wait)
                .ok_or_else(|| bad("wait looks like this: wait for Finished, or wait 3"))?,
        },
        "hover" => match place {
            Some(place) => Wish::HoverAt(place.at),
            None => Wish::Hover(without_label(name)),
        },
        "draw" => {
            parse_draw(name).ok_or_else(|| bad("draw looks like this: draw 10,10 90,10 90,90"))?
        }
        "hold" => Wish::Play(
            moves::hold(name).ok_or_else(|| bad("hold looks like this: hold w+shift for 1.5"))?,
        ),
        "play" => Wish::Play(moves::play(name).ok_or_else(|| {
            bad("play looks like this: play w 1; w+space 0.2; turn 300,0 0.5; left-mouse")
        })?),
        "react" => Wish::React(moves::react(name).ok_or_else(|| {
            bad(
                "react looks like this: react for 20 when 250,300 to 270,320 fills: space 0.2. Also: changes, shows #ff0000, loses #ff0000, and react once for 20 when",
            )
        })?),
        // Small models say it like this too.
        "drag" if name.starts_with(|c: char| c.is_ascii_digit()) && !name.contains(" onto ") => {
            parse_draw(&name.replacen(" to ", " ", 1))
                .ok_or_else(|| bad("between places, it looks like this: drag 10,10 to 90,90 = Archive"))?
        }
        "drag" => {
            let (what, onto) = name
                .split_once(" onto ")
                .ok_or_else(|| bad("drag looks like this: drag Report onto Archive. Between places in a picture, use draw 10,10 90,90 = Archive"))?;
            Wish::Drag(what.trim().to_owned(), onto.trim().to_owned())
        }
        "scroll" => parse_scroll(name)
            .ok_or_else(|| bad("scroll looks like this: scroll down 3 in Results"))?,
        "open" => Wish::Open(Open::App(choose(apps, name).map_err(|why| bad(&why))?)),
        "go" => Wish::Open(Open::Web(
            WebAddress::parse(name.strip_prefix("to ").unwrap_or(name))
                .ok_or_else(|| {
                    bad(
                        "go opens only web pages. For a page of the browser itself, such as chrome://dino, \
open the browser, press ctrl+l, type the address and press enter",
                    )
                })?,
        )),
        _ => return Err(bad(HELP)),
    };
    let only_looks = matches!(wish, Wish::ScrollTo(..) | Wish::Wait(_) | Wish::WaitFor(_));
    if only_looks && expected.is_some() {
        return Err(bad("this step already checks itself, so leave out ->"));
    }
    // The target and the window do not exist yet.
    let is_checkable =
        !matches!(wish, Wish::Open(_)) || matches!(expected, None | Some(Expected::WindowTitle(_)));
    if !is_checkable {
        return Err(bad("after this step, only title can be checked"));
    }
    Ok(Line { wish, expected })
}

fn parse_draw(text: &str) -> Option<Wish> {
    let (path, label) = match text.split_once('=') {
        Some((path, label)) => (path, Some(PrivateText::new(label.trim()))),
        None => (text, None),
    };
    let (button, path) = match path.split_once(' ')? {
        ("left", path) => (Button::Left, path),
        ("right", path) => (Button::Right, path),
        ("middle", path) => (Button::Middle, path),
        _ => (Button::Left, path),
    };
    let path: Option<Vec<_>> = path.split_whitespace().map(parse_point).collect();
    let path = path.filter(|path| path.len() >= 2)?;
    Some(Wish::Stroke(button, path, label))
}

fn parse_expected(text: &str) -> Option<Expected> {
    let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
    let rest = rest.trim();
    match (verb.to_lowercase().as_str(), rest.is_empty()) {
        ("see", false) => Some(Expected::Appears(PrivateText::new(rest))),
        ("title", false) => Some(Expected::WindowTitle(PrivateText::new(rest))),
        ("gone", true) => Some(Expected::TargetGone),
        ("on", true) => Some(Expected::TargetOn(true)),
        ("off", true) => Some(Expected::TargetOn(false)),
        _ => None,
    }
}

fn parse_scroll(text: &str) -> Option<Wish> {
    let seek = |name: &str, direction| {
        let name = name.trim();
        (!name.is_empty()).then(|| Wish::ScrollTo(name.to_owned(), Seek::new(name, direction)))
    };
    if let Some(name) = text.strip_prefix("to ") {
        return seek(name, Direction::Down);
    }
    let (way, rest) = text.split_once(' ').unwrap_or((text, ""));
    let direction = match way.to_lowercase().as_str() {
        "up" => Direction::Up,
        "down" => Direction::Down,
        "left" => Direction::Left,
        "right" => Direction::Right,
        _ => return None,
    };
    let rest = rest.trim();
    if let Some(name) = rest.strip_prefix("to ") {
        return seek(name, direction);
    }
    let (number, rest) = match rest.split_once(' ').unwrap_or((rest, "")) {
        (number, rest) if number.parse::<u8>().is_ok() => (number.parse().ok()?, rest.trim()),
        _ => (3, rest),
    };
    let over = match rest.split_once(' ') {
        _ if rest.is_empty() => None,
        Some((word, name)) if word.eq_ignore_ascii_case("in") && !name.trim().is_empty() => {
            Some(name.trim().to_owned())
        }
        _ => return None,
    };
    (1..=20)
        .contains(&number)
        .then_some(Wish::Scroll(direction, number, over))
}

pub(crate) fn parse_keys(text: &str) -> Option<KeyCombo> {
    let text = text.to_lowercase();
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let last = parts.pop()?;
    let mut modifiers = Modifiers::default();
    for part in parts {
        *parse_modifier(part, &mut modifiers)? = true;
    }
    let key = match last {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "esc" | "escape" => Key::Escape,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "play" | "pause" | "playpause" => Key::PlayPause,
        "nexttrack" => Key::NextTrack,
        "prevtrack" | "previoustrack" => Key::PreviousTrack,
        "stopmedia" => Key::StopMedia,
        "volumeup" => Key::VolumeUp,
        "volumedown" => Key::VolumeDown,
        "mute" => Key::Mute,
        other => {
            let mut letters = other.chars();
            match (letters.next(), letters.as_str()) {
                (Some(c), "") => Key::Char(c),
                (Some('f'), number) => {
                    Key::Function(number.parse().ok().filter(|n| (1..=24).contains(n))?)
                }
                _ => return None,
            }
        }
    };
    Some(KeyCombo { modifiers, key })
}
