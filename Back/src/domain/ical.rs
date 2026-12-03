//! iCalendar feeds of the platforms (F014, ADR-0022): reading the few properties Airbnb and
//! Booking send, writing the site's export, and telling a double booking from an echo.
//!
//! Pure functions: no network, no database.

use std::fmt::Write as _;

use time::{Date, Month, OffsetDateTime, UtcOffset};

use crate::domain::calendar::DateRange;

/// Largest feed read.
pub const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
/// Text of every exported event.
const NOT_AVAILABLE: &str = "Not available";

/// An event of a platform's feed: its stable id and its nights (end excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEvent {
    pub uid: String,
    pub start: Date,
    pub end: Date,
}

/// Why a feed cannot be used; the text is shown to the owners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FeedError {
    #[error("adresse injoignable")]
    Unreachable,
    #[error("la plateforme ne répond pas assez vite")]
    Timeout,
    #[error("la plateforme refuse le lien (adresse périmée ?)")]
    Refused,
    #[error("ce lien ne donne pas un calendrier iCal")]
    NotCalendar,
    #[error("calendrier trop volumineux")]
    TooLarge,
}

impl FeedError {
    /// Stored name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::Timeout => "timeout",
            Self::Refused => "refused",
            Self::NotCalendar => "not_calendar",
            Self::TooLarge => "too_large",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Unreachable,
            Self::Timeout,
            Self::Refused,
            Self::NotCalendar,
            Self::TooLarge,
        ]
        .into_iter()
        .find(|error| error.as_str() == value)
    }
}

/// Lines of a feed with folded lines joined (RFC 5545 §3.1).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t'))
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        lines.push(line.to_owned());
    }
    lines
}

/// `YYYYMMDD` at the start of a value (a date, or the date of a date-time).
fn date_of(value: &str) -> Option<Date> {
    let digits = value.get(..8)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i32 = digits[..4].parse().ok()?;
    let month: u8 = digits[4..6].parse().ok()?;
    let day: u8 = digits[6..8].parse().ok()?;
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

/// Name (without parameters) and value of a content line.
fn property(line: &str) -> Option<(String, &str)> {
    let (head, value) = line.split_once(':')?;
    let name = head.split(';').next()?.trim().to_ascii_uppercase();
    Some((name, value.trim()))
}

/// Events of a feed. Events without `UID` or `DTSTART` are skipped; without `DTEND`, an
/// event lasts one night; an end not after the start is one night too.
///
/// # Errors
///
/// [`FeedError::NotCalendar`] when the text is not an iCalendar object.
pub fn parse_feed(bytes: &[u8]) -> Result<Vec<FeedEvent>, FeedError> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    if !text
        .trim_start()
        .to_ascii_uppercase()
        .starts_with("BEGIN:VCALENDAR")
    {
        return Err(FeedError::NotCalendar);
    }
    let mut events = Vec::new();
    let mut current: Option<(Option<String>, Option<Date>, Option<Date>)> = None;
    for line in unfold(text) {
        let Some((name, value)) = property(&line) else {
            continue;
        };
        match (name.as_str(), value.to_ascii_uppercase().as_str()) {
            ("BEGIN", "VEVENT") => current = Some((None, None, None)),
            ("END", "VEVENT") => {
                if let Some((Some(uid), Some(start), end)) = current.take() {
                    let end = end
                        .filter(|end| *end > start)
                        .or_else(|| start.next_day())
                        .unwrap_or(start);
                    events.push(FeedEvent { uid, start, end });
                }
            }
            _ => {
                if let Some((uid, start, end)) = current.as_mut() {
                    match name.as_str() {
                        "UID" if !value.is_empty() => {
                            *uid = Some(value.chars().take(255).collect());
                        }
                        "DTSTART" => *start = date_of(value),
                        "DTEND" => *end = date_of(value),
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(events)
}

/// A night range of the export with its stable id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportEvent {
    pub uid: String,
    pub start: Date,
    pub end: Date,
}

fn ical_date(date: Date) -> String {
    format!(
        "{:04}{:02}{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// Appends a content line, folded at 75 octets, ended by CRLF.
fn push_line(out: &mut String, line: &str) {
    let mut width = 0;
    for character in line.chars() {
        let size = character.len_utf8();
        if width + size > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(character);
        width += size;
    }
    out.push_str("\r\n");
}

/// The site's export (RFC 5545): every event "Not available", all day, nothing else.
#[must_use]
pub fn write_export(events: &[ExportEvent], stamp: OffsetDateTime, product: &str) -> String {
    let stamp = stamp.to_offset(UtcOffset::UTC);
    let stamp = format!(
        "{}T{:02}{:02}{:02}Z",
        ical_date(stamp.date()),
        stamp.hour(),
        stamp.minute(),
        stamp.second()
    );
    let mut out = String::new();
    push_line(&mut out, "BEGIN:VCALENDAR");
    push_line(&mut out, "VERSION:2.0");
    push_line(&mut out, &format!("PRODID:-//{product}//FR"));
    push_line(&mut out, "CALSCALE:GREGORIAN");
    push_line(&mut out, "METHOD:PUBLISH");
    for event in events {
        push_line(&mut out, "BEGIN:VEVENT");
        push_line(&mut out, &format!("UID:{}", event.uid));
        push_line(&mut out, &format!("DTSTAMP:{stamp}"));
        let mut line = String::new();
        let _ = write!(line, "DTSTART;VALUE=DATE:{}", ical_date(event.start));
        push_line(&mut out, &line);
        push_line(
            &mut out,
            &format!("DTEND;VALUE=DATE:{}", ical_date(event.end)),
        );
        push_line(&mut out, &format!("SUMMARY:{NOT_AVAILABLE}"));
        push_line(&mut out, "TRANSP:OPAQUE");
        push_line(&mut out, "END:VEVENT");
    }
    push_line(&mut out, "END:VCALENDAR");
    out
}

/// Whether an imported stay is a double booking: it shares a night with one of `others`
/// (the site's own stays and the other platforms' stays), and is not an echo, that is an
/// exact copy of the dates of one of them.
#[must_use]
pub fn is_conflict(stay: &DateRange, others: &[DateRange]) -> bool {
    !others.iter().any(|other| other == stay) && others.iter().any(|other| other.overlaps(stay))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::macros::{date, datetime};

    use super::*;

    const AIRBNB: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Airbnb Inc//Hosting Calendar 0.8.8//EN\r\n\
        VERSION:2.0\r\nBEGIN:VEVENT\r\nDTEND;VALUE=DATE:20270714\r\n\
        DTSTART;VALUE=DATE:20270710\r\nUID:1418fb94e984-a7c4bb10f4c\r\n 8dc0f7c3b1b7@airbnb.com\r\n\
        SUMMARY:Reserved\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20270801T140000Z\r\n\
        UID:no-end@booking.com\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:no uid\r\n\
        DTSTART;VALUE=DATE:20270901\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn f014_s01_reads_the_events_of_a_platform() {
        let events = parse_feed(AIRBNB.as_bytes()).unwrap();
        assert_eq!(
            events,
            vec![
                FeedEvent {
                    uid: "1418fb94e984-a7c4bb10f4c8dc0f7c3b1b7@airbnb.com".to_owned(),
                    start: date!(2027 - 07 - 10),
                    end: date!(2027 - 07 - 14),
                },
                FeedEvent {
                    uid: "no-end@booking.com".to_owned(),
                    start: date!(2027 - 08 - 01),
                    end: date!(2027 - 08 - 02),
                },
            ]
        );
    }

    #[test]
    fn anything_else_than_a_calendar_is_refused() {
        assert_eq!(
            parse_feed(b"<html>Login</html>"),
            Err(FeedError::NotCalendar)
        );
        assert_eq!(
            parse_feed(b"BEGIN:VCALENDAR\nEND:VCALENDAR\n"),
            Ok(Vec::new())
        );
        for error in [FeedError::Timeout, FeedError::TooLarge, FeedError::Refused] {
            assert_eq!(FeedError::parse(error.as_str()), Some(error));
        }
    }

    #[test]
    fn f014_s04_export_says_only_not_available() {
        let export = write_export(
            &[ExportEvent {
                uid: "booking-1@site".to_owned(),
                start: date!(2027 - 07 - 10),
                end: date!(2027 - 07 - 14),
            }],
            datetime!(2027-03-01 10:00 UTC),
            "La Petite Grange",
        );
        assert!(export.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(export.contains("DTSTART;VALUE=DATE:20270710\r\nDTEND;VALUE=DATE:20270714\r\n"));
        assert!(export.contains("DTSTAMP:20270301T100000Z\r\n"));
        assert!(export.contains("SUMMARY:Not available\r\n"));
        assert!(export.ends_with("END:VCALENDAR\r\n"));
        assert!(!export.contains("\n\n"));
        // The export reads back as the same nights.
        assert_eq!(
            parse_feed(export.as_bytes()).unwrap()[0].end,
            date!(2027 - 07 - 14)
        );
    }

    #[test]
    fn long_lines_are_folded() {
        let mut out = String::new();
        push_line(&mut out, &format!("UID:{}", "é".repeat(60)));
        assert!(out.lines().all(|line| line.len() <= 75));
        assert_eq!(unfold(&out)[0], format!("UID:{}", "é".repeat(60)));
    }

    #[test]
    fn f014_s07_conflict_or_echo() {
        let range = |start, end| DateRange {
            start,
            end: Some(end),
        };
        let direct = range(date!(2027 - 07 - 10), date!(2027 - 07 - 14));
        assert!(is_conflict(
            &range(date!(2027 - 07 - 12), date!(2027 - 07 - 15)),
            &[direct]
        ));
        assert!(!is_conflict(&direct, &[direct]));
        assert!(!is_conflict(
            &range(date!(2027 - 07 - 14), date!(2027 - 07 - 16)),
            &[direct]
        ));
    }
}
