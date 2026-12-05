#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::codec::MAX_ICALENDAR_EVENTS;
use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
use crate::calendar::event::{EventInput, EventTime};
use crate::calendar::object::CalendarObject;

/// Le 2 juin 2025 à 10 h, à Paris, `n` jours plus tard.
fn at(n: u8) -> EventTime {
    paris(wall(day(2025, 6, 2 + n), 10, 0))
}

fn event(uid: &str, n: u8) -> Event {
    let mut input = EventInput::new(uid, at(n));
    input.title = format!("Train {n}");
    Event::new(input, &ZoneTable).unwrap()
}

fn single(uid: &str, n: u8) -> CalendarObject {
    CalendarObject::new(Some(event(uid, n)), Vec::new()).unwrap()
}

fn file(method: Option<Method>, objects: Vec<CalendarObject>) -> DecodedCalendar {
    DecodedCalendar {
        tasks: Default::default(),
        method,
        objects,
        skipped: 0,
    }
}

#[test]
fn only_the_first_calendar_attachments_of_a_message_are_read() {
    let mut attachments = vec![("application/pdf", Some("facture.pdf"))];
    attachments.extend(std::iter::repeat_n(
        ("text/calendar", None),
        MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE + 2,
    ));
    attachments.push(("image/png", None));
    let read = calendar_attachments_to_read(attachments);
    let mut expected = vec![false];
    expected.extend(std::iter::repeat_n(
        true,
        MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE,
    ));
    expected.extend([false, false, false]);
    assert_eq!(read, expected);
}

#[test]
fn calendar_types_and_ics_names_are_calendar_attachments() {
    assert!(is_calendar_attachment("text/calendar", None));
    assert!(is_calendar_attachment(
        "application/ics",
        Some("billet.txt")
    ));
    assert!(is_calendar_attachment(
        "application/octet-stream",
        Some("billet.ICS")
    ));
    assert!(is_calendar_attachment("", Some("programme.ics")));
}

#[test]
fn other_attachments_are_not_calendar_attachments() {
    assert!(!is_calendar_attachment(
        "application/pdf",
        Some("billet.pdf")
    ));
    assert!(!is_calendar_attachment("text/plain", None));
    assert!(!is_calendar_attachment(
        "application/octet-stream",
        Some("ics")
    ));
    assert!(!is_calendar_attachment(
        "text/plain",
        Some("billet.ics.exe")
    ));
}

#[test]
fn a_file_without_method_with_one_event_proposes_that_event() {
    let decoded = file(None, vec![single("billet", 0)]);
    assert_eq!(
        attached_calendar(&decoded),
        Some(AttachedCalendar::One(Box::new(event("billet", 0))))
    );
}

#[test]
fn a_published_file_with_several_events_proposes_their_number() {
    let decoded = file(
        Some(Method::Publish),
        vec![single("a", 0), single("b", 1), single("c", 2)],
    );
    assert_eq!(
        attached_calendar(&decoded),
        Some(AttachedCalendar::Several(3))
    );
}

#[test]
fn a_published_file_with_one_event_proposes_that_event() {
    let decoded = file(Some(Method::Publish), vec![single("billet", 0)]);
    assert_eq!(
        attached_calendar(&decoded),
        Some(AttachedCalendar::One(Box::new(event("billet", 0))))
    );
}

#[test]
fn a_series_with_modified_occurrences_counts_as_one_event() {
    let mut moved = EventInput::new("série", at(7));
    moved.recurrence_id = Some(at(6));
    let moved = Event::new(moved, &ZoneTable).unwrap();
    let series = CalendarObject::new(None, vec![moved.clone()]).unwrap();
    let decoded = file(None, vec![series]);
    assert_eq!(
        attached_calendar(&decoded),
        Some(AttachedCalendar::One(Box::new(moved)))
    );
}

#[test]
fn invitation_messages_are_not_proposed_for_adding() {
    for method in Method::ALL.into_iter().filter(|m| *m != Method::Publish) {
        let decoded = file(Some(method), vec![single("réunion", 0)]);
        assert_eq!(attached_calendar(&decoded), None, "{method:?}");
    }
}

#[test]
fn a_file_the_import_refuses_proposes_nothing() {
    assert_eq!(attached_calendar(&file(None, Vec::new())), None);
    let too_many = (0..=MAX_ICALENDAR_EVENTS)
        .map(|i| single(&format!("e{i}"), 0))
        .collect();
    assert_eq!(attached_calendar(&file(None, too_many)), None);
}
