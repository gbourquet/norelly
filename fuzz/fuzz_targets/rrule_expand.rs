//! Règle de récurrence reçue (RRULE, RDATE, EXDATE, occurrences
//! modifiées) : développement sans panique ni calcul sans fin, borné en
//! nombre, ordonné, dans la période demandée. Comme un passage des cas
//! d'usage, seul ce que le budget du domaine admet est calculé
//! (`norelly_domain::calendar::cost`) ; le délai court de libFuzzer
//! (`-timeout`, nightly.yml) fait d'une estimation de coût trop basse un
//! plantage. Corpus de départ : `fuzz/corpus/rrule_expand/` (règles de
//! la revue de sécurité de l'ADR-018).
#![no_main]

use libfuzzer_sys::fuzz_target;
use norelly_calendar::{CalcardExpander, ICalendarCodec};
use norelly_domain::calendar::cost::{MAX_EXPANSION_COST, expansion_cost};
use norelly_domain::calendar::expansion::{ExpansionRange, OccurrenceLimit};
use norelly_domain::calendar::time::{Date, Instant, SECONDS_PER_DAY, TimeZoneId};
use norelly_domain::ports::{CalendarCodec, RecurrenceExpander};

fuzz_target!(|bytes: &[u8]| {
    // Huit octets choisissent le début de la série (an 1 à 9999, mois,
    // jour), l'écart entre le début et la période (trois octets, jusqu'à
    // 9 999 ans, la période toujours après le début) et la borne ; le
    // reste complète un VEVENT.
    let [y1, y2, month, day, d1, d2, d3, limit, rest @ ..] = bytes else {
        return;
    };
    let year = 1 + i32::from(u16::from_be_bytes([*y1, *y2])) % 9999;
    let month = 1 + month % 12;
    let day = 1 + day % 31;
    let Ok(first) = Date::new(year, month, day) else {
        return;
    };
    let lines = String::from_utf8_lossy(rest);
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:fuzz@norelly.test\r\n\
         DTSTART;TZID=Europe/Paris:{year:04}{month:02}{day:02}T093000\r\nDURATION:PT1H\r\n\
         {lines}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let Ok(decoded) = ICalendarCodec.decode(ics.as_bytes()) else {
        return;
    };
    let gap = i64::from(u32::from_be_bytes([0, *d1, *d2, *d3])) % (9999 * 366);
    let start = (first.days_since_epoch() + gap) * SECONDS_PER_DAY;
    let (Ok(from), Ok(to)) = (
        Instant::from_unix_seconds(start),
        Instant::from_unix_seconds(start + 31 * SECONDS_PER_DAY),
    ) else {
        return;
    };
    let range = ExpansionRange::new(from, to).expect("période valide");
    let limit = OccurrenceLimit::new(usize::from(*limit).max(1)).expect("borne valide");
    let zone = TimeZoneId::new("Europe/Paris").expect("fuseau valide");
    for object in &decoded.objects {
        if expansion_cost(object, range) > MAX_EXPANSION_COST {
            continue;
        }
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
