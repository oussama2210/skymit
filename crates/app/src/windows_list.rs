//! `skymitt windows`: the windows that the agent could switch to.

use std::error::Error;

use skymitt_core::{Apps, InstalledApp};
use skymitt_platform_win::{installed_apps, open_windows};

use crate::apps;

pub fn run() -> Result<(), Box<dyn Error>> {
    let lines = lines(&installed_apps()?, &apps::allowed()?);
    if lines.is_empty() {
        println!("No window is open.");
    }
    // Shown to the user only, who can see the screen anyway.
    lines.iter().for_each(|line| println!("{line}"));
    Ok(())
}

/// The apps that are open, so that speech recognition knows their names.
pub fn app_names(installed: &[InstalledApp]) -> Vec<String> {
    let mut names: Vec<String> = open_windows(installed, &Apps::Only(Vec::new()))
        .into_iter()
        .filter_map(|window| window.app.map(|app| app.to_string()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Titles only for allowed apps, because they can hold private text.
pub fn lines(installed: &[InstalledApp], allowed: &Apps) -> Vec<String> {
    let mut lines = Vec::new();
    for window in open_windows(installed, allowed) {
        let mut line = window
            .program
            .as_ref()
            .map_or("(program not known)", |p| p.as_str())
            .to_owned();
        if let Some(app) = &window.app {
            line.push_str(&format!("  {app}"));
        }
        match &window.title {
            Some(title) => line.push_str(&format!("  “{}”", title.expose())),
            None => line.push_str("  (title hidden: not on your list)"),
        }
        if window.is_in_front {
            line.push_str("  in front");
        }
        if window.is_minimised {
            line.push_str("  minimised");
        }
        lines.push(line);
    }
    lines
}
