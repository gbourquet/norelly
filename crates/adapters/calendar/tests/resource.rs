//! Ressource d'un agenda en ligne (ADR-019) : objet réécrit depuis le
//! modèle, horodaté et daté de modification, `SCHEDULE-AGENT=CLIENT` sur
//! les participants, relu à l'identique.
#![allow(clippy::unwrap_used)]

use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::remote::{ScheduleAgent, same_object};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::CalendarCodec;

const MEETING: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Example//Agenda//EN\r\n\
BEGIN:VEVENT\r\n\
UID:revue@example.com\r\n\
DTSTAMP:20200101T000000Z\r\n\
LAST-MODIFIED:20200101T000000Z\r\n\
SEQUENCE:2\r\n\
DTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\n\
SUMMARY:Revue de projet\r\n\
X-INCONNUE:gardée\r\n\
ORGANIZER;CN=Alice;SCHEDULE-AGENT=SERVER:mailto:alice@example.com\r\n\
ATTENDEE;CUTYPE=INDIVIDUAL;PARTSTAT=NEEDS-ACTION:mailto:bob@example.org\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

/// Lignes logiques (continuations recollées).
fn unfolded(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split("\r\n") {
        match line.strip_prefix(' ') {
            Some(rest) => out.last_mut().unwrap().push_str(rest),
            None => out.push(line.to_owned()),
        }
    }
    out
}

fn stamp() -> Instant {
    Instant::from_unix_seconds(1_780_000_000).unwrap()
}

#[test]
fn ressource_horodatee_sans_invitation_du_serveur() {
    let object = ICalendarCodec
        .decode(MEETING.as_bytes())
        .unwrap()
        .objects
        .remove(0);
    let written = ICalendarCodec
        .encode_resource(&object, stamp(), ScheduleAgent::Client)
        .unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    let lines = unfolded(&text);
    let starting =
        |prefix: &str| -> Vec<&String> { lines.iter().filter(|l| l.starts_with(prefix)).collect() };
    assert!(!text.contains("METHOD"), "{text}");
    assert_eq!(starting("DTSTAMP"), ["DTSTAMP:20260528T202640Z"], "{text}");
    assert_eq!(
        starting("LAST-MODIFIED"),
        ["LAST-MODIFIED:20260528T202640Z"],
        "{text}"
    );
    assert_eq!(starting("X-INCONNUE"), ["X-INCONNUE:gardée"], "{text}");
    let organizer = starting("ORGANIZER");
    assert_eq!(organizer.len(), 1, "{text}");
    assert!(organizer[0].contains("SCHEDULE-AGENT=CLIENT"), "{text}");
    assert!(!organizer[0].contains("SERVER"), "{text}");
    let attendee = starting("ATTENDEE");
    assert!(attendee[0].contains("SCHEDULE-AGENT=CLIENT"), "{text}");
    assert!(attendee[0].contains("CUTYPE=INDIVIDUAL"), "{text}");
    assert!(text.contains("BEGIN:VTIMEZONE"), "{text}");

    // Relu : le même objet, horodatages et paramètre d'envoi mis à part.
    let decoded = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(decoded.method, None);
    assert_eq!(decoded.objects.len(), 1);
    assert_eq!(decoded.objects[0].uid(), "revue@example.com");
    let reread = decoded.objects[0].master().unwrap().input();
    assert_eq!(reread.sequence, 2);
    assert_eq!(reread.title, "Revue de projet");
}

#[test]
fn une_ressource_sans_participant_reste_egale() {
    let plain = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//x//x//EN\r\n\
        BEGIN:VEVENT\r\nUID:a@example.com\r\nDTSTART:20250602T100000Z\r\n\
        SUMMARY:Seul\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let object = ICalendarCodec
        .decode(plain.as_bytes())
        .unwrap()
        .objects
        .remove(0);
    let written = ICalendarCodec
        .encode_resource(&object, stamp(), ScheduleAgent::Client)
        .unwrap();
    let reread = ICalendarCodec.decode(&written).unwrap().objects.remove(0);
    assert!(same_object(&reread, &object));
    assert!(
        !String::from_utf8(written)
            .unwrap()
            .contains("SCHEDULE-AGENT")
    );
}

#[test]
fn un_message_itip_ne_porte_aucun_parametre_d_envoi_du_serveur() {
    let pulled = MEETING.replace(
        "PARTSTAT=NEEDS-ACTION:",
        "PARTSTAT=NEEDS-ACTION;SCHEDULE-STATUS=1.2;SCHEDULE-AGENT=CLIENT:",
    );
    let object = ICalendarCodec
        .decode(pulled.as_bytes())
        .unwrap()
        .objects
        .remove(0);
    let itip = ICalendarCodec
        .encode_itip(Method::Request, &object, stamp())
        .unwrap();
    let text = String::from_utf8(itip).unwrap();
    assert!(!text.contains("SCHEDULE-"), "{text}");
    assert!(text.contains("CUTYPE=INDIVIDUAL"), "{text}");
}

#[test]
fn une_ressource_envoyee_par_le_serveur_ne_porte_aucun_parametre_d_envoi() {
    let pulled = MEETING.replace(
        "PARTSTAT=NEEDS-ACTION:",
        "PARTSTAT=NEEDS-ACTION;SCHEDULE-STATUS=1.2;SCHEDULE-AGENT=CLIENT:",
    );
    let object = ICalendarCodec
        .decode(pulled.as_bytes())
        .unwrap()
        .objects
        .remove(0);
    let written = ICalendarCodec
        .encode_resource(&object, stamp(), ScheduleAgent::Server)
        .unwrap();
    let text = String::from_utf8(written).unwrap();
    // Sans `SCHEDULE-AGENT`, le serveur envoie lui-même les invitations
    // (RFC 6638) ; les états d'envoi qu'il avait posés ne repartent pas.
    assert!(!text.contains("SCHEDULE-"), "{text}");
    assert!(
        text.contains("ORGANIZER;CN=Alice:mailto:alice@example.com"),
        "{text}"
    );
    assert!(text.contains("CUTYPE=INDIVIDUAL"), "{text}");
}
