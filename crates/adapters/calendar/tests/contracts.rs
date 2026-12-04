//! Suites de contrat des ports de l'agenda jouées contre l'adaptateur, et
//! cas propres à `calcard-next` et `jiff` (règles que le faux ne sait pas
//! développer, fuseaux propriétaires, règles hostiles).
#![allow(clippy::unwrap_used)]

use std::time::Instant as Clock;

use norelly_calendar::{CalcardExpander, ICalendarCodec, JiffTimeZones};
use norelly_domain::account::AccountId;
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::event::{Event, EventEnd, EventInput, EventTime, Transparency};
use norelly_domain::calendar::expansion::{
    ExpansionRange, MAX_OCCURRENCES_PER_SERIES, OccurrenceLimit, OccurrenceSource,
};
use norelly_domain::calendar::itip::EventStatus;
use norelly_domain::calendar::mail_link::{MailLink, without_mail_links};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};
use norelly_domain::calendar::zone::TimeZoneError;
use norelly_domain::ports::{CalendarCodec, RecurrenceExpander, TimeZones};
use norelly_test_support::calendar_contracts::{
    SAMPLE_ICALENDAR, SAMPLE_INVITATION, calendar_codec_contract, calendar_codec_itip_contract,
    recurrence_expander_contract, sample_calendar, sample_invitation, time_zones_contract,
};

fn date(y: i32, m: u8, d: u8) -> Date {
    Date::new(y, m, d).unwrap()
}

fn wall(d: Date, h: u8, mi: u8) -> DateTime {
    DateTime::new(d, Time::new(h, mi, 0).unwrap())
}

fn utc(d: Date, h: u8, mi: u8) -> Instant {
    Instant::from_utc(wall(d, h, mi))
}

fn zone(name: &str) -> TimeZoneId {
    TimeZoneId::new(name).unwrap()
}

fn paris_at(d: Date, h: u8, mi: u8) -> EventTime {
    EventTime::Zoned {
        local: wall(d, h, mi),
        zone: zone("Europe/Paris"),
    }
}

fn series(
    start: EventTime,
    edit: impl FnOnce(&mut RecurrenceRuleInput),
    frequency: Frequency,
) -> CalendarObject {
    let mut rule = RecurrenceRuleInput::new(frequency);
    edit(&mut rule);
    let mut input = EventInput::new("serie@norelly.test", start);
    input.rule = Some(RecurrenceRule::new(rule).unwrap());
    CalendarObject::single(Event::new(input, &JiffTimeZones).unwrap()).unwrap()
}

fn range(start: Instant, end: Instant) -> ExpansionRange {
    ExpansionRange::new(start, end).unwrap()
}

fn starts(object: &CalendarObject, range: ExpansionRange, limit: usize) -> Vec<Instant> {
    CalcardExpander
        .expand(
            object,
            range,
            OccurrenceLimit::new(limit).unwrap(),
            &zone("Europe/Paris"),
        )
        .unwrap()
        .occurrences
        .iter()
        .map(|o| o.start)
        .collect()
}

#[test]
fn fuseaux_jiff_respectent_le_contrat() {
    time_zones_contract(&JiffTimeZones);
}

#[test]
fn developpement_calcard_respecte_le_contrat() {
    recurrence_expander_contract(&CalcardExpander);
}

#[test]
fn traducteur_calcard_respecte_le_contrat() {
    calendar_codec_contract(
        &ICalendarCodec,
        SAMPLE_ICALENDAR.as_bytes(),
        &sample_calendar(),
    );
}

#[test]
fn traducteur_calcard_respecte_le_contrat_itip() {
    calendar_codec_itip_contract(
        &ICalendarCodec,
        SAMPLE_INVITATION.as_bytes(),
        &sample_invitation(),
    );
}

#[test]
fn chaque_fuseau_de_la_base_a_un_identifiant_valide() {
    let names: Vec<String> = jiff::tz::db()
        .available()
        .map(|name| name.to_string())
        .collect();
    assert!(names.len() > 300, "base des fuseaux embarquée");
    for name in names {
        let id = TimeZoneId::new(&name).unwrap_or_else(|_| panic!("{name}"));
        assert!(
            JiffTimeZones
                .resolve(&id, wall(date(2025, 6, 1), 12, 0))
                .is_ok(),
            "{name}"
        );
    }
}

#[test]
fn instant_hors_bornes() {
    let last = utc(date(9999, 12, 31), 23, 0);
    assert_eq!(
        JiffTimeZones.to_local(&zone("Asia/Tokyo"), last),
        Err(TimeZoneError::OutOfRange)
    );
}

#[test]
fn dernier_jour_ouvre_du_mois() {
    let object = series(
        paris_at(date(2025, 6, 2), 9, 0),
        |r| {
            r.by_day = [
                Weekday::Monday,
                Weekday::Tuesday,
                Weekday::Wednesday,
                Weekday::Thursday,
                Weekday::Friday,
            ]
            .map(WeekdayNum::every)
            .to_vec();
            r.by_set_pos = vec![-1];
        },
        Frequency::Monthly,
    );
    let summer = range(utc(date(2025, 6, 3), 0, 0), utc(date(2025, 9, 1), 0, 0));
    assert_eq!(
        starts(&object, summer, 10),
        vec![
            utc(date(2025, 6, 30), 7, 0),
            utc(date(2025, 7, 31), 7, 0),
            utc(date(2025, 8, 29), 7, 0),
        ]
    );
}

#[test]
fn le_29_fevrier_les_annees_bissextiles() {
    let object = series(
        EventTime::Date(date(2024, 2, 29)),
        |r| {
            r.by_month = vec![2];
            r.by_month_day = vec![29];
        },
        Frequency::Yearly,
    );
    let leap = range(utc(date(2024, 1, 1), 0, 0), utc(date(2025, 1, 31), 0, 0));
    assert_eq!(
        starts(&object, leap, 10),
        vec![utc(date(2024, 2, 28), 23, 0)]
    );
    let next = range(utc(date(2027, 6, 1), 0, 0), utc(date(2028, 6, 1), 0, 0));
    assert_eq!(
        starts(&object, next, 10),
        vec![utc(date(2028, 2, 28), 23, 0)]
    );
    let none = range(utc(date(2025, 1, 1), 0, 0), utc(date(2025, 12, 31), 0, 0));
    assert!(starts(&object, none, 10).is_empty());
}

#[test]
fn le_31_saute_les_mois_courts() {
    let object = series(
        EventTime::Floating(wall(date(2025, 1, 31), 18, 0)),
        |r| r.by_month_day = vec![31],
        Frequency::Monthly,
    );
    let year = range(utc(date(2025, 1, 1), 0, 0), utc(date(2025, 12, 31), 0, 0));
    let months: Vec<u8> = starts(&object, year, 20)
        .iter()
        .map(|s| s.to_utc().date().month())
        .collect();
    assert_eq!(months, vec![1, 3, 5, 7, 8, 10]);
}

#[test]
fn regle_demesuree_bornee_et_rapide() {
    // Chaque seconde depuis l'an 2000, sans fin : la borne s'applique et
    // le calcul ne part pas du début de la série.
    let object = series(
        EventTime::Utc(wall(date(2000, 1, 1), 0, 0)),
        |_| {},
        Frequency::Secondly,
    );
    let window = range(utc(date(2025, 6, 1), 0, 0), utc(date(2026, 6, 1), 0, 0));
    let clock = Clock::now();
    let found = CalcardExpander
        .expand(&object, window, OccurrenceLimit::MAX, &zone("UTC"))
        .unwrap();
    assert!(clock.elapsed().as_secs() < 5, "{:?}", clock.elapsed());
    assert!(found.truncated);
    assert_eq!(found.occurrences.len(), MAX_OCCURRENCES_PER_SERIES);
    assert_eq!(found.occurrences[0].start, utc(date(2025, 6, 1), 0, 0));

    // Chaque heure depuis l'an 1, jusqu'à une date passée : rien.
    let ended = series(
        EventTime::Utc(wall(date(1, 1, 1), 0, 0)),
        |r| r.end = RecurrenceEnd::Until(EventTime::Utc(wall(date(2024, 1, 1), 0, 0))),
        Frequency::Hourly,
    );
    let clock = Clock::now();
    assert!(starts(&ended, window, 10).is_empty());
    assert!(clock.elapsed().as_secs() < 5, "{:?}", clock.elapsed());

    // Tous les jours à 9 h depuis l'an 1 : les occurrences de la période.
    let daily = series(
        paris_at(date(1, 1, 1), 9, 0),
        |r| r.interval = 3,
        Frequency::Daily,
    );
    let june = range(utc(date(2025, 6, 1), 0, 0), utc(date(2025, 7, 1), 0, 0));
    let found = starts(&daily, june, 100);
    assert_eq!(found.len(), 10);
    let gaps: Vec<i64> = found
        .windows(2)
        .map(|w| w[1].unix_seconds() - w[0].unix_seconds())
        .collect();
    assert!(gaps.iter().all(|&g| g == 3 * 86_400), "{gaps:?}");
}

#[test]
fn hebdomadaire_rebasee_garde_ses_jours() {
    // Lundi et jeudi depuis 1990, toutes les deux semaines.
    let object = series(
        paris_at(date(1990, 1, 1), 18, 30),
        |r| {
            r.interval = 2;
            r.by_day = vec![
                WeekdayNum::every(Weekday::Monday),
                WeekdayNum::every(Weekday::Thursday),
            ];
        },
        Frequency::Weekly,
    );
    let june = range(utc(date(2025, 6, 1), 0, 0), utc(date(2025, 7, 1), 0, 0));
    let found = starts(&object, june, 100);
    assert!(!found.is_empty());
    for start in &found {
        let local = JiffTimeZones
            .to_local(&zone("Europe/Paris"), *start)
            .unwrap()
            .local;
        assert!(
            matches!(local.date().weekday(), Weekday::Monday | Weekday::Thursday),
            "{local}"
        );
        assert_eq!((local.time().hour(), local.time().minute()), (18, 30));
        // Semaines paires depuis le 1er janvier 1990.
        let weeks = (local.date().days_since_epoch() - date(1990, 1, 1).days_since_epoch()) / 7;
        assert_eq!(weeks % 2, 0, "{local}");
    }
}

#[test]
fn occurrence_modifiee_d_une_serie_rebasee() {
    let mut input = EventInput::new("ancienne@norelly.test", paris_at(date(2000, 1, 3), 10, 0));
    input.rule = Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
    input.exdates = vec![paris_at(date(2025, 6, 9), 10, 0)];
    let master = Event::new(input, &JiffTimeZones).unwrap();
    let mut moved = EventInput::new("ancienne@norelly.test", paris_at(date(2025, 6, 17), 15, 0));
    moved.recurrence_id = Some(paris_at(date(2025, 6, 16), 10, 0));
    moved.end = Some(EventEnd::At(paris_at(date(2025, 6, 17), 16, 0)));
    let moved = Event::new(moved, &JiffTimeZones).unwrap();
    let object = CalendarObject::new(Some(master), vec![moved]).unwrap();
    let june = range(utc(date(2025, 6, 1), 0, 0), utc(date(2025, 7, 1), 0, 0));
    let found = CalcardExpander
        .expand(&object, june, OccurrenceLimit::MAX, &zone("Europe/Paris"))
        .unwrap();
    let summary: Vec<(Instant, OccurrenceSource)> = found
        .occurrences
        .iter()
        .map(|o| (o.start, o.source))
        .collect();
    assert_eq!(
        summary,
        vec![
            (utc(date(2025, 6, 2), 8, 0), OccurrenceSource::Master),
            (utc(date(2025, 6, 17), 13, 0), OccurrenceSource::Override(0)),
            (utc(date(2025, 6, 23), 8, 0), OccurrenceSource::Master),
            (utc(date(2025, 6, 30), 8, 0), OccurrenceSource::Master),
        ]
    );
    assert_eq!(
        found.occurrences[0].recurrence_id,
        Some(paris_at(date(2025, 6, 2), 10, 0))
    );
}

/// Les valeurs de `from` à `to`.
fn every<T: TryFrom<i32>>(from: i32, to: i32) -> Vec<T> {
    (from..=to).filter_map(|v| T::try_from(v).ok()).collect()
}

#[test]
fn mensuelle_et_annuelle_denses_rebasees_rapides() {
    // Chaque jour de l'année de 0 h à 12 h depuis l'an 1 : près de la
    // borne du domaine par période, le calcul ne part pas du début.
    let yearly = series(
        EventTime::Utc(wall(date(1, 1, 1), 0, 0)),
        |r| {
            r.by_year_day = every(1, 366);
            r.by_hour = every(0, 12);
        },
        Frequency::Yearly,
    );
    let day = range(utc(date(2026, 12, 1), 0, 0), utc(date(2026, 12, 2), 0, 0));
    let clock = Clock::now();
    let found = CalcardExpander
        .expand(&yearly, day, OccurrenceLimit::MAX, &zone("UTC"))
        .unwrap();
    assert!(clock.elapsed().as_secs() < 2, "{:?}", clock.elapsed());
    let hours: Vec<Instant> = (0..=12).map(|h| utc(date(2026, 12, 1), h, 0)).collect();
    assert_eq!(
        found
            .occurrences
            .iter()
            .map(|o| o.start)
            .collect::<Vec<_>>(),
        hours
    );

    // Chaque jour du mois, toutes les dix minutes, depuis 1900 ; le début
    // est un 31.
    let monthly = series(
        EventTime::Floating(wall(date(1900, 1, 31), 18, 0)),
        |r| {
            r.by_month_day = every(1, 31);
            r.by_hour = every(0, 23);
            r.by_minute = (0..60).step_by(10).collect();
        },
        Frequency::Monthly,
    );
    let hour = range(utc(date(2026, 2, 28), 9, 0), utc(date(2026, 2, 28), 10, 0));
    let clock = Clock::now();
    let found = starts(&monthly, hour, 100);
    assert!(clock.elapsed().as_secs() < 2, "{:?}", clock.elapsed());
    let tens: Vec<Instant> = (0..6).map(|n| utc(date(2026, 2, 28), 9, n * 10)).collect();
    assert_eq!(found, tens);
}

#[test]
fn jours_du_debut_gardes_par_le_rebasage() {
    // Le 31 de chaque mois depuis 1990 : les mois courts restent sautés.
    let monthly = series(
        EventTime::Floating(wall(date(1990, 1, 31), 18, 0)),
        |_| {},
        Frequency::Monthly,
    );
    let year = range(utc(date(2025, 1, 1), 0, 0), utc(date(2025, 12, 31), 0, 0));
    let months: Vec<u8> = starts(&monthly, year, 20)
        .iter()
        .map(|s| s.to_utc().date().month())
        .collect();
    assert_eq!(months, vec![1, 3, 5, 7, 8, 10]);

    // Le 29 février depuis 1904, tous les trois ans : seulement les années
    // bissextiles de la règle (2036, pas 2028).
    let leap = series(
        EventTime::Date(date(1904, 2, 29)),
        |r| r.interval = 3,
        Frequency::Yearly,
    );
    let year = |y| range(utc(date(y - 1, 6, 1), 0, 0), utc(date(y, 6, 1), 0, 0));
    assert!(starts(&leap, year(2028), 20).is_empty());
    assert_eq!(
        starts(&leap, year(2036), 20),
        vec![utc(date(2036, 2, 28), 23, 0)]
    );

    // Le 2e mardi de chaque trimestre depuis 1995 (janvier, avril…).
    let quarterly = series(
        paris_at(date(1995, 1, 10), 14, 0),
        |r| {
            r.interval = 3;
            r.by_day = vec![WeekdayNum::nth(2, Weekday::Tuesday)];
        },
        Frequency::Monthly,
    );
    let year = range(utc(date(2026, 1, 1), 0, 0), utc(date(2027, 1, 1), 0, 0));
    let days: Vec<(u8, u8)> = starts(&quarterly, year, 20)
        .iter()
        .map(|s| (s.to_utc().date().month(), s.to_utc().date().day()))
        .collect();
    assert_eq!(days, vec![(1, 13), (4, 14), (7, 14), (10, 13)]);
}

#[test]
fn fuseau_d_outlook_ramene_a_iana() {
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Microsoft Corporation//Outlook 16.0 MIMEDIR//EN\r\n\
BEGIN:VTIMEZONE\r\nTZID:W. Europe Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16011028T030000\r\n\
RRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\n\
BEGIN:DAYLIGHT\r\nDTSTART:16010325T020000\r\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\r\n\
TZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:outlook@norelly.test\r\nDTSTAMP:20250501T120000Z\r\n\
DTSTART;TZID=W. Europe Standard Time:20250602T100000\r\n\
DTEND;TZID=W. Europe Standard Time:20250602T110000\r\nSUMMARY:Réunion Outlook\r\n\
RRULE:FREQ=WEEKLY;UNTIL=20250630;BYDAY=MO\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let decoded = ICalendarCodec.decode(ics.as_bytes()).unwrap();
    assert_eq!(decoded.skipped, 0);
    let event = decoded.objects[0].master().unwrap();
    // Fuseau d'Outlook « W. Europe Standard Time » : Europe/Berlin (CLDR).
    assert_eq!(
        event.start(),
        &EventTime::Zoned {
            local: wall(date(2025, 6, 2), 10, 0),
            zone: zone("Europe/Berlin"),
        }
    );
    assert_eq!(event.input().title, "Réunion Outlook");
    // UNTIL en date pour un début dans un fuseau : ramené à un instant UTC
    // (fin de la journée à Berlin), comme RFC 5545 l'exige.
    let until = match event.input().rule.as_ref().unwrap().end() {
        RecurrenceEnd::Until(until) => until.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        until,
        EventTime::Utc(DateTime::new(
            date(2025, 6, 30),
            Time::new(21, 59, 59).unwrap()
        ))
    );
    // DTSTAMP gardé dans les propriétés inconnues.
    assert!(
        event
            .input()
            .extra
            .as_str()
            .contains("DTSTAMP:20250501T120000Z")
    );
    let june = range(utc(date(2025, 6, 1), 0, 0), utc(date(2025, 7, 1), 0, 0));
    assert_eq!(starts(&decoded.objects[0], june, 10).len(), 5);
}

#[test]
fn evenements_invalides_ecartes_et_comptes() {
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n\
BEGIN:VEVENT\r\nUID:sans-debut@norelly.test\r\nSUMMARY:Sans début\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART:20250602T100000Z\r\nSUMMARY:Sans UID\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:a-l-envers@norelly.test\r\nDTSTART:20250602T100000Z\r\nDTEND:20250602T090000Z\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:regle@norelly.test\r\nDTSTART:20250602T100000Z\r\nRRULE:FREQ=WEEKLY;BYMONTHDAY=1\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:bon@norelly.test\r\nDTSTART:20250602T100000Z\r\nSUMMARY:Titre\r\n sur deux lignes\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";
    let decoded = ICalendarCodec.decode(ics.as_bytes()).unwrap();
    assert_eq!(
        decoded.skipped,
        4,
        "{:#?}",
        decoded
            .objects
            .iter()
            .map(CalendarObject::uid)
            .collect::<Vec<_>>()
    );
    assert_eq!(decoded.objects.len(), 1);
    let event = decoded.objects[0].master().unwrap();
    assert_eq!(event.uid(), "bon@norelly.test");
    assert_eq!(event.input().title, "Titresur deux lignes");
    assert_eq!(
        event.start(),
        &EventTime::Utc(wall(date(2025, 6, 2), 10, 0))
    );
}

#[test]
fn texte_qui_n_est_pas_de_l_icalendar() {
    let vcard = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Alice\r\nEND:VCARD\r\n";
    assert_eq!(
        ICalendarCodec.decode(vcard.as_bytes()),
        Err(CalendarCodecError::NotICalendar)
    );
    assert_eq!(
        ICalendarCodec.decode(b"\xff\xfe\x00BEGIN"),
        Err(CalendarCodecError::NotICalendar)
    );
    // Un agenda vide est un agenda.
    let empty = ICalendarCodec
        .decode(b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n")
        .unwrap();
    assert!(empty.objects.is_empty());
}

#[test]
fn ecriture_relue_avec_ses_fuseaux() {
    let written = ICalendarCodec.encode(&sample_calendar().objects).unwrap();
    let text = String::from_utf8(written).unwrap();
    assert!(text.starts_with("BEGIN:VCALENDAR\r\n"), "{text}");
    assert!(
        text.contains("BEGIN:VTIMEZONE\r\nTZID:Europe/Paris\r\n"),
        "{text}"
    );
    assert!(text.contains("DTSTART;VALUE=DATE:20250714\r\n"), "{text}");
    assert!(
        text.contains("RRULE:FREQ=WEEKLY;COUNT=6;BYDAY=MO,WE\r\n"),
        "{text}"
    );
    assert!(text.contains("X-NORELLY-TEST:valeur\r\n"), "{text}");
    // Une propriété opaque ne peut pas fermer l'événement pour en ouvrir un
    // autre.
    let mut forged = EventInput::new("forge@norelly.test", EventTime::Date(date(2025, 1, 1)));
    forged.extra = norelly_domain::calendar::event::OpaqueProperties::new(
        "X-A:1\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:intrus\r\nDTSTART:20250101T000000Z\r\n"
            .to_owned(),
    )
    .unwrap();
    let forged = CalendarObject::single(Event::new(forged, &JiffTimeZones).unwrap()).unwrap();
    let written = ICalendarCodec.encode(&[forged]).unwrap();
    let decoded = ICalendarCodec.decode(&written).unwrap();
    assert_eq!(decoded.objects.len(), 1);
    assert_eq!(decoded.objects[0].uid(), "forge@norelly.test");
    assert!(!String::from_utf8(written).unwrap().contains("intrus"));
}

#[test]
fn visio_adresse_et_disponibilite_lues_et_ecrites() {
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//test//FR\r\n\
BEGIN:VEVENT\r\nUID:visio@norelly.test\r\nDTSTART;TZID=Europe/Paris:20250602T100000\r\n\
DTEND;TZID=Europe/Paris:20250602T110000\r\nSUMMARY:Point\r\n\
CONFERENCE;VALUE=URI;FEATURE=VIDEO;LABEL=Salle:https://visio.example/abc\r\n\
CONFERENCE;VALUE=URI;FEATURE=PHONE:tel:+33100000000\r\n\
URL:https://agenda.example/1\r\nTRANSP:TRANSPARENT\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";
    let decoded = ICalendarCodec.decode(ics.as_bytes()).unwrap();
    assert_eq!(decoded.skipped, 0);
    let input = decoded.objects[0].master().unwrap().input();
    assert_eq!(input.conference, "https://visio.example/abc");
    assert_eq!(input.url, "https://agenda.example/1");
    assert_eq!(input.transparency, Transparency::Free);
    // Le second lien de visioconférence reste en propriété inconnue.
    assert!(
        input.extra.as_str().contains("tel:+33100000000"),
        "{:?}",
        input.extra
    );
    assert!(
        !input.extra.as_str().contains("visio.example"),
        "{:?}",
        input.extra
    );

    let written = ICalendarCodec.encode(&decoded.objects).unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    assert!(
        text.contains("CONFERENCE;VALUE=URI:https://visio.example/abc\r\n"),
        "{text}"
    );
    assert!(text.contains("URL:https://agenda.example/1\r\n"), "{text}");
    assert!(text.contains("TRANSP:TRANSPARENT\r\n"), "{text}");
    assert_eq!(
        ICalendarCodec.decode(&written).unwrap().objects,
        decoded.objects
    );

    // Occupé : valeur par défaut, non écrite ; lue si présente.
    let busy = ics.replace("TRANSP:TRANSPARENT", "TRANSP:OPAQUE");
    let decoded = ICalendarCodec.decode(busy.as_bytes()).unwrap();
    let input = decoded.objects[0].master().unwrap().input();
    assert_eq!(input.transparency, Transparency::Busy);
    let text = String::from_utf8(ICalendarCodec.encode(&decoded.objects).unwrap()).unwrap();
    assert!(!text.contains("TRANSP"), "{text}");
}

#[test]
fn lien_vers_le_mail_ni_lu_ni_ecrit() {
    // Un fichier reçu ne relie jamais un événement à un mail du poste : le
    // lien n'entre que par la création depuis un mail (stockage local).
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//test//FR\r\n\
BEGIN:VEVENT\r\nUID:mail@norelly.test\r\nDTSTART:20250602T100000Z\r\n\
X-NORELLY-MAIL:1/victime@banque.example\r\nX-AUTRE:1\r\n\
x-norelly-mail:2/autre@banque.example\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";
    let decoded = ICalendarCodec.decode(ics.as_bytes()).unwrap();
    assert_eq!(decoded.skipped, 0);
    let input = decoded.objects[0].master().unwrap().input();
    assert_eq!(input.mail_link, None);
    assert_eq!(input.extra.as_str(), "X-AUTRE:1\r\n");

    // Le lien reste sur ce poste : ni compte ni Message-ID dans un fichier
    // écrit, même sans l'avoir retiré d'abord.
    let mut linked = input.clone();
    linked.mail_link =
        Some(MailLink::new(AccountId::new(3).unwrap(), "a,b;c@mail.example").unwrap());
    let linked = CalendarObject::single(Event::new(linked, &JiffTimeZones).unwrap()).unwrap();
    let written = ICalendarCodec
        .encode(std::slice::from_ref(&linked))
        .unwrap();
    let text = String::from_utf8(written.clone()).unwrap();
    assert!(!text.contains("X-NORELLY-MAIL"), "{text}");
    assert!(!text.contains("mail.example"), "{text}");
    assert_eq!(
        ICalendarCodec.decode(&written).unwrap().objects,
        decoded.objects
    );

    // Partage (export, invitation) : lien retiré d'abord, même fichier.
    assert_eq!(
        ICalendarCodec
            .encode(&[without_mail_links(&linked)])
            .unwrap(),
        written
    );
}

/// Nombre de lignes de `text` qui commencent par la propriété `name`
/// (suivie de `:` ou de `;`).
fn count_property(text: &str, name: &str) -> usize {
    text.split("\r\n")
        .filter(|line| {
            line.strip_prefix(name)
                .is_some_and(|rest| rest.starts_with(':') || rest.starts_with(';'))
        })
        .count()
}

#[test]
fn doublons_et_composants_imbriques_ecartes() {
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//test//test//FR\r\n\
BEGIN:VEVENT\r\n\
UID:premier@norelly.test\r\nUID:second@norelly.test\r\n\
DTSTAMP:20250101T000000Z\r\nDTSTAMP:20250202T000000Z\r\n\
DTSTART:20250602T100000Z\r\nDTSTART:20250603T100000Z\r\n\
DTEND:20250602T110000Z\r\nDURATION:PT5H\r\nDTEND:20250602T120000Z\r\n\
SEQUENCE:2\r\nSEQUENCE:9\r\n\
RRULE:FREQ=DAILY;COUNT=3\r\nRRULE:FREQ=SECONDLY;BYSETPOS=0\r\n\
SUMMARY:Titre\r\nSUMMARY:Autre titre\r\n\
LOCATION:Ici\r\nLOCATION:Là\r\n\
DESCRIPTION:Texte\r\nDESCRIPTION:Autre texte\r\n\
URL:https://a.example/\r\nURL:https://b.example/\r\n\
TRANSP:TRANSPARENT\r\nTRANSP:OPAQUE\r\n\
STATUS:CONFIRMED\r\nSTATUS:CANCELLED\r\n\
CLASS:PUBLIC\r\nCLASS:PRIVATE\r\n\
ORGANIZER:mailto:a@a.example\r\nORGANIZER:mailto:b@b.example\r\n\
PRIORITY:1\r\nPRIORITY:9\r\n\
CREATED:20250101T000000Z\r\nCREATED:20250102T000000Z\r\n\
LAST-MODIFIED:20250101T000000Z\r\nLAST-MODIFIED:20250102T000000Z\r\n\
GEO:1.5;2.5\r\nGEO:3.5;4.5\r\n\
COLOR:red\r\nCOLOR:blue\r\n\
ATTENDEE:mailto:x@x.example\r\nATTENDEE:mailto:y@y.example\r\n\
CATEGORIES:A\r\nCATEGORIES:B\r\n\
CONFERENCE;VALUE=URI:https://visio.example/1\r\nCONFERENCE;VALUE=URI:tel:+33100000000\r\n\
BEGIN:VEVENT\r\nUID:intrus@norelly.test\r\nDTSTART:20250101T000000Z\r\nEND:VEVENT\r\n\
BEGIN:VTODO\r\nUID:tache@norelly.test\r\nEND:VTODO\r\n\
BEGIN:VTIMEZONE\r\nTZID:Fausse/Zone\r\nEND:VTIMEZONE\r\n\
BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n\
BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER:-PT5M\r\n\
BEGIN:VEVENT\r\nUID:cache@norelly.test\r\nEND:VEVENT\r\nEND:VALARM\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";
    let decoded = ICalendarCodec.decode(ics.as_bytes()).unwrap();
    assert_eq!(decoded.objects.len(), 1);
    let input = decoded.objects[0].master().unwrap().input();
    assert_eq!(input.uid, "premier@norelly.test");
    assert_eq!(input.sequence, 2);
    assert_eq!(
        input.end,
        Some(EventEnd::At(EventTime::Utc(wall(date(2025, 6, 2), 11, 0))))
    );
    assert_eq!(input.title, "Titre");
    assert_eq!(input.transparency, Transparency::Free);
    // Statut, organisateur et participants lus dans le modèle (le premier
    // statut et le premier organisateur seulement).
    assert_eq!(input.status, Some(EventStatus::Confirmed));
    assert_eq!(
        input.organizer.as_ref().map(|o| o.address.to_string()),
        Some("a@a.example".to_owned())
    );
    assert_eq!(
        input
            .attendees
            .iter()
            .map(|a| a.address.to_string())
            .collect::<Vec<_>>(),
        ["x@x.example", "y@y.example"]
    );
    assert_eq!(
        input.extra.as_str(),
        "DTSTAMP:20250101T000000Z\r\n\
CLASS:PUBLIC\r\n\
PRIORITY:1\r\n\
CREATED:20250101T000000Z\r\n\
LAST-MODIFIED:20250101T000000Z\r\n\
GEO:1.5;2.5\r\n\
COLOR:red\r\n\
CATEGORIES:A\r\n\
CATEGORIES:B\r\n\
CONFERENCE;VALUE=URI:tel:+33100000000\r\n\
BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n"
    );

    let text = String::from_utf8(ICalendarCodec.encode(&decoded.objects).unwrap()).unwrap();
    for name in [
        "UID",
        "DTSTAMP",
        "DTSTART",
        "DTEND",
        "SEQUENCE",
        "RRULE",
        "SUMMARY",
        "LOCATION",
        "DESCRIPTION",
        "URL",
        "TRANSP",
        "STATUS",
        "CLASS",
        "ORGANIZER",
        "PRIORITY",
        "CREATED",
        "LAST-MODIFIED",
        "GEO",
        "COLOR",
    ] {
        assert_eq!(count_property(&text, name), 1, "{name} : {text}");
    }
    assert_eq!(count_property(&text, "DURATION"), 0, "{text}");
    // VCALENDAR, VEVENT et le rappel sonore.
    assert_eq!(count_property(&text, "BEGIN"), 3, "{text}");
    assert!(!text.contains("SECONDLY"), "{text}");
    for hidden in ["intrus", "tache", "Fausse", "cache@"] {
        assert!(!text.contains(hidden), "{hidden} : {text}");
    }
}

#[test]
fn opaque_ne_redouble_pas_le_modele_a_l_ecriture() {
    let mut input = EventInput::new("seul@norelly.test", EventTime::Date(date(2025, 1, 1)));
    input.title = "Titre".to_owned();
    input.extra = norelly_domain::calendar::event::OpaqueProperties::new(
        "UID:autre@norelly.test\r\nDTSTART:20300101T000000Z\r\n\
RRULE:FREQ=SECONDLY\r\nSUMMARY:Autre\r\nX-NORELLY-MAIL:1/a@b.example\r\n\
DTSTAMP:20250101T000000Z\r\nDTSTAMP:20250202T000000Z\r\nX-A:1\r\n\
BEGIN:VTODO\r\nUID:tache@norelly.test\r\nEND:VTODO\r\n\
BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n"
            .to_owned(),
    )
    .unwrap();
    let object = CalendarObject::single(Event::new(input, &JiffTimeZones).unwrap()).unwrap();
    let text = String::from_utf8(ICalendarCodec.encode(&[object]).unwrap()).unwrap();
    for name in ["UID", "DTSTART", "SUMMARY", "DTSTAMP", "X-A"] {
        assert_eq!(count_property(&text, name), 1, "{name} : {text}");
    }
    for hidden in [
        "autre@",
        "SECONDLY",
        "Autre",
        "X-NORELLY-MAIL",
        "tache@",
        "20250202",
    ] {
        assert!(!text.contains(hidden), "{hidden} : {text}");
    }
    assert!(text.contains("BEGIN:VALARM\r\nACTION:AUDIO\r\n"), "{text}");
}

#[test]
fn traducteur_calcard_respecte_le_contrat_des_taches() {
    norelly_test_support::tasks_contracts::task_codec_contract(&ICalendarCodec);
}
