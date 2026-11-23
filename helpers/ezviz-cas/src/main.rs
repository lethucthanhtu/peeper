//! `ezviz-cas` helper executable (i686). Subcommands:
//!
//! - `selftest`: load libCASClient in place, print version, InitLib/FiniLib.
//! - `owner-test`: interactive owner-run test (hidden login prompts, 10 s live, last SD
//!   recording, redacted report). Options: `--out FILE`, `--seconds N`, `--no-records`,
//!   `--no-playback`.
//! - `live`, `playback --begin T --end T`, `search --begin T --end T`: bridge commands; the
//!   session arrives as one JSON line on stdin (see `bridge.rs`), media leaves as §7.3 records.
//!
//! `selftest` relaunches itself at low integrity first, so the vendor DLLs cannot write into
//! the Studio folder. `owner-test` loads no vendor DLL and runs at the caller's integrity.
//! Pass `--no-sandbox` only for debugging unit pieces.

#[cfg(windows)]
fn main() {
    std::process::exit(ezviz_cas::cli::main(std::env::args().skip(1).collect()));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ezviz-cas only runs on Windows (i686)");
    std::process::exit(2);
}
