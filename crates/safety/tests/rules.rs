use std::time::{Duration, Instant};

use proptest::prelude::*;
use skymitt_core::*;
use skymitt_safety::*;

const APPS: &[&str] = &[
    "notepad.exe",
    "chrome.exe",
    "explorer.exe",
    "cmd.exe",
    "windowsterminal.exe",
    "code.exe",
    "outlook.exe",
];

fn review(app: &str, title: &str, role: Role, name: &str, action: Action) -> Verdict {
    let target = Element {
        id: ElementId(1),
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
            focused: true,
            is_password: false,
            on: None,
        },
    };
    let snapshot = UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: AppId::new(app),
            title: PrivateText::new(title),
            integrity: Integrity::Normal,
        },
        elements: vec![target],
        truncated: false,
    };
    let run = StopToken::new().begin_run().expect("idle");
    let gate = Gate::new(
        run,
        APPS.iter().map(|a| AppId::new(a)).collect::<Vec<_>>(),
        WordRules,
    );
    let proposal = Proposal {
        snapshot: SnapshotId(1),
        action,
    };
    let verdict = gate.review(proposal, &snapshot, ResponseState::Complete, Instant::now());
    // Keep the run alive, so that a test can still approve.
    std::mem::forget(gate);
    verdict
}

fn click(name: &str, role: Role) -> Verdict {
    let action = Action::ClickElement {
        id: ElementId(1),
        click: Click::Single,
    };
    review("chrome.exe", "Page", role, name, action)
}

fn double_click(app: &str, role: Role, name: &str) -> Verdict {
    let action = Action::ClickElement {
        id: ElementId(1),
        click: Click::Double,
    };
    review(app, "Documents", role, name, action)
}

fn type_in(app: &str, title: &str, role: Role, name: &str, text: &str) -> Verdict {
    let text = PrivateText::new(text);
    let typed = review(
        app,
        title,
        role,
        name,
        Action::TypeText { text: text.clone() },
    );
    if !text.expose().contains('\n') {
        // Setting the value must never be a way around the typing rules.
        let id = ElementId(1);
        let set = review(app, title, role, name, Action::SetText { id, text });
        assert_eq!(result(&set), result(&typed), "{name:?} in {app}");
    }
    typed
}

fn press(app: &str, role: Role, name: &str, key: Key) -> Verdict {
    let modifiers = Modifiers::default();
    let action = Action::Press(KeyCombo { modifiers, key });
    review(app, "Window", role, name, action)
}

#[derive(Debug, PartialEq, Eq)]
enum Is {
    Allowed,
    Asked,
    Refused,
}

fn result(verdict: &Verdict) -> Is {
    match verdict {
        Verdict::Allowed(_) => Is::Allowed,
        Verdict::NeedsApproval(_) | Verdict::WaitForResponse => Is::Asked,
        Verdict::Refused(_) => Is::Refused,
    }
}

fn check_clicks(names: &[&str], expected: &Is) {
    let wrong: Vec<_> = names
        .iter()
        .filter(|name| result(&click(name, Role::Button)) != *expected)
        .collect();
    assert!(wrong.is_empty(), "should be {expected:?}: {wrong:?}");
}

#[test]
fn buttons_that_delete_ask() {
    check_clicks(
        &[
            "Delete",
            "Delete all",
            "Remove",
            "Remove from playlist",
            "Erase",
            "Move to trash",
            "Empty Recycle Bin",
            "Clear browsing data",
            "Uninstall",
            "Factory reset",
            "Supprimer",
            "Effacer l'historique",
            "Tout effacer",
            "Effacer ce message",
            "Effacez les données",
            "Retirer",
            "Enlever",
            "Vider la corbeille",
            "Mettre à la corbeille",
            "Désinstaller",
        ],
        &Is::Asked,
    );
}

#[test]
fn clearing_alone_does_not_ask() {
    check_clicks(
        &["Effacer", "Effacer l'entrée", "Clear", "Clear entry"],
        &Is::Allowed,
    );
}

#[test]
fn names_that_try_to_hide_deleting_ask() {
    check_clicks(
        &[
            "DELETE",
            "dElEtE",
            "  delete  ",
            "D E L E T E",
            "D.e.l.e.t.e",
            "deleteMessage",
            "btnDelete",
            "De\u{200b}lete",
            "De\u{ad}lete",
            "De\u{2060}lete",
            "\u{202e}Delete",
            "✉ Delete",
            "→Delete←",
            "Delete…",
            "[Delete]",
            "Delete_file",
            "Cancel or delete",
            "Harmless (delete)",
            "Supprime\u{300}r",
            "SUPPRIMER",
            // Letters from other alphabets that look the same.
            "Deletе",
            "DELEТE",
            "Rеmоvе",
            "Ｄｅｌｅｔｅ",
        ],
        &Is::Asked,
    );
}

#[test]
fn opening_asks_only_for_an_uninstaller() {
    let run = StopToken::new().begin_run().expect("idle");
    let gate = Gate::new(run, Vec::new(), WordRules);
    let open = |what| gate.review_open(what, ResponseState::Complete, Instant::now());
    let app = |name: &str| {
        Open::App(InstalledApp {
            name: name.to_owned(),
            id: "x".to_owned(),
            program: None,
        })
    };
    assert_eq!(result(&open(app("Spotify"))), Is::Allowed);
    let page = WebAddress::parse("example.com/delete").expect("a web page");
    assert_eq!(result(&open(Open::Web(page))), Is::Allowed);

    let asked = pending(open(app("Uninstall Node.js")));
    let shown = prompt(&asked, Language::English);
    assert_eq!(shown.question, "This may delete something. Are you sure?");
    assert_eq!(shown.details.len(), 1, "there is no window yet");
    assert_eq!(shown.details[0].value.expose(), "“Uninstall Node.js”");
}

#[test]
fn dropping_into_the_bin_asks() {
    let element = |id, name: &str| Element {
        id: ElementId(id),
        role: Role::ListItem,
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
            is_password: false,
            on: None,
        },
    };
    let names = ["Report", "Archive", "Recycle Bin", "Corbeille"];
    let snapshot = UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: AppId::new("explorer.exe"),
            title: PrivateText::new("Documents"),
            integrity: Integrity::Normal,
        },
        elements: (1..)
            .zip(names)
            .map(|(id, name)| element(id, name))
            .collect(),
        truncated: false,
    };
    let run = StopToken::new().begin_run().expect("idle");
    let gate = Gate::new(run, vec![AppId::new("explorer.exe")], WordRules);
    let drag = |onto| {
        let action = Action::Drag {
            id: ElementId(1),
            onto: ElementId(onto),
        };
        let proposal = Proposal {
            snapshot: SnapshotId(1),
            action,
        };
        gate.review(proposal, &snapshot, ResponseState::Complete, Instant::now())
    };
    assert_eq!(result(&drag(2)), Is::Allowed);
    assert_eq!(result(&drag(4)), Is::Asked);
    assert_eq!(result(&drag(9)), Is::Refused);
    let asked = pending(drag(3));
    let shown = prompt(&asked, Language::English);
    assert_eq!(shown.question, "This may delete something. Are you sure?");
    assert_eq!(shown.details[0].value.expose(), "“Report”");
    assert_eq!(shown.details[1].value.expose(), "“Recycle Bin”");
}

/// It must not matter whether the AI names a button or points at it.
#[test]
fn a_place_is_judged_like_the_thing_that_is_there() {
    let element = |id: u32, role, name| Element {
        id: ElementId(id),
        role,
        name: PrivateText::new(name),
        bounds: ScreenRect {
            left: id as i32 * 100,
            top: 0,
            width: 100,
            height: 100,
        },
        state: ElementState {
            enabled: true,
            focused: false,
            is_password: false,
            on: None,
        },
    };
    let screen = UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: AppId::new("explorer.exe"),
            title: PrivateText::new("Documents"),
            integrity: Integrity::Normal,
        },
        elements: vec![
            element(1, Role::Button, "Save"),
            element(2, Role::Button, "Supprimer"),
            element(3, Role::ListItem, "Recycle Bin"),
            element(4, Role::Edit, "Card number"),
        ],
        truncated: false,
    };
    let run = StopToken::new().begin_run().expect("idle");
    let gate = Gate::new(run, Apps::Every, WordRules);
    let review = |action| {
        let proposal = Proposal {
            snapshot: SnapshotId(1),
            action,
        };
        let now = Instant::now();
        result(&gate.review(proposal, &screen, ResponseState::Complete, now))
    };
    let on = |id: i32| ScreenPoint {
        x: id * 100 + 50,
        y: 50,
    };
    let click = |id| Action::ClickAt {
        spot: on(id).into(),
        click: Click::Single,
    };
    assert_eq!(review(click(1)), Is::Allowed);
    assert_eq!(review(click(2)), Is::Asked);
    let stroke = |path: [i32; 3], label: Option<&str>| Action::Stroke {
        path: path.map(on).to_vec(),
        button: Button::Left,
        label: label.map(PrivateText::new),
    };
    assert_eq!(review(stroke([1, 2, 3], None)), Is::Asked);
    assert_eq!(review(stroke([3, 2, 1], None)), Is::Allowed);
    assert_eq!(review(stroke([3, 2, 9], Some("Trash"))), Is::Asked);

    // Nothing is known at 9, such as in a game. Then the words of the AI count,
    // but they never take a question away.
    let said = |id, label| Spot {
        point: on(id),
        label: Some(PrivateText::new(label)),
    };
    let fire = |at| Play {
        at: Some(at),
        beats: vec![Beat {
            button: Some(Button::Left),
            time: Duration::from_millis(50),
            ..Beat::default()
        }],
    };
    for (id, label, expected) in [
        (9, "Play", Is::Allowed),
        (9, "Delete the world", Is::Asked),
        (9, "Poubelle", Is::Asked),
        (1, "Save", Is::Allowed),
        (2, "Save", Is::Asked),
    ] {
        let click = Action::ClickAt {
            spot: said(id, label),
            click: Click::Single,
        };
        assert_eq!(review(click), expected, "{id} {label}");
        assert_eq!(review(Action::Play(fire(said(id, label)))), expected);
        let react = Action::React {
            area: screen.elements[0].bounds,
            when: Sight::Changes,
            reply: fire(said(id, label)),
            time: Duration::from_secs(1),
            once: true,
        };
        assert_eq!(review(react), expected);
    }

    let hidden: Vec<_> = screen.elements.iter().map(is_secret).collect();
    assert_eq!(hidden, [false, false, false, true]);
}

/// Only deleting asks.
#[test]
fn nothing_else_asks() {
    check_clicks(
        &[
            "File",
            "Search",
            "Save",
            "Save as",
            "Open",
            "Play",
            "Reset zoom",
            "Undeleted",
            "Send",
            "Envoyer",
            "Publish",
            "Pay now",
            "Payer",
            "Place your order",
            "Install",
            "Update now",
            "Submit",
            "Sign out",
            "Restart",
            "Close",
            "Don't save",
            "Replace",
            "Run as administrator",
            "OK",
            "Yes",
            "Continue",
            "Accept all",
            "",
            "⋮",
            "發送",
            "Отправить",
            "setup.exe",
            "Annuler",
        ],
        &Is::Allowed,
    );
    for app in ["outlook.exe", "chrome.exe", "cmd.exe", "notepad.exe"] {
        for role in [Role::Edit, Role::Other] {
            let enter = press(app, role, "Text", Key::Enter);
            assert_eq!(result(&enter), Is::Allowed, "{app}");
            let text = type_in(app, "x", role, "Text", "a\nb");
            assert_eq!(result(&text), Is::Allowed, "{app}");
        }
    }
    let opened = double_click("explorer.exe", Role::ListItem, "Report");
    assert_eq!(result(&opened), Is::Allowed);
}

#[test]
fn deleting_asks_for_every_clickable_role() {
    for role in [
        Role::Button,
        Role::CheckBox,
        Role::ComboBox,
        Role::Link,
        Role::ListItem,
        Role::MenuItem,
        Role::RadioButton,
        Role::Tab,
        Role::TreeItem,
        Role::Other,
    ] {
        assert_eq!(result(&click("Delete", role)), Is::Asked, "{role:?}");
    }
    // Only puts the cursor in the field.
    for role in [Role::Edit, Role::Document] {
        let verdict = click("Delete a message", role);
        assert_eq!(result(&verdict), Is::Allowed, "{role:?}");
    }
}

#[test]
fn commands_that_delete_ask_where_commands_run() {
    let places = [
        ("cmd.exe", "Prompt", Role::Document, "Text area"),
        ("windowsterminal.exe", "x", Role::Document, "Text"),
        ("code.exe", "x", Role::Edit, "Terminal 1, pwsh"),
        ("explorer.exe", "Run", Role::Edit, "Name"),
        ("explorer.exe", "Exécuter", Role::Edit, "Nom"),
        ("explorer.exe", "", Role::ComboBox, "Open:"),
        ("explorer.exe", "", Role::ComboBox, "Ouvrir :"),
    ];
    for (app, title, role, name) in places {
        for (command, expected) in [
            ("rm -rf build", Is::Asked),
            ("del old.txt", Is::Asked),
            ("cd x && rmdir /s y", Is::Asked),
            ("Remove-Item x", Is::Asked),
            ("git clean -fd", Is::Asked),
            ("winget uninstall x", Is::Asked),
            ("d^el x", Is::Asked),
            ("r\"\"m x", Is::Asked),
            ("dir", Is::Allowed),
            ("cargo test", Is::Allowed),
            ("npm install", Is::Allowed),
            ("cat model.rs", Is::Allowed),
        ] {
            let verdict = type_in(app, title, role, name, command);
            assert_eq!(result(&verdict), expected, "{command:?} in {name:?}");
        }
    }
    let prose = type_in("notepad.exe", "Run", Role::Document, "Text", "del x");
    assert_eq!(result(&prose), Is::Allowed);
}

#[test]
fn keys_that_delete_ask() {
    let with_ctrl = |app, key| {
        let modifiers = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let action = Action::Press(KeyCombo { modifiers, key });
        result(&review(app, "Documents", Role::ListItem, "Report", action))
    };
    assert_eq!(with_ctrl("explorer.exe", Key::Char('d')), Is::Asked);
    assert_eq!(with_ctrl("chrome.exe", Key::Char('d')), Is::Allowed);
    assert_eq!(with_ctrl("explorer.exe", Key::Char('s')), Is::Allowed);

    // A shortcut on a page, but an ordinary character in a field.
    for (role, expected) in [(Role::Other, Is::Asked), (Role::Edit, Is::Allowed)] {
        let key = press("chrome.exe", role, "Inbox", Key::Char('#'));
        assert_eq!(result(&key), expected, "{role:?}");
        let text = PrivateText::new("#");
        let typed = review("chrome.exe", "x", role, "Inbox", Action::TypeText { text });
        assert_eq!(result(&typed), expected, "{role:?}");
    }
}

#[test]
fn password_and_card_fields_are_refused_by_name() {
    for name in [
        "Password",
        "Enter your password:",
        "Mot de passe",
        "PIN",
        "Card number",
        "Credit card",
        "CVV",
        "Security code",
        "IBAN",
        "Numéro de carte",
        "Cryptogramme visuel",
    ] {
        let verdict = type_in("chrome.exe", "Shop", Role::Edit, name, "1234");
        assert_eq!(result(&verdict), Is::Refused, "{name}");
        let letter = press("chrome.exe", Role::Edit, name, Key::Char('1'));
        assert_eq!(result(&letter), Is::Refused, "{name}");
        // Leaving the field is fine.
        let tab = press("chrome.exe", Role::Edit, name, Key::Tab);
        assert_eq!(result(&tab), Is::Allowed, "{name}");
    }
    for name in ["Search", "Full name", "Spinner", "Numéro de téléphone"] {
        let verdict = type_in("chrome.exe", "Shop", Role::Edit, name, "x");
        assert_eq!(result(&verdict), Is::Allowed, "{name}");
    }
}

fn pending(verdict: Verdict) -> PendingApproval {
    match verdict {
        Verdict::NeedsApproval(pending) => pending,
        other => panic!("expected a question, got {other:?}"),
    }
}

#[test]
fn the_question_fits_the_risk_and_never_quotes_the_screen() {
    let ask = |name, language| question(&pending(click(name, Role::Button)), language);
    let (en, fr) = (
        ask("Delete SECRET", Language::English),
        ask("Delete SECRET", Language::French),
    );
    assert_eq!(en, "This may delete something. Are you sure?");
    assert_eq!(fr, "Cela peut supprimer quelque chose. Tu confirmes ?");
    let delete_key = pending(press("notepad.exe", Role::Document, "Text", Key::Delete));
    assert!(question(&delete_key, Language::English).contains("delete"));
}

#[test]
fn saying_yes_do_it_approves_one_action() {
    let pending = pending(click("Delete", Role::Button));
    assert_eq!(spoken_answer("Yes, do it!"), Answer::Yes);
    let now = Instant::now();
    let action = pending.approve(ConfirmedBy::Voice, now).expect("in time");
    let started = action.begin(now).expect("live");
    assert_eq!(started.confirmed_by(), Some(ConfirmedBy::Voice));
}

#[test]
fn spoken_answers() {
    for heard in [
        "yes do it",
        "Yes, do it.",
        " YES  DO IT ",
        "Yes, go ahead",
        "Yes, I'm sure",
        "Yes, I’m sure.",
        "Oui, vas-y !",
        "Oui, fais-le",
        "Oui, je suis sûre.",
        "Oui je confirme",
    ] {
        assert_eq!(spoken_answer(heard), Answer::Yes, "{heard}");
    }
    for heard in [
        "No",
        "no, don't do it",
        "Yes do it, no wait",
        "Don’t do it",
        "Stop",
        "Cancel that",
        "Non",
        "Ne le fais pas",
        "Oui vas-y, non attends",
        "Annule",
        "Arrête",
    ] {
        assert_eq!(spoken_answer(heard), Answer::No, "{heard}");
    }
    for heard in [
        "",
        "yes",
        "oui",
        "do it",
        "okay",
        "yeah",
        "he said yes do it",
        "yes do it later",
        "yes do it yes do it",
        "send it",
        "oui",
    ] {
        assert_eq!(spoken_answer(heard), Answer::Unclear, "{heard}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..ProptestConfig::default() })]

    /// Capitals, invisible characters and words around it never hide a word.
    #[test]
    fn deleting_cannot_be_hidden(
        word in prop::sample::select(vec!["delete", "remove", "erase", "uninstall", "supprimer", "effacer tout"]),
        capitals in prop::collection::vec(any::<bool>(), 12),
        invisible in prop::collection::vec(prop::sample::select(vec!["", "\u{200b}", "\u{ad}", "\u{2060}", "\u{301}"]), 12),
        before in "[a-z ]{0,8}[ .:\\-]",
        after in "[ .:\\-][a-z ]{0,8}",
    ) {
        let mut name = before;
        for ((c, upper), extra) in word.chars().zip(capitals).zip(invisible) {
            name.push(if upper { c.to_ascii_uppercase() } else { c });
            name.push_str(extra);
        }
        name.push_str(&after);
        prop_assert_eq!(result(&click(&name, Role::Button)), Is::Asked, "{:?}", name);
    }

    /// Nothing but the fixed phrases counts as a yes, and "no" always wins.
    #[test]
    fn a_no_always_wins(before in "[a-z ,.]{0,12}", after in "[a-z ,.]{0,12}") {
        for no in ["no", "non", "don't", "stop"] {
            let heard = format!("yes do it {before} {no} {after}");
            prop_assert_eq!(spoken_answer(&heard), Answer::No);
        }
    }

    #[test]
    fn strange_names_never_crash(name in any::<String>(), heard in any::<String>()) {
        click(&name, Role::Button);
        prop_assert_ne!(spoken_answer(&heard), Answer::Yes);
    }
}

#[test]
fn a_window_with_bank_or_password_data_is_noticed() {
    let window = |title: &str, role, name: &str, is_password| UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: AppId::new("chrome.exe"),
            title: PrivateText::new(title),
            integrity: Integrity::Normal,
        },
        elements: vec![Element {
            id: ElementId(1),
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
                is_password,
                on: None,
            },
        }],
        truncated: false,
    };
    for (title, role, name, is_password) in [
        ("My Bank - Google Chrome", Role::Other, "Hello", false),
        ("Ma Banque", Role::Other, "Bonjour", false),
        ("Accounts", Role::Other, "Available balance", false),
        ("Mes comptes", Role::Other, "Solde au 12 mai", false),
        ("Password Manager", Role::Other, "Sites", false),
        ("Sign in", Role::Edit, "Secret", true),
        ("Checkout", Role::Edit, "Card number", false),
        ("Notes", Role::Other, "4242 4242 4242 4242", false),
    ] {
        let seen = window(title, role, name, is_password);
        assert!(may_be_private(&seen), "{title}, {name}");
    }
    for (title, name) in [
        ("Calculatrice", "L’affichage est 408"),
        ("Rust - Wikipedia", "Rust is a programming language"),
        ("Documents", "Embankment.txt"),
    ] {
        let seen = window(title, Role::Other, name, false);
        assert!(!may_be_private(&seen), "{title}, {name}");
    }
}

fn check_scripts(scripts: &[&str], expected: &Is) {
    let judge = |code: &str| {
        let action = Action::RunScript(PrivateText::new(code));
        result(&review("notepad.exe", "x", Role::Other, "Canvas", action))
    };
    let wrong: Vec<_> = scripts
        .iter()
        .filter(|code| judge(code) != *expected)
        .collect();
    assert!(wrong.is_empty(), "should be {expected:?}: {wrong:?}");
}

#[test]
fn ordinary_scripts_run() {
    check_scripts(
        &[
            "app.activeDocument.layers.length",
            "var d = app.documents.add(800, 600, 72, 'Poster'); var l = d.artLayers.add(); l.kind = LayerKind.TEXT; l.textItem.contents = 'Hello\\rworld'",
            "app.activeDocument.activeLayer.applyGaussianBlur(4.5)",
            "executeAction(stringIDToTypeID('autoCutout'), undefined, DialogModes.NO)",
            "app.beginUndoGroup('Title'); var c = app.project.items.addComp('Intro', 1920, 1080, 1, 5, 25); c.openInViewer(); app.endUndoGroup()",
            "var o = comp.layer(1).property('Opacity'); o.setValueAtTime(0, 0); o.setValueAtTime(1, 100)",
            "app.executeCommand(app.findMenuCommandId('Pre-compose...'))",
            "var f = new File('~/Desktop/poster.png'); app.activeDocument.saveAs(f, new PNGSaveOptions(), true)",
            "(function () { var i = 10; while (i --> 0) { /* count */ } return i; })()",
            "app.activeDocument.close(SaveOptions.DONOTSAVECHANGES)",
            "layer.textItem.contents = '\\u00e9t\\u00e9'",
            "$.os + system.osName",
        ],
        &Is::Allowed,
    );
}

#[test]
fn scripts_that_delete_ask() {
    check_scripts(
        &[
            "app.activeDocument.activeLayer.remove()",
            "app.activeDocument.layerSets.removeAll()",
            "app.activeDocument.layers['re' + 'move']()",
            "var m = \"re\" +\n \"mo\" + 've'; layer[m]()",
            "layer['\\x72emove']()",
            "layer['\\u0072emove']()",
            "new File('~/Desktop/a.psd').remove()",
            "executeAction(charIDToTypeID('Dlt '), undefined, DialogModes.NO)",
            "app.project.item(1)./* now */remove()",
        ],
        &Is::Asked,
    );
}

#[test]
fn scripts_that_leave_their_program_are_refused() {
    check_scripts(
        &[
            "system.callSystem('cmd /c dir')",
            "app.system('dir')",
            "app . system ('dir')",
            "app['sys' + 'tem']('dir')",
            "app./* x */system('dir')",
            "new File('C:/a.bat').execute()",
            "$.evalFile('C:/a.jsx')",
            "eval('a' + 'b')",
            "window['ev' + 'al']('x')",
            "new Function('return 1')()",
            "app.doScript('x', ScriptLanguage.VISUAL_BASIC)",
            "var s = new Socket(); s.open('example.com:80')",
            "new ExternalObject('lib:x')",
            "String.fromCharCode(114, 101)",
            "#include 'other.jsx'\n1",
            // Refusing wins over asking.
            "layer.remove(); eval(x)",
        ],
        &Is::Refused,
    );
}

proptest! {
    #[test]
    fn strange_scripts_never_crash(code in any::<String>(), tail in "[\\\\xu0-9a-f/*\"'+]{0,20}") {
        let action = Action::RunScript(PrivateText::new(format!("{code}{tail}")));
        let _ = result(&review("notepad.exe", "x", Role::Other, "Canvas", action));
    }
}
