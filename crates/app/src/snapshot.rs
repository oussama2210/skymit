use std::time::{Duration, Instant};

use skymitt_core::{AppId, Apps, Element, Role, Scope, UiSnapshot, UiTree};
use skymitt_platform_win::{ReadError, UiReader};

#[derive(clap::Args)]
pub struct Args {
    /// Program name of an open app, such as notepad.exe.
    app: String,
    /// Reads the window this many times and shows how long it takes.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=1000))]
    repeat: u32,
    /// Shows only numbers, never names or text from the window.
    #[arg(long)]
    counts: bool,
}

pub fn run(args: &Args) -> Result<(), ReadError> {
    let app = AppId::new(&args.app);
    let allowed = Apps::Only(vec![app.clone()]);
    let reader = UiReader::start();
    let read = || {
        let start = Instant::now();
        let snapshot = reader.snapshot(Scope::App(app.clone()), &allowed)?;
        Ok((snapshot, start.elapsed()))
    };

    let (mut snapshot, first) = read()?;
    let mut later = Vec::new();
    for _ in 1..args.repeat {
        let (next, time) = read()?;
        snapshot = next;
        later.push(time);
    }

    if !args.counts {
        println!("{}", snapshot.window.title.expose());
        for element in &snapshot.elements {
            println!("{}", line(element));
        }
    }
    println!("{}", summary(&snapshot));
    println!("first read: {:.0} ms", ms(first));
    later.sort_unstable();
    if let (Some(middle), Some(worst)) = (later.get(later.len() / 2), later.last()) {
        println!(
            "next {} reads: median {:.0} ms, worst {:.0} ms",
            later.len(),
            ms(*middle),
            ms(*worst)
        );
    }
    Ok(())
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

pub fn line(e: &Element) -> String {
    let is_box = matches!(e.role, Role::CheckBox | Role::RadioButton);
    let mut line = format!("{} {:?} {:?}", e.id.0, e.role, e.name.expose());
    for (is_set, flag) in [
        (e.state.focused, " focused"),
        (!e.state.enabled, " disabled"),
        (e.state.is_password, " password"),
        (e.state.on == Some(true), " on"),
        (is_box && e.state.on == Some(false), " off"),
    ] {
        if is_set {
            line.push_str(flag);
        }
    }
    line
}

fn summary(snapshot: &UiSnapshot) -> String {
    let elements = &snapshot.elements;
    let count = |test: fn(&Element) -> bool| elements.iter().filter(|e| test(e)).count();
    let mut roles: Vec<(String, usize)> = Vec::new();
    for e in elements {
        let role = format!("{:?}", e.role);
        match roles.iter_mut().find(|(name, _)| *name == role) {
            Some((_, n)) => *n += 1,
            None => roles.push((role, 1)),
        }
    }
    let roles: Vec<_> = roles.iter().map(|(r, n)| format!("{n} {r}")).collect();
    format!(
        "{} elements ({}), {} focused, {} password, {} without a name{}",
        elements.len(),
        roles.join(", "),
        count(|e| e.state.focused),
        count(|e| e.state.is_password),
        count(|e| e.name.expose().trim().is_empty()),
        if snapshot.truncated {
            ", some left out"
        } else {
            ""
        }
    )
}
