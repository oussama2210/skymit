//! Judges a script before it runs inside a program.
//!
//! Like the word rules, this reads what the script says. It finds the usual ways
//! to hide a name, not every possible one.

use crate::kind::Kind;
use crate::words;

/// Names that lead out of the program, or run text that nobody has judged.
const OUTSIDE: &[&str] = &[
    "callsystem",
    "eval",
    "evalfile",
    "externalobject",
    "socket",
    "activexobject",
    "bridgetalk",
    "wscript",
    "createobject",
    "visual basic",
    "xmlhttprequest",
    "fromcharcode",
    "unescape",
    "decodeuri",
    "decodeuricomponent",
    "atob",
];

/// The same for names that only mean this in one place, without spaces and in
/// small letters.
const OUTSIDE_CALLS: &[&str] = &[
    ".system(",
    "[system]",
    ".execute(",
    "[execute]",
    "newfunction(",
    "#include",
    "@include",
];

/// "Dlt " is what Photoshop calls deleting inside.
const DELETE: &[&str] = &["dlt"];

pub(crate) fn kind(code: &str) -> Option<Kind> {
    let plain = without_escapes(code);
    let bare = without_comments(&plain);
    let is = |test: &dyn Fn(&str) -> bool| {
        [code, &plain, &bare]
            .iter()
            .any(|text| test(text) || test(&joined(text)))
    };
    if is(&leaves_the_program) {
        Some(Kind::Outside)
    } else if is(&|text| words::deletes(text) || words::contains_any(text, DELETE)) {
        Some(Kind::Delete)
    } else {
        None
    }
}

fn leaves_the_program(text: &str) -> bool {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    words::contains_any(text, OUTSIDE) || OUTSIDE_CALLS.iter().any(|call| compact.contains(call))
}

/// Puts a name together that was written in parts, as in `"re" + "move"`.
fn joined(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '+'))
        .collect()
}

/// Writes `\x72` and `\u0072` as the letter that they stand for.
fn without_escapes(code: &str) -> String {
    let mut plain = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(at) = rest.find('\\') {
        plain.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let length = match rest.chars().next() {
            Some('x') => 2,
            Some('u') => 4,
            _ => {
                plain.push('\\');
                continue;
            }
        };
        let letter = rest
            .get(1..=length)
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .and_then(char::from_u32);
        match letter {
            Some(letter) => {
                plain.push(letter);
                rest = &rest[length + 1..];
            }
            None => plain.push('\\'),
        }
    }
    plain.push_str(rest);
    plain
}

/// A comment can stand in the middle of a call. A text can look like a comment,
/// so this is only one more way to read the script.
fn without_comments(code: &str) -> String {
    let mut bare = String::with_capacity(code.len());
    let mut rest = code;
    while let Some((before, after)) = rest.split_once("/*") {
        bare.push_str(before);
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    bare.push_str(rest);
    bare
}
