//! Fichier iCalendar reçu (import, invitation, CalDAV) : lecture sans
//! panique, bornes respectées, réécriture relisible.
#![no_main]

use libfuzzer_sys::fuzz_target;
use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::codec::MAX_ICALENDAR_EVENTS;
use norelly_domain::ports::CalendarCodec;

fuzz_target!(|bytes: &[u8]| {
    let Ok(decoded) = ICalendarCodec.decode(bytes) else {
        return;
    };
    let events: usize = decoded
        .objects
        .iter()
        .map(|o| usize::from(o.master().is_some()) + o.overrides().len())
        .sum();
    assert!(events + decoded.skipped <= MAX_ICALENDAR_EVENTS);
    let written = ICalendarCodec
        .encode(&decoded.objects)
        .expect("objets lus réécrits");
    let again = ICalendarCodec.decode(&written).expect("fichier écrit relu");
    assert_eq!(again.objects.len(), decoded.objects.len());
});
