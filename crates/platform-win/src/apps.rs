//! The apps that Windows can start, and opening them. Knows no app by name, apart
//! from the AI program that can be our model.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{
    Action, ActionInProgress, AppId, Apps, AuthorizedAction, InstalledApp, Open, OpenWindow,
    Outcome, PrivateText,
};
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IBindCtx, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE, AssocQueryStringW, BHID_EnumItems,
    CSIDL_DESKTOP, FOLDERID_AppsFolder, IEnumAssocHandlers, IEnumShellItems, IObjectWithProgID,
    IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellItem, IShellItem2, IShellWindows,
    KF_FLAG_DEFAULT, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHAssocEnumHandlersForProtocolByApplication, SHCreateItemFromParsingName, SHELLEXECUTEINFOW,
    SHGetKnownFolderItem, SID_STopLevelBrowser, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellExecuteExW,
    ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result as WinResult, w};

use crate::executor::{ActError, Problem};
use crate::uia::Com;
use crate::{Executor, window};

/// Reading the list normally takes a fraction of a second.
const LIST_LIMIT: Duration = Duration::from_secs(10);
/// How long Windows may take to start something.
const START_LIMIT: Duration = Duration::from_secs(10);
/// How long a window may take to appear. A cold start of a large app is slow.
const WINDOW_LIMIT: Duration = Duration::from_secs(15);
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Windows did not list the installed apps")]
pub struct NoList;

/// Every app in the Start menu, also those from the Store.
pub fn installed_apps() -> Result<Vec<InstalledApp>, NoList> {
    on_shell_thread(LIST_LIMIT, list)
        .and_then(Result::ok)
        .filter(|apps| !apps.is_empty())
        .ok_or(NoList)
}

/// The shell may call into other programs, so it gets a thread of its own and a
/// time limit. After the limit the thread is left behind.
fn on_shell_thread<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (reply, answer) = mpsc::channel();
    thread::Builder::new()
        .name("shell".into())
        .spawn(move || {
            let Ok(_com) = Com::start_for_shell() else {
                return;
            };
            let _ = reply.send(job());
        })
        .ok()?;
    answer.recv_timeout(limit).ok()
}

fn list() -> WinResult<Vec<InstalledApp>> {
    let mut apps = Vec::new();
    // SAFETY: COM is ready on this thread, and the slice is valid for writing.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        let mut item = [None];
        while items.Next(&mut item, None).is_ok() {
            let Some(item) = item[0].take() else { break };
            apps.extend(describe(&item));
        }
    }
    // Several apps can share one program, such as all that run inside Java.
    // Then the program does not tell which one it is.
    let programs: Vec<_> = apps.iter().map(|app| app.program.clone()).collect();
    for app in &mut apps {
        if programs.iter().filter(|p| **p == app.program).count() > 1 {
            app.program = None;
        }
    }
    Ok(apps)
}

fn describe(item: &IShellItem) -> Option<InstalledApp> {
    let id = name_of(item, SIGDN_PARENTRELATIVEPARSING)?;
    // Some entries are only links to a web page.
    if id.contains("://") {
        return None;
    }
    Some(InstalledApp {
        name: name_of(item, SIGDN_NORMALDISPLAY)?,
        program: target_of(item).and_then(|path| program_in(&path)),
        id,
    })
}

fn name_of(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: Windows returns a string that we must free.
    unsafe { item.GetDisplayName(kind).ok().and_then(|text| take(text)) }
}

fn target_of(item: &IShellItem) -> Option<String> {
    let key: *const PROPERTYKEY = &PKEY_Link_TargetParsingPath;
    // SAFETY: the key is static. Windows returns a string that we must free.
    unsafe {
        let item: IShellItem2 = item.cast().ok()?;
        take(item.GetString(key).ok()?)
    }
}

/// # Safety
/// `text` must be a string that Windows gave us to free.
unsafe fn take(text: PWSTR) -> Option<String> {
    // SAFETY: the caller promises it. It is read before it is freed.
    unsafe {
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast::<c_void>()));
        copy
    }
}

fn program_in(path: &str) -> Option<AppId> {
    let name = AppId::new(path.rsplit('\\').next()?);
    name.as_str().ends_with(".exe").then_some(name)
}

/// What opens a web page.
struct Browser {
    app: AppId,
    /// The class of files under which Windows knows it. `None` for the one that
    /// was chosen in Windows.
    class: Option<String>,
}

/// The browser in front, because that is the one the user works with. Else the
/// one that was chosen in Windows.
fn browser() -> Option<Browser> {
    let chosen = opener("https", ASSOCSTR_EXECUTABLE).and_then(|path| program_in(&path));
    let front = window::app_of(window::in_front()).map(|(_, app)| app);
    if front.is_some() && front != chosen {
        let mut all = browsers();
        if let Some(at) = all.iter().position(|b| Some(&b.app) == front.as_ref()) {
            return Some(all.swap_remove(at));
        }
    }
    Some(Browser {
        app: chosen?,
        class: None,
    })
}

/// Every app that Windows offers for web pages.
fn browsers() -> Vec<Browser> {
    let mut all = Vec::new();
    // SAFETY: COM is ready on this thread, and each text is ours to free.
    unsafe {
        let list: WinResult<IEnumAssocHandlers> =
            SHAssocEnumHandlersForProtocolByApplication(w!("https"));
        let Ok(list) = list else { return all };
        loop {
            let mut next = [None];
            if list.Next(&mut next, None).is_err() {
                return all;
            }
            let [Some(handler)] = next else { return all };
            let path = handler.GetName().ok().and_then(|text| take(text));
            let class = handler
                .cast::<IObjectWithProgID>()
                .and_then(|handler| handler.GetProgID())
                .ok()
                .and_then(|text| take(text));
            if let (Some(app), Some(class)) = (path.and_then(|p| program_in(&p)), class) {
                all.push(Browser {
                    app,
                    class: Some(class),
                });
            }
        }
    }
}

/// The installed app that opens links which begin like this.
pub fn app_of_link(scheme: &str, installed: &[InstalledApp]) -> Option<InstalledApp> {
    let id = opener(scheme, ASSOCSTR_APPID);
    let program = opener(scheme, ASSOCSTR_EXECUTABLE).and_then(|path| program_in(&path));
    let is_it = |app: &&InstalledApp| {
        id.as_ref() == Some(&app.id) || (program.is_some() && program == app.program)
    };
    installed.iter().find(is_it).cloned()
}

/// The Codex program that came with the Codex app, or one that can be started
/// by its name.
pub fn codex_program() -> Option<PathBuf> {
    let in_app = package_folder("OpenAI.Codex_2p2nqsd0c76g0")
        .map(|folder| folder.join("app").join("resources").join("codex.exe"));
    let folders = std::env::var_os("PATH").unwrap_or_default();
    // An empty entry would mean the current folder, where anything could be.
    let in_path = std::env::split_paths(&folders)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join("codex.exe"));
    let mut all = in_app.into_iter().chain(in_path);
    all.find(|path| path.is_file())
}

/// Where an app from the Store is installed. The name of its family contains who
/// made it, and Windows checks that.
fn package_folder(family: &str) -> Option<PathBuf> {
    let family = HSTRING::from(family);
    let (mut count, mut length) = (0, 0);
    // SAFETY: without buffers it only says how large they must be.
    let _ = unsafe { GetPackagesByPackageFamily(&family, &mut count, None, &mut length, None) };
    if count == 0 {
        return None;
    }
    let mut names = vec![PWSTR::null(); count as usize];
    let mut text = vec![0_u16; length as usize];
    let mut path = [0_u16; 1024];
    let mut path_length = path.len() as u32;
    // SAFETY: the buffers are as large as we say, and `names` points into
    // `text`, which lives until the end.
    unsafe {
        GetPackagesByPackageFamily(
            &family,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut length,
            Some(PWSTR(text.as_mut_ptr())),
        )
        .ok()
        .ok()?;
        let name = PCWSTR(names.first()?.0);
        GetPackagePathByFullName(name, &mut path_length, Some(PWSTR(path.as_mut_ptr())))
            .ok()
            .ok()?;
    }
    let length = (path_length as usize).checked_sub(1)?;
    Some(String::from_utf16_lossy(path.get(..length)?).into())
}

/// What Windows knows about the program for links which begin like this.
fn opener(scheme: &str, what: ASSOCSTR) -> Option<String> {
    let scheme = HSTRING::from(scheme);
    let mut buffer = [0_u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the pointer and length describe `buffer`, and the name outlives
    // the call.
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            what,
            &scheme,
            PCWSTR::null(),
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()
    .ok()?;
    let length = (length as usize).checked_sub(1)?;
    Some(String::from_utf16_lossy(buffer.get(..length)?))
}

/// Starts something, as a file of this class if there is one. Does not wait for
/// its window.
fn start(action: &ActionInProgress, file: &str, class: Option<&str>) -> Result<(), Problem> {
    let file = HSTRING::from(file);
    let has_class = if class.is_some() {
        SEE_MASK_CLASSNAME
    } else {
        0
    };
    let class = class.map(HSTRING::from).unwrap_or_default();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | has_class,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpClass: PCWSTR(class.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    action.next_batch()?;
    // SAFETY: the strings outlive the call.
    unsafe {
        // Otherwise Windows may open it behind the window in front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        ShellExecuteExW(&mut info)
    }
    .map_err(|_| Problem::Blocked)
}

fn start_app(action: &ActionInProgress, app: &InstalledApp) -> Result<(), Problem> {
    let path = format!("shell:AppsFolder\\{}", app.id);
    // SAFETY: the string outlives the call.
    let item: WinResult<IShellItem> =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_str()), None::<&IBindCtx>) };
    // Only what the list says. Never a path or a command that someone made up.
    let is_listed = item.ok().and_then(|item| describe(&item));
    if !is_listed.is_some_and(|listed| listed.id == app.id && listed.name == app.name) {
        return Err(Problem::Gone);
    }
    action.next_batch()?;
    // SAFETY: plain values.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    if start_from_explorer(&path).is_ok() {
        return Ok(());
    }
    start(action, &path, None)
}

/// Lets Explorer start it, as a click in the Start menu does. Started by us, a
/// program can attach itself to our terminal. A code editor did, wrote its log
/// there, and would get the user's Ctrl+C too, or end with the terminal.
///
/// The way is Microsoft's: <https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643>.
fn start_from_explorer(path: &str) -> WinResult<()> {
    let nothing = VARIANT::default();
    let mut window = 0;
    // SAFETY: COM is ready on this thread, and all arguments outlive the calls.
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let desktop = VARIANT::from(CSIDL_DESKTOP as i32);
        let desktop = windows.FindWindowSW(
            &desktop,
            &nothing,
            SWC_DESKTOP,
            &mut window,
            SWFO_NEEDDISPATCH,
        )?;
        let browser: IShellBrowser = desktop
            .cast::<IServiceProvider>()?
            .QueryService(&SID_STopLevelBrowser)?;
        let folder: IDispatch = browser
            .QueryActiveShellView()?
            .GetItemObject(SVGIO_BACKGROUND)?;
        let explorer: IShellDispatch2 = folder
            .cast::<IShellFolderViewDual>()?
            .Application()?
            .cast()?;
        explorer.ShellExecute(
            &path.into(),
            &nothing,
            &nothing,
            &VARIANT::from("open"),
            &VARIANT::from(SW_SHOWNORMAL.0),
        )
    }
}

/// Whether a window belongs to this app. Unknown means no.
fn is_window_of(candidate: HWND, app: &InstalledApp) -> bool {
    let by_program = window::app_of(candidate).is_some_and(|(process, program)| {
        app.program == Some(program) || window::store_id(process).is_some_and(|id| id == app.id)
    });
    // A minimised app from the Store leaves its frame, but the frame keeps its id.
    by_program || id_of_window(candidate).is_some_and(|id| id == app.id)
}

/// The id that an app gave to its window, so that the taskbar can group it.
fn id_of_window(window: HWND) -> Option<String> {
    // SAFETY: COM is ready on this thread. A bad handle gives an error.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        (!value.is_empty()).then(|| value.to_string())
    }
}

/// What came in front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub outcome: Outcome,
    /// The app, only if its window is really the one in front.
    pub app: Option<AppId>,
}

struct InFront {
    app: AppId,
    title_before: Option<String>,
}

/// Every window that a person could switch to, also the minimised ones. Names
/// come from `installed`. Titles only for apps in `allowed`.
pub fn open_windows(installed: &[InstalledApp], allowed: &Apps) -> Vec<OpenWindow> {
    let (installed, allowed) = (installed.to_vec(), allowed.clone());
    on_shell_thread(LIST_LIMIT, move || {
        let front = window::in_front();
        window::list_apps()
            .into_iter()
            .filter_map(|w| {
                let program = window::app_of(w).map(|(_, program)| program);
                let app = installed.iter().find(|app| is_window_of(w, app));
                if program.is_none() && app.is_none() {
                    return None;
                }
                let title = program
                    .as_ref()
                    .is_some_and(|p| allowed.has(p))
                    .then(|| PrivateText::new(window::title_of(w)));
                Some(OpenWindow {
                    app: app.map(|app| app.name.clone()),
                    program,
                    title,
                    is_minimised: window::is_minimised(w),
                    is_in_front: w == front,
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Opens it, or brings it in front. `None` means that it is not there in time.
fn open(action: &ActionInProgress, what: &Open) -> Result<Option<InFront>, ActError> {
    let browser = browser();
    let belongs = |w: HWND| match what {
        Open::App(app) | Open::Chat(app, _) => is_window_of(w, app),
        Open::Web(_) => window::app_of(w)
            .is_some_and(|(_, app)| browser.as_ref().is_some_and(|browser| browser.app == app)),
    };
    let existing = || window::list_apps().into_iter().find(|w| belongs(*w));
    let front = window::in_front();
    let title_before = belongs(front).then(|| window::title_of(front));
    match what {
        // Starting it again could open a second window.
        Open::App(app) if existing().is_none() => start_app(action, app)?,
        Open::App(_) => {}
        Open::Chat(app, link) => {
            // The link must not reach another program than the one we wait for.
            if app_of_link(link.scheme(), std::slice::from_ref(app)).is_none() {
                return Err(Problem::Gone.into());
            }
            start(action, link.expose(), None)?;
        }
        Open::Web(address) => {
            let class = browser
                .as_ref()
                .and_then(|browser| browser.class.as_deref());
            start(action, address.expose(), class)?;
        }
    }
    let until = Instant::now() + WINDOW_LIMIT;
    while Instant::now() < until {
        action
            .next_batch()
            .map_err(|stopped| Problem::from(stopped).maybe_done())?;
        match existing() {
            Some(w) if window::is_in_front(w) => {
                // A Store app joins its frame again a moment after it is restored.
                if let Some((_, app)) = window::app_of(w) {
                    return Ok(Some(InFront { app, title_before }));
                }
            }
            Some(w) => window::bring_in_front(w),
            None => {}
        }
        thread::sleep(PAUSE);
    }
    Ok(None)
}

impl Executor {
    /// Opens what the gate allowed and waits for its window. Takes up to 15
    /// seconds, because large apps start slowly.
    ///
    /// An app is confirmed when one of its windows is in front. For a web page
    /// that only shows that the browser is in front, so give a word from the
    /// title.
    pub fn open_and_check(
        &self,
        action: AuthorizedAction,
        title: Option<&PrivateText>,
    ) -> Result<Opened, ActError> {
        let action = std::sync::Arc::new(action.begin(Instant::now())?);
        // It also makes us the last program to send input, and only that one
        // may bring a window in front.
        self.watch.verify_hook()?;
        if self.watch.is_paused() {
            return Err(Problem::Asking.into());
        }
        let Action::Open(what) = action.next_batch()?.clone() else {
            return Err(Problem::Unsupported.into());
        };
        let is_app = matches!(what, Open::App(_) | Open::Chat(..));
        let found = {
            let action = action.clone();
            on_shell_thread(START_LIMIT + WINDOW_LIMIT, move || open(&action, &what))
                .unwrap_or_else(|| Err(Problem::NoAnswer.maybe_done()))?
        };
        let Some(InFront { app, title_before }) = found else {
            return Ok(Opened {
                outcome: Outcome::NotConfirmed,
                app: None,
            });
        };
        let is_confirmed = match title {
            None => is_app,
            Some(title) => wait_for_title(&action, &app, title, title_before.as_deref()),
        };
        Ok(Opened {
            outcome: if is_confirmed {
                Outcome::Confirmed
            } else {
                Outcome::NotConfirmed
            },
            app: Some(app),
        })
    }

    /// The program in front. Reads nothing else.
    pub fn app_in_front(&self) -> Option<AppId> {
        window::app_of(window::in_front()).map(|(_, app)| app)
    }
}

/// Whether the title of this app gets these words. If it had them before, that
/// proves nothing.
fn wait_for_title(
    action: &ActionInProgress,
    app: &AppId,
    title: &PrivateText,
    before: Option<&str>,
) -> bool {
    let wanted = title.expose().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&wanted);
    if before.is_some_and(has) {
        return false;
    }
    let until = Instant::now() + WINDOW_LIMIT;
    while Instant::now() < until && action.next_batch().is_ok() {
        let front = window::in_front();
        let is_app = window::app_of(front).is_some_and(|(_, now)| now == *app);
        if is_app && has(&window::title_of(front)) {
            return true;
        }
        thread::sleep(PAUSE);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens nothing.
    #[test]
    #[ignore = "needs a desktop"]
    fn lists_the_browsers() {
        let start = Instant::now();
        let all = on_shell_thread(LIST_LIMIT, || {
            let all = browsers().into_iter();
            all.map(|b| (b.app, b.class)).collect::<Vec<_>>()
        });
        println!("{all:?} in {:?}", start.elapsed());
        let chosen = on_shell_thread(LIST_LIMIT, || {
            program_in(&opener("https", ASSOCSTR_EXECUTABLE)?)
        });
        let chosen = chosen.flatten().expect("a browser");
        assert!(all.expect("a list").iter().any(|(app, _)| *app == chosen));
    }

    /// Reads the Start menu and opens nothing.
    #[test]
    #[ignore = "needs a desktop"]
    fn lists_the_start_menu() {
        let start = Instant::now();
        let apps = installed_apps().expect("a Start menu");
        println!("{} apps in {:?}", apps.len(), start.elapsed());
        assert!(apps.iter().all(|a| !a.name.is_empty() && !a.id.is_empty()));
        let mut programs: Vec<_> = apps.iter().filter_map(|a| a.program.clone()).collect();
        let count = programs.len();
        programs.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        programs.dedup();
        assert_eq!(programs.len(), count, "each program names one app");
    }
}
