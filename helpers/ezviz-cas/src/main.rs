//! `ezviz-cas` helper executable (i686). Subcommands:
//!
//! - `selftest`: load libCASClient in place, print version, InitLib/FiniLib.
//! - `owner-test`: interactive owner-run test (hidden login prompts, 10 s live, last SD
//!   recording, redacted report). Options: `--out FILE`, `--seconds N`, `--no-records`,
//!   `--no-playback`.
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
