//! The loop with a made-up screen. Nothing here touches the computer.

use std::time::{Duration, Instant};

use skymitt_brain::*;
use skymitt_core::*;

const APP: &str = "notepad.exe";

struct Permissive;

impl RiskClassifier for Permissive {
    fn classify(&self, _: &Action, _: Option<&Element>, _: Option<&WindowInfo>) -> Assessment {
        Assessment::new(Risk::Low, "only the floor counts here")
    }
}

fn element(id: u32, role: Role, name: &str) -> Element {
    Element {
        id: ElementId(id),
        role,
        name: PrivateText::new(name),
        bounds: ScreenRect {
            left: 0,
            top: 0,
            width: 10,
            height: 10,
        },
        state: ElementState {
            enabled: true,
            focused: false,
            is_password: name == "Password",
            on: None,
        },
    }
}

fn apps() -> Vec<InstalledApp> {
    ["Google Chrome", "Spotify", "Old Player", "New Player"]
        .map(|name| InstalledApp {
            name: name.to_owned(),
            id: String::new(),
            program: None,
        })
        .to_vec()
}

/// What a click, text or key did, in words.
fn describe(action: &Action) -> String {
    match action {
        Action::ClickElement { id, click } => format!("{click:?} {}", id.0),
        Action::SetText { id, text } => format!("write {} {}", id.0, text.expose()),
        Action::TypeText { text } => format!("type {}", text.expose()),
        Action::Press(combo) => format!("press {:?}", combo.key),
        Action::Hover { id } => format!("hover {}", id.0),
        Action::Drag { id, onto } => format!("drag {} {}", id.0, onto.0),
        Action::ClickAt { spot, .. } => {
            let label = spot.label.as_ref().map_or("", |label| label.expose());
            format!("click at {},{} {label}", spot.point.x, spot.point.y)
        }
        Action::HoverAt { point } => format!("hover at {},{}", point.x, point.y),
        Action::Stroke { path, button, .. } => format!("draw {button:?} {}", path.len()),
        Action::Play(play) => format!("play {}", play.beats.len()),
        Action::React { area, time, .. } => {
            format!(
                "react {},{} {}x{} {time:?}",
                area.left, area.top, area.width, area.height
            )
        }
        Action::Scroll {
            at,
            direction,
            steps,
        } => format!("scroll {direction:?} {steps} {at:?}"),
        Action::Open(Open::App(app)) => format!("open {}", app.name),
        Action::Open(Open::Chat(app, _)) => format!("new chat {}", app.name),
        Action::RunScript(code) => format!("script {}", code.expose()),
        Action::Open(Open::Web(address)) => format!("go {}", address.expose()),
    }
}

struct Fake {
    stop: StopToken,
    /// So many looks show only a part of the window.
    partial_looks: usize,
    /// The screen shows one after another, and then stays at the last.
    screens: Vec<Result<Vec<Element>, String>>,
    looks: usize,
    /// Otherwise, each look shows the next screen.
    moves_by_scrolling: bool,
    short_looks: usize,
    answer: Result<ConfirmedBy, No>,
    asked: usize,
    results: Vec<Result<Outcome, Slip>>,
    stops_after: Option<usize>,
    log: Vec<String>,
    allowed: Vec<AppId>,
    /// The app that every step claims to have opened.
    opens: Option<AppId>,
}

impl Fake {
    fn new(screen: Vec<Element>) -> Self {
        Self {
            stop: StopToken::new(),
            partial_looks: 0,
            screens: vec![Ok(screen)],
            looks: 0,
            moves_by_scrolling: false,
            short_looks: 0,
            answer: Err(No::Declined),
            asked: 0,
            results: Vec::new(),
            stops_after: None,
            log: Vec::new(),
            allowed: vec![AppId::new(APP)],
            opens: None,
        }
    }

    fn run(&mut self, steps: &[&str]) -> End {
        let limits = Limits {
            patience: Duration::from_millis(400),
            steps: 5,
            ..Limits::default()
        };
        let mut script = Script::parse(steps, &apps()).expect("good steps");
        self.drive(&mut script, limits)
    }

    fn drive(&mut self, planner: &mut impl Planner, limits: Limits) -> End {
        let run = self.stop.begin_run().expect("idle");
        let mut gate = Gate::new(run, self.allowed.clone(), Permissive);
        drive(&mut gate, planner, self, limits)
    }
}

impl World for Fake {
    fn look(&mut self) -> Result<UiSnapshot, String> {
        let last = self.screens.len() - 1;
        let scrolls = || self.log.iter().filter(|l| l.starts_with("scroll")).count();
        let at = if self.moves_by_scrolling {
            scrolls()
        } else {
            self.looks
        };
        let screen = self.screens[at.min(last)].clone();
        self.looks += 1;
        let elements = screen?;
        Ok(UiSnapshot {
            id: SnapshotId(self.looks as u64),
            taken_at: Instant::now(),
            window: WindowInfo {
                app: AppId::new(APP),
                title: PrivateText::new("Notes"),
                integrity: Integrity::Normal,
            },
            elements,
            truncated: self.looks <= self.partial_looks,
        })
    }

    fn look_at_focus(&mut self) -> Result<UiSnapshot, String> {
        self.short_looks += 1;
        self.look()
    }

    fn ask(&mut self, pending: PendingApproval) -> Result<AuthorizedAction, No> {
        self.asked += 1;
        let by = self.answer?;
        pending.approve(by, Instant::now()).map_err(|_| No::Stopped)
    }

    fn act(
        &mut self,
        action: AuthorizedAction,
        _: &Step,
        seen: Option<&UiSnapshot>,
    ) -> Result<Acted, Slip> {
        let action = action.begin(Instant::now()).expect("live");
        let is_open = matches!(action.next_batch(), Ok(Action::Open(_)));
        let expected = seen.filter(|_| !is_open).map(|seen| seen.id);
        assert_eq!(action.snapshot(), expected, "planned for another screen");
        self.log.push(describe(action.next_batch().expect("live")));
        if self.stops_after == Some(self.log.len()) {
            self.stop.stop();
        }
        let outcome = if self.results.is_empty() {
            Ok(Outcome::Confirmed)
        } else {
            self.results.remove(0)
        };
        Ok(Acted {
            outcome: outcome?,
            opened: self.opens.clone(),
        })
    }
}

#[test]
fn only_a_key_after_a_key_needs_no_whole_look() {
    let mut world = Fake::new(menu());
    let steps = [
        "click File",
        "type a",
        "press tab",
        "type b -> see Save",
        "press enter",
    ];
    assert!(matches!(world.run(&steps), End::Done(_)));
    // Not after a click, which may still move the focus, and not if the result
    // is something else in the window.
    assert_eq!(world.short_looks, 2);
}

fn menu() -> Vec<Element> {
    vec![
        element(1, Role::MenuItem, "File"),
        element(2, Role::Edit, "Search"),
        element(3, Role::Other, "Search"),
        element(4, Role::Edit, "Password"),
        element(5, Role::Button, "Twin"),
        beside(element(6, Role::Button, "Twin")),
    ]
}

fn beside(mut element: Element) -> Element {
    element.bounds.left = 20;
    element
}

fn slip(may_have_acted: bool) -> Result<Outcome, Slip> {
    Err(Slip {
        why: "in the way".to_owned(),
        may_have_acted,
    })
}

#[test]
fn it_does_the_steps_in_order() {
    let mut fake = Fake::new(menu());
    let end = fake.run(&[
        "click file",
        "write Search = a = b",
        "type hello",
        "press ctrl+s",
        "right-click File",
    ]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    let expected = [
        "Single 1",
        "write 2 a = b",
        "type hello",
        "press Char([private])",
        "Right 1",
    ];
    assert_eq!(fake.log, expected);
    assert_eq!(fake.asked, 0);
}

#[test]
fn it_never_calls_an_unchecked_step_a_success() {
    let mut fake = Fake::new(menu());
    fake.results = vec![Ok(Outcome::NotConfirmed)];
    let End::Done(words) = fake.run(&["click File", "press esc"]) else {
        panic!("the steps were performed");
    };
    assert!(words.contains("could not check step 1."), "{words}");

    let mut fake = Fake::new(menu());
    fake.results = vec![Ok(Outcome::Contradicted)];
    let end = fake.run(&["click File", "press esc"]);
    assert_eq!(end, End::GaveUp("Step 1: it did not work".to_owned()));
    assert_eq!(fake.log.len(), 1, "the rest must not run");
}

#[test]
fn deleting_waits_for_a_yes() {
    let mut fake = Fake::new(menu());
    fake.answer = Ok(ConfirmedBy::Click);
    let end = fake.run(&["press delete", "click File"]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    assert_eq!((fake.asked, fake.log.len()), (1, 2));

    for no in [No::Declined, No::NoAnswer, No::Stopped] {
        let mut fake = Fake::new(menu());
        fake.answer = Err(no);
        assert_eq!(fake.run(&["press delete", "click File"]), End::No(no));
        assert_eq!((fake.asked, fake.log.len()), (1, 0), "{no:?}");
    }
}

#[test]
fn a_refusal_ends_it_without_a_question() {
    let mut fake = Fake::new(menu());
    let end = fake.run(&["write Password = x", "click File"]);
    let why = "Step 1: this is a password field, and password data is not allowed";
    assert_eq!(end, End::GaveUp(why.to_owned()));
    assert_eq!((fake.asked, fake.log.len()), (0, 0));
}

#[test]
fn it_waits_for_something_to_appear() {
    let mut fake = Fake::new(menu());
    fake.screens = vec![Err("not ready".to_owned()), Ok(Vec::new()), Ok(menu())];
    assert_eq!(fake.run(&["click File"]), End::Done("Done.".to_owned()));

    let mut fake = Fake::new(menu());
    for (step, why) in [
        ("click Missing", "Step 1: there is nothing called “Missing”"),
        ("click Twin", "Step 1: 2 things are called “Twin”"),
        ("write File = x", "Step 1: there is nothing called “File”"),
    ] {
        assert_eq!(fake.run(&[step]), End::GaveUp(why.to_owned()));
    }
    assert!(fake.log.is_empty());

    let mut fake = Fake::new(menu());
    fake.screens = vec![Err("there is no window to read".to_owned())];
    let end = fake.run(&["press enter"]);
    assert_eq!(end, End::GaveUp("there is no window to read".to_owned()));
}

#[test]
fn an_entry_and_its_text_are_one_thing() {
    let mut entry = element(1, Role::ListItem, "Report");
    entry.bounds.width = 100;
    let text = beside(element(2, Role::ListItem, "Report"));
    let mut fake = Fake::new(vec![entry.clone(), text.clone()]);
    assert_eq!(fake.run(&["click Report"]), End::Done("Done.".to_owned()));
    assert_eq!(fake.log, ["Single 2"]);

    // Two texts in one entry are still two things.
    let mut other = text.clone();
    other.id = ElementId(3);
    other.bounds.left = 60;
    let mut fake = Fake::new(vec![entry, text, other]);
    let why = "Step 1: 3 things are called “Report”";
    assert_eq!(fake.run(&["click Report"]), End::GaveUp(why.to_owned()));
    assert!(fake.log.is_empty());
}

#[test]
fn a_window_that_stands_still_is_not_waited_for() {
    let begin = Instant::now();
    let limits = Limits {
        patience: Duration::from_secs(30),
        ..Limits::default()
    };
    let mut script = Script::parse(&["click Missing"], &apps()).expect("good steps");
    let end = Fake::new(menu()).drive(&mut script, limits);
    let why = "Step 1: there is nothing called “Missing”";
    assert_eq!(end, End::GaveUp(why.to_owned()));
    let time = begin.elapsed();
    assert!(time > Duration::from_secs(1) && time < Duration::from_secs(10));
}

#[test]
fn a_number_may_have_a_name() {
    let mut fake = Fake::new(menu());
    let seen = fake.look().expect("a window");
    let steps = [
        "click 5 = Twin",
        "click #6 Button \"Twin\"",
        "hover 1 = File",
    ];
    let script = Script::parse(&steps, &apps()).expect("good steps");
    let limits = Limits {
        patience: Duration::from_millis(100),
        ..Limits::default()
    };
    let end = fake.drive(&mut script.with_numbers(Some(seen)), limits);
    assert_eq!(end, End::Done("Done.".to_owned()));
    assert_eq!(fake.log, ["Single 5", "Single 6", "hover 1"]);
}

#[test]
fn it_repeats_only_what_surely_did_not_happen() {
    let mut fake = Fake::new(menu());
    fake.results = vec![slip(false), slip(false), Ok(Outcome::Confirmed)];
    assert_eq!(fake.run(&["click File"]), End::Done("Done.".to_owned()));
    assert_eq!(fake.log.len(), 3);

    let mut fake = Fake::new(menu());
    fake.results = vec![slip(false), slip(false), slip(false)];
    let end = fake.run(&["click File"]);
    assert_eq!(end, End::GaveUp("in the way".to_owned()));
    assert_eq!(fake.log.len(), 3);

    let mut fake = Fake::new(menu());
    fake.results = vec![slip(true)];
    let end = fake.run(&["click File"]);
    assert_eq!(end, End::GaveUp("Step 1: in the way".to_owned()));
    assert_eq!(fake.log.len(), 1);
}

#[test]
fn a_stop_ends_it_at_once() {
    let mut fake = Fake::new(menu());
    fake.stops_after = Some(2);
    let end = fake.run(&["click File", "click File", "click File"]);
    assert_eq!(end, End::No(No::Stopped));
    assert_eq!(fake.log.len(), 2);

    // Also when it was the last step.
    let mut fake = Fake::new(menu());
    fake.stops_after = Some(1);
    assert_eq!(fake.run(&["click File"]), End::No(No::Stopped));
}

#[test]
fn opening_needs_no_window() {
    let mut fake = Fake::new(menu());
    // Nothing can be read until something is open.
    fake.screens = vec![Err("this app is not on your list".to_owned()), Ok(menu())];
    let end = fake.run(&[
        "open crome -> title Google",
        "go to amazon.com",
        "click File",
    ]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    let expected = ["open Google Chrome", "go https://amazon.com", "Single 1"];
    assert_eq!(fake.log, expected);
}

/// The agent may use what it opens.
#[test]
fn an_app_that_it_opened_may_be_used() {
    let mut fake = Fake::new(menu());
    fake.allowed.clear();
    fake.opens = Some(AppId::new(APP));
    let end = fake.run(&["open Spotify", "click File"]);
    assert_eq!(end, End::Done("Done.".to_owned()));

    let not_listed = End::GaveUp("Step 2: this app is not on your list".to_owned());
    // It is not known what came in front, or it is another app.
    for opens in [None, Some(AppId::new("spotify.exe"))] {
        let mut fake = Fake::new(menu());
        fake.allowed.clear();
        fake.opens = opens;
        assert_eq!(fake.run(&["open Spotify", "click File"]), not_listed);
        assert_eq!(fake.log.len(), 1);
    }

    // A click that opens another app allows nothing.
    let mut fake = Fake::new(menu());
    fake.allowed.clear();
    fake.opens = Some(AppId::new(APP));
    let end = fake.run(&["click File"]);
    assert!(matches!(end, End::GaveUp(_)));
    assert!(fake.log.is_empty());
}

#[test]
fn scrolling_and_media_keys() {
    let mut fake = Fake::new(menu());
    let end = fake.run(&[
        "scroll down",
        "scroll up 5 in File",
        "press playpause",
        "press volumeup",
    ]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    let expected = [
        "scroll Down 3 None",
        "scroll Up 5 Some(ElementId(1))",
        "press PlayPause",
        "press VolumeUp",
    ];
    assert_eq!(fake.log, expected);
    for bad in [
        "scroll",
        "scroll sideways",
        "scroll down 0",
        "scroll down 21",
        "scroll down over File",
    ] {
        assert!(Script::parse(&[bad], &apps()).is_err(), "{bad}");
    }
}

/// One screen of a long page, with a list of contents that is always visible.
fn page(texts: &[&str]) -> Vec<Element> {
    let mut elements = vec![element(1, Role::Link, "History")];
    for (id, text) in (2..).zip(texts) {
        elements.push(element(id, Role::Other, text));
    }
    elements
}

#[test]
fn it_scrolls_to_a_place_and_stops_there() {
    let mut fake = Fake::new(menu());
    fake.moves_by_scrolling = true;
    fake.screens = [["Top"], ["Middle"], ["History of the mouse"], ["After"]]
        .map(|texts| Ok(page(&texts)))
        .to_vec();
    let end = fake.run(&["scroll to history", "press alt+left"]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    // The link in the contents is not the place.
    assert_eq!(
        fake.log,
        ["scroll Down 2 None", "scroll Down 2 None", "press Left"]
    );
}

#[test]
fn it_does_not_judge_a_page_that_is_still_moving() {
    let mut fake = Fake::new(menu());
    // After the scroll, it first shows the old place, then one on the way.
    let looks = [
        ["Top"],
        ["Top"],
        ["Top"],
        ["Top"],
        ["Between"],
        ["History"],
        ["History"],
        ["After"],
    ];
    fake.screens = looks.map(|texts| Ok(page(&texts))).to_vec();
    let end = fake.run(&["scroll to History"]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    assert_eq!(fake.log, ["scroll Down 2 None"]);
}

#[test]
fn links_that_appear_while_a_page_loads_are_not_the_place() {
    let mut fake = Fake::new(menu());
    let loading = vec![element(1, Role::Button, "Reload")];
    let looks = [["Top"], ["Top"], ["History"], ["History"]].map(|texts| Ok(page(&texts)));
    fake.screens = [Ok(loading)].into_iter().chain(looks).collect();
    let end = fake.run(&["scroll to History"]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    assert_eq!(fake.log, ["scroll Down 2 None"]);
}

#[test]
fn it_notices_the_end_of_a_page() {
    let mut fake = Fake::new(menu());
    fake.moves_by_scrolling = true;
    fake.screens = vec![Ok(page(&["Top"])), Ok(page(&["Bottom"]))];
    let end = fake.run(&["scroll to Contact"]);
    let expected = "Step 1: I reached the end and did not see “Contact”. It may be in the other direction (scroll up to, scroll to), or have another name";
    assert_eq!(end, End::GaveUp(expected.to_owned()));
    assert!(fake.log.len() <= 5, "{} scrolls", fake.log.len());
}

#[test]
fn it_never_calls_a_partial_look_the_end() {
    let mut fake = Fake::new(menu());
    fake.screens = vec![Ok(page(&["Top"]))];
    fake.partial_looks = usize::MAX;
    let end = fake.run(&["scroll to Contact"]);
    let End::GaveUp(why) = end else {
        panic!("{end:?}")
    };
    assert!(why.contains("cannot read the whole window"), "{why}");
    assert!(fake.log.is_empty(), "scrolling on could miss it");

    // It goes on as soon as the whole window can be read.
    let mut fake = Fake::new(menu());
    fake.moves_by_scrolling = true;
    fake.screens = [["Top"], ["Contact us"]]
        .map(|texts| Ok(page(&texts)))
        .to_vec();
    fake.partial_looks = 2;
    assert_eq!(
        fake.run(&["scroll to Contact"]),
        End::Done("Done.".to_owned())
    );
    assert_eq!(fake.log, ["scroll Down 2 None"]);
}

#[test]
fn it_waits_hovers_and_drags() {
    let mut fake = Fake::new(menu());
    let mut done = menu();
    done.push(element(9, Role::Other, "Download finished"));
    fake.screens = vec![Ok(menu()), Ok(menu()), Ok(done)];
    let end = fake.run(&[
        "wait for finished",
        "hover File",
        "drag File onto Search",
        "wait 0.2",
    ]);
    assert_eq!(end, End::Done("Done.".to_owned()));
    assert_eq!(fake.log, ["hover 1", "drag 1 2"]);
    for bad in [
        "wait",
        "wait 0",
        "wait 99",
        "drag File",
        "scroll to",
        "wait 3 -> see File",
    ] {
        assert!(Script::parse(&[bad], &apps()).is_err(), "{bad}");
    }
}

#[test]
fn a_number_means_the_element_that_was_seen() {
    // Two buttons with one name, and something new above them.
    let before = vec![
        element(1, Role::Button, "Add"),
        element(2, Role::Button, "Add"),
    ];
    let now = vec![
        element(1, Role::Link, "News"),
        element(2, Role::Button, "Add"),
        element(3, Role::Button, "Add"),
    ];
    let run = |now: Vec<Element>, step: &str| {
        let mut fake = Fake::new(before.clone());
        let known = fake.look().expect("a window");
        fake.screens = vec![Ok(now)];
        let script = Script::parse(&[step], &apps()).expect("a step");
        let limits = Limits {
            patience: Duration::from_millis(200),
            ..Limits::default()
        };
        let end = fake.drive(&mut script.with_numbers(Some(known)), limits);
        (end, fake.log)
    };
    let (end, log) = run(now.clone(), "hover #2");
    assert_eq!(end, End::Done("Done.".to_owned()));
    assert_eq!(log, ["hover 3"]);
    // One of them is gone, so nobody can say which one is left.
    let (end, log) = run(now[..2].to_vec(), "hover #2");
    assert!(matches!(end, End::GaveUp(_)), "{end:?}");
    assert!(log.is_empty());
    assert!(matches!(run(now, "hover #9").0, End::GaveUp(_)));
}

#[test]
fn it_says_why_an_app_cannot_be_chosen() {
    let why = |step| {
        Script::parse(&[step], &apps())
            .expect_err("no single app")
            .to_string()
    };
    assert!(why("open player").contains("Old Player, New Player"));
    assert!(why("open firefox").contains("no installed app"));
}

/// As a model that never finishes would.
struct Endless;

impl Planner for Endless {
    fn next(&mut self, _: Option<&UiSnapshot>) -> Next {
        Next::Act(Step {
            action: Action::ClickElement {
                id: ElementId(1),
                click: Click::Single,
            },
            expected: None,
        })
    }

    fn learn(&mut self, _: &Happened) {}
}

#[test]
fn it_never_runs_without_an_end() {
    let mut fake = Fake::new(menu());
    let limits = Limits {
        steps: 7,
        ..Limits::default()
    };
    let end = fake.drive(&mut Endless, limits);
    assert_eq!(end, End::GaveUp("it took more than 7 steps".to_owned()));
    assert_eq!(fake.log.len(), 7);

    let limits = Limits {
        time: Duration::ZERO,
        ..Limits::default()
    };
    let end = fake.drive(&mut Endless, limits);
    assert_eq!(end, End::GaveUp("it took too long".to_owned()));
}

#[test]
fn bad_steps_are_found_before_anything_runs() {
    for bad in [
        "",
        "click",
        "click  ",
        "open File",
        "write Search",
        "press hyper+s",
        "press f99",
        "press ctrl+",
        "click File -> maybe",
        "open Spotify -> gone",
        "go file:///C:/x",
        "go nowhere",
        "click File -> see",
        "click File -> gone now",
    ] {
        assert!(
            Script::parse(&["click File", bad], &apps()).is_err(),
            "{bad:?}"
        );
    }
    for good in [
        "press f5",
        "press ctrl+shift+PageDown",
        "press é",
        "click File -> see Save as",
        "click Box -> on",
        "CLICK File -> GONE",
        "type a -> b -> title Notes",
    ] {
        assert!(Script::parse(&[good], &apps()).is_ok(), "{good:?}");
    }
}

#[test]
fn it_uses_places_in_a_picture_and_holds_keys() {
    let view = |app| View {
        app: AppId::new(app),
        area: ScreenRect {
            left: 100,
            top: 0,
            width: 800,
            height: 600,
        },
        width: 800,
        height: 600,
    };
    let steps = [
        "click at 5,6 = Play",
        "click 5,6 = Play",
        "drag 1,1 to 20,20 = Archive",
        "hover at 7, 8",
        "draw 1,1 20,1 20,20",
        "draw middle 1,1 20,1",
        "hold w+shift for 0.5",
        "play w 0.2; turn 30,0; wait 0.1",
        "react for 2 when 10,20 to 40,60 changes: space",
    ];
    let script = || Script::parse(&steps, &apps()).expect("good steps");
    let mut fake = Fake::new(menu());
    let end = fake.drive(&mut script().with_view(Some(view(APP))), Limits::default());
    assert_eq!(end, End::Done("Done.".to_owned()));
    let done = [
        "click at 105,6 Play",
        "click at 105,6 Play",
        "draw Left 2",
        "hover at 107,8",
        "draw Left 3",
        "draw Middle 2",
        "play 1",
        "play 3",
        "react 110,20 30x40 2s",
    ];
    assert_eq!(fake.log, done);

    // Without a picture, or with one of another app, nothing is clicked.
    for old in [None, Some(view("other.exe"))] {
        let mut fake = Fake::new(menu());
        let limits = Limits {
            patience: Duration::from_millis(50),
            ..Limits::default()
        };
        let end = fake.drive(&mut script().with_view(old), limits);
        assert!(!matches!(end, End::Done(_)), "{end:?}");
        assert!(fake.log.is_empty());
    }
    for bad in [
        "draw 1,1",
        "draw 1,1 x",
        "hold w",
        "hold w for x",
        "hold for 1",
    ] {
        assert!(Script::parse(&[bad], &apps()).is_err(), "{bad}");
    }
}

fn typing(focus: bool) -> Element {
    let mut field = element(7, Role::Edit, "Message");
    field.state.focused = focus;
    field
}

fn say(fake: &mut Fake, words: &str) -> End {
    let app = apps().swap_remove(0);
    let mut message = Message::new(words, Some(Open::App(app)));
    fake.drive(&mut message, Limits::default())
}

#[test]
fn what_the_user_said_is_typed_and_sent() {
    let mut fake = Fake::new(vec![typing(true)]);
    assert_eq!(
        say(&mut fake, " Hello\nyou. "),
        End::Done("Sent".to_owned())
    );
    let expected = ["open Google Chrome", "type Hello you.", "press Enter"];
    assert_eq!(fake.log, expected);

    // A sign for a command must not begin the message.
    let mut fake = Fake::new(vec![typing(true)]);
    say(&mut fake, "! /clear");
    assert_eq!(fake.log[1], "type clear");
}

#[test]
fn it_clicks_into_the_only_box_and_types_once() {
    let mut fake = Fake::new(Vec::new());
    // The cursor comes some looks after the click.
    fake.screens = vec![Ok(vec![typing(false)]); 14];
    fake.screens.push(Ok(vec![typing(true)]));
    assert_eq!(say(&mut fake, "Hello"), End::Done("Sent".to_owned()));
    let expected = [
        "open Google Chrome",
        "Single 7",
        "type Hello",
        "press Enter",
    ];
    assert_eq!(fake.log, expected);
}

#[test]
fn words_never_go_to_another_window_or_twice() {
    // The app did not come to the front.
    let mut fake = Fake::new(vec![typing(true)]);
    fake.results = vec![Ok(Outcome::NotConfirmed)];
    assert!(matches!(say(&mut fake, "Hello"), End::GaveUp(_)));
    assert_eq!(fake.log, ["open Google Chrome"]);

    // Typing was cut off.
    let mut fake = Fake::new(vec![typing(true)]);
    fake.results = vec![Ok(Outcome::Confirmed), slip(true)];
    assert!(matches!(say(&mut fake, "Hello"), End::GaveUp(_)));
    assert_eq!(fake.log.len(), 2);

    // Enter somewhere else could do anything.
    let mut fake = Fake::new(vec![typing(true)]);
    fake.screens = vec![Ok(vec![typing(true)]); 2];
    fake.screens.push(Ok(vec![element(1, Role::Button, "Buy")]));
    assert!(matches!(say(&mut fake, "Hello"), End::GaveUp(_)));
    assert_eq!(fake.log.len(), 2);
}

#[test]
fn it_says_sent_only_if_that_was_seen() {
    let opened = || Ok(Outcome::Confirmed);
    for (typed, sent, bubble, is_sent, count) in [
        (Outcome::Contradicted, Outcome::Confirmed, false, false, 2),
        (Outcome::NotConfirmed, Outcome::Confirmed, false, false, 2),
        (Outcome::Confirmed, Outcome::Contradicted, false, false, 3),
        (Outcome::Confirmed, Outcome::NotConfirmed, false, false, 3),
        (Outcome::Confirmed, Outcome::NotConfirmed, true, true, 3),
    ] {
        let mut screen = vec![typing(true)];
        if bubble {
            screen.push(element(8, Role::Other, "You said: Hello"));
        }
        let mut fake = Fake::new(screen);
        fake.results = vec![opened(), Ok(typed), Ok(sent)];
        let app = Open::App(apps().swap_remove(0));
        let limits = Limits {
            patience: Duration::from_millis(400),
            ..Limits::default()
        };
        let end = fake.drive(&mut Message::new("Hello", Some(app)), limits);
        assert_eq!(matches!(end, End::Done(_)), is_sent, "{typed:?} {sent:?}");
        assert_eq!(fake.log.len(), count, "{typed:?} {sent:?}");
    }
}

#[test]
fn it_waits_until_an_app_that_starts_is_still() {
    let mut fake = Fake::new(Vec::new());
    let loading = |n: u32| {
        let mut screen = vec![typing(true)];
        screen.extend((0..n).map(|id| element(20 + id, Role::Button, "More")));
        Ok(screen)
    };
    fake.screens = (0..6).map(loading).collect();
    let app = apps().swap_remove(0);
    let link = ChatLink::all("C:\\code").swap_remove(0);
    let mut message = Message::new("Hello", Some(Open::Chat(app, link)));
    let end = fake.drive(&mut message, Limits::default());
    assert_eq!(end, End::Done("Sent".to_owned()));
    assert_eq!(fake.log[0], "new chat Google Chrome");
    assert!(fake.looks >= 11, "{}", fake.looks);
}

#[test]
fn a_script_keeps_its_own_arrows() {
    for (step, code) in [
        ("script app.documents.length", "script app.documents.length"),
        ("script while (i --> 0) x()", "script while (i --> 0) x()"),
        ("Script a = 1 -> title Poster", "script a = 1"),
        // There is no element that could be gone.
        ("script a -> gone", "script a -> gone"),
    ] {
        let mut fake = Fake::new(Vec::new());
        assert!(matches!(fake.run(&[step]), End::Done(_)));
        assert_eq!(fake.log, [code]);
        assert_eq!(fake.short_looks, 1, "a script needs only the window");
    }
    assert!(Script::parse(&["script"], &apps()).is_err());
}

#[test]
fn a_name_may_be_in_quotes() {
    let screen = vec![
        element(1, Role::Button, "Legacy and reception"),
        element(2, Role::Button, "Save \"a\" as \"b\""),
    ];
    for (step, done) in [
        ("click \"Legacy and reception\"", "Single 1"),
        ("click “Legacy and reception”", "Single 1"),
        ("click Save \"a\" as \"b\"", "Single 2"),
    ] {
        let mut fake = Fake::new(screen.clone());
        assert!(matches!(fake.run(&[step]), End::Done(_)), "{step}");
        assert_eq!(fake.log, [done], "{step}");
    }
    let help = Script::parse(&["press win"], &apps()).unwrap_err();
    assert!(help.to_string().contains("open notepad"));
}
