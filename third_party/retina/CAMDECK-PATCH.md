# Vendored retina 0.4.22 (camdeck patch)

This is retina 0.4.22 from crates.io (https://github.com/scottlamb/retina, tag `v0.4.22`,
by Scott Lamb and contributors, MIT OR Apache-2.0; see `LICENSE-MIT.txt` and
`LICENSE-APACHE.txt`). The workspace `Cargo.toml` points `[patch.crates-io] retina` here.
The decision is recorded in `docs/adr/0050-retina-empty-header-tolerance.md`.

## Why

The EZVIZ H8c answers the backchannel (talk) `PLAY` with an empty header, `RTP-Info: `.
RFC 2326 section 4.2 makes the field-value optional, but retina 0.4.22 rejects any empty
header value, so the whole response fails to parse and talk never starts.

## What changed

Every change to upstream code is marked `// camdeck patch:`. Nothing else was changed.

- `src/rtsp/parse.rs`: the header parser no longer returns `invalid("field-value")` for an
  empty value.
- `src/rtsp/table.rs`: `is_valid_header_value(&[])` is `true`.
- `src/client/parse.rs`, `parse_play`: empty `RTP-Info` entries are skipped.
- `src/client/parse.rs`, `parse_session_id`: an empty session id is still refused. The
  check used to come for free from `HeaderValue::try_from`, which now accepts empty values.
- `src/error.rs`: two read-only accessors on `Error`, `is_framing_error()` and
  `io_error_kind()`, so camdeck can classify a failure without parsing the Display text
  (which names peer addresses).

Tests added: `rtsp::parse::tests::parse_response_with_empty_header_value` (every split of
the bytes) `client::parse::tests::rtp_info_empty_is_ignored` and
`client::parse::tests::session_id_empty_is_refused`. retina's own test suite (253 tests)
passes with the patch.

Files removed from the crates.io package: `.cargo_vcs_info.json`, `.cargo-ok`, `Cargo.lock`.
The licence files come from the upstream tag, because the crates.io package has none.

## Testing the vendored crate

The crate is excluded from the workspace (`exclude` in the root `Cargo.toml`), so the
workspace fmt, clippy and test steps skip it. Its tests need its dev-dependencies, which the
packaged `Cargo.toml` drops (`mylog` is a git dependency). To run them, copy `src/`,
`benches/` and `Cargo.toml.orig` (renamed to `Cargo.toml`, `[workspace]` members removed) to
a scratch folder and run `cargo test --lib` there.

## Updating

When retina is upgraded, check whether upstream accepts empty header values. If it does,
drop this folder and the `[patch.crates-io]` entry. If not, re-vendor the new version and
re-apply the marked lines.
