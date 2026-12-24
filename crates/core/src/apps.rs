//! Finding an installed app by a name that a person said or typed.

use crate::{AppId, PrivateText};

/// An app that Windows can start, as the Start menu lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    pub name: String,
    /// Windows' own id for it. Means nothing to a person.
    pub id: String,
    /// The program behind it, if no other app in the list uses the same one.
    pub program: Option<AppId>,
}

/// A window that a person could switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWindow {
    /// `None` for a minimised app from the Store, whose program is not known
    /// until it is in front again.
    pub program: Option<AppId>,
    /// The name in the Start menu, if it was found.
    pub app: Option<String>,
    /// Only for apps that the agent may read: a title can hold private text,
    /// such as the subject of an email.
    pub title: Option<PrivateText>,
    pub is_minimised: bool,
    pub is_in_front: bool,
}

/// How well an app fits a name. A smaller one is better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Same,
    /// Every word is in the name, such as "chrome" for "Google Chrome".
    Part,
    /// Windows uses this name inside, such as "calculator" on a computer where
    /// the app is called "Calculatrice".
    Inside,
    /// This many letters are different, such as "spotifi" for "Spotify".
    Similar(usize),
}

/// The apps that fit, best first. There is no list of known apps here: it works
/// the same for every app on the computer. Whoever asked makes the choice.
pub fn find_apps<'a>(apps: &'a [InstalledApp], name: &str) -> Vec<(Fit, &'a InstalledApp)> {
    let wanted = words(name);
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<_> = apps
        .iter()
        .filter_map(|app| {
            let inside = || is_inside(&wanted, app).then_some(Fit::Inside);
            let by_name = fit(&wanted, &words(&app.name));
            // `None` sorts first, so compare only what is there.
            let best = by_name.into_iter().chain(inside()).min()?;
            Some((best, app))
        })
        .collect();
    found.sort_by_key(|(fit, app)| (*fit, app.name.len()));
    found
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn fit(wanted: &[String], name: &[String]) -> Option<Fit> {
    let joined = wanted.concat();
    if joined == name.concat() {
        return Some(Fit::Same);
    }
    if wanted.iter().all(|word| name.contains(word)) {
        return Some(Fit::Part);
    }
    // Speech recognition splits and joins words, so compare without spaces, and
    // with every group of words that follow each other.
    let allowed = joined.chars().count() / 4;
    let groups = (0..name.len()).flat_map(|from| (from + 1..=name.len()).map(move |to| (from, to)));
    groups
        .map(|(from, to)| distance(&joined, &name[from..to].concat()))
        .min()
        .filter(|&letters| letters <= allowed)
        .map(Fit::Similar)
}

fn is_inside(wanted: &[String], app: &InstalledApp) -> bool {
    let joined = wanted.concat();
    let program = app.program.as_ref().map_or("", AppId::as_str);
    // Short ones would be found by chance.
    joined.chars().count() >= 4
        && (app.id.to_lowercase().contains(&joined)
            || program.strip_suffix(".exe") == Some(joined.as_str()))
}

/// How many letters to add, remove or change to turn one into the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, from) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, to) in b.iter().enumerate() {
            let change = corner + usize::from(from != *to);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(name: &str) -> Vec<(Fit, String)> {
        let apps = [
            "Google Chrome",
            "Chrome Remote Desktop",
            "Spotify",
            "Visual Studio Code",
            "Notepad",
            "Notepad++",
            "Adobe Photoshop 2026",
            "Paint",
            "Éditeur de vidéos",
        ]
        .map(|name| InstalledApp {
            name: name.to_owned(),
            id: if name == "Paint" {
                "Vendor.Pinceau_x!App".to_owned()
            } else {
                String::new()
            },
            program: None,
        });
        find_apps(&apps, name)
            .into_iter()
            .map(|(fit, app)| (fit, app.name.clone()))
            .collect()
    }

    #[test]
    fn finds_an_app_by_what_people_say() {
        for (said, fit, app) in [
            ("spotify", Fit::Same, "Spotify"),
            ("note pad", Fit::Same, "Notepad"),
            ("photoshop", Fit::Part, "Adobe Photoshop 2026"),
            ("code", Fit::Part, "Visual Studio Code"),
            ("Spotifi", Fit::Similar(1), "Spotify"),
            ("spoty fy", Fit::Similar(1), "Spotify"),
            ("pinceau", Fit::Inside, "Paint"),
            ("crome", Fit::Similar(1), "Google Chrome"),
            ("fotoshop", Fit::Similar(2), "Adobe Photoshop 2026"),
            ("editeur de videos", Fit::Similar(2), "Éditeur de vidéos"),
        ] {
            assert_eq!(names(said)[0], (fit, app.to_owned()), "{said}");
        }
    }

    #[test]
    fn several_that_fit_are_all_returned() {
        let found = names("chrome");
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|(fit, _)| *fit == Fit::Part));
    }

    #[test]
    fn something_else_is_not_found() {
        for said in ["", " ", "?", "firefox", "pin", "a", "spot"] {
            assert_eq!(names(said), [], "{said:?}");
        }
    }
}
