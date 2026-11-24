//! Owner: T1. One-time smoke checks for `support`'s helpers (TF-03).
//!
//! `support::tool` and `support::mediamtx`'s hand-rolled base64/sha256 are used by every other
//! integration test binary; each used to carry its own copy of these two checks, running them
//! once per binary (24 redundant executions across the suite). They live here instead.
#![forbid(unsafe_code)]

mod support;

use support::mediamtx::{base64, sha256};
use support::tool;

#[test]
fn support_finds_no_tool_named_nonexistent() {
    assert!(tool("nonexistent").is_none());
}

#[test]
fn sha256_known_vector() {
    // FIPS 180-2 example "abc".
    assert_eq!(
        base64(&sha256(b"abc")),
        "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
    );
}
