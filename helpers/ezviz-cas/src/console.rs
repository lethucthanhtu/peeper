//! Console prompts for the owner-run test. Secrets are read with echo off and go straight into
//! [`Secret`]; nothing typed is ever echoed, logged or saved.

use std::io::{self, BufRead, Write};

use crate::redact::Secret;

/// Prints `prompt` and reads one visible line (for non-secret answers such as a serial).
pub fn ask(prompt: &str) -> io::Result<String> {
    eprint!("{prompt}");
    io::stderr().flush()?;
    let mut s = String::new();
    io::stdin().lock().read_line(&mut s)?;
    Ok(trim_eol(s))
}

/// Prints `prompt` and reads one line with console echo disabled.
pub fn ask_secret(prompt: &str) -> io::Result<Secret> {
    eprint!("{prompt}");
    io::stderr().flush()?;
    let _echo = EchoOff::new();
    let mut s = String::new();
    let r = io::stdin().lock().read_line(&mut s);
    eprintln!();
    r?;
    let out = Secret::new(trim_eol(std::mem::take(&mut s)));
    wipe(&mut s);
    Ok(out)
}

fn trim_eol(mut s: String) -> String {
    while s.ends_with(['\r', '\n']) {
        s.pop();
    }
    s
}

pub fn wipe(s: &mut str) {
    // SAFETY: zero bytes are valid UTF-8.
    for b in unsafe { s.as_bytes_mut() } {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}

/// Turns console echo off for its lifetime (no-op when stdin is not a console).
struct EchoOff {
    #[cfg(windows)]
    restore: Option<(windows_sys::Win32::Foundation::HANDLE, u32)>,
}

impl EchoOff {
    fn new() -> Self {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Console::{
                ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
            };
            let h = GetStdHandle(STD_INPUT_HANDLE);
            let mut mode = 0;
            if GetConsoleMode(h, &mut mode) != 0
                && SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) != 0
            {
                return Self {
                    restore: Some((h, mode)),
                };
            }
            Self { restore: None }
        }
        #[cfg(not(windows))]
        Self {}
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some((h, mode)) = self.restore {
            unsafe { windows_sys::Win32::System::Console::SetConsoleMode(h, mode) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_line_endings_only() {
        assert_eq!(trim_eol("abc \r\n".into()), "abc ");
        assert_eq!(trim_eol("x\n".into()), "x");
        assert_eq!(trim_eol("".into()), "");
    }
}
