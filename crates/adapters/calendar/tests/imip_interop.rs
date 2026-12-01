//! Interopérabilité des invitations envoyées : la réunion organisée dans
//! Norelly s'écrit comme les invitations de Google Agenda et d'Outlook
//! (exemples ci-dessous, anonymisés), et ces invitations se relisent et
//! se réécrivent sans perte de ce qui compte.
#![allow(clippy::unwrap_used)]

use norelly_calendar::{ICalendarCodec, JiffTimeZones};
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::edit::{DraftTimes, EventDraft, new_event};
use norelly_domain::calendar::imip::{DraftParticipants, shared_object};
use norelly_domain::calendar::itip::{ItipMessage, Method, PartStat};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::CalendarCodec;

/// Invitation de Google Agenda (`multipart/alternative`, partie
/// `text/calendar; method=REQUEST`).
const GOOGLE: &str = "BEGIN:VCALENDAR\r\n\
PRODID:-//Google Inc//Google Calendar 70.9054//EN\r\n\
VERSION:2.0\r\n\
CALSCALE:GREGORIAN\r\n\
METHOD:REQUEST\r\n\
BEGIN:VTIMEZONE\r\n\
TZID:Europe/Paris\r\n\
X-LIC-LOCATION:Europe/Paris\r\n\
BEGIN:DAYLIGHT\r\n\
TZOFFSETFROM:+0100\r\n\
TZOFFSETTO:+0200\r\n\
TZNAME:GMT+2\r\n\
DTSTART:19700329T020000\r\n\
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\n\
END:DAYLIGHT\r\n\
BEGIN:STANDARD\r\n\
TZOFFSETFROM:+0200\r\n\
TZOFFSETTO:+0100\r\n\
TZNAME:GMT+1\r\n\
DTSTART:19701025T030000\r\n\
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\n\
END:STANDARD\r\n\
END:VTIMEZONE\r\n\
BEGIN:VEVENT\r\n\
DTSTART;TZID=Europe/Paris:20261207T100000\r\n\
DTEND;TZID=Europe/Paris:20261207T110000\r\n\
DTSTAMP:20261201T093000Z\r\n\
ORGANIZER;CN=alice@example.com:mailto:alice@example.com\r\n\
UID:0a1b2c3d4e5f@google.com\r\n\
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;RSVP=TRUE\r\n \
;CN=alice@example.com;X-NUM-GUESTS=0:mailto:alice@example.com\r\n\
ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=\r\n \
TRUE;CN=bob@example.org;X-NUM-GUESTS=0:mailto:bob@example.org\r\n\
X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\n\
CREATED:20261201T093000Z\r\n\
DESCRIPTION:Ordre du jour : budget\r\n\
LAST-MODIFIED:20261201T093000Z\r\n\
LOCATION:Salle 2\r\n\
SEQUENCE:0\r\n\
STATUS:CONFIRMED\r\n\
SUMMARY:Revue de projet\r\n\
TRANSP:OPAQUE\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

/// Invitation d'Outlook (Microsoft 365), fuseau Windows décrit par son
/// VTIMEZONE.
const OUTLOOK: &str = "BEGIN:VCALENDAR\r\n\
METHOD:REQUEST\r\n\
PRODID:Microsoft Exchange Server 2010\r\n\
VERSION:2.0\r\n\
BEGIN:VTIMEZONE\r\n\
TZID:Romance Standard Time\r\n\
BEGIN:STANDARD\r\n\
DTSTART:16010101T030000\r\n\
TZOFFSETFROM:+0200\r\n\
TZOFFSETTO:+0100\r\n\
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\r\n\
END:STANDARD\r\n\
BEGIN:DAYLIGHT\r\n\
DTSTART:16010101T020000\r\n\
TZOFFSETFROM:+0100\r\n\
TZOFFSETTO:+0200\r\n\
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=3\r\n\
END:DAYLIGHT\r\n\
END:VTIMEZONE\r\n\
BEGIN:VEVENT\r\n\
ORGANIZER;CN=Alice Martin:mailto:alice@example.com\r\n\
ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE;CN=Bob:mailto:bob@example.org\r\n\
DESCRIPTION;LANGUAGE=fr-FR:Ordre du jour : budget\\n\r\n\
UID:040000008200E00074C5B7101A82E00800000000A1B2C3D4E5F6@example.com\r\n\
SUMMARY;LANGUAGE=fr-FR:Revue de projet\r\n\
DTSTART;TZID=Romance Standard Time:20261207T100000\r\n\
DTEND;TZID=Romance Standard Time:20261207T110000\r\n\
CLASS:PUBLIC\r\n\
PRIORITY:5\r\n\
DTSTAMP:20261201T093000Z\r\n\
TRANSP:OPAQUE\r\n\
STATUS:CONFIRMED\r\n\
SEQUENCE:0\r\n\
LOCATION;LANGUAGE=fr-FR:Salle 2\r\n\
X-MICROSOFT-CDO-APPT-SEQUENCE:0\r\n\
X-MICROSOFT-CDO-BUSYSTATUS:TENTATIVE\r\n\
X-MICROSOFT-CDO-IMPORTANCE:1\r\n\
X-MICROSOFT-CDO-INSTTYPE:0\r\n\
X-MICROSOFT-DONOTFORWARDMEETING:FALSE\r\n\
X-MICROSOFT-DISALLOW-COUNTER:FALSE\r\n\
BEGIN:VALARM\r\n\
DESCRIPTION:REMINDER\r\n\
TRIGGER;RELATED=START:-PT15M\r\n\
ACTION:DISPLAY\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

/// Propriétés que portent les deux invitations, et que la nôtre doit
/// porter : celles du VCALENDAR, puis celles du VEVENT.
const CALENDAR_PROPERTIES: [&str; 3] = ["VERSION", "PRODID", "METHOD:REQUEST"];
const EVENT_PROPERTIES: [&str; 7] = [
    "UID",
    "DTSTAMP",
    "DTSTART;TZID=",
    "DTEND;TZID=",
    "SUMMARY",
    "ORGANIZER;CN=",
    "ATTENDEE;",
];

fn unfolded(raw: &[u8]) -> String {
    String::from_utf8(raw.to_vec())
        .unwrap()
        .replace("\r\n ", "")
}

fn lines(text: &str) -> Vec<&str> {
    text.split("\r\n").collect()
}

fn has_line(text: &str, start: &str) -> bool {
    lines(text).iter().any(|l| l.starts_with(start))
}

/// Ligne du participant `address`.
fn attendee_line<'a>(text: &'a str, address: &str) -> &'a str {
    lines(text)
        .into_iter()
        .find(|l| l.starts_with("ATTENDEE") && l.ends_with(&format!("mailto:{address}")))
        .unwrap_or_else(|| panic!("{address} absent : {text}"))
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap()
}

/// Réunion organisée dans Norelly par Alice, avec Bob, telle qu'envoyée.
fn our_request() -> String {
    let zone = TimeZoneId::new("Europe/Paris").unwrap();
    let day = Date::new(2026, 12, 7).unwrap();
    let at = |h| DateTime::new(day, Time::new(h, 0, 0).unwrap());
    let mut draft = EventDraft::new(
        "Revue de projet",
        DraftTimes::Timed {
            start: at(10),
            start_zone: zone.clone(),
            end: at(11),
            end_zone: zone,
        },
    );
    draft.location = "Salle 2".to_owned();
    draft.participants = Some(DraftParticipants {
        organizer: Recipient::new("Alice Martin", address("alice@example.com")),
        attendees: vec![Recipient::new("Bob", address("bob@example.org"))],
    });
    let object = new_event("0a1b2c3d@norelly", draft, &JiffTimeZones).unwrap();
    let written = ICalendarCodec
        .encode_itip(
            Method::Request,
            &shared_object(&object),
            Instant::saturating_from_unix_seconds(1_796_117_400),
        )
        .unwrap();
    unfolded(&written)
}

#[test]
fn les_invitations_de_reference_portent_les_proprietes_attendues() {
    for sample in [GOOGLE, OUTLOOK] {
        let text = unfolded(sample.as_bytes());
        for property in CALENDAR_PROPERTIES.iter().chain(&EVENT_PROPERTIES) {
            assert!(has_line(&text, property), "{property} : {text}");
        }
        assert!(attendee_line(&text, "bob@example.org").contains("RSVP=TRUE"));
    }
}

#[test]
fn notre_invitation_ecrite_comme_celles_de_google_et_outlook() {
    let text = our_request();
    for property in CALENDAR_PROPERTIES.iter().chain(&EVENT_PROPERTIES) {
        assert!(has_line(&text, property), "{property} : {text}");
    }
    assert!(has_line(&text, "DTSTAMP:20261201T093000Z"), "{text}");
    assert!(
        has_line(
            &text,
            "ORGANIZER;CN=\"Alice Martin\":mailto:alice@example.com"
        ),
        "{text}"
    );
    let bob = attendee_line(&text, "bob@example.org");
    for param in [
        "CN=Bob",
        "ROLE=REQ-PARTICIPANT",
        "PARTSTAT=NEEDS-ACTION",
        "RSVP=TRUE",
    ] {
        assert!(bob.contains(param), "{param} : {bob}");
    }
    // Le fuseau du début est décrit (Outlook ne connaît pas les noms
    // IANA) ; pas de rappel de l'organisateur chez les invités.
    assert!(has_line(&text, "BEGIN:VTIMEZONE"), "{text}");
    assert!(has_line(&text, "TZID:Europe/Paris"), "{text}");
    assert!(!text.contains("VALARM"), "{text}");
}

#[test]
fn notre_invitation_relue_comme_une_invitation_recue() {
    let text = our_request();
    let message = ItipMessage::new(ICalendarCodec.decode(text.as_bytes()).unwrap()).unwrap();
    assert_eq!(message.method(), Method::Request);
    let input = message.main_event().unwrap().input();
    assert_eq!(
        input.organizer.as_ref().map(|o| o.address.to_string()),
        Some("alice@example.com".to_owned())
    );
    assert_eq!(input.attendees.len(), 1);
    assert_eq!(input.attendees[0].partstat, PartStat::NeedsAction);
    assert!(input.attendees[0].rsvp);
}

#[test]
fn invitations_de_reference_reecrites_sans_perte() {
    for (sample, kept) in [
        (GOOGLE, "X-GOOGLE-CONFERENCE"),
        (OUTLOOK, "X-MICROSOFT-CDO-BUSYSTATUS"),
    ] {
        let message = ItipMessage::new(ICalendarCodec.decode(sample.as_bytes()).unwrap()).unwrap();
        let input = message.main_event().unwrap().input();
        assert_eq!(input.title, "Revue de projet");
        assert_eq!(
            input.organizer.as_ref().map(|o| o.address.to_string()),
            Some("alice@example.com".to_owned())
        );
        let written = ICalendarCodec
            .encode_itip(
                Method::Request,
                &shared_object(message.object()),
                Instant::saturating_from_unix_seconds(1_796_117_400),
            )
            .unwrap();
        let text = unfolded(&written);
        assert!(has_line(&text, kept), "{kept} : {text}");
        assert!(
            attendee_line(&text, "bob@example.org").contains("RSVP=TRUE"),
            "{text}"
        );
        assert_eq!(text.matches("DTSTAMP").count(), 1, "{text}");
    }
}
