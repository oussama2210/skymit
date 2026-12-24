/// What the user said after "Are you sure?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// Not understood. It approves nothing: ask again or wait for a click.
    Unclear,
}

/// A bare "yes" is left out on purpose. It is the word most often heard from a
/// video or another person.
const YES: &[&str] = &[
    "yes do it",
    "yes doit",
    "yes go ahead",
    "yes i am sure",
    "yes i m sure",
    "yes im sure",
    "oui fais le",
    "oui vas y",
    "oui allez y",
    "oui je confirme",
    "oui je suis sur",
    "oui je suis sure",
];

const NO: &[&str] = &[
    "no", "nope", "not", "don", "dont", "never", "stop", "cancel", "wait", "non", "pas", "ne",
    "jamais", "annule", "annuler", "attends", "attendez", "arrete", "arretez",
];

/// Reads the words that came from the microphone.
///
/// Says yes only to a short fixed phrase and nothing around it, so the words
/// "yes do it" inside a longer conversation do not count. Any "no" wins.
pub fn spoken_answer(heard: &str) -> Answer {
    let heard = plain(heard);
    if heard.split(' ').any(|word| NO.contains(&word)) {
        Answer::No
    } else if YES.contains(&heard.as_str()) {
        Answer::Yes
    } else {
        Answer::Unclear
    }
}

/// Whether the user only said to stop. A longer sentence with "stop" in it can be
/// an order, such as "stop the music".
pub fn is_stop(heard: &str) -> bool {
    matches!(
        plain(heard).as_str(),
        "stop"
            | "stop it"
            | "stop now"
            | "stop stop"
            | "please stop"
            | "arrete"
            | "arrete toi"
            | "arretez"
    )
}

/// Whether the user told skymitt itself to close. "Close it" and "goodbye" can
/// be meant for something or somebody else, so only the model judges those.
pub fn is_goodbye(heard: &str) -> bool {
    const POLITE: &[&str] = &[
        "please",
        "now",
        "ok",
        "okay",
        "can",
        "could",
        "you",
        "just",
        "and",
        "then",
        "maintenant",
    ];
    let heard = plain(heard);
    let words: Vec<_> = heard.split(' ').filter(|w| !POLITE.contains(w)).collect();
    matches!(
        words.join(" ").as_str(),
        "close yourself"
            | "close your self"
            | "close skymitt"
            | "close space dive"
            | "shut yourself down"
            | "shut down yourself"
            | "turn yourself off"
            | "turn off yourself"
            | "quit yourself"
            | "exit yourself"
            | "ferme toi"
            | "fermez vous"
            | "eteins toi"
            | "ferme skymitt"
    )
}

/// Lower case words with single spaces, without punctuation or French accents.
fn plain(text: &str) -> String {
    let text: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' => 'e',
            'û' | 'ù' => 'u',
            'à' | 'â' => 'a',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_stop_stops() {
        for heard in ["Stop.", "stop it!", "Arrête", "Arrête-toi !"] {
            assert!(is_stop(heard), "{heard}");
        }
        for heard in ["Stop the music.", "Where is the bus stop?", "", "no"] {
            assert!(!is_stop(heard), "{heard}");
        }
    }

    #[test]
    fn it_closes_only_when_it_is_meant() {
        for heard in [
            "Close yourself.",
            "OK, now close your self",
            "Can you close yourself, please?",
            "Turn yourself off!",
            "Ferme-toi.",
            "Éteins-toi maintenant",
        ] {
            assert!(is_goodbye(heard), "{heard}");
        }
        for heard in [
            "Close it.",
            "Close the window yourself.",
            "Close",
            "Goodbye.",
            "Don't close yourself.",
            "",
        ] {
            assert!(!is_goodbye(heard), "{heard}");
        }
    }
}
