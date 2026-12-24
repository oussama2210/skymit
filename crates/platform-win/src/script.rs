//! Runs a script inside a program that has a way of its own for this. A script is
//! faster and more exact than clicking in a crowded window.
//!
//! None of this has met the real programs yet.

use std::fmt::Write as _;
use std::mem::ManuallyDrop;
use std::os::windows::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::sync::{Arc, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{ActionInProgress, AppId};
use windows::Win32::Foundation::{
    DISP_E_EXCEPTION, RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER,
};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromProgID, CoCreateInstance, DISPATCH_METHOD, DISPPARAMS, EXCEPINFO,
    IDispatch,
};
use windows::Win32::System::Ole::GetActiveObject;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, GUID, HSTRING, Interface, PCWSTR, Result as WinResult};

use crate::uia::Com;
use crate::{ActError, Executor, Problem, act};

/// Codex waits 60 seconds for a tool. A longer script goes on by itself.
const LIMIT: Duration = Duration::from_secs(35);
/// A program that is busy for a moment refuses the script without running it.
const BUSY_LIMIT: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(50);
/// Windows allows 32767 letters for a program and what it is told.
const LONGEST_COMMAND: usize = 32_000;
/// What InDesign calls JavaScript.
const INDESIGN_JAVASCRIPT: i32 = 1_246_973_031;

/// How a script gets into a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Through the object that the program offers to others. It answers.
    Object {
        name: &'static str,
        method: &'static str,
        language: Option<i32>,
    },
    /// By starting the program again, which hands the script to the one that is
    /// open. There is no answer.
    CommandLine,
}

/// The only place that knows these programs by name.
fn way_into(app: &AppId) -> Option<Way> {
    let object = |name, method, language| Way::Object {
        name,
        method,
        language,
    };
    Some(match app.as_str() {
        "photoshop.exe" => object("Photoshop.Application", "DoJavaScript", None),
        "illustrator.exe" => object("Illustrator.Application", "DoJavaScript", None),
        "indesign.exe" => object(
            "InDesign.Application",
            "DoScript",
            Some(INDESIGN_JAVASCRIPT),
        ),
        "afterfx.exe" => Way::CommandLine,
        _ => return None,
    })
}

/// Whether a script can work inside this program.
pub fn takes_scripts(app: &AppId) -> bool {
    way_into(app).is_some()
}

/// What became of a script.
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Said(String),
    Failed(String),
    Problem(Problem),
}

impl Executor {
    /// What the program said to the last script, also an error. Untrusted, like
    /// everything from the screen. Only once.
    pub fn take_answer(&self) -> Option<String> {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        said.take().filter(|said| !said.trim().is_empty())
    }

    pub(crate) fn run_script(
        &self,
        action: &Arc<ActionInProgress>,
        code: &str,
    ) -> Result<(), ActError> {
        self.take_answer();
        let app = action.window().map(|window| &window.app);
        let way = app.and_then(way_into).ok_or(Problem::NoScripts)?;
        let program = self.ask(action, |session, action, _, _| {
            act::program(session, action)
        })?;
        let (method, language) = match way {
            Way::CommandLine => {
                let script = packed(code);
                if program.len() + script.len() > LONGEST_COMMAND {
                    return Err(Problem::ScriptTooLong.into());
                }
                action.next_batch()?;
                return hand_over(&program, &script);
            }
            Way::Object {
                method, language, ..
            } => (method, language),
        };
        let class = way.class().ok_or(Problem::NotReachable)?;
        let (sender, answer) = mpsc::channel();
        let (code, live) = (code.to_owned(), action.clone());
        // If the program never answers, this thread is left behind.
        thread::Builder::new()
            .name("script".into())
            .spawn(move || {
                let is_live = || live.next_batch().is_ok();
                let _ = sender.send(run(&class, method, language, &code, &is_live));
            })
            .map_err(|_| Problem::Blocked)?;
        let reply = wait_for(&answer, LIMIT, || action.next_batch().map(|_| ()))?;
        let (said, result) = match reply {
            Reply::Said(words) => (words, Ok(())),
            Reply::Failed(why) => (why, Err(Problem::ScriptFailed.maybe_done())),
            Reply::Problem(problem) => return Err(problem.into()),
        };
        *self.said.lock().unwrap_or_else(PoisonError::into_inner) = Some(said);
        result
    }
}

impl Way {
    fn class(self) -> Option<GUID> {
        let Way::Object { name, .. } = self else {
            return None;
        };
        // SAFETY: the text lives until the call returns.
        unsafe { CLSIDFromProgID(&HSTRING::from(name)) }.ok()
    }
}

fn wait_for(
    answer: &mpsc::Receiver<Reply>,
    limit: Duration,
    check: impl Fn() -> Result<(), skymitt_core::NotLive>,
) -> Result<Reply, ActError> {
    let end = Instant::now() + limit;
    loop {
        match answer.recv_timeout(PAUSE) {
            Ok(reply) => return Ok(reply),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Problem::NoAnswer.maybe_done());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        check().map_err(|stopped| Problem::from(stopped).maybe_done())?;
        if Instant::now() >= end {
            return Err(Problem::StillRunning.maybe_done());
        }
    }
}

/// Blocks for as long as the script runs.
fn run(
    class: &GUID,
    method: &str,
    language: Option<i32>,
    code: &str,
    is_live: &dyn Fn() -> bool,
) -> Reply {
    let Ok(_com) = Com::start() else {
        return Reply::Problem(Problem::NotReachable);
    };
    let end = Instant::now() + BUSY_LIMIT;
    loop {
        // Right before it may run, because the user can stop it any time.
        if !is_live() {
            return Reply::Problem(Problem::NotLive(skymitt_core::NotLive::Stopped));
        }
        let result = connect(class).and_then(|object| call(&object, method, language, code));
        match result {
            Ok(reply) => return reply,
            // It was refused, so nothing of it has run.
            Err(error)
                if [RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER].contains(&error.code()) =>
            {
                if Instant::now() >= end {
                    return Reply::Problem(Problem::ProgramBusy);
                }
                thread::sleep(PAUSE);
            }
            Err(error) => return Reply::Failed(error.message()),
        }
    }
}

/// The program that is open, or else the one that Windows starts for it.
fn connect(class: &GUID) -> WinResult<IDispatch> {
    let mut open = None;
    // SAFETY: COM is ready on this thread, and the pointers are valid.
    unsafe {
        if GetActiveObject(class, None, &mut open).is_ok()
            && let Some(object) = open
        {
            return object.cast();
        }
        CoCreateInstance(class, None, CLSCTX_LOCAL_SERVER)
    }
}

fn call(object: &IDispatch, method: &str, language: Option<i32>, code: &str) -> WinResult<Reply> {
    // The last argument comes first.
    let mut arguments: Vec<VARIANT> = language.map(VARIANT::from).into_iter().collect();
    arguments.push(VARIANT::from(code));
    let parameters = DISPPARAMS {
        rgvarg: arguments.as_mut_ptr(),
        cArgs: arguments.len() as u32,
        ..Default::default()
    };
    let method = HSTRING::from(method);
    let mut number = 0;
    let mut result = VARIANT::default();
    let mut exception = EXCEPINFO::default();
    // SAFETY: all pointers are valid for the length of the calls, and the count
    // is that of `arguments`.
    let called = unsafe {
        object.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(method.as_ptr()), 1, 0, &mut number)?;
        object.Invoke(
            number,
            &GUID::zeroed(),
            0,
            DISPATCH_METHOD,
            &parameters,
            Some(&mut result),
            Some(&mut exception),
            None,
        )
    };
    let why = ManuallyDrop::into_inner(exception.bstrDescription);
    drop(ManuallyDrop::into_inner(exception.bstrSource));
    drop(ManuallyDrop::into_inner(exception.bstrHelpFile));
    match called {
        Ok(()) => Ok(Reply::Said(BSTR::try_from(&result).map_or_else(
            |_| String::new(),
            |text| String::from_utf16_lossy(&text),
        ))),
        Err(error) if error.code() == DISP_E_EXCEPTION => {
            Ok(Reply::Failed(String::from_utf16_lossy(&why)))
        }
        Err(error) => Err(error),
    }
}

/// The program's own guide says that this reaches the one that is open.
fn hand_over(program: &str, script: &str) -> Result<(), ActError> {
    Command::new(program)
        .raw_arg(format!("-s \"{script}\""))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| Problem::Blocked.into())
}

/// Writes a script without the signs that mean something on a command line. The
/// program takes it apart again by itself.
fn packed(code: &str) -> String {
    let mut text = String::with_capacity(code.len() * 2);
    for byte in code.bytes() {
        let is_plain = byte.is_ascii_alphanumeric() || b" .,;:()[]{}=+-*/<>!?_".contains(&byte);
        if is_plain {
            text.push(char::from(byte));
        } else {
            // Writing into a text cannot fail.
            let _ = write!(text, "%{byte:02X}");
        }
    }
    format!("eval(decodeURIComponent('{text}'))")
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::Foundation::{DISP_E_MEMBERNOTFOUND, DISP_E_UNKNOWNNAME, E_NOTIMPL};
    use windows::Win32::System::Com::{DISPATCH_FLAGS, IDispatch_Impl, ITypeInfo};
    use windows::Win32::System::Ole::{ACTIVEOBJECT_STRONG, RegisterActiveObject};
    use windows::core::implement;

    use super::*;

    /// Made up for these tests.
    const PRETEND: GUID = GUID::from_u128(0x5b0c_7c1e_9a41_4d0e_8f27_3f1d_62a7_0b95);
    const NOBODY: GUID = GUID::from_u128(0x5b0c_7c1e_9a41_4d0e_8f27_3f1d_62a7_0b96);

    /// Stands in for Photoshop, in a program of its own.
    #[implement(IDispatch)]
    struct Pretend {
        calls: AtomicU32,
    }

    impl IDispatch_Impl for Pretend_Impl {
        fn GetTypeInfoCount(&self) -> WinResult<u32> {
            Ok(0)
        }

        fn GetTypeInfo(&self, _: u32, _: u32) -> WinResult<ITypeInfo> {
            Err(E_NOTIMPL.into())
        }

        fn GetIDsOfNames(
            &self,
            _: *const GUID,
            names: *const PCWSTR,
            _: u32,
            _: u32,
            number: *mut i32,
        ) -> WinResult<()> {
            // SAFETY: COM gives one name and room for one number.
            let (name, number) = unsafe { ((*names).to_string(), &mut *number) };
            *number = match name.unwrap_or_default().as_str() {
                "DoJavaScript" => 1,
                "DoScript" => 2,
                _ => return Err(DISP_E_UNKNOWNNAME.into()),
            };
            Ok(())
        }

        fn Invoke(
            &self,
            number: i32,
            _: *const GUID,
            _: u32,
            _: DISPATCH_FLAGS,
            parameters: *const DISPPARAMS,
            result: *mut VARIANT,
            exception: *mut EXCEPINFO,
            _: *mut u32,
        ) -> WinResult<()> {
            // SAFETY: COM describes the arguments and gives room for the answer.
            let (arguments, result, exception) = unsafe {
                let parameters = &*parameters;
                let count = parameters.cArgs as usize;
                let arguments = std::slice::from_raw_parts(parameters.rgvarg, count);
                (arguments, &mut *result, &mut *exception)
            };
            let code = match (number, arguments) {
                (1, [code]) => String::from_utf16_lossy(&BSTR::try_from(code)?),
                (2, [language, code]) if i32::try_from(language)? == INDESIGN_JAVASCRIPT => {
                    String::from_utf16_lossy(&BSTR::try_from(code)?)
                }
                _ => return Err(DISP_E_MEMBERNOTFOUND.into()),
            };
            match code.as_str() {
                "busy" if self.calls.fetch_add(1, Ordering::SeqCst) < 3 => {
                    Err(RPC_E_CALL_REJECTED.into())
                }
                "number" => {
                    *result = VARIANT::from(42);
                    Ok(())
                }
                "nothing" => Ok(()),
                "wrong" => {
                    exception.bstrDescription = ManuallyDrop::new(BSTR::from("Error 24: é"));
                    Err(DISP_E_EXCEPTION.into())
                }
                code => {
                    *result = VARIANT::from(format!("ran {code}").as_str());
                    Ok(())
                }
            }
        }
    }

    /// Not a test of its own: the next one starts it as another program.
    #[test]
    #[ignore = "waits until it is closed"]
    fn pretend_program() {
        let _com = Com::start().expect("COM");
        let pretend: IDispatch = Pretend {
            calls: AtomicU32::new(0),
        }
        .into();
        let mut number = 0;
        // SAFETY: the object and the pointers are valid.
        unsafe { RegisterActiveObject(&pretend, &PRETEND, ACTIVEOBJECT_STRONG, &mut number) }
            .expect("a place in the list of running objects");
        println!("ready");
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    #[test]
    fn a_script_runs_in_another_program() {
        let mut other = Command::new(std::env::current_exe().expect("a path"))
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "script::tests::pretend_program",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("another program");
        let lines = BufReader::new(other.stdout.take().expect("its words")).lines();
        let is_ready = lines
            .map_while(Result::ok)
            .any(|line| line.contains("ready"));

        let said = |words: &str| Reply::Said(words.to_owned());
        let js = |code| run(&PRETEND, "DoJavaScript", None, code, &|| true);
        let results = [
            js("alert(\"é\")\n1"),
            js("number"),
            js("nothing"),
            js("busy"),
            js("wrong"),
            run(
                &PRETEND,
                "DoScript",
                Some(INDESIGN_JAVASCRIPT),
                "x",
                &|| true,
            ),
        ];
        let stopped = run(&PRETEND, "DoJavaScript", None, "x", &|| false);
        let nobody = run(&NOBODY, "DoJavaScript", None, "x", &|| true);
        let _ = other.kill();
        let _ = other.wait();

        assert!(is_ready);
        let expected = [
            said("ran alert(\"é\")\n1"),
            said("42"),
            said(""),
            said("ran busy"),
            Reply::Failed("Error 24: é".to_owned()),
            said("ran x"),
        ];
        assert_eq!(results, expected);
        assert!(matches!(stopped, Reply::Problem(Problem::NotLive(_))));
        assert!(matches!(nobody, Reply::Failed(_)));
    }

    #[test]
    fn a_long_script_is_not_waited_for_for_ever() {
        let (sender, answer) = mpsc::channel();
        let short = Duration::from_millis(80);
        let late = wait_for(&answer, short, || Ok(()));
        let is_late = |e: &ActError| e.problem == Problem::StillRunning && e.may_have_acted;
        assert!(late.is_err_and(|e| is_late(&e)));
        let stopped = wait_for(&answer, LIMIT, || Err(skymitt_core::NotLive::Stopped));
        assert!(stopped.is_err_and(|e| e.may_have_acted));
        drop(sender);
        assert!(wait_for(&answer, LIMIT, || Ok(())).is_err());
    }

    #[test]
    fn a_script_for_the_command_line_has_no_dangerous_signs() {
        let script = packed("var a = \"C:\\\\é 100%\" + 'b'; // x\nalert(a) & 1");
        assert_eq!(
            script,
            "eval(decodeURIComponent('var a = %22C:%5C%5C%C3%A9 100%25%22 + %27b%27; // x%0Aalert(a) %26 1'))"
        );
    }

    #[test]
    fn only_some_programs_take_scripts() {
        let way = |app| way_into(&AppId::new(app));
        assert!(matches!(way("Photoshop.exe"), Some(Way::Object { .. })));
        assert_eq!(way("AfterFX.exe"), Some(Way::CommandLine));
        assert_eq!(way("notepad.exe"), None);
    }
}
