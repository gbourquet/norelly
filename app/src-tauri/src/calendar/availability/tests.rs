use norelly_calendar::JiffTimeZones;
use norelly_domain::calendar::time::Instant;

use super::*;

fn paris() -> TimeZoneId {
    TimeZoneId::new("Europe/Paris").unwrap_or_else(|e| panic!("{e}"))
}

/// Instant du 1er juin 2026 à 0 h UTC, plus `seconds`.
fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(1_780_272_000 + seconds).unwrap_or_else(|e| panic!("{e}"))
}

fn slot(start: i64, end: i64) -> TimeSlot {
    TimeSlot::new(at(start), at(end)).unwrap_or_else(|| panic!("période"))
}

#[test]
fn attendees_are_revalidated_and_bounded() {
    let ok = attendees_of(&["ana@exemple.fr".into(), " bob@exemple.fr ".into()]);
    assert_eq!(
        ok.ok()
            .map(|list| list.iter().map(ToString::to_string).collect::<Vec<_>>()),
        Some(vec![
            "ana@exemple.fr".to_owned(),
            "bob@exemple.fr".to_owned()
        ])
    );
    let invalid = attendees_of(&["pas une adresse".into()]).err();
    assert_eq!(
        invalid.as_ref().map(|e| e.code),
        Some(ErrorCodeDto::InvalidInput)
    );
    assert_eq!(invalid.and_then(|e| e.field), Some(FieldDto::Address));
    let many: Vec<String> = (0..=MAX_FREEBUSY_ATTENDEES)
        .map(|i| format!("p{i}@exemple.fr"))
        .collect();
    assert_eq!(
        attendees_of(&many).err().map(|e| e.code),
        Some(ErrorCodeDto::TooManyRecipients)
    );
}

#[test]
fn availability_is_rendered_in_local_times() {
    let found = Availability {
        own: vec![slot(7 * 3600, 8 * 3600)],
        own_incomplete: true,
        attendees: vec![
            (
                EmailAddress::parse("ana@exemple.fr").unwrap_or_else(|e| panic!("{e}")),
                ParticipantBusy::Known(vec![slot(12 * 3600, 13 * 3600)]),
            ),
            (
                EmailAddress::parse("x@exemple.fr").unwrap_or_else(|e| panic!("{e}")),
                ParticipantBusy::Unknown,
            ),
        ],
        source: AttendeeSource::Server,
        free: vec![slot(8 * 3600, 12 * 3600)],
        suggestions: vec![slot(8 * 3600, 9 * 3600)],
    };
    let dto = availability_dto(&found, &paris(), &JiffTimeZones);
    // Paris en été : UTC+2.
    assert_eq!(
        dto.own,
        vec![TimeSlotDto {
            start: "2026-06-01T09:00:00".into(),
            end: "2026-06-01T10:00:00".into(),
        }]
    );
    assert!(dto.own_incomplete);
    assert_eq!(dto.attendees[0].address, "ana@exemple.fr");
    assert_eq!(
        dto.attendees[0].busy,
        Some(vec![TimeSlotDto {
            start: "2026-06-01T14:00:00".into(),
            end: "2026-06-01T15:00:00".into(),
        }])
    );
    assert_eq!(dto.attendees[1].busy, None);
    assert_eq!(dto.source, AvailabilitySourceDto::Server);
    assert_eq!(dto.free[0].start, "2026-06-01T10:00:00");
    assert_eq!(dto.suggestions[0].end, "2026-06-01T11:00:00");
}

#[test]
fn sources_become_codes() {
    assert_eq!(
        source_dto(AttendeeSource::NotLinked),
        AvailabilitySourceDto::NotLinked
    );
    assert_eq!(
        source_dto(AttendeeSource::NotSupported),
        AvailabilitySourceDto::NotSupported
    );
    assert_eq!(
        source_dto(AttendeeSource::Unavailable),
        AvailabilitySourceDto::Unavailable
    );
    assert_eq!(
        source_dto(AttendeeSource::NoAttendee),
        AvailabilitySourceDto::NoAttendee
    );
    assert_eq!(
        window_error(AvailabilityError::UnknownZone).field,
        Some(FieldDto::TimeZone)
    );
    assert_eq!(
        window_error(AvailabilityError::TooLong).field,
        Some(FieldDto::Period)
    );
}
