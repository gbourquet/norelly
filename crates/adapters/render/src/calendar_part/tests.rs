#![allow(clippy::unwrap_used)]

use norelly_domain::calendar::itip::MAX_INVITATION_BYTES;
use norelly_domain::fetch_policy::PartPath;
use norelly_domain::ports::{CalendarPartExtractor, FetchedBody};

use super::MimeCalendarExtractor;

const ICS: &str = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n";

/// Invitation façon Google : texte, HTML et `text/calendar` en
/// alternatives, puis la même invitation en pièce jointe `invite.ics`.
fn google_like() -> Vec<u8> {
    format!(
        "From: Alice <alice@example.com>\r\n\
Subject: Invitation\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"ext\"\r\n\
\r\n\
--ext\r\n\
Content-Type: multipart/alternative; boundary=\"alt\"\r\n\
\r\n\
--alt\r\n\
Content-Type: text/plain; charset=UTF-8\r\n\
\r\n\
Vous êtes invité.\r\n\
--alt\r\n\
Content-Type: text/html; charset=UTF-8\r\n\
\r\n\
<p>Vous êtes invité.</p>\r\n\
--alt\r\n\
Content-Type: text/calendar; charset=UTF-8; method=REQUEST\r\n\
Content-Transfer-Encoding: 7bit\r\n\
\r\n\
{ICS}\
--alt--\r\n\
--ext\r\n\
Content-Type: application/ics; name=\"invite.ics\"\r\n\
Content-Disposition: attachment; filename=\"invite.ics\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
QkVHSU46VkNBTEVOREFSDQpFTkQ6VkNBTEVOREFSDQo=\r\n\
--ext--\r\n"
    )
    .into_bytes()
}

/// Invitation façon Outlook : la seule partie iCalendar est une pièce
/// jointe encodée en base64.
fn attachment_only() -> Vec<u8> {
    "From: Alice <alice@example.com>\r\n\
Subject: Invitation\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"ext\"\r\n\
\r\n\
--ext\r\n\
Content-Type: text/plain; charset=UTF-8\r\n\
\r\n\
Bonjour\r\n\
--ext\r\n\
Content-Type: text/calendar; name=\"invite.ics\"; method=REQUEST\r\n\
Content-Disposition: attachment; filename=\"invite.ics\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
QkVHSU46VkNBTEVOREFSDQpFTkQ6VkNBTEVOREFSDQo=\r\n\
--ext--\r\n"
        .as_bytes()
        .to_vec()
}

fn extract(body: &FetchedBody) -> Option<String> {
    MimeCalendarExtractor
        .calendar_part(body, None)
        .map(|bytes| String::from_utf8(bytes).unwrap())
}

#[test]
fn alternative_text_calendar_d_abord() {
    assert_eq!(
        extract(&FetchedBody::Full(google_like())).as_deref(),
        // Le dernier saut de ligne appartient à la frontière (RFC 2046).
        Some(ICS.trim_end())
    );
}

#[test]
fn piece_jointe_ics_decodee() {
    assert_eq!(
        extract(&FetchedBody::Full(attachment_only())).as_deref(),
        Some("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n")
    );
}

#[test]
fn message_sans_agenda() {
    let plain = b"From: a@example.com\r\nSubject: x\r\n\r\nBonjour\r\n".to_vec();
    assert_eq!(extract(&FetchedBody::Full(plain)), None);
}

#[test]
fn partie_trop_grosse_ignoree() {
    let big = format!(
        "Content-Type: text/calendar; method=REQUEST\r\n\r\n{}",
        "X".repeat(MAX_INVITATION_BYTES + 1)
    );
    assert_eq!(extract(&FetchedBody::Full(big.into_bytes())), None);
}

#[test]
fn corps_partiel_avec_la_partie_telechargee() {
    let header = b"From: a@example.com\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/alternative; boundary=\"alt\"\r\n\r\n"
        .to_vec();
    let text = b"Content-Type: text/plain\r\n\r\nBonjour\r\n".to_vec();
    let calendar = format!("Content-Type: text/calendar; method=REQUEST\r\n\r\n{ICS}").into_bytes();
    let body = FetchedBody::Partial {
        header,
        parts: vec![
            (PartPath::parse("1").unwrap(), text.clone()),
            (PartPath::parse("2").unwrap(), calendar),
        ],
    };
    assert_eq!(extract(&body).as_deref(), Some(ICS));
    let without = FetchedBody::Partial {
        header: b"From: a@example.com\r\n\r\n".to_vec(),
        parts: vec![(PartPath::parse("1").unwrap(), text)],
    };
    assert_eq!(extract(&without), None);
}
