//! Rappels (`VALARM`) lus et écrits par `calcard-next` : les rappels
//! affichés (`ACTION:DISPLAY`) passent dans le modèle, les autres restent
//! opaques.
#![allow(clippy::unwrap_used)]

use norelly_calendar::{ICalendarCodec, JiffTimeZones};
use norelly_domain::calendar::event::{Event, EventInput};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::ports::CalendarCodec;

fn utc(y: i32, m: u8, d: u8, h: u8, mi: u8) -> Instant {
    Instant::from_utc(DateTime::new(
        Date::new(y, m, d).unwrap(),
        Time::new(h, mi, 0).unwrap(),
    ))
}

fn decoded_master(text: &str) -> EventInput {
    let decoded = ICalendarCodec.decode(text.as_bytes()).unwrap();
    assert_eq!(decoded.skipped, 0);
    decoded.objects[0].master().unwrap().input().clone()
}

fn with_alarms(alarms: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Tests//FR\r\nBEGIN:VEVENT\r\n\
         UID:rappels@norelly.test\r\nDTSTART:20250602T080000Z\r\nDTEND:20250602T090000Z\r\n\
         SUMMARY:Réunion\r\n{alarms}END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

#[test]
fn rappels_affiches_lus_dans_le_modele() {
    let input = decoded_master(&with_alarms(
        "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nDESCRIPTION:x\r\nEND:VALARM\r\n\
         BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:PT5M\r\nDESCRIPTION:x\r\n\
         X-WR-ALARMUID:abc\r\nUID:def\r\nEND:VALARM\r\n\
         BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-P1W\r\nEND:VALARM\r\n\
         BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:20250601T070000Z\r\n\
         DESCRIPTION:x\r\nEND:VALARM\r\n",
    ));
    assert_eq!(
        input.reminders,
        vec![
            Reminder::before_start(10).unwrap(),
            Reminder::new(ReminderTrigger::Relative {
                anchor: ReminderAnchor::End,
                offset_seconds: 300,
            })
            .unwrap(),
            Reminder::before_start(7 * 24 * 60).unwrap(),
            Reminder::new(ReminderTrigger::Absolute(utc(2025, 6, 1, 7, 0))).unwrap(),
        ]
    );
    assert_eq!(input.extra.as_str(), "");
}

#[test]
fn autres_rappels_gardes_opaques() {
    let alarms = "BEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT10M\r\nDESCRIPTION:x\r\n\
                  SUMMARY:x\r\nATTENDEE:mailto:a@norelly.test\r\nEND:VALARM\r\n\
                  BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nREPEAT:2\r\n\
                  DURATION:PT5M\r\nDESCRIPTION:x\r\nEND:VALARM\r\n\
                  BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-P60D\r\nDESCRIPTION:x\r\nEND:VALARM\r\n";
    let input = decoded_master(&with_alarms(alarms));
    assert!(input.reminders.is_empty());
    let extra = input.extra.as_str();
    assert_eq!(extra.matches("BEGIN:VALARM").count(), 3, "{extra}");
    assert!(extra.contains("ACTION:EMAIL") && extra.contains("REPEAT:2"));
}

#[test]
fn rappels_au_dela_de_la_borne_gardes_opaques() {
    let one = "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT1M\r\nDESCRIPTION:x\r\nEND:VALARM\r\n";
    let input = decoded_master(&with_alarms(&one.repeat(12)));
    assert_eq!(input.reminders.len(), 10);
    assert_eq!(input.extra.as_str().matches("BEGIN:VALARM").count(), 2);
}

#[test]
fn rappels_ecrits_puis_relus() {
    let mut input = decoded_master(&with_alarms(""));
    input.reminders = vec![
        Reminder::before_start(15).unwrap(),
        Reminder::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::End,
            offset_seconds: 90,
        })
        .unwrap(),
        Reminder::before_start(2 * 24 * 60).unwrap(),
        Reminder::new(ReminderTrigger::Absolute(utc(2025, 6, 1, 7, 30))).unwrap(),
    ];
    let object = CalendarObject::single(Event::new(input, &JiffTimeZones).unwrap()).unwrap();
    let bytes = ICalendarCodec
        .encode(std::slice::from_ref(&object))
        .unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert_eq!(text.matches("BEGIN:VALARM").count(), 4, "{text}");
    assert_eq!(text.matches("ACTION:DISPLAY").count(), 4, "{text}");
    // DESCRIPTION exigée pour un rappel affiché (RFC 5545 § 3.6.6).
    assert!(text.contains("DESCRIPTION:Réunion"), "{text}");
    let decoded = ICalendarCodec.decode(&bytes).unwrap();
    assert_eq!(decoded.objects, vec![object]);
}
