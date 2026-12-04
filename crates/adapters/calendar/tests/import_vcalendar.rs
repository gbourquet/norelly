//! Import de fichiers vCalendar 1.0 (`.vcs`) exportés par un vieil
//! Outlook et par des téléphones (Nokia, Sony Ericsson) : traduits vers le
//! même modèle qu'un fichier iCalendar, puis planifiés par le domaine
//! (ajoutés, puis ignorés à la réimportation). Heures UTC, flottantes ou
//! rapportées au décalage du fichier (`TZ`, `DAYLIGHT`), règles de
//! répétition 1.0, rappels (`DALARM`, `AALARM`), textes en
//! quoted-printable et jeux de caractères déclarés, `UID` absent.
#![allow(clippy::unwrap_used)]

use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::codec::{
    CalendarCodecError, DecodedCalendar, MAX_ICALENDAR_BYTES, MAX_ICALENDAR_EVENTS,
};
use norelly_domain::calendar::event::{Event, EventEnd, EventTime, Transparency};
use norelly_domain::calendar::import::{
    CalendarImportCounts, ImportSource, check_importable, plan_calendar_import,
};
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd, WeekdayNum};
use norelly_domain::calendar::reminder::{ReminderAnchor, ReminderTrigger};
use norelly_domain::calendar::time::{Date, DateTime, Time, Weekday};
use norelly_domain::ports::CalendarCodec;

const OUTLOOK: &str = include_str!("fixtures/import/outlook.vcs");
const NOKIA: &str = include_str!("fixtures/import/nokia.vcs");
const SONY_ERICSSON: &str = include_str!("fixtures/import/sony_ericsson.vcs");

fn decode(bytes: &[u8]) -> DecodedCalendar {
    ICalendarCodec.decode(bytes).unwrap()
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
    let decoded = decode(text.as_bytes());
    assert_eq!(decoded.skipped, 0, "événements écartés");
    assert_eq!(check_importable(&decoded), Ok(()));
    let plan = plan_calendar_import(&decoded, &[], ImportSource::File).unwrap();
    assert_eq!(plan.counts(), counts(added, 0, 0));
    let again =
        plan_calendar_import(&decode(text.as_bytes()), &plan.create, ImportSource::File).unwrap();
    assert_eq!(again.counts(), counts(0, 0, added), "réimporté");
    decoded
}

fn master(decoded: &DecodedCalendar, index: usize) -> &Event {
    decoded.objects[index].master().unwrap()
}

fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> DateTime {
    DateTime::new(
        Date::new(year, month, day).unwrap(),
        Time::new(hour, minute, 0).unwrap(),
    )
}

fn date(year: i32, month: u8, day: u8) -> EventTime {
    EventTime::Date(Date::new(year, month, day).unwrap())
}

fn before_start(seconds: i64) -> ReminderTrigger {
    ReminderTrigger::Relative {
        anchor: ReminderAnchor::Start,
        offset_seconds: -seconds,
    }
}

fn day(weekday: Weekday, ordinal: Option<i8>) -> WeekdayNum {
    WeekdayNum { ordinal, weekday }
}

#[test]
fn export_d_un_vieil_outlook() {
    let decoded = imports_then_ignores(OUTLOOK, 2);
    let meeting = master(&decoded, 0);
    let input = meeting.input();
    assert_eq!(
        meeting.uid(),
        "040000008200E00074C5B7101A82E00800000000A0B2C3D4E5F6"
    );
    assert_eq!(input.title, "Point d'équipe");
    assert_eq!(input.location, "Salle de réunion");
    assert_eq!(input.description, "Ordre du jour :\n- budget\n- planning");
    assert_eq!(input.start, EventTime::Utc(at(2024, 1, 15, 8, 0)));
    assert_eq!(
        input.end,
        Some(EventEnd::At(EventTime::Utc(at(2024, 1, 15, 9, 0))))
    );
    let rule = input.rule.as_ref().unwrap();
    assert_eq!(rule.frequency(), Frequency::Weekly);
    assert_eq!(rule.parts().by_day, [day(Weekday::Monday, None)]);
    assert_eq!(rule.end(), &RecurrenceEnd::Count(10));
    assert_eq!(input.exdates, [EventTime::Utc(at(2024, 1, 29, 8, 0))]);
    // Le rappel affiché (DALARM) et le rappel sonore (AALARM) au même
    // instant n'en font qu'un.
    let triggers: Vec<_> = input.reminders.iter().map(|r| r.trigger()).collect();
    assert_eq!(triggers, [before_start(15 * 60)]);
    assert_eq!(input.transparency, Transparency::Busy);

    let review = master(&decoded, 1).input();
    assert_eq!(review.transparency, Transparency::Free);
    let extra = review.extra.as_str();
    assert!(extra.contains("CATEGORIES:Travail,Rendez-vous"), "{extra}");
    assert!(extra.contains("CLASS:PRIVATE"), "{extra}");
}

#[test]
fn fins_de_ligne_windows() {
    let crlf = OUTLOOK.replace('\n', "\r\n");
    let decoded = imports_then_ignores(&crlf, 2);
    assert_eq!(decoded, decode(OUTLOOK.as_bytes()));
}

#[test]
fn export_d_un_telephone_nokia() {
    // La tâche (VTODO) n'est pas un événement : ni lue ni comptée.
    let decoded = imports_then_ignores(NOKIA, 3);

    // Anniversaire : journée entière, tous les ans en juin.
    let birthday = master(&decoded, 0);
    assert_eq!(birthday.input().title, "Anniversaire de Léa");
    assert_eq!(birthday.start(), &date(2024, 6, 12));
    let rule = birthday.input().rule.as_ref().unwrap();
    assert_eq!(rule.frequency(), Frequency::Yearly);
    assert_eq!(rule.parts().by_month, [6]);
    assert_eq!(rule.end(), &RecurrenceEnd::Forever);
    assert!(
        birthday
            .input()
            .extra
            .as_str()
            .contains("X-SYMBIAN-LUID:12")
    );

    // Heure d'été du fichier (+02:00) : 14 h 30 locales, 12 h 30 UTC.
    let dentist = master(&decoded, 1).input();
    assert_eq!(dentist.location, "Cabinet du Dr Martin");
    assert_eq!(dentist.start, EventTime::Utc(at(2024, 7, 10, 12, 30)));
    assert_eq!(
        dentist.end,
        Some(EventEnd::At(EventTime::Utc(at(2024, 7, 10, 13, 15))))
    );
    let triggers: Vec<_> = dentist.reminders.iter().map(|r| r.trigger()).collect();
    assert_eq!(triggers, [before_start(30 * 60)]);

    // Heure d'hiver (+01:00) au début, fin de la série en heure d'été.
    let piano = master(&decoded, 2).input();
    assert_eq!(piano.start, EventTime::Utc(at(2024, 1, 8, 17, 0)));
    let rule = piano.rule.as_ref().unwrap();
    assert_eq!(rule.frequency(), Frequency::Weekly);
    assert_eq!(
        rule.parts().by_day,
        [day(Weekday::Monday, None), day(Weekday::Wednesday, None)]
    );
    assert_eq!(
        rule.end(),
        &RecurrenceEnd::Until(EventTime::Utc(at(2024, 6, 26, 16, 0)))
    );
}

#[test]
fn export_d_un_telephone_sony_ericsson_sans_uid() {
    // Sans UID : un UID dérivé du contenu, le même à chaque lecture, si
    // bien que la réimportation reconnaît les événements.
    let decoded = imports_then_ignores(SONY_ERICSSON, 3);
    let uids: Vec<_> = decoded.objects.iter().map(|o| o.uid()).collect();
    assert!(
        uids.iter().all(|uid| uid.ends_with("@vcalendar.norelly")),
        "{uids:?}"
    );
    assert_ne!(uids[0], uids[1]);
    assert_ne!(uids[1], uids[2]);

    let garage = master(&decoded, 0).input();
    assert_eq!(garage.title, "Révision voiture");
    assert_eq!(garage.description, "Garage; pneus hiver");
    assert_eq!(garage.start, EventTime::Floating(at(2024, 3, 5, 9, 0)));
    let triggers: Vec<_> = garage.reminders.iter().map(|r| r.trigger()).collect();
    assert_eq!(triggers, [before_start(30 * 60)]);
    let rule = garage.rule.as_ref().unwrap();
    assert_eq!(rule.frequency(), Frequency::Monthly);
    assert_eq!(rule.parts().by_month_day, [15]);
    assert_eq!(
        rule.end(),
        &RecurrenceEnd::Until(EventTime::Floating(at(2024, 12, 15, 9, 0)))
    );

    let club = master(&decoded, 1).input();
    let rule = club.rule.as_ref().unwrap();
    assert_eq!(rule.frequency(), Frequency::Monthly);
    assert_eq!(rule.parts().by_day, [day(Weekday::Monday, Some(1))]);
    assert_eq!(rule.end(), &RecurrenceEnd::Forever);

    // De minuit à 23 h 59 : journées entières, fin exclue le lendemain.
    let holidays = master(&decoded, 2);
    assert_eq!(holidays.start(), &date(2024, 8, 5));
    assert_eq!(holidays.input().end, Some(EventEnd::At(date(2024, 8, 17))));
}

/// Fichier vCalendar 1.0 d'un seul événement de propriétés `props`.
fn single(props: &str) -> Vec<u8> {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:1.0\r\nBEGIN:VEVENT\r\n{props}END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    .into_bytes()
}

#[test]
fn fichier_en_windows_1252() {
    // Octets hors UTF-8 sans jeu déclaré : lus en Windows-1252.
    let bytes: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:1.0\r\nBEGIN:VEVENT\r\nUID:a\r\n\
        DTSTART:20240105T090000\r\nSUMMARY:R\xE9union \x80\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let decoded = decode(bytes);
    assert_eq!(master(&decoded, 0).input().title, "Réunion €");
}

#[test]
fn fichier_en_utf_16() {
    // BOM UTF-16, petit ou grand boutiste : reconnu comme vCalendar 1.0.
    let text = "BEGIN:VCALENDAR\r\nVERSION:1.0\r\nBEGIN:VEVENT\r\nUID:a\r\n\
        DTSTART:20240105T090000\r\nSUMMARY:Réunion €\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let little: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let big: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    for bytes in [little, big] {
        assert_eq!(master(&decode(&bytes), 0).input().title, "Réunion €");
    }
}

#[test]
fn regles_de_repetition() {
    let rule_of = |rrule: &str| {
        let decoded = decode(&single(&format!(
            "UID:r\r\nDTSTART:20240105T090000Z\r\nRRULE:{rrule}\r\n"
        )));
        assert_eq!(decoded.skipped, 0, "{rrule}");
        master(&decoded, 0).input().rule.clone().unwrap()
    };
    let daily = rule_of("D2 #5");
    assert_eq!(daily.frequency(), Frequency::Daily);
    assert_eq!(daily.parts().interval, 2);
    assert_eq!(daily.end(), &RecurrenceEnd::Count(5));

    // Sans durée ni date de fin, deux occurrences (vCalendar 1.0).
    assert_eq!(rule_of("W1").end(), &RecurrenceEnd::Count(2));

    // `2-` : avant-dernier jour ; `LD` : dernier jour.
    let last_days = rule_of("MD1 1 2- LD #0");
    assert_eq!(last_days.parts().by_month_day, [1, -2, -1]);
    let ranked = rule_of("MP2 1+ 2- FR #3");
    assert_eq!(ranked.parts().interval, 2);
    assert_eq!(
        ranked.parts().by_day,
        [
            day(Weekday::Friday, Some(1)),
            day(Weekday::Friday, Some(-2))
        ]
    );
    assert_eq!(rule_of("YM1 1 7$ #0").parts().by_month, [1, 7]);
    let year_days = rule_of("YD1 1 100 #0");
    assert_eq!(year_days.frequency(), Frequency::Yearly);
    assert_eq!(year_days.parts().by_year_day, [1, 100]);
}

#[test]
fn regle_inconnue_ou_debut_illisible_ecartes() {
    // Liste d'heures (D1 0800 1200) : non reprise, l'événement est écarté
    // plutôt que lu avec d'autres occurrences.
    for props in [
        "UID:a\r\nDTSTART:20240105T090000Z\r\nRRULE:D1 0800 1200 #5\r\n",
        "UID:b\r\nDTSTART:20240105T090000Z\r\nRRULE:Q1 #5\r\n",
        "UID:c\r\nDTSTART:demain\r\n",
        "UID:d\r\n",
    ] {
        let decoded = decode(&single(props));
        assert_eq!(decoded.objects.len(), 0, "{props}");
        assert_eq!(decoded.skipped, 1, "{props}");
    }
}

#[test]
fn trop_d_evenements_refuse() {
    let event = "BEGIN:VEVENT\r\nDTSTART:20240105T090000Z\r\nEND:VEVENT\r\n";
    let text = format!(
        "BEGIN:VCALENDAR\r\nVERSION:1.0\r\n{}END:VCALENDAR\r\n",
        event.repeat(MAX_ICALENDAR_EVENTS + 1)
    );
    assert_eq!(
        ICalendarCodec.decode(text.as_bytes()),
        Err(CalendarCodecError::TooManyEvents)
    );
}

#[test]
fn traduction_plus_grande_que_la_borne_refusee() {
    // Sous la borne en octets, mais la traduction grossit : `;` échappé
    // en `\;`, octet Windows-1252 0x80 lu `€` (trois octets UTF-8). Le
    // texte iCalendar traduit est borné comme un fichier iCalendar.
    let head: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:1.0\r\nBEGIN:VEVENT\r\nUID:a\r\n\
        DTSTART:20240105\r\nX-PAD:";
    let tail: &[u8] = b"\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let padded = |fill: u8, len: usize| {
        let mut bytes = head.to_vec();
        bytes.resize(len - tail.len(), fill);
        bytes.extend_from_slice(tail);
        bytes
    };
    for bytes in [
        padded(b';', MAX_ICALENDAR_BYTES),
        padded(0x80, MAX_ICALENDAR_BYTES / 2),
    ] {
        assert!(bytes.len() <= MAX_ICALENDAR_BYTES);
        assert_eq!(
            ICalendarCodec.decode(&bytes),
            Err(CalendarCodecError::TooLarge)
        );
    }
}
