//! `skymitt cursor`: plays a demo of the agent's cursor. It only draws. It
//! clicks nothing, types nothing and reads nothing.

use std::error::Error;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use clap::ValueEnum;
use skymitt_platform_win::{Colour, Look, Mood, Overlay, Speed};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long, value_enum, default_value = "sky")]
    colour: ColourName,
    #[arg(long, value_enum, default_value = "balanced")]
    speed: SpeedName,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColourName {
    Sky,
    Coral,
    Green,
    Plum,
}

#[derive(Clone, Copy, ValueEnum)]
enum SpeedName {
    Calm,
    Balanced,
    Fast,
}

impl From<&Args> for Look {
    fn from(args: &Args) -> Self {
        Self {
            colour: match args.colour {
                ColourName::Sky => Colour::Sky,
                ColourName::Coral => Colour::Coral,
                ColourName::Green => Colour::Green,
                ColourName::Plum => Colour::Plum,
            },
            speed: match args.speed {
                SpeedName::Calm => Speed::Calm,
                SpeedName::Balanced => Speed::Balanced,
                SpeedName::Fast => Speed::Fast,
            },
        }
    }
}

struct Step {
    mood: Mood,
    label: &'static str,
    /// A place on the main display, in parts of its width and height.
    place: Option<(f64, f64)>,
    clicks: bool,
    milliseconds: u64,
}

const fn step(
    mood: Mood,
    label: &'static str,
    place: Option<(f64, f64)>,
    clicks: bool,
    milliseconds: u64,
) -> Step {
    Step {
        mood,
        label,
        place,
        clicks,
        milliseconds,
    }
}

const DEMO: [Step; 11] = [
    step(Mood::Ready, "Ready", None, false, 1200),
    step(Mood::Thinking, "Looking at the screen", None, false, 1800),
    step(
        Mood::Working,
        "Opening the browser",
        Some((0.35, 0.92)),
        true,
        1300,
    ),
    step(Mood::Working, "Searching", Some((0.45, 0.35)), true, 900),
    step(Mood::Typing, "Typing", None, false, 1800),
    step(
        Mood::Working,
        "Opening a result",
        Some((0.25, 0.55)),
        true,
        1300,
    ),
    // Here the dock has to make room.
    step(
        Mood::Working,
        "Choosing another tab",
        Some((0.5, 0.06)),
        true,
        1600,
    ),
    step(
        Mood::Working,
        "Opening your mail",
        Some((0.72, 0.6)),
        true,
        1300,
    ),
    step(Mood::Waiting, "Waiting for you", None, false, 3500),
    step(
        Mood::Speaking,
        "Done. This was only a demo.",
        None,
        false,
        2600,
    ),
    step(Mood::Ready, "Ready", None, false, 1000),
];

pub fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    let (stop, stopped) = mpsc::channel();
    let overlay = Overlay::start(args.into(), move || {
        let _ = stop.send(());
    })?;
    println!("This demo only draws. It clicks and types nothing.");
    println!("To end it, click the round stop button, or press Ctrl+C in this window.");
    println!("The cursor does not appear in screenshots or screen recordings.");

    let display = Overlay::main_display();
    let part = |size: u32, share: f64| (f64::from(size) * share) as i32;
    for step in DEMO {
        overlay.show(step.mood, step.label);
        if let Some((x, y)) = step.place {
            overlay.move_to(
                display.left + part(display.width, x),
                display.top + part(display.height, y),
            );
        }
        if step.clicks {
            overlay.show_click();
        }
        match stopped.recv_timeout(Duration::from_millis(step.milliseconds)) {
            Err(RecvTimeoutError::Timeout) => {}
            // The demo has no task to end, so it only shows the sign.
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                overlay.show(Mood::Stopped, "Stopped");
                let _ = stopped.recv_timeout(Duration::from_millis(1500));
                println!("Stopped.");
                return Ok(());
            }
        }
    }
    Ok(())
}
