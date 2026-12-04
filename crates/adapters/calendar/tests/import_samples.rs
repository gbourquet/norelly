//! Import d'agendas exportés par Google Agenda, Outlook, Apple Calendrier
//! et Thunderbird : lus par le traducteur, puis planifiés par le domaine
//! (ajoutés, puis ignorés ou mis à jour à la réimportation). Fuseaux
//! embarqués (`VTIMEZONE`) et fuseaux propriétaires d'Outlook ramenés à
//! IANA.
#![allow(clippy::unwrap_used)]

use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::event::EventTime;
use norelly_domain::calendar::import::{
    CalendarImportCounts, ImportSource, check_importable, plan_calendar_import,
};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::ports::CalendarCodec;

const GOOGLE: &str = include_str!("fixtures/import/google.ics");
const OUTLOOK: &str = include_str!("fixtures/import/outlook.ics");
const APPLE: &str = include_str!("fixtures/import/apple.ics");
const THUNDERBIRD: &str = include_str!("fixtures/import/thunderbird.ics");

fn decode(text: &str) -> DecodedCalendar {
    ICalendarCodec.decode(text.as_bytes()).unwrap()
}

fn counts(added: usize, updated: usize, ignored: usize) -> CalendarImportCounts {
    CalendarImportCounts {
        added,
        updated,
        ignored,
    }
}

/// Fichier importé dans un agenda vide (`added` objets), puis réimporté
/// tel quel : rien ne change.
fn imports_then_ignores(text: &str, added: usize) -> DecodedCalendar {
    let decoded = decode(text);
    assert_eq!(decoded.skipped, 0, "événements écartés");
    assert_eq!(check_importable(&decoded), Ok(()));
    let plan = plan_calendar_import(&decoded, &[], ImportSource::File).unwrap();
    assert_eq!(plan.counts(), counts(added, 0, 0));
    let again = plan_calendar_import(&decode(text), &plan.create, ImportSource::File).unwrap();
    assert_eq!(again.counts(), counts(0, 0, added), "réimporté");
    decoded
}

fn zone_of(time: &EventTime) -> Option<&str> {
    match time {
        EventTime::Zoned { zone, .. } => Some(zone.as_str()),
        _ => None,
    }
}

#[test]
fn export_de_google_agenda() {
    let decoded = imports_then_ignores(GOOGLE, 3);
    let series = &decoded.objects[0];
    assert_eq!(series.overrides().len(), 1, "occurrence déplacée");
    assert_eq!(
        zone_of(series.master().unwrap().start()),
        Some("Europe/Paris")
    );

    // Réexporté après une modification dans Google : mis à jour, le
    // reste ignoré.
    let edited = GOOGLE.replacen(
        "SEQUENCE:0\r\nSTATUS:CONFIRMED\r\nSUMMARY:Fête nationale",
        "SEQUENCE:1\r\nSTATUS:CONFIRMED\r\nSUMMARY:Fête nationale (férié)",
        1,
    );
    assert_ne!(edited, GOOGLE);
    let plan =
        plan_calendar_import(&decode(&edited), &decoded.objects, ImportSource::File).unwrap();
    assert_eq!(plan.counts(), counts(0, 1, 2));
}

#[test]
fn export_d_outlook_et_fuseau_windows() {
    let decoded = imports_then_ignores(OUTLOOK, 3);
    for object in &decoded.objects {
        let start = object.master().unwrap().start();
        if let Some(zone) = zone_of(start) {
            // « Romance Standard Time » : Europe/Paris (CLDR).
            assert_eq!(zone, "Europe/Paris");
        }
    }
    let uid = decoded.objects[0].uid();
    assert!(
        uid.starts_with("040000008200E000"),
        "UID replié relu : {uid}"
    );
    assert!(uid.ends_with("C6D7E8F9"), "UID replié relu : {uid}");
}

#[test]
fn export_d_apple_calendrier() {
    let decoded = imports_then_ignores(APPLE, 2);
    let lunch = decoded.objects[0].master().unwrap();
    assert_eq!(lunch.input().title, "Déjeuner");
    assert_eq!(lunch.input().sequence, 2);
    assert_eq!(
        zone_of(lunch.start()),
        Some(TimeZoneId::new("Europe/Paris").unwrap().as_str())
    );
    assert!(decoded.objects[1].master().unwrap().is_all_day());
}

#[test]
fn export_de_thunderbird() {
    // La tâche (VTODO) n'est pas un événement : ni lue ni comptée.
    let decoded = imports_then_ignores(THUNDERBIRD, 2);
    assert_eq!(decoded.objects[0].overrides().len(), 1);
    assert!(matches!(
        decoded.objects[1].master().unwrap().start(),
        EventTime::Floating(_)
    ));
}
