//! Command-line entry. See `main.rs` for the subcommand list.

use std::path::PathBuf;

use crate::cas::{Cas, DEFAULT_STUDIO, Paths};
use crate::win;

pub struct Opts {
    pub studio: PathBuf,
    pub sandbox: bool,
    pub cmd: String,
    pub rest: Vec<String>,
}

pub fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        studio: DEFAULT_STUDIO.into(),
        sandbox: true,
        cmd: String::new(),
        rest: vec![],
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--studio" => o.studio = it.next().ok_or("--studio needs a path")?.into(),
            "--no-sandbox" => o.sandbox = false,
            _ if o.cmd.is_empty() && !a.starts_with('-') => o.cmd = a.clone(),
            _ => o.rest.push(a.clone()),
        }
    }
    if o.cmd.is_empty() {
        return Err(
            "usage: ezviz-cas [--studio DIR] [--no-sandbox] <selftest|owner-test|live|playback|search> ...".into(),
        );
    }
    Ok(o)
}

pub fn main(args: Vec<String>) -> i32 {
    let o = match parse(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let rid = win::integrity_rid().unwrap_or(0);
    // Only commands that load vendor DLLs run at low integrity; owner-test is pure protocol
    // and must write its result file next to the owner.
    if o.sandbox && o.cmd == "selftest" && rid > 0x1000 {
        return match win::run_low_il(&args) {
            Ok(c) => c as i32,
            Err(e) => {
                eprintln!("sandbox: {e}");
                3
            }
        };
    }
    eprintln!("[ezviz-cas] integrity 0x{rid:x}");
    let r = match o.cmd.as_str() {
        "selftest" => selftest(&o),
        "owner-test" => crate::owner::run(&o),
        "live" | "playback" | "search" => crate::bridge::run(&o.cmd, &o.rest),
        c => Err(format!("unknown command {c}")),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn selftest(o: &Opts) -> Result<(), String> {
    let cas = Cas::load(&Paths::new(&o.studio))?;
    cas.set_log_print(false)?;
    eprintln!("version {}", cas.version()?);
    let rc = cas.init()?;
    eprintln!("InitLib {rc}");
    if rc != 0 {
        eprintln!("GetLastError {}", cas.last_error()?);
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
    eprintln!("FiniLib {}", cas.fini()?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_flags_anywhere() {
        let o = parse(&v(&["--no-sandbox", "selftest", "--studio", r"D:\S", "x"])).unwrap();
        assert!(!o.sandbox);
        assert_eq!(o.cmd, "selftest");
        assert_eq!(o.studio, PathBuf::from(r"D:\S"));
        assert_eq!(o.rest, v(&["x"]));
        assert!(parse(&v(&["--studio"])).is_err());
        assert!(parse(&v(&[])).is_err());
    }
}
