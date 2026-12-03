use super::fake::FakeHttp;
use super::*;

const V1: Version = Version {
    major: 0,
    minor: 1,
    patch: 0,
};

fn release_json(tag: &str, draft: bool, prerelease: bool, size: u64) -> String {
    let v = tag.trim_start_matches('v');
    let base = format!("https://github.com/{REPO}/releases/download/{tag}");
    format!(
        r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{prerelease},"body":"Fixes\r\nand more",
        "assets":[
          {{"name":"Peeper-{v}-x64.msi","size":{size},"browser_download_url":"{base}/Peeper-{v}-x64.msi"}},
          {{"name":"Peeper-{v}-x64.msi.sha256","size":90,"browser_download_url":"{base}/Peeper-{v}-x64.msi.sha256"}}
        ]}}"#
    )
}

fn latest(status: u16, body: &str) -> FakeHttp {
    FakeHttp::default().on(&latest_url(), status, body.as_bytes())
}

fn available(out: CheckOutcome) -> Release {
    match out {
        CheckOutcome::Available(r) => r,
        other => panic!("expected an update, got {other:?}"),
    }
}

#[test]
fn versions_parse_and_order() {
    assert_eq!(
        Version::parse("v1.2.3"),
        Some((
            Version {
                major: 1,
                minor: 2,
                patch: 3
            },
            false
        ))
    );
    assert_eq!(Version::parse("0.10.0").unwrap().0.minor, 10);
    assert_eq!(Version::parse("1.2.3-rc.1").map(|v| v.1), Some(true));
    assert_eq!(Version::parse("1.2.3+build5").map(|v| v.1), Some(false));
    for bad in [
        "", "v", "1.2", "1.2.3.4", "a.b.c", "1.2.x", "-1.2.3", "1..3",
    ] {
        assert_eq!(Version::parse(bad), None, "{bad}");
    }
    assert!(Version::parse("0.10.0").unwrap().0 > Version::parse("0.9.9").unwrap().0);
    assert!(Version::parse("1.0.0").unwrap().0 > Version::parse("0.99.99").unwrap().0);
    assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn a_newer_release_is_offered_with_its_assets_and_notes() {
    let http = latest(200, &release_json("v0.2.0", false, false, 1234));
    let r = available(check(&http, V1).unwrap());
    assert_eq!(r.version.to_string(), "0.2.0");
    assert_eq!(r.msi.name, "Peeper-0.2.0-x64.msi");
    assert_eq!(r.sha256.name, "Peeper-0.2.0-x64.msi.sha256");
    assert_eq!(r.msi.size, 1234);
    assert_eq!(r.notes, "Fixes\nand more");
    assert_eq!(
        r.page_url,
        "https://github.com/lethucthanhtu/peeper/releases/tag/v0.2.0"
    );
    assert_eq!(http.asked(), vec![latest_url()]);
}

#[test]
fn the_same_or_an_older_version_is_up_to_date() {
    for tag in ["v0.1.0", "v0.0.9"] {
        let http = latest(200, &release_json(tag, false, false, 10));
        assert_eq!(check(&http, V1).unwrap(), CheckOutcome::UpToDate, "{tag}");
    }
}

#[test]
fn a_prerelease_or_draft_is_ignored() {
    for (tag, draft, pre) in [
        ("v9.0.0", false, true),
        ("v9.0.0", true, false),
        ("v9.0.0-rc.1", false, false),
    ] {
        let http = latest(200, &release_json(tag, draft, pre, 10));
        assert_eq!(check(&http, V1).unwrap(), CheckOutcome::UpToDate, "{tag}");
    }
}

#[test]
fn offline_is_reported() {
    let http = FakeHttp::default();
    assert_eq!(check(&http, V1), Err(UpdateError::Offline));
    let http = FakeHttp::default().fail(&latest_url(), HttpError::Tls);
    assert_eq!(check(&http, V1), Err(UpdateError::Tls));
}

#[test]
fn rate_limit_statuses_are_reported() {
    for status in [403, 429] {
        assert_eq!(
            check(&latest(status, "{}"), V1),
            Err(UpdateError::RateLimited)
        );
    }
    assert_eq!(check(&latest(500, ""), V1), Err(UpdateError::Http(500)));
}

#[test]
fn no_release_yet_is_not_an_error() {
    assert_eq!(
        check(&latest(404, r#"{"message":"Not Found"}"#), V1),
        Ok(CheckOutcome::NoReleases)
    );
}

#[test]
fn malformed_json_and_tags_are_refused() {
    for body in [
        "",
        "not json",
        "[]",
        r#"{"tag_name":5}"#,
        r#"{"tag_name":"latest"}"#,
        r#"{"tag_name":"v1.2"}"#,
    ] {
        assert_eq!(
            check(&latest(200, body), V1),
            Err(UpdateError::Malformed),
            "{body}"
        );
    }
}

#[test]
fn a_release_without_its_assets_is_refused() {
    let body = r#"{"tag_name":"v0.2.0","assets":[]}"#;
    assert_eq!(
        check(&latest(200, body), V1),
        Err(UpdateError::MissingAssets)
    );
}

#[test]
fn asset_urls_outside_the_repo_are_refused() {
    let good = release_json("v0.2.0", false, false, 10);
    for bad in [
        good.replace("github.com/lethucthanhtu/peeper", "github.com/someone/else"),
        good.replace("https://github.com", "http://github.com"),
        good.replace("/download/v0.2.0/", "/download/v0.1.0/"),
        good.replace("https://github.com", "https://evil.example"),
    ] {
        assert_eq!(check(&latest(200, &bad), V1), Err(UpdateError::Untrusted));
    }
}

#[test]
fn an_absurd_msi_size_is_refused() {
    for size in [0, MAX_MSI_BYTES + 1] {
        let http = latest(200, &release_json("v0.2.0", false, false, size));
        assert_eq!(check(&http, V1), Err(UpdateError::SizeMismatch));
    }
}

#[test]
fn long_release_notes_are_cut() {
    let body = release_json("v0.2.0", false, false, 10)
        .replace("Fixes\\r\\nand more", &"x".repeat(MAX_NOTES_CHARS * 2));
    let r = available(check(&latest(200, &body), V1).unwrap());
    assert_eq!(r.notes.chars().count(), MAX_NOTES_CHARS);
}

#[test]
fn the_sha256_file_formats_are_understood() {
    let h = "ab".repeat(32);
    assert_eq!(parse_sha256(&h, "a.msi"), Some(h.clone()));
    assert_eq!(parse_sha256(&format!("{h}\n"), "a.msi"), Some(h.clone()));
    assert_eq!(
        parse_sha256(&format!("{h}  a.msi\r\n"), "a.msi"),
        Some(h.clone())
    );
    assert_eq!(
        parse_sha256(&format!("{h} *a.msi"), "a.msi"),
        Some(h.clone())
    );
    assert_eq!(parse_sha256(&h.to_uppercase(), "a.msi"), Some(h.clone()));
    assert_eq!(parse_sha256(&format!("{h}  other.msi"), "a.msi"), None);
    assert_eq!(parse_sha256(&format!("{h} a.msi extra"), "a.msi"), None);
    assert_eq!(parse_sha256("abc", "a.msi"), None);
    assert_eq!(parse_sha256(&"zz".repeat(32), "a.msi"), None);
    assert_eq!(parse_sha256("", "a.msi"), None);
}

/// A release for `msi_body`, plus a fake serving it and a `.sha256` of `sha_text`.
fn download_setup(msi_body: &[u8], sha_text: &str, listed_size: u64) -> (Release, FakeHttp) {
    let r = available(
        check(
            &latest(200, &release_json("v0.2.0", false, false, listed_size)),
            V1,
        )
        .unwrap(),
    );
    let http = FakeHttp::default().on(&r.msi.url, 200, msi_body).on(
        &r.sha256.url,
        200,
        sha_text.as_bytes(),
    );
    (r, http)
}

fn sha_of(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[test]
fn a_good_download_is_kept_under_its_name() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let updates = dir.path().join("updates");
    // An older download is cleaned up.
    fs::create_dir_all(&updates).unwrap();
    fs::write(updates.join("Peeper-0.0.1-x64.msi"), b"old").unwrap();
    let (r, http) = download_setup(
        msi,
        &format!("{}  Peeper-0.2.0-x64.msi\n", sha_of(msi)),
        msi.len() as u64,
    );
    let got = download(&http, &r, &updates).unwrap();
    let path = got.path.clone();
    assert_eq!(path, updates.join("Peeper-0.2.0-x64.msi"));
    assert_eq!(fs::read(&path).unwrap(), msi);
    assert_eq!(got.size, msi.len() as u64);
    assert_eq!(got.sha256, sha_of(msi));
    assert_eq!(reverify(&got), Ok(()));
    let names: Vec<_> = fs::read_dir(&updates)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(names.len(), 1);
    // Only the two assets of this release were asked for.
    assert_eq!(http.asked(), vec![r.sha256.url.clone(), r.msi.url.clone()]);
}

#[test]
fn a_download_changed_on_disk_is_refused_and_deleted_before_install() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let sha = sha_of(msi);
    let (r, http) = download_setup(msi, &sha, msi.len() as u64);

    // Same size, other bytes.
    let got = download(&http, &r, dir.path()).unwrap();
    fs::write(&got.path, b"MSI bytes of the old version").unwrap();
    assert_eq!(reverify(&got), Err(UpdateError::HashMismatch));
    assert!(!got.path.exists());

    // Cut short.
    let got = download(&http, &r, dir.path()).unwrap();
    fs::write(&got.path, b"MSI").unwrap();
    assert_eq!(reverify(&got), Err(UpdateError::SizeMismatch));
    assert!(!got.path.exists());

    // Gone.
    assert!(matches!(reverify(&got), Err(UpdateError::Io(_))));
}

#[test]
fn a_hash_mismatch_deletes_the_download() {
    let msi = b"tampered";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, &sha_of(b"the real one"), msi.len() as u64);
    assert_eq!(
        download(&http, &r, dir.path()),
        Err(UpdateError::HashMismatch)
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_size_mismatch_deletes_the_download() {
    let msi = b"short";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, &sha_of(msi), 99);
    assert_eq!(
        download(&http, &r, dir.path()),
        Err(UpdateError::SizeMismatch)
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_bad_or_missing_sha256_file_stops_before_the_msi_is_fetched() {
    let msi = b"x";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, "not a hash", 1);
    assert_eq!(download(&http, &r, dir.path()), Err(UpdateError::Malformed));
    assert_eq!(http.asked(), vec![r.sha256.url.clone()]);

    let (r, _) = download_setup(msi, "", 1);
    let http = FakeHttp::default().on(&r.sha256.url, 404, b"");
    assert_eq!(download(&http, &r, dir.path()), Err(UpdateError::Http(404)));
}

#[test]
fn offline_during_the_download_leaves_nothing_behind() {
    let msi = b"x";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), 1);
    let http = FakeHttp::default()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .fail(&r.msi.url, HttpError::Offline);
    assert_eq!(download(&http, &r, dir.path()), Err(UpdateError::Offline));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn the_installer_command_is_msiexec_with_the_file() {
    let cmd = install_command(Path::new(r"E:\data\updates\Peeper-0.2.0-x64.msi"));
    assert_eq!(cmd.get_program(), "msiexec");
    let args: Vec<_> = cmd.get_args().collect();
    assert_eq!(args, ["/i", r"E:\data\updates\Peeper-0.2.0-x64.msi"]);
}

#[test]
fn the_daily_check_is_due_after_a_day_or_a_clock_change() {
    let now = 2_000_000_000;
    assert!(check_due(None, now));
    assert!(!check_due(Some(now - 60), now));
    assert!(!check_due(Some(now - CHECK_INTERVAL_SECS + 1), now));
    assert!(check_due(Some(now - CHECK_INTERVAL_SECS), now));
    assert!(check_due(Some(now + 5), now));
}

#[test]
fn updates_dir_is_inside_the_data_dir() {
    assert_eq!(
        updates_dir(Path::new(r"E:\Peeper\data")),
        Path::new(r"E:\Peeper\data\updates")
    );
}
