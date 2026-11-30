//! Règle de récurrence reçue (RRULE, RDATE, EXDATE, occurrences
//! modifiées) : développement sans panique ni calcul sans fin, borné en
//! nombre, ordonné, dans la période demandée.
#![no_main]

use libfuzzer_sys::fuzz_target;
use norelly_calendar::{CalcardExpander, ICalendarCodec};
use norelly_domain::calendar::expansion::{ExpansionRange, OccurrenceLimit};
use norelly_domain::calendar::time::{Instant, TimeZoneId};
use norelly_domain::ports::{CalendarCodec, RecurrenceExpander};

fuzz_target!(|bytes: &[u8]| {
    // Deux octets choisissent la période (un mois entre 1990 et 2100) et
    // la borne ; le reste complète un VEVENT.
    let [month, limit, rest @ ..] = bytes else {
        return;
    };
    let lines = String::from_utf8_lossy(rest);
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:fuzz@norelly.test\r\n\
         DTSTART;TZID=Europe/Paris:20000101T093000\r\nDURATION:PT1H\r\n{lines}\r\n\
         END:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let Ok(decoded) = ICalendarCodec.decode(ics.as_bytes()) else {
        return;
    };
    let start = 631_152_000 + i64::from(*month) * 15 * 86_400;
    let (Ok(from), Ok(to)) = (
        Instant::from_unix_seconds(start),
        Instant::from_unix_seconds(start + 31 * 86_400),
    ) else {
        return;
    };
    let range = ExpansionRange::new(from, to).expect("période valide");
    let limit = OccurrenceLimit::new(usize::from(*limit).max(1)).expect("borne valide");
    let zone = TimeZoneId::new("Europe/Paris").expect("fuseau valide");
    for object in &decoded.objects {
        let Ok(expansion) = CalcardExpander.expand(object, range, limit, &zone) else {
            continue;
        };
        assert!(expansion.occurrences.len() <= limit.get());
        assert!(
            expansion
                .occurrences
                .windows(2)
                .all(|w| w[0].start <= w[1].start)
        );
        for occurrence in &expansion.occurrences {
            assert!(range.overlaps(occurrence.start, occurrence.end));
        }
    }
});
