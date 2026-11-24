//! Owner-run end-to-end test (pure protocol, no vendor DLL).
//!
//! The owner types the account, password and verification code with echo off; they live only
//! in [`Secret`]s in this process. The run logs in, lists devices, fetches a VTDU token and the
//! stream key, records `--seconds` (10) of live view through the VTM client, optionally counts
//! the SD recordings of the last 24 h, and writes ONLY the redacted [`Report`]: step codes,
//! connection mode, byte counts, codec and AU counts. Every secret of the run (credentials,
//! session, tokens, URLs, device serial) is scrubbed from it, and the write is refused if one
//! still appears.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::cloud::{
    Cloud, CloudError, LoginOutcome, b64url_decode, feature_code, md5_hex, playback_url,
};
use crate::console::{ask, ask_secret};
use crate::crypto::StreamKey;
use crate::https::WinHttp;
use crate::redact::Secret;
use crate::report::Report;
use crate::stream::{Container, Crypt, Pipeline};
use crate::vtm::{self, Event};

pub struct Args {
    pub out: PathBuf,
    pub seconds: u64,
    pub records: bool,
    pub playback: bool,
}

pub fn parse_args(rest: &[String]) -> Result<Args, String> {
    let mut a = Args {
        out: "ezviz-owner-result.json".into(),
        seconds: 10,
        records: true,
        playback: true,
    };
    let mut it = rest.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--out" => a.out = it.next().ok_or("--out needs a path")?.into(),
            "--seconds" => {
                a.seconds = it
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|s| (1..=120).contains(s))
                    .ok_or("--seconds needs 1..120")?
            }
            "--no-records" => a.records = false,
            "--no-playback" => a.playback = false,
            o => return Err(format!("unknown owner-test option {o}")),
        }
    }
    Ok(a)
}

/// Stable per-machine feature code, so the account sees one terminal across runs.
fn machine_feature_code() -> String {
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let h = md5_hex(format!("camdeck-ezviz-cas:{name}").as_bytes());
    let mut mac = [0u8; 6];
    for (i, m) in mac.iter_mut().enumerate() {
        *m = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap_or(0);
    }
    mac[0] = (mac[0] | 0x02) & 0xfe; // locally administered, unicast
    feature_code(mac)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

struct Run {
    report: Report,
    secrets: Vec<Secret>,
}

impl Run {
    fn keep(&mut self, s: &Secret) {
        if !s.is_empty() {
            self.secrets.push(s.clone());
        }
    }

    fn cloud_step<V>(&mut self, name: &str, r: Result<V, CloudError>) -> Result<V, String> {
        match r {
            Ok(v) => {
                self.report.step(name, "ok");
                Ok(v)
            }
            Err(e) => {
                self.report.step(
                    name,
                    e.code
                        .map_or_else(|| e.reason.to_string(), |c| format!("{c} {}", e.reason)),
                );
                Err(format!("{name} failed: {}", e.reason))
            }
        }
    }
}

pub fn run(o: &crate::cli::Opts) -> Result<(), String> {
    let args = parse_args(&o.rest)?;
    let mut run = Run {
        report: Report::default(),
        secrets: Vec::new(),
    };
    let result = steps(&args, &mut run);
    if let Err(e) = &result {
        run.report.note(format!("stopped: {e}"));
    }
    let refs: Vec<&Secret> = run.secrets.iter().collect();
    run.report
        .write(&args.out, &refs)
        .map_err(|e| format!("writing the result file: {e}"))?;
    eprintln!("Result file written: {}", args.out.display());
    result
}

fn steps(args: &Args, run: &mut Run) -> Result<(), String> {
    eprintln!("EZVIZ owner test. Nothing you type is shown, logged or saved.");
    let account = ask_secret("EZVIZ account (email or phone): ").map_err(|e| e.to_string())?;
    let password = ask_secret("Password: ").map_err(|e| e.to_string())?;
    run.keep(&account);
    run.keep(&password);
    run.keep(&Secret::new(md5_hex(password.expose().as_bytes())));

    let http = WinHttp;
    let mut cloud = Cloud::new(&http, machine_feature_code());
    let first = cloud.login(account.expose(), &password, None);
    let session = match run.cloud_step("login", first)? {
        LoginOutcome::Ok(s) => s,
        LoginOutcome::NeedCode { contact } => {
            let channel = match &contact {
                Some(c) => {
                    run.keep(&c.address);
                    let sent = cloud.send_code(c);
                    run.cloud_step("send_code", sent)?;
                    eprintln!(
                        "A verification code was sent ({}).",
                        if c.channel == 3 { "email" } else { "SMS" }
                    );
                    c.channel
                }
                None => {
                    eprintln!(
                        "Confirm the login in the EZVIZ app if asked, then enter the code it shows."
                    );
                    0
                }
            };
            let code = ask_secret("Verification code: ").map_err(|e| e.to_string())?;
            run.keep(&code);
            let second = cloud.login(account.expose(), &password, Some((&code, channel)));
            match run.cloud_step("login_code", second)? {
                LoginOutcome::Ok(s) => s,
                LoginOutcome::NeedCode { .. } => return Err("the code was not accepted".into()),
            }
        }
    };
    run.keep(&session.session_id);
    run.keep(&session.rf_session_id);
    drop(password);

    let pl = cloud.page_list();
    let pl = run.cloud_step("pagelist", pl)?;
    run.report.note(format!("devices {}", pl.resources.len()));
    if pl.resources.is_empty() {
        return Err("no camera on this account".into());
    }
    for (i, r) in pl.resources.iter().enumerate() {
        eprintln!("  [{i}] camera {} channel {}", r.serial, r.channel);
    }
    let pick = if pl.resources.len() == 1 {
        0
    } else {
        ask("Camera number: ")
            .map_err(|e| e.to_string())?
            .trim()
            .parse()
            .unwrap_or(usize::MAX)
    };
    let res = pl.resources.get(pick).ok_or("no such camera")?.clone();
    for r in &pl.resources {
        run.keep(&Secret::new(r.serial.clone()));
        run.keep(&Secret::new(r.resource_id.clone()));
    }
    let server = pl
        .vtm_for(&res.resource_id)
        .cloned()
        .ok_or("no VTM server for this camera")?;
    run.keep(&Secret::new(server.host.clone()));

    let tokens = cloud.vtdu_tokens();
    let tokens = run.cloud_step("vtdutoken2", tokens)?;
    tokens.iter().for_each(|t| run.keep(t));
    let token = tokens.first().cloned().ok_or("no VTDU token")?;
    let key = cloud.encrypt_key(&res.serial);
    let key = match key {
        Ok(k) => {
            run.report.step("encryptkey", "ok");
            run.keep(&k);
            Some(k)
        }
        Err(e) => {
            run.report.step(
                "encryptkey",
                e.code
                    .map_or_else(|| e.reason.to_string(), |c| format!("{c} {}", e.reason)),
            );
            None
        }
    };

    let url = crate::cloud::live_url(&server, &res, &token, 1, now_ms());
    run.keep(&url);
    let live = stream(
        run,
        "live",
        &url,
        false,
        key.as_ref(),
        Duration::from_secs(args.seconds),
    );

    if args.records {
        let end = (now_ms() / 1000) as i64;
        let begin = end - 86_400;
        let rr = crate::records::query(
            |a, b, size| {
                cloud
                    .search_records_v2(&res.serial, res.channel, a, b, size)
                    .map_err(|e| e.to_string())
            },
            begin,
            end,
        );
        match rr {
            Ok((recs, st)) => {
                run.report.step("records", "ok");
                run.report.note(format!(
                    "records_24h {} queries {} splits {}",
                    recs.len(),
                    st.queries,
                    st.splits
                ));
                if args.playback
                    && let Some(&(s, e)) = recs.last()
                {
                    let e = e.min(s + args.seconds as i64);
                    let tokens = cloud.vtdu_tokens();
                    let token = run
                        .cloud_step("vtdutoken2_playback", tokens)?
                        .into_iter()
                        .next()
                        .ok_or("no VTDU token")?;
                    run.keep(&token);
                    let purl = playback_url(
                        &server,
                        &res,
                        &token,
                        &crate::cloud::vtm_time(s),
                        &crate::cloud::vtm_time(e),
                        None,
                        now_ms(),
                    );
                    run.keep(&purl);
                    let _ = stream(
                        run,
                        "playback",
                        &purl,
                        true,
                        key.as_ref(),
                        Duration::from_secs(args.seconds + 10),
                    );
                }
            }
            Err(e) => run.report.step("records", e.to_string()),
        }
    }
    live
}

/// Runs one VTM stream for up to `dur` and records its counters under `name`.
fn stream(
    run: &mut Run,
    name: &str,
    url: &Secret,
    playback: bool,
    key: Option<&Secret>,
    dur: Duration,
) -> Result<(), String> {
    let mut client = vtm::Client::new(vtm::Tcp::default(), playback);
    let t0 = Instant::now();
    let started = client.start(url, None, Duration::from_secs(10)).cloned();
    let info = match started {
        Ok(i) => i,
        Err(e) => {
            run.report
                .step(&format!("{name}_streaminfo"), e.to_string());
            return Err(format!("{name}: {e}"));
        }
    };
    run.report.step(&format!("{name}_streaminfo"), info.result);
    for s in [&info.streamssn, &info.vtmstreamkey, &info.streamurl]
        .into_iter()
        .flatten()
    {
        run.keep(s);
    }
    let head = info.streamhead.as_deref().and_then(b64url_decode);
    let mut p = Pipeline::new(
        std::io::sink(),
        head.as_deref(),
        key.map(StreamKey::from_code),
    );
    let mut first_au = None;
    let mut end = "deadline";
    let mut err = None;
    while t0.elapsed() < dur {
        match client.next_event() {
            Ok(Event::Media(b)) => {
                if let Err(e) = p.push(&b) {
                    err = Some(e.to_string());
                    break;
                }
                if first_au.is_none() && p.sink.stats.aus > 0 {
                    first_au = Some(t0.elapsed().as_millis() as u64);
                }
            }
            Ok(Event::Idle) => {}
            Ok(Event::Eof) => {
                end = "eof";
                break;
            }
            Err(e) => {
                err = Some(e.to_string());
                break;
            }
        }
    }
    client.close();
    let _ = p.finish();
    let s = &p.sink.stats;
    let c = client.counters;
    let r = &mut run.report;
    r.step(&format!("{name}_end"), err.as_deref().unwrap_or(end));
    if name == "live" {
        r.connection_mode = Some(format!("vtm-tcp redirects={}", c.redirects));
        r.bytes_raw = p.raw_bytes;
        r.bytes_video = s.video_bytes;
        r.bytes_audio = s.audio_bytes;
        r.codec = s.codec.map(|c| format!("{c:?}"));
        r.audio_codec = s.audio_codec.map(|c| format!("{c:?}"));
        r.aus = s.aus;
        r.keyframes = s.keyframes;
        r.duration_ms = t0.elapsed().as_millis() as u64;
        r.first_au_ms = first_au;
        r.encrypted = match p.crypt {
            Crypt::Clear => Some(false),
            Crypt::Encrypted(_) => Some(true),
            _ => None,
        };
    }
    let container = match p.container {
        Container::Ps => "ps",
        Container::Rtp => "rtp",
        Container::Unknown => "none",
    };
    r.note(format!(
        "{name}: container {container} crypt {:?} imkh {} raw {} aus {} key {} audio {} dropped {} packets {} control {} keepalives {} ms {}",
        p.crypt,
        p.header.is_some(),
        p.raw_bytes,
        s.aus,
        s.keyframes,
        s.audio_units,
        s.dropped_before_key + p.dropped_pending,
        c.packets,
        c.control,
        c.keepalives_sent,
        t0.elapsed().as_millis()
    ));
    match err {
        Some(e) if name == "live" => Err(format!("{name}: {e}")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_and_feature_code() {
        let a = parse_args(&["--seconds".into(), "5".into(), "--no-records".into()]).unwrap();
        assert_eq!((a.seconds, a.records), (5, false));
        assert!(parse_args(&["--seconds".into(), "0".into()]).is_err());
        assert!(parse_args(&["--bogus".into()]).is_err());
        let f = machine_feature_code();
        assert_eq!(f, machine_feature_code());
        assert_eq!(f.len(), 32);
    }

    #[test]
    fn run_report_scrubs_every_kept_secret() {
        let mut run = Run {
            report: Report::default(),
            secrets: Vec::new(),
        };
        let url = Secret::new("ysproto://vtm.example:8554/live?dev=C12345678&chn=1&ssn=tok-abcdef");
        for s in [
            "owner@example.com",
            "hunter22",
            "123456",
            "C12345678",
            "tok-abcdef",
        ] {
            run.keep(&Secret::new(s));
        }
        run.keep(&url);
        run.keep(&Secret::new(""));
        run.report.step("login", "ok");
        run.report.note(format!(
            "stopped: connect {} failed for owner@example.com code 123456",
            url.expose()
        ));
        run.report
            .note("live: camera C12345678 token tok-abcdef".to_string());
        let refs: Vec<&Secret> = run.secrets.iter().collect();
        let json = run.report.to_json(&refs);
        for s in [
            "owner@example.com",
            "hunter22",
            "123456",
            "C12345678",
            "tok-abcdef",
            "vtm.example",
        ] {
            assert!(!json.contains(s), "{s} leaked: {json}");
        }
        assert!(!crate::report::leaks(&json, &refs));
        assert!(json.contains("login"));
    }
}
