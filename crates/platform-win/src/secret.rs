//! API keys, in the Windows Credential Manager of the user.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use std::{io, thread};

use skymitt_core::PrivateText;
use windows::Win32::Foundation::{ERROR_BUSY, ERROR_NOT_FOUND};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};
use windows::core::{HSTRING, PWSTR, Result};

/// When two programs change the list of Windows at the same moment, one of the
/// changes can get lost, although Windows reports success (measured). So
/// each change is checked, and done again.
const TRIES: u32 = 10;
/// The other program may still write what it read before our change.
const SETTLE: Duration = Duration::from_millis(60);

/// The program had another name before. Keys that were saved then still work.
const FORMER: &str = "spacedive";

fn place(name: &str) -> HSTRING {
    HSTRING::from(format!("skymitt/{name}"))
}

fn former_place(name: &str) -> HSTRING {
    HSTRING::from(format!("{FORMER}/{name}"))
}

pub fn save_secret(name: &str, secret: &PrivateText) -> Result<()> {
    write(&place(name), secret)
}

fn change(act: impl Fn() -> Result<()>, is_done: impl Fn() -> Result<bool>) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    for _ in 0..TRIES {
        act()?;
        thread::sleep(SETTLE);
        if is_done()? {
            return Ok(());
        }
    }
    Err(ERROR_BUSY.into())
}

fn write(place: &HSTRING, secret: &PrivateText) -> Result<()> {
    let is_there = || Ok(read(place)?.as_ref() == Some(secret));
    change(|| write_once(place, secret), is_there)
}

fn write_once(place: &HSTRING, secret: &PrivateText) -> Result<()> {
    let mut bytes = secret.expose().as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(place.as_ptr().cast_mut()),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer is valid during the call, and Windows only reads.
    unsafe { CredWriteW(&credential, 0) }
}

/// `None` if there is no such secret.
pub fn load_secret(name: &str) -> Result<Option<PrivateText>> {
    match read(&place(name))? {
        Some(secret) => Ok(Some(secret)),
        None => read(&former_place(name)),
    }
}

fn read(place: &HSTRING) -> Result<Option<PrivateText>> {
    let mut found = std::ptr::null_mut();
    // SAFETY: Windows writes a pointer into `found`, and we free it once.
    unsafe {
        if let Err(error) = CredReadW(place, CRED_TYPE_GENERIC, None, &mut found) {
            return if error.code() == ERROR_NOT_FOUND.to_hresult() {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let blob = &*found;
        let bytes = if blob.CredentialBlob.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(blob.CredentialBlob, blob.CredentialBlobSize as usize)
        };
        let secret = PrivateText::new(String::from_utf8_lossy(bytes));
        CredFree(found.cast_const().cast());
        Ok(Some(secret))
    }
}

/// Deletes it under both names. One that does not exist is no error.
pub fn delete_secret(name: &str) -> Result<()> {
    for place in [place(name), former_place(name)] {
        change(|| delete_once(&place), || Ok(read(&place)?.is_none()))?;
    }
    Ok(())
}

fn delete_once(place: &HSTRING) -> Result<()> {
    // SAFETY: the name is valid during the call.
    match unsafe { CredDeleteW(place, CRED_TYPE_GENERIC, None) } {
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}

/// Reads a line that the user types, without showing it. Fails outside a real
/// terminal, so that a key never comes from a script or a chat.
pub fn read_hidden_line() -> io::Result<PrivateText> {
    struct Restore(windows::Win32::Foundation::HANDLE, CONSOLE_MODE);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: the same handle and mode as before.
            let _ = unsafe { SetConsoleMode(self.0, self.1) };
        }
    }
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: plain calls. A handle that is no console gives an error.
    let _restore = unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE)?;
        GetConsoleMode(input, &mut mode)?;
        SetConsoleMode(input, mode & !ENABLE_ECHO_INPUT)?;
        Restore(input, mode)
    };
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(PrivateText::new(line.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_can_be_saved_read_and_deleted() {
        let name = format!("test-{}", std::process::id());
        assert_eq!(load_secret(&name).expect("an answer"), None);
        save_secret(&name, &PrivateText::new("not a real key")).expect("saved");
        let found = load_secret(&name).expect("an answer").expect("a secret");
        assert_eq!(found.expose(), "not a real key");
        delete_secret(&name).expect("deleted");
        assert_eq!(load_secret(&name).expect("an answer"), None);
        delete_secret(&name).expect("nothing to delete");
    }

    #[test]
    fn a_secret_under_the_former_name_still_works() {
        let name = format!("test-former-{}", std::process::id());
        write(&former_place(&name), &PrivateText::new("an old one")).expect("saved");
        let found = load_secret(&name).expect("an answer").expect("a secret");
        assert_eq!(found.expose(), "an old one");
        save_secret(&name, &PrivateText::new("a new one")).expect("saved");
        let found = load_secret(&name).expect("an answer").expect("a secret");
        assert_eq!(found.expose(), "a new one");
        delete_secret(&name).expect("deleted");
        assert_eq!(load_secret(&name).expect("an answer"), None);
    }
}
