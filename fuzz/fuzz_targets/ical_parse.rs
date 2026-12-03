//! Fichier iCalendar (ou vCalendar 1.0) reçu (import, invitation, CalDAV) : lecture sans
//! panique, bornes respectées, réécriture relisible ; un VEVENT réécrit
//! n'a ni propriété à valeur unique en double, ni composant imbriqué qui
//! n'a pas sa place dans un VEVENT, ni lien vers un mail.
#![no_main]

use libfuzzer_sys::fuzz_target;
use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::codec::MAX_ICALENDAR_EVENTS;
use norelly_domain::ports::CalendarCodec;

/// Propriétés à valeur unique d'un VEVENT (RFC 5545 § 3.6.1, RFC 7986
/// § 5.9) ; `DTEND` et `DURATION` comptent ensemble.
const SINGLE_VALUED: &[&str] = &[
    "DTSTAMP",
    "UID",
    "CLASS",
    "CREATED",
    "DESCRIPTION",
    "DTSTART",
    "GEO",
    "LAST-MODIFIED",
    "LOCATION",
    "ORGANIZER",
    "PRIORITY",
    "SEQUENCE",
    "STATUS",
    "SUMMARY",
    "TRANSP",
    "URL",
    "RECURRENCE-ID",
    "RRULE",
    "DTEND",
    "COLOR",
];

/// Sous-composants admis dans un VEVENT, à toute profondeur.
const NESTABLE: &[&str] = &["VALARM", "PARTICIPANT", "VLOCATION", "VRESOURCE"];

/// Vérifie l'écriture `text`, analysée à la main (indépendamment de
/// l'analyseur du codec).
fn check_written(text: &str) {
    // Composants ouverts ; pour un VEVENT, les propriétés uniques vues.
    let mut stack: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.split("\r\n") {
        // Ligne de continuation (repliée) : pas une nouvelle propriété.
        if line.is_empty() || line.starts_with([' ', '\t']) {
            continue;
        }
        let name_end = line.find([';', ':']).unwrap_or(line.len());
        let name = line[..name_end].to_ascii_uppercase();
        let value = line.get(name_end + 1..).unwrap_or("").to_ascii_uppercase();
        let in_event = stack.iter().any(|(kind, _)| kind == "VEVENT");
        match name.as_str() {
            "BEGIN" => {
                if in_event {
                    assert!(
                        NESTABLE.contains(&value.as_str()),
                        "{value} imbriqué dans un VEVENT : {text}"
                    );
                }
                stack.push((value, Vec::new()));
            }
            "END" => {
                let (kind, _) = stack.pop().expect("END sans BEGIN");
                assert_eq!(kind, value, "{text}");
            }
            _ => {
                assert_ne!(name, "X-NORELLY-MAIL", "lien vers un mail écrit : {text}");
                let Some((kind, seen)) = stack.last_mut() else {
                    continue;
                };
                if kind != "VEVENT" {
                    continue;
                }
                let key = if name == "DURATION" {
                    "DTEND".to_owned()
                } else {
                    name
                };
                if SINGLE_VALUED.contains(&key.as_str()) {
                    assert!(!seen.contains(&key), "{key} en double : {text}");
                    seen.push(key);
                }
            }
        }
    }
    assert!(stack.is_empty(), "composant non fermé : {text}");
}

/// En-tête d'un fichier vCalendar 1.0, ajouté devant l'entrée pour que le
/// fuzzing parcoure aussi la traduction vers iCalendar.
const VCALENDAR_1_HEADER: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:1.0\r\n";

fuzz_target!(|bytes: &[u8]| {
    check(bytes);
    check(&[VCALENDAR_1_HEADER, bytes].concat());
});

/// Lecture de `bytes`, puis réécriture et relecture.
fn check(bytes: &[u8]) {
    let Ok(decoded) = ICalendarCodec.decode(bytes) else {
        return;
    };
    let events: usize = decoded
        .objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum();
    assert!(events + decoded.skipped <= MAX_ICALENDAR_EVENTS);
    assert!(
        decoded
            .objects
            .iter()
            .flat_map(|o| o.master().into_iter().chain(o.overrides()))
            .all(|e| e.input().mail_link.is_none()),
        "lien vers un mail lu d'un fichier"
    );
    let written = ICalendarCodec
        .encode(&decoded.objects)
        .expect("objets lus réécrits");
    check_written(std::str::from_utf8(&written).expect("écriture en UTF-8"));
    let again = ICalendarCodec.decode(&written).expect("fichier écrit relu");
    assert_eq!(again.objects.len(), decoded.objects.len());
}
