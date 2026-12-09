use super::fake::FakeHttp;
use super::release_key::test_keys::TestKey;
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
fn a_sha256_asset_alone_off_the_trusted_url_is_refused() {
    let good = release_json("v0.2.0", false, false, 10);
    let sha = "Peeper-0.2.0-x64.msi.sha256";
    let on_tag = format!("https://github.com/{REPO}/releases/download/v0.2.0/{sha}");
    assert!(good.contains(&on_tag));
    for other in [
        // another tag of the same repo
        format!("https://github.com/{REPO}/releases/download/v0.1.0/{sha}"),
        // another repo
        format!("https://github.com/someone/else/releases/download/v0.2.0/{sha}"),
        // another host
        format!("https://evil.example/{REPO}/releases/download/v0.2.0/{sha}"),
        // the CDN host, which is allowed for redirects but is not the asset URL
        format!("https://objects.githubusercontent.com/{REPO}/releases/download/v0.2.0/{sha}"),
        // another file name under the right tag
        format!("https://github.com/{REPO}/releases/download/v0.2.0/Peeper-0.1.0-x64.msi.sha256"),
        // a query string tacked on
        format!("{on_tag}?x=1"),
    ] {
        let bad = good.replace(&on_tag, &other);
        assert_ne!(bad, good);
        assert_eq!(
            check(&latest(200, &bad), V1),
            Err(UpdateError::Untrusted),
            "{other}"
        );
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
    let http = with_sig(
        FakeHttp::default().on(&r.msi.url, 200, msi_body).on(
            &r.sha256.url,
            200,
            sha_text.as_bytes(),
        ),
        &r,
        msi_body,
    );
    (r, http)
}

/// One TEST-ONLY key pair for the download tests (see `release_key::test_keys`).
fn key() -> &'static TestKey {
    static KEY: std::sync::OnceLock<TestKey> = std::sync::OnceLock::new();
    KEY.get_or_init(TestKey::new)
}

fn pk() -> PublicKey {
    key().public()
}

/// `http`, also serving a good `.minisig` of `msi` for the release's MSI.
fn with_sig(http: FakeHttp, r: &Release, msi: &[u8]) -> FakeHttp {
    http.on(
        &format!("{}.minisig", r.msi.url),
        200,
        key().sign(msi, &r.msi.name).as_bytes(),
    )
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
    // The helper copy and the install report stay.
    fs::write(updates.join(helper::HELPER_EXE), b"helper").unwrap();
    fs::write(updates.join(helper::REPORT_FILE), b"result=ok").unwrap();
    let (r, http) = download_setup(
        msi,
        &format!("{}  Peeper-0.2.0-x64.msi\n", sha_of(msi)),
        msi.len() as u64,
    );
    let got = download(&http, &r, &updates, &pk(), &mut |_| {}).unwrap();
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
    assert_eq!(names.len(), 4);
    // The verified signature is kept for the helper, which checks it again.
    let kept = fs::read_to_string(release_key::signature_path(&path)).unwrap();
    assert_eq!(
        release_key::verify_file(&pk(), &path, &kept, &r.msi.name),
        Ok(())
    );
    assert!(updates.join(helper::HELPER_EXE).is_file());
    assert!(updates.join(helper::REPORT_FILE).is_file());
    assert!(!updates.join("Peeper-0.0.1-x64.msi").exists());
    // Only the three assets of this release were asked for, the signature before the MSI.
    assert_eq!(
        http.asked(),
        vec![
            r.sha256.url.clone(),
            format!("{}.minisig", r.msi.url),
            r.msi.url.clone()
        ]
    );
}

#[test]
fn a_download_changed_on_disk_is_refused_and_deleted_before_install() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let sha = sha_of(msi);
    let (r, http) = download_setup(msi, &sha, msi.len() as u64);

    // Same size, other bytes.
    let got = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap();
    fs::write(&got.path, b"MSI bytes of the old version").unwrap();
    assert_eq!(reverify(&got), Err(UpdateError::HashMismatch));
    assert!(!got.path.exists());

    // Cut short.
    let got = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap();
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
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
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
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
        Err(UpdateError::SizeMismatch)
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_sha256_file_naming_another_file_or_a_bad_hash_stops_before_the_msi_is_fetched() {
    let msi = b"x";
    let good = sha_of(msi);
    for text in [
        // a valid hash line, but for another version's MSI
        format!("{good}  Peeper-0.1.0-x64.msi"),
        format!("{good} *Peeper-0.1.0-x64.msi"),
        // right name in another folder
        format!("{good}  ../Peeper-0.2.0-x64.msi"),
        // wrong length (too short, too long), non-hex, and a hash with a prefix
        good[..63].to_owned(),
        format!("{good}0"),
        format!("{}g", &good[..63]),
        format!("sha256:{good}"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (r, http) = download_setup(msi, &text, 1);
        assert_eq!(
            download(&http, &r, dir.path(), &pk(), &mut |_| {}),
            Err(UpdateError::Malformed),
            "{text}"
        );
        assert_eq!(http.asked(), vec![r.sha256.url.clone()], "{text}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "{text}");
    }
}

#[test]
fn a_download_refused_for_its_url_is_untrusted_and_leaves_no_file() {
    // The transport refuses a redirect off the allowed hosts with `BadUrl`.
    let msi = b"x";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), 1);
    let http = with_sig(FakeHttp::default(), &r, msi)
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .fail(
            &r.msi.url,
            HttpError::BadUrl("https://evil.example/a.msi".into()),
        );
    let e = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap_err();
    assert_eq!(e, UpdateError::Untrusted);
    assert!(!e.is_transient());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_bad_or_missing_sha256_file_stops_before_the_msi_is_fetched() {
    let msi = b"x";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, "not a hash", 1);
    assert_eq!(
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
        Err(UpdateError::Malformed)
    );
    assert_eq!(http.asked(), vec![r.sha256.url.clone()]);

    let (r, _) = download_setup(msi, "", 1);
    let http = FakeHttp::default().on(&r.sha256.url, 404, b"");
    assert_eq!(
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
        Err(UpdateError::Http(404))
    );
}

#[test]
fn offline_during_the_download_keeps_the_part_for_a_resume() {
    let msi = b"MSI bytes that arrive in two goes";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let http = with_sig(FakeHttp::default(), &r, msi)
        .with_ranges()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .cut_once(&r.msi.url, msi, 10);
    assert_eq!(
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
        Err(UpdateError::Offline)
    );
    let part = dir.path().join("Peeper-0.2.0-x64.msi.part");
    assert_eq!(fs::read(&part).unwrap(), &msi[..10]);

    let mut seen = Vec::new();
    let got = download(&http, &r, dir.path(), &pk(), &mut |n| seen.push(n)).unwrap();
    assert_eq!(fs::read(&got.path).unwrap(), msi);
    assert!(!part.exists());
    // The second try asked only for the rest.
    assert_eq!(http.offsets(&r.msi.url), [0, 10]);
    assert_eq!(seen.first(), Some(&10));
    assert_eq!(seen.last(), Some(&(msi.len() as u64)));
}

#[test]
fn a_server_that_ignores_ranges_still_resumes_correctly() {
    let msi = b"MSI bytes that arrive in two goes";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let http = with_sig(FakeHttp::default(), &r, msi)
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .cut_once(&r.msi.url, msi, 12);
    assert!(download(&http, &r, dir.path(), &pk(), &mut |_| {}).is_err());
    let got = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap();
    assert_eq!(fs::read(&got.path).unwrap(), msi);
    assert_eq!(http.offsets(&r.msi.url), [0, 12]);
}

#[test]
fn a_part_past_the_end_starts_over() {
    let msi = b"MSI bytes";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    // A part as long as the whole file cannot be resumed: it starts again from byte 0.
    fs::write(dir.path().join("Peeper-0.2.0-x64.msi.part"), b"XXXXXXXXX").unwrap();
    let http = with_sig(FakeHttp::default(), &r, msi)
        .with_ranges()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .on(&r.msi.url, 200, msi);
    let got = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap();
    assert_eq!(fs::read(&got.path).unwrap(), msi);
    assert_eq!(http.offsets(&r.msi.url), [0]);
}

#[test]
fn a_part_with_wrong_bytes_is_deleted_after_the_hash_check() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let part = dir.path().join("Peeper-0.2.0-x64.msi.part");
    fs::write(&part, b"garbage!").unwrap();
    let http = with_sig(FakeHttp::default(), &r, msi)
        .with_ranges()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .on(&r.msi.url, 200, msi);
    assert_eq!(
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
        Err(UpdateError::HashMismatch)
    );
    assert!(!part.exists());
    // The next try starts clean and works.
    assert!(download(&http, &r, dir.path(), &pk(), &mut |_| {}).is_ok());
}

#[test]
fn a_416_restarts_from_the_beginning() {
    let msi = b"MSI bytes";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    // The server's copy is shorter than the part claims: 416 for the range.
    let http = with_sig(FakeHttp::default(), &r, msi)
        .with_ranges()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .on(&r.msi.url, 200, msi);
    fs::write(dir.path().join("Peeper-0.2.0-x64.msi.part"), b"MSI").unwrap();
    let short = with_sig(FakeHttp::default(), &r, msi)
        .with_ranges()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .on(&r.msi.url, 200, b"MS");
    assert!(download(&short, &r, dir.path(), &pk(), &mut |_| {}).is_err());
    assert_eq!(short.offsets(&r.msi.url), [3, 0]);
    assert!(download(&http, &r, dir.path(), &pk(), &mut |_| {}).is_ok());
}

#[test]
fn a_finished_download_is_reused_and_other_releases_are_removed() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap();
    fs::write(dir.path().join("Peeper-0.1.5-x64.msi.part"), b"old").unwrap();
    let mut seen = Vec::new();
    let got = download(&http, &r, dir.path(), &pk(), &mut |n| seen.push(n)).unwrap();
    assert_eq!(fs::read(&got.path).unwrap(), msi);
    assert_eq!(http.offsets(&r.msi.url), [0]);
    assert_eq!(seen, [msi.len() as u64]);
    assert!(!dir.path().join("Peeper-0.1.5-x64.msi.part").exists());
}

#[test]
fn transient_failures_are_retried_with_pauses() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let http = with_sig(FakeHttp::default(), &r, msi)
        .with_ranges()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .cut_once(&r.msi.url, msi, 5);
    let pauses = std::cell::RefCell::new(Vec::new());
    let got = download_with_retry(&http, &r, dir.path(), &pk(), &mut |_| {}, &|d| {
        pauses.borrow_mut().push(d)
    });
    assert!(got.is_ok());
    assert_eq!(*pauses.borrow(), [RETRY_DELAYS[0]]);

    // Always offline: every delay is used, then the error comes back.
    let http = FakeHttp::default().fail(&r.sha256.url, HttpError::Offline);
    pauses.borrow_mut().clear();
    let got = download_with_retry(&http, &r, dir.path(), &pk(), &mut |_| {}, &|d| {
        pauses.borrow_mut().push(d)
    });
    assert_eq!(got, Err(UpdateError::Offline));
    assert_eq!(*pauses.borrow(), RETRY_DELAYS);

    // A bad hash is not retried.
    let (r, http) = download_setup(msi, &sha_of(b"other"), msi.len() as u64);
    pauses.borrow_mut().clear();
    let got = download_with_retry(&http, &r, dir.path(), &pk(), &mut |_| {}, &|d| {
        pauses.borrow_mut().push(d)
    });
    assert_eq!(got, Err(UpdateError::HashMismatch));
    assert!(pauses.borrow().is_empty());
}

#[test]
fn a_missing_signature_refuses_the_update_before_the_msi_is_fetched() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let sig_url = format!("{}.minisig", r.msi.url);
    let http = FakeHttp::default()
        .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
        .on(&sig_url, 404, b"")
        .on(&r.msi.url, 200, msi);
    let e = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap_err();
    assert_eq!(e, UpdateError::MissingSignature);
    assert!(!e.is_transient());
    assert_eq!(http.asked(), vec![r.sha256.url.clone(), sig_url]);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_signature_by_another_key_refuses_the_update_and_deletes_the_msi() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let other = TestKey::new();
    let e = download(&http, &r, dir.path(), &other.public(), &mut |_| {}).unwrap_err();
    assert_eq!(e, UpdateError::BadSignature);
    assert!(!e.is_transient());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_tampered_msi_with_a_matching_sha256_is_refused_by_its_signature() {
    // An attacker who can replace both the MSI and its .sha256 cannot forge the signature.
    let signed = b"MSI bytes of the new version";
    let evil = b"MSI bytes of an evil version";
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = download_setup(evil, &sha_of(evil), evil.len() as u64);
    let http = with_sig(
        FakeHttp::default()
            .on(&r.sha256.url, 200, sha_of(evil).as_bytes())
            .on(&r.msi.url, 200, evil),
        &r,
        signed,
    );
    assert_eq!(
        download(&http, &r, dir.path(), &pk(), &mut |_| {}),
        Err(UpdateError::BadSignature)
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_garbage_or_huge_signature_file_is_a_bad_signature() {
    let msi = b"MSI bytes";
    let sig_url = |r: &Release| format!("{}.minisig", r.msi.url);
    for body in [
        b"not a signature".to_vec(),
        vec![0xff, 0xfe, 0x00],
        vec![b'a'; release_key::MAX_SIG_BYTES as usize + 1],
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (r, _) = download_setup(msi, &sha_of(msi), msi.len() as u64);
        let http = FakeHttp::default()
            .on(&r.sha256.url, 200, sha_of(msi).as_bytes())
            .on(&sig_url(&r), 200, &body)
            .on(&r.msi.url, 200, msi);
        assert_eq!(
            download(&http, &r, dir.path(), &pk(), &mut |_| {}),
            Err(UpdateError::BadSignature)
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn a_kept_download_is_checked_against_the_signature_again() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let got = download(&http, &r, dir.path(), &pk(), &mut |_| {}).unwrap();
    assert!(got.path.is_file());
    // The kept MSI is not trusted on the next run if the key does not match.
    let other = TestKey::new();
    assert_eq!(
        download(&http, &r, dir.path(), &other.public(), &mut |_| {}),
        Err(UpdateError::BadSignature)
    );
    assert!(!got.path.exists());
}

#[test]
fn signature_failures_are_not_retried() {
    let msi = b"MSI bytes of the new version";
    let dir = tempfile::tempdir().unwrap();
    let (r, http) = download_setup(msi, &sha_of(msi), msi.len() as u64);
    let pauses = std::cell::RefCell::new(Vec::new());
    let got = download_with_retry(
        &http,
        &r,
        dir.path(),
        &TestKey::new().public(),
        &mut |_| {},
        &|d| pauses.borrow_mut().push(d),
    );
    assert_eq!(got, Err(UpdateError::BadSignature));
    assert!(pauses.borrow().is_empty());
}

#[test]
fn only_network_server_and_disk_errors_are_transient() {
    assert!(!UpdateError::MissingSignature.is_transient());
    assert!(!UpdateError::BadSignature.is_transient());
    assert!(!UpdateError::NoReleaseKey.is_transient());
    assert!(UpdateError::Offline.is_transient());
    assert!(UpdateError::Tls.is_transient());
    assert!(UpdateError::Http(503).is_transient());
    assert!(UpdateError::Io("disk".into()).is_transient());
    assert!(!UpdateError::Http(404).is_transient());
    assert!(!UpdateError::HashMismatch.is_transient());
    assert!(!UpdateError::WrongPackage.is_transient());
    assert!(!UpdateError::RateLimited.is_transient());
}

#[test]
fn the_check_is_due_every_six_hours_or_after_a_clock_change() {
    let now = 2_000_000_000;
    assert_eq!(CHECK_INTERVAL_SECS, 6 * 60 * 60);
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

#[test]
fn the_staged_version_comes_from_the_file_name() {
    let v = |s: &str| Version::parse(s).unwrap().0;
    assert_eq!(
        staged_version(Path::new(r"C:\data\updates\Peeper-0.4.0-x64.msi")),
        Some(v("0.4.0"))
    );
    assert_eq!(staged_version(Path::new("Peeper-x-x64.msi")), None);
    assert_eq!(staged_version(Path::new("Other-0.4.0-x64.msi")), None);
}
