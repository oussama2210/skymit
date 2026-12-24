mod common;

use std::time::{Duration, Instant};

use common::*;
use skymitt_core::*;

fn floor(action: Action, snapshot: &UiSnapshot) -> Risk {
    risk_of(&review(
        &gate(&StopToken::new(), Permissive),
        action,
        snapshot,
    ))
}

#[test]
fn rules_for_the_clicked_element() {
    let screen = snapshot(vec![
        element(1, Role::Button, "File"),
        element(2, Role::Button, ""),
        element(3, Role::Button, " \u{200b}\u{feff}"),
        element(4, Role::Button, "⋮"),
        element(5, Role::Button, "Éditer"),
        password(element(6, Role::Edit, "Password")),
        element(7, Role::Edit, "Search"),
    ]);
    for (action, expected) in [
        (click(1), Risk::Normal),
        (click(2), Risk::Normal),
        (click(3), Risk::Normal),
        (click(4), Risk::Normal),
        (click(5), Risk::Normal),
        (click(6), Risk::Refuse),
        (set_text(6, "x"), Risk::Refuse),
        (set_text(7, "x"), Risk::Normal),
        (set_text(2, "x"), Risk::Normal),
        (click(99), Risk::Refuse),
    ] {
        assert_eq!(floor(action.clone(), &screen), expected, "{action:?}");
    }
}

#[test]
fn rules_for_typing_and_keys() {
    let document = element(1, Role::Document, "Text editor");
    let field = element(1, Role::Edit, "Search");
    let button = element(1, Role::Button, "OK");
    let secret = password(element(1, Role::Edit, "Password"));
    use Risk::{Confirm, Normal, Refuse};
    let runs = [Normal, Normal, Normal, Refuse, Normal];
    let asks = [Confirm, Confirm, Confirm, Refuse, Confirm];
    // Each row: action, then the result in a document, a field, on a button,
    // in a password field, and with no known focus.
    for (action, expected) in [
        (type_text("été"), runs),
        (type_text("a\nb"), runs),
        (type_text("a\rb"), runs),
        (type_text("a\tb"), [Refuse; 5]),
        (type_text("a\u{1b}b"), [Refuse; 5]),
        (press("a"), runs),
        (press("\n"), [Refuse; 5]),
        (press("Enter"), runs),
        (press("ctrl+Enter"), runs),
        (press("Space"), runs),
        (press("Tab"), runs),
        (press("ctrl+shift+Down"), runs),
        (press("ctrl+v"), runs),
        (press("ctrl+s"), runs),
        (press("alt+F4"), runs),
        (press("win+r"), runs),
        (press("Delete"), asks),
        (press("shift+Delete"), asks),
        (press("ctrl+Delete"), asks),
    ] {
        let screens = [&document, &field, &button, &secret]
            .map(|e| snapshot(vec![focused(e.clone())]))
            .into_iter()
            .chain([snapshot(vec![document.clone()])]);
        let actual: Vec<_> = screens.map(|s| floor(action.clone(), &s)).collect();
        assert_eq!(actual, expected, "{}", describe(&action));
    }
}

/// `Debug` hides characters, so test failures need their own description.
fn describe(action: &Action) -> String {
    match action {
        Action::TypeText { text } => format!("type {:?}", text.expose()),
        Action::Press(combo) => match combo.key {
            Key::Char(c) => format!("press {c:?} with {:?}", combo.modifiers),
            key => format!("press {key:?} with {:?}", combo.modifiers),
        },
        other => format!("{other:?}"),
    }
}

#[test]
fn a_password_field_wins_when_two_elements_claim_the_focus() {
    let screen = snapshot(vec![
        focused(password(element(1, Role::Edit, "Password"))),
        focused(element(2, Role::Edit, "Search")),
    ]);
    assert_eq!(floor(type_text("x"), &screen), Risk::Refuse);
}

#[test]
fn rules_for_the_window() {
    let good = snapshot(vec![element(1, Role::Button, "File")]);
    assert_eq!(floor(click(1), &good), Risk::Normal);

    for integrity in [Integrity::Elevated, Integrity::Unknown] {
        let mut screen = good.clone();
        screen.window.integrity = integrity;
        assert_eq!(floor(click(1), &screen), Risk::Refuse);
    }

    let mut other_app = good.clone();
    other_app.window.app = AppId::new("bank.exe");
    assert_eq!(floor(click(1), &other_app), Risk::Refuse);

    let mut upper_case = good.clone();
    upper_case.window.app = AppId::new("NOTEPAD.EXE");
    assert_eq!(floor(click(1), &upper_case), Risk::Normal);

    let mut newer = good;
    newer.id = SnapshotId(2);
    assert_eq!(floor(click(1), &newer), Risk::Refuse);
}

#[test]
fn the_classifier_can_be_stricter_but_not_weaker() {
    let screen = snapshot(vec![element(1, Role::Button, "File")]);
    let secret = snapshot(vec![focused(password(element(1, Role::Edit, "Password")))]);
    for (classifier, expected) in [
        (Risk::Low, [Risk::Normal, Risk::Confirm, Risk::Refuse]),
        (Risk::Confirm, [Risk::Confirm, Risk::Confirm, Risk::Refuse]),
        (Risk::Refuse, [Risk::Refuse; 3]),
    ] {
        let gate = gate(&StopToken::new(), Always(classifier));
        let actual = [
            (click(1), &screen),
            (press("Delete"), &screen),
            (click(1), &secret),
        ]
        .map(|(action, screen)| risk_of(&review(&gate, action, screen)));
        assert_eq!(actual, expected, "classifier says {classifier:?}");
    }
}

#[test]
fn a_question_waits_until_the_model_has_finished() {
    let screen = snapshot(vec![element(1, Role::Button, "File")]);
    let gate = gate(&StopToken::new(), Permissive);
    let early = |action| {
        gate.review(
            propose(action),
            &screen,
            ResponseState::Streaming,
            Instant::now(),
        )
    };
    assert!(matches!(early(click(1)), Verdict::Allowed(_)));
    assert!(matches!(early(press("Delete")), Verdict::WaitForResponse));
}

fn pending(gate: &Gate, now: Instant) -> PendingApproval {
    let screen = snapshot(vec![element(2, Role::Button, "File")]);
    let delete = propose(press("Delete"));
    match gate.review(delete, &screen, ResponseState::Complete, now) {
        Verdict::NeedsApproval(pending) => pending,
        other => panic!("expected a question, got {other:?}"),
    }
}

#[test]
fn opening_needs_no_window_but_a_live_task() {
    let token = StopToken::new();
    let gate = gate(&token, Permissive);
    let open = || {
        let page = WebAddress::parse("example.com").expect("a web page");
        gate.review_open(Open::Web(page), ResponseState::Complete, Instant::now())
    };
    let Verdict::Allowed(action) = open() else {
        panic!("expected permission");
    };
    let started = action.begin(Instant::now()).expect("live");
    assert!(started.snapshot().is_none() && started.window().is_none());
    token.stop();
    assert!(started.next_batch().is_err());
    assert!(matches!(open(), Verdict::Refused(_)));
}

#[test]
fn approval_and_start_have_time_limits() {
    let gate = gate(&StopToken::new(), Permissive);
    let now = Instant::now();
    let late = Duration::from_millis(1);

    let too_late = pending(&gate, now).approve(ConfirmedBy::Click, now + APPROVAL_WINDOW + late);
    assert_eq!(too_late.err(), Some(NotLive::Expired));

    let answered = now + APPROVAL_WINDOW;
    let approve = || {
        pending(&gate, now)
            .approve(ConfirmedBy::KeyPress, answered)
            .expect("in time")
    };
    let started = approve().begin(answered + START_WINDOW).expect("in time");
    assert_eq!(started.confirmed_by(), Some(ConfirmedBy::KeyPress));
    assert_eq!(
        approve().begin(answered + START_WINDOW + late).err(),
        Some(NotLive::Expired)
    );
}

#[test]
fn a_stop_beats_every_stage() {
    let token = StopToken::new();
    let screen = snapshot(vec![element(1, Role::Button, "File")]);
    let now = Instant::now();

    // Waiting for an answer, authorised, and already running.
    let gate = gate(&token, Permissive);
    let waiting = pending(&gate, now);
    let Verdict::Allowed(authorised) = review(&gate, click(1), &screen) else {
        panic!("expected permission");
    };
    let Verdict::Allowed(other) = review(&gate, click(1), &screen) else {
        panic!("expected permission");
    };
    let running = other.begin(now).expect("live");
    assert!(running.next_batch().is_ok());

    assert!(token.stop());

    assert_eq!(
        waiting.approve(ConfirmedBy::Click, now).err(),
        Some(NotLive::Stopped)
    );
    assert_eq!(authorised.begin(now).err(), Some(NotLive::Stopped));
    assert_eq!(running.next_batch(), Err(NotLive::Stopped));
    // The model may still be answering. Its next action must not get through.
    assert!(matches!(
        review(&gate, click(1), &screen),
        Verdict::Refused(_)
    ));
}

#[test]
fn the_stop_key_is_only_taken_while_working() {
    let token = StopToken::new();
    assert!(!token.is_working());
    assert!(!token.stop(), "idle: Ctrl+C must stay copy");

    let run = token.begin_run().expect("idle");
    assert!(token.is_working());
    assert!(token.begin_run().is_none(), "one task at a time");
    assert!(token.stop());
    assert!(!token.stop(), "the second press is copy again");
    assert!(!run.is_live());

    // Dropping the stopped run must not end the next one.
    let next = token.begin_run().expect("idle again");
    drop(run);
    assert!(next.is_live());
    drop(next);
    assert!(!token.is_working());
}

#[test]
fn private_text_never_appears_in_debug_output() {
    let gate = gate(&StopToken::new(), Permissive);
    let mut screen = snapshot(vec![focused(element(1, Role::Edit, "SECRET-name"))]);
    screen.window.title = PrivateText::new("SECRET-title");
    let typed = review(&gate, type_text("SECRET-typed"), &screen);
    let asked = review(&gate, press("Delete"), &screen);
    assert!(matches!(typed, Verdict::Allowed(_)));
    assert!(matches!(asked, Verdict::NeedsApproval(_)));
    let output = format!("{typed:?} {asked:?} {screen:?} {gate:?}");
    assert!(output.contains("[private]"));
    assert!(!output.contains("SECRET"));
    assert!(!format!("{:?}", press("§")).contains('§'));
}

#[test]
fn nothing_runs_after_stop_returns() {
    for _ in 0..200 {
        let token = StopToken::new();
        let gate = gate(&token, Permissive);
        let screen = snapshot(vec![element(1, Role::Button, "File")]);
        let Verdict::Allowed(action) = review(&gate, click(1), &screen) else {
            panic!("expected permission");
        };
        let running = action.begin(Instant::now()).expect("live");
        let stopped = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                loop {
                    let after_stop = stopped.load(std::sync::atomic::Ordering::SeqCst);
                    let batch = running.next_batch();
                    assert!(!(after_stop && batch.is_ok()), "ran after the stop");
                    if batch.is_err() {
                        break;
                    }
                }
            });
            token.stop();
            stopped.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    }
}

/// Every app is allowed, unless there is a list.
#[test]
fn without_a_list_every_app_is_allowed() {
    let mut apps = Apps::Every;
    apps.add(AppId::new("a.exe"));
    assert_eq!(apps, Apps::Every);
    assert!(apps.has(&AppId::new("anything.exe")));

    let mut only = Apps::from(vec![AppId::new("a.exe")]);
    assert!(!only.has(&AppId::new("b.exe")));
    only.add(AppId::new("b.exe"));
    assert!(only.has(&AppId::new("b.exe")));
}

fn placed(mut element: Element, left: i32, width: u32) -> Element {
    element.bounds = ScreenRect {
        left,
        top: 0,
        width,
        height: 100,
    };
    element
}

const fn on(x: i32) -> ScreenPoint {
    ScreenPoint { x, y: 50 }
}

fn click_at(x: i32) -> Action {
    Action::ClickAt {
        spot: on(x).into(),
        click: Click::Single,
    }
}

fn stroke(path: Vec<ScreenPoint>) -> Action {
    Action::Stroke {
        path,
        button: Button::Left,
        label: None,
    }
}

/// A place in a picture is judged by what lies there.
#[test]
fn a_click_on_a_place_cannot_reach_a_password_field() {
    let screen = snapshot(vec![
        placed(element(1, Role::Other, "A form"), 0, 1000),
        placed(password(element(2, Role::Edit, "Password")), 100, 100),
        placed(element(3, Role::Button, "OK"), 300, 100),
        placed(element(4, Role::Button, ""), 500, 100),
    ]);
    assert_eq!(floor(click_at(150), &screen), Risk::Refuse);
    let to_and_from = [vec![on(350), on(150)], vec![on(150), on(350)]];
    for path in to_and_from {
        assert_eq!(floor(stroke(path), &screen), Risk::Refuse);
    }
    let gate = gate(&StopToken::new(), Permissive);
    let Verdict::Allowed(action) = review(&gate, click_at(350), &screen) else {
        panic!("an ordinary click");
    };
    let action = action.begin(Instant::now()).expect("in time");
    let name = action.target().map(|e| e.name.expose());
    assert_eq!(name, Some("OK"), "the button wins over what is around it");
    // Nothing is known there, such as in a game.
    let labelled = |label: &str| Action::ClickAt {
        spot: Spot {
            point: on(5000),
            label: Some(PrivateText::new(label)),
        },
        click: Click::Single,
    };
    assert_eq!(floor(labelled("Play"), &screen), Risk::Normal);
    // Then the AI has to say what it sees.
    assert_eq!(floor(click_at(5000), &screen), Risk::Refuse);
    assert_eq!(floor(labelled(" "), &screen), Risk::Refuse);
    assert_eq!(floor(click_at(50), &screen), Risk::Refuse);
    // An icon without a name could be a bin.
    assert_eq!(floor(click_at(550), &screen), Risk::Refuse);
}

fn beat(keys: &[Key], millis: u64) -> Beat {
    Beat {
        keys: keys.to_vec(),
        time: Duration::from_millis(millis),
        ..Beat::default()
    }
}

#[test]
fn sequences_and_reflexes_have_limits() {
    let screen = snapshot(vec![focused(element(1, Role::Other, "Game"))]);
    let secret = snapshot(vec![focused(password(element(1, Role::Edit, "Password")))]);
    let (w, d) = (Key::Char('w'), Key::Char('d'));
    let turn = Beat {
        turn: (300, 0),
        ..beat(&[], 50)
    };
    let fire = Beat {
        button: Some(Button::Left),
        ..beat(&[], 50)
    };
    let far = Beat {
        turn: (9000, 0),
        ..beat(&[], 50)
    };
    for (at, beats, expected) in [
        (None, vec![beat(&[w, d], 10_000)], Risk::Normal),
        (
            None,
            vec![beat(&[w], 500), turn.clone(), fire.clone()],
            Risk::Normal,
        ),
        (
            None,
            vec![beat(&[w], 500), beat(&[Key::Delete], 50)],
            Risk::Confirm,
        ),
        (None, vec![beat(&[w], 6_000); 2], Risk::Refuse),
        (None, vec![beat(&[w], 0)], Risk::Refuse),
        (None, vec![beat(&[w; 5], 50)], Risk::Refuse),
        (None, vec![beat(&[w], 1); 61], Risk::Refuse),
        (None, vec![far], Risk::Refuse),
        (None, Vec::new(), Risk::Refuse),
        (Some("Cannon"), vec![fire.clone()], Risk::Normal),
        (
            Some("Cannon"),
            vec![fire.clone(), beat(&[w], 50)],
            Risk::Refuse,
        ),
        (Some("Cannon"), vec![fire.clone(), turn], Risk::Refuse),
        (Some("Cannon"), vec![beat(&[], 50)], Risk::Refuse),
        (Some(""), vec![fire], Risk::Refuse),
    ] {
        let at = at.map(|label| Spot {
            point: on(5000),
            label: Some(PrivateText::new(label)),
        });
        let reply = Play { at, beats };
        let react = |time| Action::React {
            area: ScreenRect {
                left: 0,
                top: 0,
                width: 10,
                height: 10,
            },
            when: Sight::Changes,
            reply: reply.clone(),
            time: Duration::from_secs(time),
            once: false,
        };
        assert_eq!(floor(react(60), &screen), expected, "{reply:?}");
        assert_eq!(floor(react(61), &screen), Risk::Refuse);
        let is_typing = reply.uses_keys();
        let play = Action::Play(reply);
        assert_eq!(floor(play.clone(), &screen), expected);
        if is_typing {
            assert_eq!(floor(play, &secret), Risk::Refuse);
        }
    }
}

#[test]
fn a_place_in_a_smaller_picture_is_the_right_place_on_the_screen() {
    let view = View {
        app: AppId::new("a.exe"),
        area: ScreenRect {
            left: -1000,
            top: 20,
            width: 2000,
            height: 1000,
        },
        width: 1000,
        height: 500,
    };
    assert_eq!(view.on_screen(0, 0), Some(ScreenPoint { x: -999, y: 21 }));
    assert_eq!(
        view.on_screen(999, 499),
        Some(ScreenPoint { x: 999, y: 1019 })
    );
    assert_eq!(view.on_screen(1000, 0), None);
}

#[test]
fn a_script_needs_a_program_that_may_be_used() {
    let script = |code: &str| propose(Action::RunScript(PrivateText::new(code)));
    let gate = gate(&StopToken::new(), Permissive);
    let review = |code: &str, seen: &UiSnapshot| {
        gate.review(script(code), seen, ResponseState::Complete, Instant::now())
    };
    let seen = snapshot(Vec::new());
    assert!(matches!(review("1;\n\t2", &seen), Verdict::Allowed(_)));
    for code in ["", " \n ", "a\0b", "a\u{1b}b", &"x".repeat(20_001)] {
        assert!(matches!(review(code, &seen), Verdict::Refused(_)));
    }
    let mut elevated = seen.clone();
    elevated.window.integrity = Integrity::Elevated;
    assert!(matches!(review("1", &elevated), Verdict::Refused(_)));
    let mut other = seen;
    other.window.app = AppId::new("other.exe");
    assert!(matches!(review("1", &other), Verdict::Refused(_)));
}
