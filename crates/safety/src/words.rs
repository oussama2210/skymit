//! Finds words for deleting in names that an app, a web page or an email chose,
//! and in commands.

/// Words and phrases that delete something, anywhere in a name. Written without
/// accents and punctuation.
const DELETE: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "wipe",
    "trash",
    "move to bin",
    "clear all",
    "clear data",
    "clear history",
    "clear browsing data",
    "empty recycle bin",
    "uninstall",
    "factory reset",
    "destroy",
    "purge",
    "format disk",
    "supprimer",
    "supprimez",
    "supprime",
    "suppression",
    // Alone, "effacer" means "clear", as in a calculator. With what it clears, it deletes, like "clear history".
    "effacer tout",
    "effacer l historique",
    "effacer les donnees",
    "effacer definitivement",
    "effacer le",
    "effacer la",
    "effacer les",
    "effacer ce",
    "effacer cet",
    "effacer cette",
    "effacer ces",
    "effacez tout",
    "effacez l historique",
    "effacez les donnees",
    "effacez definitivement",
    "effacez le",
    "effacez la",
    "effacez les",
    "effacez ce",
    "effacez cet",
    "effacez cette",
    "effacez ces",
    "efface tout",
    "tout effacer",
    "retirer",
    "enlever",
    "vider",
    "videz",
    "la corbeille",
    "desinstaller",
    "detruire",
    "formater",
];

/// Commands that delete, on top of the words above. "Remove-Item" is already
/// covered by "remove".
const DELETE_COMMANDS: &[&str] = &[
    "rm",
    "del",
    "rd",
    "rmdir",
    "ri",
    "unlink",
    "shred",
    "format",
    "diskpart",
    "mkfs",
    "drop",
    "truncate",
    "clean",
    "reset",
    "clear content",
    "clear recyclebin",
];

/// Names of fields that must never be typed into.
const SECRET_FIELDS: &[&str] = &[
    "password",
    "passcode",
    "passphrase",
    "pin",
    "mot de passe",
    "code secret",
    "card number",
    "credit card",
    "debit card",
    "cvv",
    "cvc",
    "security code",
    "iban",
    "numero de carte",
    "numero de la carte",
    "carte bancaire",
    "carte de credit",
    "cryptogramme",
];

/// In the title of a window.
const PRIVATE_TITLES: &[&str] = &[
    "bank",
    "banking",
    "banque",
    "password",
    "passwords",
    "mot de passe",
    "mots de passe",
];

const BANK_DATA: &[&str] = &[
    "iban",
    "account balance",
    "available balance",
    "account number",
    "bank account",
    "solde",
    "numero de compte",
    "compte bancaire",
    "compte courant",
    "releve de compte",
    "online banking",
    "banque en ligne",
];

const TERMINAL_FIELDS: &[&str] = &[
    "terminal",
    "console",
    "powershell",
    "command prompt",
    "invite de commandes",
];

/// Whether something with this name deletes.
pub(crate) fn deletes(name: &str) -> bool {
    contains_any(name, DELETE)
}

/// Whether something dropped here is deleted.
pub(crate) fn is_bin(name: &str) -> bool {
    contains_any(name, &["recycle bin", "trash", "corbeille", "poubelle"]) || deletes(name)
}

/// Whether text for a terminal contains a command that deletes.
pub(crate) fn command_deletes(text: &str) -> bool {
    // Shells ignore these inside a word, so `d^el` is `del`.
    let joined = text.replace(['^', '`', '"', '\'', '\\'], "");
    [text, &joined]
        .iter()
        .any(|text| deletes(text) || contains_any(text, DELETE_COMMANDS))
}

pub(crate) fn is_secret_field(name: &str) -> bool {
    contains_any(name, SECRET_FIELDS)
}

pub(crate) fn is_private_title(title: &str) -> bool {
    contains_any(title, PRIVATE_TITLES)
}

pub(crate) fn is_bank_data(text: &str) -> bool {
    contains_any(text, BANK_DATA)
}

pub(crate) fn is_terminal_field(name: &str) -> bool {
    contains_any(name, TERMINAL_FIELDS)
}

/// Whether the whole name is one of these phrases.
pub(crate) fn is_any(name: &str, phrases: &[&str]) -> bool {
    let words = Words::new(name);
    phrases.iter().any(|phrase| words.are(phrase))
}

pub(crate) fn contains_any(name: &str, phrases: &[&str]) -> bool {
    let words = Words::new(name);
    phrases.iter().any(|phrase| words.contain(phrase))
}

/// The words of a name, in lower case and without accents.
///
/// Names can be written to avoid a word list, so there are three readings:
/// plain, split at capitals ("sendMessage"), and joined ("S E N D").
struct Words {
    readings: Vec<Vec<String>>,
}

impl Words {
    fn new(name: &str) -> Self {
        let name = visible(name);
        let mut plain = vec![String::new()];
        let mut split = vec![String::new()];
        let mut after_small_letter = false;
        for c in name.chars() {
            if !c.is_alphabetic() {
                plain.push(String::new());
                split.push(String::new());
                after_small_letter = false;
                continue;
            }
            if c.is_uppercase() && after_small_letter {
                split.push(String::new());
            }
            after_small_letter = c.is_lowercase();
            for small in c.to_lowercase() {
                let mut buffer = [0; 4];
                let text = fold(small).unwrap_or_else(|| small.encode_utf8(&mut buffer));
                for words in [&mut plain, &mut split] {
                    if let Some(word) = words.last_mut() {
                        word.push_str(text);
                    }
                }
            }
        }
        for words in [&mut plain, &mut split] {
            words.retain(|word| !word.is_empty());
        }
        let mut readings = Vec::new();
        if plain.len() > 1 && plain.iter().all(|word| word.chars().count() == 1) {
            readings.push(vec![plain.concat()]);
        }
        if split != plain {
            readings.push(split);
        }
        readings.push(plain);
        Self { readings }
    }

    fn contain(&self, phrase: &str) -> bool {
        self.any(phrase, |words, phrase| {
            words.windows(phrase.len()).any(|part| part == phrase)
        })
    }

    fn are(&self, phrase: &str) -> bool {
        self.any(phrase, |words, phrase| words == phrase)
    }

    fn any(&self, phrase: &str, test: impl Fn(&[String], &[String]) -> bool) -> bool {
        let phrase: Vec<String> = phrase.split(' ').map(str::to_owned).collect();
        self.readings.iter().any(|words| test(words, &phrase))
    }
}

/// Removes characters that nobody can see but that would split a word, and
/// accents that are stored apart from their letter.
fn visible(name: &str) -> String {
    name.chars()
        .filter(|c| {
            !matches!(c,
                '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{300}'..='\u{34e}'
                | '\u{350}'..='\u{36f}'
                | '\u{fe00}'..='\u{fe0f}')
        })
        .collect()
}

/// The plain letter for one with an accent, a wide one, or one from another
/// alphabet that looks the same, such as a Cyrillic "е". `None` for all others.
fn fold(c: char) -> Option<&'static str> {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    if let Some(i) = LETTERS
        .find(c)
        .or_else(|| ('ａ'..='ｚ').position(|wide| wide == c))
    {
        return LETTERS.get(i..=i);
    }
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'а' | 'α' => "a",
        'в' | 'β' => "b",
        'ç' | 'с' => "c",
        'ԁ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'е' | 'ε' => "e",
        'н' | 'η' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ı' | 'і' | 'ι' => "i",
        'ј' => "j",
        'к' | 'κ' => "k",
        'ӏ' => "l",
        'м' | 'μ' => "m",
        'ñ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'о' | 'ο' => "o",
        'р' | 'ρ' => "p",
        'ѕ' => "s",
        'т' | 'τ' => "t",
        'ù' | 'ú' | 'û' | 'ü' => "u",
        'ν' => "v",
        'х' | 'χ' => "x",
        'ý' | 'ÿ' | 'у' | 'υ' => "y",
        'œ' => "oe",
        'æ' => "ae",
        _ => return None,
    })
}
