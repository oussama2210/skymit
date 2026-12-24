//! `skymitt apps`: which apps the agent may read and control. That is
//! every app, unless a list says otherwise.

use std::error::Error;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::{fs, io};

use skymitt_core::{AppId, Apps, find_apps};
use skymitt_platform_win::installed_apps;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    change: Option<Change>,
}

#[derive(clap::Subcommand)]
enum Change {
    /// Looks for an installed app by its name. Opens nothing.
    Find { name: String },
    /// Limits the agent to the apps that are added, such as notepad.exe.
    Add { app: String },
    /// Takes an app off the list. Without a list, every app is allowed.
    Remove { app: String },
}

pub fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    let file = file()?;
    let mut apps = load(&file)?;
    match &args.change {
        None if apps.is_empty() => {
            println!("Every app is allowed. To limit it: skymitt apps add notepad.exe");
        }
        None => apps.iter().for_each(|app| println!("{}", app.as_str())),
        Some(Change::Find { name }) => {
            let installed = installed_apps()?;
            let found = find_apps(&installed, name);
            if found.is_empty() {
                return Err("no installed app has a name like this".into());
            }
            for (fit, app) in found {
                let program = app.program.as_ref().map_or("", AppId::as_str);
                println!("{}  {program}  ({fit:?})", app.name);
            }
        }
        Some(Change::Add { app }) => {
            let app = parse(app).ok_or("give the name of a program, such as notepad.exe")?;
            if !apps.contains(&app) {
                apps.push(app.clone());
                save(&file, &apps)?;
            }
            println!("The agent may now use only the apps on your list.");
        }
        Some(Change::Remove { app }) => {
            let app = AppId::new(app.trim());
            let before = apps.len();
            apps.retain(|other| *other != app);
            if apps.len() == before {
                return Err(format!("{} is not on the list", app.as_str()).into());
            }
            save(&file, &apps)?;
            if apps.is_empty() {
                println!("The list is empty now, so every app is allowed again.");
            } else {
                println!("The agent may no longer use {}.", app.as_str());
            }
        }
    }
    Ok(())
}

/// The apps that the agent may read and control.
pub fn allowed() -> Result<Apps, Box<dyn Error>> {
    let apps = load(&file()?)?;
    Ok(if apps.is_empty() {
        Apps::Every
    } else {
        Apps::Only(apps)
    })
}

fn file() -> Result<PathBuf, &'static str> {
    let file = crate::settings_folder()?.join("apps.txt");
    // Before the program got its new name. Without this, an old limit would be
    // gone, and the agent could use more than the user wanted.
    let former = file
        .ancestors()
        .nth(2)
        .map(|f| f.join("spacedive").join("apps.txt"));
    Ok(match former {
        Some(former) if !file.exists() && former.exists() => former,
        _ => file,
    })
}

/// A list that cannot be read is an error, never an empty or a wider list.
fn load(file: &Path) -> io::Result<Vec<AppId>> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            parse(line).ok_or_else(|| {
                let message = format!("{} has a line that is not an app", file.display());
                io::Error::new(ErrorKind::InvalidData, message)
            })
        })
        .collect()
}

fn save(file: &Path, apps: &[AppId]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let text: String = apps.iter().map(|a| format!("{}\n", a.as_str())).collect();
    // First a new file and then a rename, so that a crash cannot cut the list.
    let new = file.with_extension("new");
    fs::write(&new, text)?;
    fs::rename(new, file)
}

/// A program name without a folder, because that is what Windows reports.
fn parse(name: &str) -> Option<AppId> {
    let name = name.trim();
    let is_plain = |c: char| !c.is_control() && !r#"\/:*?"<>|"#.contains(c);
    let app = AppId::new(name);
    let is_program = app.as_str().len() > 4 && app.as_str().ends_with(".exe");
    (is_program && name.chars().all(is_plain)).then_some(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_program_names_are_accepted() {
        assert_eq!(parse(" Notepad.EXE "), Some(AppId::new("notepad.exe")));
        assert!(parse("my app.exe").is_some());
        for bad in [
            "",
            "*",
            "*.exe",
            ".exe",
            "notepad",
            "C:\\x\\a.exe",
            "a\nb.exe",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_list_survives_and_a_damaged_one_is_an_error() {
        let folder = std::env::temp_dir().join(format!("skymitt-test-{}", std::process::id()));
        let file = folder.join("apps.txt");
        assert_eq!(load(&file).expect("no file yet"), []);
        let apps = [AppId::new("notepad.exe"), AppId::new("chrome.exe")];
        save(&file, &apps).expect("a new folder");
        save(&file, &apps).expect("over the old file");
        assert_eq!(load(&file).expect("a list"), apps);
        fs::write(&file, "notepad.exe\n*\n").expect("a file");
        assert!(load(&file).is_err());
        fs::remove_dir_all(&folder).expect("our own folder");
    }
}
