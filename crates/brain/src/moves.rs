//! The words for sequences and reflexes: `play`, `hold` and `react`.

use std::time::Duration;

use skymitt_core::{Beat, Button, Modifiers, PrivateText, Sight};

use crate::script::{parse_keys, parse_modifier, parse_point};

/// Long enough for a game that looks at the keys 30 times a second.
const TAP: Duration = Duration::from_millis(50);

/// A place in the picture, and what is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub at: (u32, u32),
    pub label: Option<PrivateText>,
}

/// A sequence whose place is still counted in the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Moves {
    pub at: Option<Named>,
    pub beats: Vec<Beat>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reflex {
    pub from: (u32, u32),
    pub to: (u32, u32),
    pub when: Sight,
    pub reply: Moves,
    pub time: Duration,
    pub once: bool,
}

/// Such as `at 300,200` or `at 300,200 = Play`.
pub(crate) fn named(text: &str) -> Option<Named> {
    let text = text.strip_prefix("at ")?;
    let (place, label) = match text.split_once('=') {
        Some((place, label)) => (place, Some(PrivateText::new(label.trim()))),
        None => (text, None),
    };
    let at = parse_point(place)?;
    Some(Named { at, label })
}

/// Such as `w 1; w+space 0.2; turn 300,0 0.5; left-mouse`.
pub(crate) fn play(text: &str) -> Option<Moves> {
    let text = text.trim();
    let (at, beats) = if text.starts_with("at ") {
        let (place, beats) = text.split_once(':')?;
        (Some(named(place)?), beats)
    } else {
        (None, text)
    };
    let beats = beats.trim().trim_end_matches(';').split(';');
    let beats = beats.map(beat).collect::<Option<_>>()?;
    Some(Moves { at, beats })
}

/// Such as `w+shift for 1.5`, or `left-mouse at 300,200 = Fire for 1`.
pub(crate) fn hold(text: &str) -> Option<Moves> {
    let (what, time) = text.rsplit_once(" for ")?;
    let (names, at) = match what.split_once(" at ") {
        Some((names, place)) => (names, Some(named(&format!("at {place}"))?)),
        None => (what, None),
    };
    let mut beat = held(names.trim())?;
    beat.time = seconds(time)?;
    let beats = vec![beat];
    Some(Moves { at, beats })
}

/// Such as `once for 20 when 250,300 to 270,320 changes: space`.
pub(crate) fn react(text: &str) -> Option<Reflex> {
    let (text, once) = match text.trim().strip_prefix("once ") {
        Some(rest) => (rest, true),
        None => (text.trim(), false),
    };
    let (time, rest) = text.strip_prefix("for ")?.split_once(" when ")?;
    let (condition, reply) = rest.split_once(':')?;
    let (from, rest) = condition.split_once(" to ")?;
    let mut words = rest.split_whitespace();
    let to = parse_point(words.next()?)?;
    let when = match (words.next()?, words.next()) {
        ("changes", None) => Sight::Changes,
        ("fills", None) => Sight::Fills,
        ("shows", Some(colour)) => Sight::Shows(parse_colour(colour)?),
        ("loses", Some(colour)) => Sight::Loses(parse_colour(colour)?),
        _ => return None,
    };
    if words.next().is_some() {
        return None;
    }
    Some(Reflex {
        from: parse_point(from)?,
        to,
        when,
        reply: play(reply)?,
        time: seconds(time)?,
        once,
    })
}

fn beat(text: &str) -> Option<Beat> {
    let mut words = text.split_whitespace().peekable();
    let mut beat = Beat::default();
    match *words.peek()? {
        "turn" => {}
        "wait" => {
            words.next();
        }
        names => {
            beat = held(names)?;
            words.next();
        }
    }
    if words.next_if_eq(&"turn").is_some() {
        let (x, y) = words.next()?.split_once(',')?;
        beat.turn = (x.parse().ok()?, y.parse().ok()?);
    }
    beat.time = words.next().map_or(Some(TAP), seconds)?;
    words.next().is_none().then_some(beat)
}

/// What is held together, such as `w+shift+left-mouse`.
fn held(names: &str) -> Option<Beat> {
    let (mut modifiers, mut keys, mut button) = (Modifiers::default(), Vec::new(), None);
    for name in names.split('+').map(str::trim) {
        let name = name.to_lowercase();
        let pressed = match name.as_str() {
            "left-mouse" => Some(Button::Left),
            "right-mouse" => Some(Button::Right),
            "middle-mouse" => Some(Button::Middle),
            _ => None,
        };
        if pressed.is_some() {
            if button.is_some() {
                return None;
            }
            button = pressed;
        } else if let Some(modifier) = parse_modifier(&name, &mut modifiers) {
            // In a game, Shift or Ctrl alone can be a key as well.
            *modifier = true;
        } else {
            keys.push(parse_keys(&name)?.key);
        }
    }
    Some(Beat {
        modifiers,
        keys,
        button,
        ..Beat::default()
    })
}

pub(crate) fn seconds(text: &str) -> Option<Duration> {
    Duration::try_from_secs_f32(text.trim().parse().ok()?).ok()
}

/// Such as `#1a2b3c`.
fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = number.to_be_bytes();
    Some([red, green, blue])
}

#[cfg(test)]
mod tests {
    use skymitt_core::Key;

    use super::*;

    #[test]
    fn reads_a_sequence() {
        let moves =
            play("w 1; w+space 0.2; w+left-mouse turn 300,-20 0.5; wait 0.3; 5;").expect("good");
        assert_eq!(moves.at, None);
        let [walk, jump, fire, wait, five] = &moves.beats[..] else {
            panic!("five beats");
        };
        assert_eq!(
            (&walk.keys[..], walk.time.as_millis()),
            (&[Key::Char('w')][..], 1000)
        );
        assert_eq!(jump.keys, [Key::Char('w'), Key::Space]);
        assert_eq!((fire.button, fire.turn), (Some(Button::Left), (300, -20)));
        assert_eq!(
            *wait,
            Beat {
                time: wait.time,
                ..Beat::default()
            }
        );
        assert_eq!((&five.keys[..], five.time), (&[Key::Char('5')][..], TAP));

        let moves = play("at 300,200 = Cannon: left-mouse; left-mouse").expect("good");
        let place = moves.at.expect("a place");
        assert_eq!(place.at, (300, 200));
        assert_eq!(place.label.expect("a label").expose(), "Cannon");
        assert_eq!(moves.beats.len(), 2);

        let moves = hold("right-mouse at 5,6 = Map for 2").expect("good");
        assert_eq!(moves.at.expect("a place").at, (5, 6));
        assert_eq!(moves.beats[0].button, Some(Button::Right));
    }

    #[test]
    fn reads_a_reflex() {
        let reflex = react("for 20 when 250,300 to 270,320 shows #1a2B3c: at 3,4 = Go: left-mouse")
            .expect("good");
        assert_eq!((reflex.from, reflex.to), ((250, 300), (270, 320)));
        assert_eq!(reflex.when, Sight::Shows([0x1a, 0x2b, 0x3c]));
        assert!(!reflex.once && reflex.reply.at.is_some());
        let reflex = react("once for 5 when 1,2 to 3,4 changes: space 0.1; down").expect("good");
        assert!(reflex.once);
        assert_eq!(reflex.reply.beats.len(), 2);
        let reflex = react("for 30 when 1,2 to 3,4 fills: space 0.2").expect("good");
        assert_eq!(reflex.when, Sight::Fills);
    }

    #[test]
    fn never_guesses() {
        for bad in [
            "",
            "w; ",
            "w -1",
            "w x",
            "turn 5",
            "w turn 1,2 3 4",
            "left-mouse+right-mouse",
            "at 1,2 left-mouse",
        ] {
            assert_eq!(play(&format!("{bad};;")), None, "{bad}");
        }
        for bad in [
            "when 1,2 to 3,4 changes: w",
            "for 5 when 1,2 changes: w",
            "for 5 when 1,2 to 3,4 shows: w",
            "for 5 when 1,2 to 3,4 shows red: w",
            "for 5 when 1,2 to 3,4 changes much: w",
            "for 5 when 1,2 to 3,4 changes",
        ] {
            assert_eq!(react(bad), None, "{bad}");
        }
    }
}
