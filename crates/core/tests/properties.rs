mod common;

use std::time::Instant;

use common::*;
use proptest::prelude::*;
use skymitt_core::*;

#[derive(Debug, Clone)]
enum Step {
    Begin,
    Stop,
    EndRun,
    Authorise,
    Ask,
    Approve(prop::sample::Index),
    Start(prop::sample::Index),
    Batch(prop::sample::Index),
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        3 => Just(Step::Begin),
        1 => Just(Step::Stop),
        1 => Just(Step::EndRun),
        3 => Just(Step::Authorise),
        3 => Just(Step::Ask),
        3 => any::<prop::sample::Index>().prop_map(Step::Approve),
        3 => any::<prop::sample::Index>().prop_map(Step::Start),
        3 => any::<prop::sample::Index>().prop_map(Step::Batch),
    ];
    prop::collection::vec(step, 1..80)
}

fn any_role() -> impl Strategy<Value = Role> {
    prop::sample::select(vec![
        Role::Button,
        Role::CheckBox,
        Role::ComboBox,
        Role::Document,
        Role::Edit,
        Role::Link,
        Role::ListItem,
        Role::MenuItem,
        Role::RadioButton,
        Role::Tab,
        Role::TreeItem,
        Role::Other,
    ])
}

fn any_action() -> impl Strategy<Value = Action> {
    let key = prop_oneof![
        any::<char>().prop_map(Key::Char),
        prop::sample::select(vec![
            Key::Enter,
            Key::Tab,
            Key::Escape,
            Key::Space,
            Key::Backspace,
            Key::Delete,
            Key::Home,
            Key::Down,
            Key::Function(4),
        ]),
    ];
    let modifiers =
        any::<(bool, bool, bool, bool)>().prop_map(|(ctrl, alt, shift, win)| Modifiers {
            ctrl,
            alt,
            shift,
            win,
        });
    prop_oneof![
        Just(click(1)),
        any::<String>().prop_map(|t| set_text(1, &t)),
        any::<String>().prop_map(|t| type_text(&t)),
        (modifiers, key).prop_map(|(modifiers, key)| Action::Press(KeyCombo { modifiers, key })),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    /// Whatever the order of events, a permission works only in the run that
    /// gave it, and only until that run is stopped or ends.
    #[test]
    fn a_permission_never_outlives_its_run(steps in steps()) {
        let token = StopToken::new();
        let screen = snapshot(vec![element(1, Role::Button, "File")]);
        let now = Instant::now();
        // The expected state, kept separately from the code under test.
        let mut run_number = 0_u32;
        let mut live = None;
        let mut gate_now: Option<(u32, Gate)> = None;
        let mut waiting = Vec::new();
        let mut authorised = Vec::new();
        let mut running = Vec::new();

        for step in steps {
            match step {
                Step::Begin => {
                    let run = token.begin_run();
                    prop_assert_eq!(run.is_some(), live.is_none());
                    if let Some(run) = run {
                        run_number += 1;
                        live = Some(run_number);
                        let gate = Gate::new(run, vec![AppId::new(APP)], Permissive);
                        gate_now = Some((run_number, gate));
                    }
                }
                Step::Stop => prop_assert_eq!(token.stop(), live.take().is_some()),
                Step::EndRun => {
                    gate_now = None;
                    live = None;
                }
                Step::Authorise | Step::Ask => {
                    let Some((run, gate)) = &gate_now else { continue };
                    let action = if matches!(step, Step::Authorise) {
                        click(1)
                    } else {
                        press("Delete")
                    };
                    match review(gate, action, &screen) {
                        Verdict::Allowed(a) => authorised.push((*run, a)),
                        Verdict::NeedsApproval(p) => waiting.push((*run, p)),
                        Verdict::Refused(_) => {
                            prop_assert_ne!(live, Some(*run));
                            continue;
                        }
                        Verdict::WaitForResponse => prop_assert!(false),
                    }
                    prop_assert_eq!(live, Some(*run));
                }
                Step::Approve(i) if !waiting.is_empty() => {
                    let (run, pending) = waiting.swap_remove(i.index(waiting.len()));
                    let result = pending.approve(ConfirmedBy::Click, now);
                    prop_assert_eq!(result.is_ok(), live == Some(run));
                    authorised.extend(result.ok().map(|a| (run, a)));
                }
                Step::Start(i) if !authorised.is_empty() => {
                    let (run, action) = authorised.swap_remove(i.index(authorised.len()));
                    let result = action.begin(now);
                    prop_assert_eq!(result.is_ok(), live == Some(run));
                    running.extend(result.ok().map(|a| (run, a)));
                }
                Step::Batch(i) if !running.is_empty() => {
                    let (run, action) = &running[i.index(running.len())];
                    prop_assert_eq!(action.next_batch().is_ok(), live == Some(*run));
                }
                Step::Approve(_) | Step::Start(_) | Step::Batch(_) => {}
            }
            prop_assert_eq!(token.is_working(), live.is_some());
        }
    }

    /// No action of any kind reaches a password field, whatever else is true.
    #[test]
    fn a_password_field_is_never_touched(action in any_action(), role in any_role(), name in any::<String>()) {
        let screen = snapshot(vec![focused(password(element(1, role, &name)))]);
        let gate = gate(&StopToken::new(), Permissive);
        prop_assert!(matches!(review(&gate, action, &screen), Verdict::Refused(_)));
    }

    /// The classifier can raise the risk but never lower it.
    #[test]
    fn the_floor_always_holds(action in any_action(), role in any_role(), name in ".{0,4}", has_focus: bool) {
        let mut target = element(1, role, &name);
        target.state.focused = has_focus;
        let screen = snapshot(vec![target]);
        let result = |level| {
            risk_of(&review(&gate(&StopToken::new(), Always(level)), action.clone(), &screen))
        };
        let floor = result(Risk::Low);
        for level in [Risk::Normal, Risk::Confirm, Risk::Refuse] {
            prop_assert_eq!(result(level), floor.max(level));
        }
    }
}
