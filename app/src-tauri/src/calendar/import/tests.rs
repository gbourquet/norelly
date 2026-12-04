use std::io::Write;

use norelly_application::calendar::import::CalendarImportTarget;
use norelly_domain::calendar::agenda::{CalendarError, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::StoreError;

use super::*;
use crate::ipc::{CalendarOwnerDto, FieldDto};

fn counts(added: usize, updated: usize, ignored: usize) -> CalendarImportCounts {
    CalendarImportCounts {
        added,
        updated,
        ignored,
    }
}

fn id(raw: i64) -> CalendarId {
    CalendarId::new(raw).unwrap_or_else(|| panic!("agenda {raw}"))
}

#[test]
fn preview_counts_each_destination() -> Result<(), IpcError> {
    let preview = CalendarImportPreview {
        objects: 12,
        invalid: 3,
        new_calendar: counts(11, 0, 1),
        calendars: vec![
            CalendarImportTarget {
                calendar: id(1),
                counts: counts(4, 2, 6),
                updated_titles: vec!["Revue\u{202e}".to_owned()],
            },
            CalendarImportTarget {
                calendar: id(7),
                counts: counts(11, 0, 1),
                updated_titles: Vec::new(),
            },
        ],
    };
    let dto = preview_dto(5, "agenda\u{202e}.ics", &preview)?;
    assert_eq!(
        dto,
        CalendarImportPreviewDto {
            token: 5,
            file_name: server_text("agenda\u{202e}.ics".as_bytes()),
            events: 12,
            invalid: 3,
            new_calendar: CalendarImportCountsDto {
                added: 11,
                updated: 0,
                ignored: 1,
            },
            calendars: vec![
                CalendarImportTargetDto {
                    calendar: 1,
                    counts: CalendarImportCountsDto {
                        added: 4,
                        updated: 2,
                        ignored: 6,
                    },
                    updated_titles: vec![server_text("Revue\u{202e}".as_bytes())],
                },
                CalendarImportTargetDto {
                    calendar: 7,
                    counts: CalendarImportCountsDto {
                        added: 11,
                        updated: 0,
                        ignored: 1,
                    },
                    updated_titles: Vec::new(),
                },
            ],
        }
    );
    assert_ne!(dto.file_name, "agenda\u{202e}.ics", "nom nettoyé");
    Ok(())
}

#[test]
fn failures_become_codes() {
    let code = |e: CalendarImportFailure| import_error(e).code;
    assert_eq!(
        code(CalendarImportError::NoEvents.into()),
        ErrorCodeDto::CalendarImportNoEvents
    );
    assert_eq!(
        code(CalendarImportError::TooManyEvents.into()),
        ErrorCodeDto::CalendarImportTooManyEvents
    );
    assert_eq!(
        code(CalendarImportError::NotAnAgenda.into()),
        ErrorCodeDto::CalendarImportNotAnAgenda
    );
    for outdated in [
        CalendarStoreError::DuplicateUid,
        CalendarStoreError::UnknownObject,
    ] {
        assert_eq!(code(outdated.into()), ErrorCodeDto::CalendarImportConflict);
    }
    let taken = import_error(CalendarFailure::Calendar(CalendarError::NameTaken).into());
    assert_eq!(taken.code, ErrorCodeDto::CalendarExists);
    assert_eq!(taken.field, Some(FieldDto::CalendarName));
    let unknown = import_error(CalendarStoreError::UnknownCalendar.into());
    assert_eq!(unknown.field, Some(FieldDto::Calendar));
    assert_eq!(
        code(StoreError("disque".into()).into()),
        IpcError::storage("x").code
    );

    let codec = |e: CalendarCodecError| codec_error(e).code;
    assert_eq!(
        codec(CalendarCodecError::TooLarge),
        ErrorCodeDto::CalendarImportTooLarge
    );
    assert_eq!(
        codec(CalendarCodecError::TooManyEvents),
        ErrorCodeDto::CalendarImportTooManyEvents
    );
    assert_eq!(
        codec(CalendarCodecError::NotICalendar),
        ErrorCodeDto::CalendarImportUnknownFormat
    );
}

#[test]
fn destination_is_revalidated() -> Result<(), IpcError> {
    assert_eq!(
        destination(CalendarImportDestinationDto::Existing { calendar: 4 })?,
        ImportDestination::Existing(id(4))
    );
    assert_eq!(
        destination(CalendarImportDestinationDto::New {
            owner: CalendarOwnerDto::ThisComputer,
            name: "  Agenda Google ".into(),
            color: "#138d90".into(),
        })?,
        ImportDestination::New {
            owner: CalendarOwner::ThisComputer,
            name: CalendarName::new("Agenda Google").map_err(IpcError::internal)?,
            color: LabelColor::new(0x13, 0x8d, 0x90),
        }
    );
    let refused = |dto| destination(dto).err().and_then(|e| e.field);
    assert_eq!(
        refused(CalendarImportDestinationDto::Existing { calendar: 0 }),
        Some(FieldDto::Calendar)
    );
    let new = |name: &str, color: &str| CalendarImportDestinationDto::New {
        owner: CalendarOwnerDto::ThisComputer,
        name: name.into(),
        color: color.into(),
    };
    assert_eq!(refused(new(" ", "#138d90")), Some(FieldDto::CalendarName));
    assert_eq!(
        refused(new("Agenda", "rouge")),
        Some(FieldDto::CalendarColor)
    );
    Ok(())
}

#[test]
fn calendar_file_is_read_within_bounds() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("norelly-agenda-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let small = dir.join("agenda.ics");
    std::fs::write(&small, b"BEGIN:VCALENDAR")?;
    assert_eq!(
        read_calendar_file(&small).map_err(|e| e.to_string())?,
        b"BEGIN:VCALENDAR"
    );

    let large = dir.join("gros.ics");
    let mut file = std::fs::File::create(&large)?;
    file.write_all(&vec![b'a'; MAX_ICALENDAR_BYTES + 1])?;
    drop(file);
    assert_eq!(
        read_calendar_file(&large).err().map(|e| e.code),
        Some(ErrorCodeDto::CalendarImportTooLarge)
    );
    assert_eq!(
        read_calendar_file(&dir).err().map(|e| e.code),
        Some(ErrorCodeDto::CalendarImportReadFailed),
        "dossier refusé"
    );
    assert_eq!(
        read_calendar_file(&dir.join("absent.ics"))
            .err()
            .map(|e| e.code),
        Some(ErrorCodeDto::CalendarImportReadFailed)
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn text_that_is_not_a_calendar_is_refused() {
    assert_eq!(
        decode_calendar(b"BEGIN:VCARD\r\nEND:VCARD\r\n")
            .err()
            .map(|e| e.code),
        Some(ErrorCodeDto::CalendarImportUnknownFormat)
    );
}

#[test]
fn pending_calendar_is_taken_once() {
    let pending = PendingCalendarImport::default();
    let decoded = DecodedCalendar {
        tasks: Default::default(),
        method: None,
        objects: Vec::new(),
        skipped: 1,
    };
    let token = pending.remember((decoded.clone(), CalendarImportOrigin::MailAttachment));
    assert_eq!(
        pending.take(token),
        Some((decoded, CalendarImportOrigin::MailAttachment))
    );
    assert_eq!(pending.take(token), None);
}

#[test]
fn picker_offers_icalendar_and_vcalendar_files() {
    for extension in ["ics", "vcs"] {
        assert!(
            CALENDAR_FILE_EXTENSIONS.contains(&extension),
            "{extension} absent du sélecteur"
        );
    }
}

#[test]
fn vcalendar_file_is_decoded_like_icalendar() -> Result<(), IpcError> {
    let decoded = decode_calendar(
        b"BEGIN:VCALENDAR\r\nVERSION:1.0\r\nBEGIN:VEVENT\r\nDTSTART:20240105T090000Z\r\n\
          SUMMARY;ENCODING=QUOTED-PRINTABLE:R=C3=A9union\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )?;
    assert_eq!(decoded.objects.len(), 1);
    assert_eq!(decoded.skipped, 0);
    Ok(())
}
