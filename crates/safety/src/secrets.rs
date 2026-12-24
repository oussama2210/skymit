//! Finds secrets that an app shows as ordinary text, so that neither a picture
//! nor a list of what is on the screen gives them to an AI.
//!
//! Card and bank account numbers have check digits, so they are hardly ever
//! mistaken for something else. A password can only be recognised by the words
//! in front of it.

/// Written without accents, in small letters.
const BEFORE_A_SECRET: &[&str] = &[
    "password",
    "passcode",
    "passphrase",
    "mot de passe",
    "code secret",
    "pin",
    "cvv",
    "cvc",
    "security code",
    "verification code",
    "one-time code",
    "recovery code",
    "code de verification",
    "code de securite",
    "code de recuperation",
];

/// Whether this text itself shows a password, a code, a card number or a bank
/// account number. The name of a password field does not count.
pub fn shows_secret(text: &str) -> bool {
    has_number(text) || has_password(text)
}

fn has_number(text: &str) -> bool {
    // Only these can be inside such a number.
    let is_part =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '\u{a0}' | '\u{202f}');
    text.split(|c| !is_part(c)).any(|piece| {
        let words: Vec<&str> = piece
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        (0..words.len()).any(|start| {
            let mut number = String::new();
            words[start..].iter().any(|word| {
                number.push_str(word);
                is_card(&number) || is_account(&number)
            })
        })
    })
}

/// The check that all bank cards use (Luhn).
fn is_card(number: &str) -> bool {
    if !(13..=19).contains(&number.len())
        || !number.bytes().all(|c| c.is_ascii_digit())
        || number.starts_with('0')
    {
        return false;
    }
    let sum: u32 = number
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, digit)| {
            let digit = u32::from(digit - b'0') * if i % 2 == 1 { 2 } else { 1 };
            digit / 10 + digit % 10
        })
        .sum();
    sum.is_multiple_of(10)
}

/// The check of an international bank account number (IBAN).
fn is_account(number: &str) -> bool {
    let bytes = number.as_bytes();
    if !(15..=34).contains(&bytes.len())
        || !bytes[..2].iter().all(u8::is_ascii_uppercase)
        || !bytes[2..4].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let rest = bytes[4..].iter().chain(&bytes[..4]).fold(0_u32, |rest, c| {
        let value = char::from(*c).to_digit(36).unwrap_or(0);
        (rest * if value < 10 { 10 } else { 100 } + value) % 97
    });
    rest == 1
}

/// Such as "Password: hunter2" or "Your verification code is 493 021".
fn has_password(text: &str) -> bool {
    let plain = plain(text);
    BEFORE_A_SECRET.iter().any(|word| {
        plain.match_indices(word).any(|(at, _)| {
            let is_whole = !plain[..at].ends_with(char::is_alphanumeric);
            let after = plain[at + word.len()..].trim_start();
            is_whole && follows(after)
        })
    })
}

fn follows(after: &str) -> bool {
    let value = |text: &str| text.split_whitespace().next().unwrap_or("").to_owned();
    // Also "is: hunter2".
    let verb = ["is", "est"]
        .iter()
        .find_map(|verb| after.strip_prefix(verb));
    let marked = verb.unwrap_or(after).trim_start();
    if let Some(rest) = marked.strip_prefix([':', '=']) {
        // "Password: required" is a hint, not a password.
        let value = value(rest);
        return value.len() >= 3 && value.chars().any(|c| !c.is_alphabetic());
    }
    ["is ", "est "].iter().any(|verb| {
        after.strip_prefix(verb).is_some_and(|rest| {
            let value = value(rest);
            value.len() >= 3 && value.chars().any(|c| c.is_ascii_digit())
        })
    })
}

fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' => 'e',
            '\u{a0}' | '\u{202f}' => ' ',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_numbers_and_passwords() {
        // These numbers are published for testing and belong to nobody.
        for text in [
            "4242 4242 4242 4242",
            "Card: 4242-4242-4242-4242, valid until 12/30",
            "378282246310005",
            "IBAN GB82 WEST 1234 5698 7654 32",
            "FR1420041010050500013M02606",
            "Password: hunter2",
            "The password is: Tr0ub4dor&3",
            "Le mot de passe est : Soleil!42",
            "Votre mot de passe : Soleil!42",
            "Your verification code is 493021",
            "Code de vérification : 493021",
            "PIN: 0000",
        ] {
            assert!(shows_secret(text), "{text}");
        }
    }

    #[test]
    fn leaves_other_text_alone() {
        for text in [
            "",
            "Password",
            "Mot de passe oublié ?",
            "Password: required",
            "Forgot your password? It is easy to change",
            "4242 4242 4242 4241",
            "Order 1234567890123",
            "Call 06 12 34 56 78",
            "2026-12-21 13:59:30",
            "0000000000000000",
            "Shopping: 3 items",
            "Spin: 100",
            "This password is weak",
        ] {
            assert!(!shows_secret(text), "{text}");
        }
    }
}
