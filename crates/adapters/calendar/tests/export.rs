//! Export d'un agenda entier par l'adaptateur : fichier que Google,
//! Outlook et Apple savent importer (nom, horodatage, fuseaux décrits,
//! lignes pliées, échappements), relu à l'identique.
#![allow(clippy::unwrap_used)]

use norelly_calendar::{ICalendarCodec, JiffTimeZones};
use norelly_domain::calendar::agenda::CalendarName;
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::event::{Event, EventEnd, EventInput, EventTime};
use norelly_domain::calendar::itip::without_local_marks;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::ports::CalendarCodec;
use norelly_test_support::calendar_contracts::{
    SAMPLE_ICALENDAR, calendar_codec_contract, itip_stamp, sample_calendar, without_stamp,
};

fn wall(y: i32, m: u8, d: u8, h: u8) -> DateTime {
    DateTime::new(Date::new(y, m, d).unwrap(), Time::new(h, 0, 0).unwrap())
}

fn zoned(zone: &str, local: DateTime) -> EventTime {
    EventTime::Zoned {
        local,
        zone: TimeZoneId::new(zone).unwrap(),
    }
}

fn single(input: EventInput) -> CalendarObject {
    CalendarObject::single(Event::new(input, &JiffTimeZones).unwrap()).unwrap()
}

fn name(raw: &str) -> CalendarName {
    CalendarName::new(raw).unwrap()
}

/// Lignes physiques (sans leur fin de ligne `CRLF`).
fn lines(text: &str) -> Vec<&str> {
    text.strip_suffix("\r\n").unwrap().split("\r\n").collect()
}

/// Lignes logiques : les lignes de continuation (une espace en tête)
/// recollées.
fn unfolded(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lines(text) {
        match line.strip_prefix(' ') {
            Some(rest) => out.last_mut().unwrap().push_str(rest),
            None => out.push(line.to_owned()),
        }
    }
    out
}

/// Blocs VEVENT, en lignes logiques.
fn events(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut current: Option<Vec<String>> = None;
    for line in unfolded(text) {
        match line.as_str() {
            "BEGIN:VEVENT" => current = Some(Vec::new()),
            "END:VEVENT" => out.extend(current.take()),
            _ => {
                if let Some(event) = current.as_mut() {
                    event.push(line);
                }
            }
        }
    }
    out
}

#[test]
fn le_traducteur_respecte_le_contrat_d_export() {
    calendar_codec_contract(
        &ICalendarCodec,
        SAMPLE_ICALENDAR.as_bytes(),
        &sample_calendar(),
    );
}

#[test]
fn export_nomme_sans_methode_et_chaque_evenement_horodate() {
    let mut local = EventInput::new(
        "local@norelly.test",
        zoned("Europe/Paris", wall(2025, 6, 2, 10)),
    );
    local.title = "Créé ici".to_owned();
    let mut received = EventInput::new(
        "recu@norelly.test",
        zoned("Europe/Paris", wall(2025, 6, 3, 10)),
    );
    received.stamp = Some(Instant::saturating_from_unix_seconds(1_700_000_000));
    received.extra = norelly_domain::calendar::event::OpaqueProperties::new(
        "DTSTAMP:20231114T221320Z\r\n".to_owned(),
    )
    .unwrap();
    let objects = vec![single(local), single(received)];
    let written = ICalendarCodec
        .encode_calendar(&name("Travail, perso; été"), &objects, itip_stamp())
        .unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    let all = unfolded(&text);
    assert!(text.starts_with("BEGIN:VCALENDAR\r\n"), "{text}");
    assert!(all.contains(&"VERSION:2.0".to_owned()), "{text}");
    assert!(
        all.contains(&"PRODID:-//Norelly//Norelly//FR".to_owned()),
        "{text}"
    );
    assert!(
        all.contains(&"X-WR-CALNAME:Travail\\, perso\\; été".to_owned()),
        "{text}"
    );
    assert!(!text.contains("METHOD"), "{text}");
    // Chaque événement a un et un seul horodatage : celui qu'il portait,
    // sinon celui de l'export.
    let blocks = events(&text);
    assert_eq!(blocks.len(), 2);
    let stamps = |block: &Vec<String>| -> Vec<String> {
        block
            .iter()
            .filter(|line| line.starts_with("DTSTAMP"))
            .cloned()
            .collect()
    };
    assert_eq!(stamps(&blocks[0]), vec!["DTSTAMP:20261201T093000Z"]);
    assert_eq!(stamps(&blocks[1]), vec!["DTSTAMP:20231114T221320Z"]);

    // Relu : le nom ne change pas les objets.
    let decoded = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(decoded.method, None);
    assert_eq!(
        decoded
            .objects
            .iter()
            .map(without_stamp)
            .collect::<Vec<_>>(),
        objects.iter().map(without_stamp).collect::<Vec<_>>()
    );
}

#[test]
fn export_decrit_chaque_fuseau_utilise_une_fois() {
    let mut paris = EventInput::new(
        "paris@norelly.test",
        zoned("Europe/Paris", wall(2025, 6, 2, 10)),
    );
    paris.end = Some(EventEnd::At(zoned("Europe/Paris", wall(2025, 6, 2, 11))));
    let other_paris = EventInput::new(
        "paris2@norelly.test",
        zoned("Europe/Paris", wall(2025, 12, 2, 10)),
    );
    let mut new_york = EventInput::new(
        "ny@norelly.test",
        zoned("America/New_York", wall(2025, 6, 2, 9)),
    );
    new_york.end = Some(EventEnd::At(zoned(
        "America/New_York",
        wall(2025, 6, 2, 10),
    )));
    let utc = EventInput::new("utc@norelly.test", EventTime::Utc(wall(2025, 6, 2, 8)));
    let objects: Vec<CalendarObject> = [paris, other_paris, new_york, utc]
        .into_iter()
        .map(single)
        .collect();
    let text = String::from_utf8(
        ICalendarCodec
            .encode_calendar(&name("Fuseaux"), &objects, itip_stamp())
            .unwrap(),
    )
    .unwrap();
    let all = unfolded(&text);
    let count = |line: &str| all.iter().filter(|l| *l == line).count();
    assert_eq!(count("BEGIN:VTIMEZONE"), 2, "{text}");
    assert_eq!(count("TZID:Europe/Paris"), 1, "{text}");
    assert_eq!(count("TZID:America/New_York"), 1, "{text}");
    assert!(
        all.contains(&"DTSTART;TZID=America/New_York:20250602T090000".to_owned()),
        "{text}"
    );
    assert!(
        all.contains(&"DTSTART:20250602T080000Z".to_owned()),
        "{text}"
    );
    // Les fuseaux sont décrits avant les événements (Outlook).
    let first_zone = text.find("BEGIN:VTIMEZONE").unwrap();
    let first_event = text.find("BEGIN:VEVENT").unwrap();
    assert!(first_zone < first_event, "{text}");
}

#[test]
fn export_plie_les_lignes_a_75_octets_et_echappe_les_textes() {
    let mut input = EventInput::new(
        "long@norelly.test",
        EventTime::Date(Date::new(2025, 6, 2).unwrap()),
    );
    input.title = "Réunion, budget; été \\ fin".to_owned();
    input.description = format!("{}\nDeuxième ligne 🎉", "é".repeat(60) + &"a".repeat(80));
    input.location = "Salle « Ω » ".repeat(12).trim().to_owned();
    let object = single(input);
    let written = ICalendarCodec
        .encode_calendar(&name("Plié"), std::slice::from_ref(&object), itip_stamp())
        .unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    for line in lines(&text) {
        assert!(
            line.len() <= 75,
            "ligne de {} octets : {line:?}",
            line.len()
        );
    }
    assert!(
        lines(&text).iter().any(|l| l.starts_with(' ')),
        "rien de plié : {text}"
    );
    let all = unfolded(&text);
    assert!(
        all.contains(&"SUMMARY:Réunion\\, budget\\; été \\\\ fin".to_owned()),
        "{text}"
    );
    assert!(
        all.iter()
            .any(|l| l.starts_with("DESCRIPTION:") && l.ends_with("\\nDeuxième ligne 🎉")),
        "{text}"
    );
    let decoded = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(
        decoded
            .objects
            .iter()
            .map(without_stamp)
            .collect::<Vec<_>>(),
        vec![without_stamp(&object)]
    );
}

#[test]
fn export_d_un_fichier_importe_le_rend_a_l_identique() {
    // Aller-retour : un fichier lu (série, exception, occurrence modifiée,
    // propriétés inconnues, rappels) puis exporté se relit en les mêmes
    // objets, sans le lien vers un mail.
    let imported = ICalendarCodec.decode(SAMPLE_ICALENDAR.as_bytes()).unwrap();
    let written = ICalendarCodec
        .encode_calendar(&name("Importé"), &imported.objects, itip_stamp())
        .unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    assert!(text.contains("X-NORELLY-TEST:valeur\r\n"), "{text}");
    let again = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(again.skipped, 0);
    assert_eq!(
        again.objects.iter().map(without_stamp).collect::<Vec<_>>(),
        imported
            .objects
            .iter()
            .map(|o| without_stamp(&without_local_marks(o)))
            .collect::<Vec<_>>()
    );
}

#[test]
fn export_trop_gros_refuse() {
    let objects: Vec<CalendarObject> = (0..=norelly_domain::calendar::codec::MAX_ICALENDAR_EVENTS)
        .map(|i| {
            single(EventInput::new(
                format!("{i}@norelly.test"),
                EventTime::Date(Date::new(2025, 1, 1).unwrap()),
            ))
        })
        .collect();
    assert_eq!(
        ICalendarCodec.encode_calendar(&name("Trop"), &objects, itip_stamp()),
        Err(CalendarCodecError::TooManyEvents)
    );
}
