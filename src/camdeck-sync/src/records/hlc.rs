//! Hybrid logical clock stamps for record versions (ADR-0063).
//!
//! A stamp is `<13-digit unix ms>-<6-digit counter>-<writer uuid>`, the format the server checks.
//! Every part is fixed width, so plain text order is time order, and the writer uuid breaks ties.

use std::cmp::Ordering;
use std::fmt;

use thiserror::Error;

/// How far ahead of the local clock a remote stamp may be before it is refused (24 hours).
pub const MAX_AHEAD_MS: u64 = 24 * 60 * 60 * 1000;

/// Largest counter value; the next stamp in the same millisecond moves to the next millisecond.
const MAX_COUNTER: u32 = 999_999;
/// Largest millisecond value that still fits 13 digits.
const MAX_MS: u64 = 9_999_999_999_999;

/// Why a stamp was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HlcError {
    /// Not `<13 digits>-<6 digits>-<lowercase uuid>`.
    #[error("malformed clock stamp")]
    Malformed,
    /// More than [`MAX_AHEAD_MS`] ahead of the local clock.
    #[error("clock stamp too far in the future")]
    TooFarAhead,
}

/// One clock stamp. Ordering is the text order of [`Hlc::to_string`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hlc {
    ms: u64,
    counter: u32,
    writer: String,
}

impl Hlc {
    /// Parse the wire form, refusing anything the server regex would refuse.
    pub fn parse(text: &str) -> Result<Hlc, HlcError> {
        let bytes = text.as_bytes();
        if bytes.len() != 13 + 1 + 6 + 1 + 36 || bytes[13] != b'-' || bytes[20] != b'-' {
            return Err(HlcError::Malformed);
        }
        let ms = digits(&text[..13])?;
        let counter = u32::try_from(digits(&text[14..20])?).map_err(|_| HlcError::Malformed)?;
        let writer = &text[21..];
        if !is_uuid(writer) {
            return Err(HlcError::Malformed);
        }
        Ok(Hlc {
            ms,
            counter,
            writer: writer.to_owned(),
        })
    }

    /// Unix milliseconds of the stamp.
    pub fn ms(&self) -> u64 {
        self.ms
    }

    /// This stamp, or one at `ms` (counter zero, same writer) when it is later than `ms`.
    pub fn capped_at(&self, ms: u64) -> Hlc {
        if self.ms <= ms {
            return self.clone();
        }
        Hlc {
            ms,
            counter: 0,
            writer: self.writer.clone(),
        }
    }

    /// A text bound that sorts below every stamp at or after `ms`, for `hlc=gt.` filters.
    pub fn floor(ms: u64) -> String {
        format!("{:013}-000000-", ms.min(MAX_MS))
    }
}

impl Ord for Hlc {
    fn cmp(&self, other: &Hlc) -> Ordering {
        (self.ms, self.counter, &self.writer).cmp(&(other.ms, other.counter, &other.writer))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Hlc) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:013}-{:06}-{}", self.ms, self.counter, self.writer)
    }
}

/// The local clock of one writer: stamps never go backwards and stay above every stamp seen.
#[derive(Debug, Clone)]
pub struct HlcClock {
    writer: String,
    last: Option<Hlc>,
}

impl HlcClock {
    /// A clock for `writer` (a lowercase uuid) that resumes after `last`, if any.
    pub fn new(writer: &str, last: Option<Hlc>) -> Result<HlcClock, HlcError> {
        if !is_uuid(writer) {
            return Err(HlcError::Malformed);
        }
        Ok(HlcClock {
            writer: writer.to_owned(),
            last,
        })
    }

    /// The highest stamp made or seen so far.
    pub fn last(&self) -> Option<&Hlc> {
        self.last.as_ref()
    }

    /// A new stamp above every stamp made or seen, at `now_ms` when the wall clock is ahead.
    pub fn stamp(&mut self, now_ms: u64) -> Hlc {
        let now_ms = now_ms.min(MAX_MS);
        let next = match &self.last {
            Some(last) if last.ms >= now_ms => {
                if last.counter >= MAX_COUNTER {
                    (last.ms.saturating_add(1).min(MAX_MS), 0)
                } else {
                    (last.ms, last.counter + 1)
                }
            }
            _ => (now_ms, 0),
        };
        // A larger ms, or the same ms with a larger counter, sorts above `last` whatever its writer.
        let hlc = Hlc {
            ms: next.0,
            counter: next.1,
            writer: self.writer.clone(),
        };
        self.last = Some(hlc.clone());
        hlc
    }

    /// Take in a remote stamp. One more than [`MAX_AHEAD_MS`] ahead of `now_ms` is refused and
    /// leaves the clock as it was.
    pub fn observe(&mut self, remote: &Hlc, now_ms: u64) -> Result<(), HlcError> {
        if remote.ms > now_ms.saturating_add(MAX_AHEAD_MS) {
            return Err(HlcError::TooFarAhead);
        }
        if self.last.as_ref().is_none_or(|last| remote > last) {
            self.last = Some(remote.clone());
        }
        Ok(())
    }
}

fn digits(text: &str) -> Result<u64, HlcError> {
    if text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().map_err(|_| HlcError::Malformed)
    } else {
        Err(HlcError::Malformed)
    }
}

/// A lowercase hyphenated uuid (8-4-4-4-12 hex).
pub(crate) fn is_uuid(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, &c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const W1: &str = "00000000-0000-4000-8000-000000000001";
    const W2: &str = "00000000-0000-4000-8000-000000000002";

    #[test]
    fn parse_and_format_round_trip() {
        let text = format!("1765000000000-000042-{W1}");
        let hlc = Hlc::parse(&text).expect("valid");
        assert_eq!(hlc.ms(), 1_765_000_000_000);
        assert_eq!(hlc.to_string(), text);
    }

    #[test]
    fn parse_refuses_what_the_server_refuses() {
        for bad in [
            String::new(),
            format!("176500000000-000042-{W1}"),
            format!("1765000000000-00042-{W1}"),
            format!(
                "1765000000000-000042-{}",
                W1.to_uppercase().replace('-', "_")
            ),
            format!("1765000000000_000042-{W1}"),
            format!("1765000000000-000042-{W1}x"),
            format!("17650000000a0-000042-{W1}"),
            "1765000000000-000042-00000000-0000-4000-8000-00000000000G".to_owned(),
        ] {
            assert_eq!(Hlc::parse(&bad), Err(HlcError::Malformed), "{bad}");
        }
    }

    #[test]
    fn order_matches_text_order() {
        let a = Hlc::parse(&format!("1765000000000-000001-{W2}")).expect("a");
        let b = Hlc::parse(&format!("1765000000000-000002-{W1}")).expect("b");
        let c = Hlc::parse(&format!("1765000000000-000002-{W2}")).expect("c");
        assert!(a < b && b < c);
        assert!(a.to_string() < b.to_string() && b.to_string() < c.to_string());
    }

    #[test]
    fn stamps_strictly_increase_even_when_the_wall_clock_goes_back() {
        let mut clock = HlcClock::new(W1, None).expect("clock");
        let a = clock.stamp(1_000);
        let b = clock.stamp(1_000);
        let c = clock.stamp(500);
        let d = clock.stamp(2_000);
        assert!(a < b && b < c && c < d);
        assert_eq!(d.ms(), 2_000);
    }

    #[test]
    fn counter_overflow_moves_to_the_next_millisecond() {
        let last = Hlc::parse(&format!("0000000001000-999999-{W1}")).expect("last");
        let mut clock = HlcClock::new(W1, Some(last.clone())).expect("clock");
        let next = clock.stamp(1_000);
        assert!(next > last);
        assert_eq!(next.to_string(), format!("0000000001001-000000-{W1}"));
    }

    #[test]
    fn stamp_after_observing_a_larger_writer_still_sorts_above() {
        let mut clock = HlcClock::new(W1, None).expect("clock");
        let remote = Hlc::parse(&format!("0000000001000-000005-{W2}")).expect("remote");
        clock.observe(&remote, 1_000).expect("observe");
        let mine = clock.stamp(1_000);
        assert!(mine > remote);
    }

    #[test]
    fn observe_refuses_stamps_more_than_a_day_ahead() {
        let mut clock = HlcClock::new(W1, None).expect("clock");
        let ok = Hlc::parse(&format!("{:013}-000000-{W2}", 1_000 + MAX_AHEAD_MS)).expect("ok");
        let far = Hlc::parse(&format!("{:013}-000000-{W2}", 1_001 + MAX_AHEAD_MS)).expect("far");
        assert_eq!(clock.observe(&far, 1_000), Err(HlcError::TooFarAhead));
        assert!(clock.last().is_none());
        assert_eq!(clock.observe(&ok, 1_000), Ok(()));
        assert!(clock.stamp(1_000) > ok);
    }

    #[test]
    fn floor_sorts_below_every_stamp_of_that_millisecond() {
        let floor = Hlc::floor(1_000);
        let at = format!("0000000001000-000000-{W1}");
        let before = format!("0000000000999-999999-{W2}");
        assert!(floor.as_str() < at.as_str());
        assert!(floor.as_str() > before.as_str());
    }

    #[test]
    fn capped_at_keeps_earlier_stamps_and_lowers_later_ones() {
        let hlc = Hlc::parse(&format!("0000000000100-000007-{W1}")).expect("valid");
        assert_eq!(hlc.capped_at(100), hlc);
        assert_eq!(hlc.capped_at(500), hlc);
        let capped = hlc.capped_at(40);
        assert_eq!(capped.to_string(), format!("0000000000040-000000-{W1}"));
        assert!(Hlc::parse(&capped.to_string()).is_ok());
    }

    #[test]
    fn clock_refuses_a_bad_writer() {
        assert!(HlcClock::new("not-a-uuid", None).is_err());
    }
}
