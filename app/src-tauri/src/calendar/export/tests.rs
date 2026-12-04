use norelly_domain::account::AccountId;
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::ports::StoreError;

use super::*;

#[test]
fn failures_become_codes() {
    let code = |e| share_error(e);
    assert_eq!(
        code(CalendarShareFailure::Refused(CalendarExportError::Empty)).code,
        ErrorCodeDto::CalendarExportEmpty
    );
    assert_eq!(
        code(CalendarShareFailure::Refused(CalendarExportError::TooLarge)).code,
        ErrorCodeDto::CalendarExportTooLarge
    );
    let unknown = code(CalendarShareFailure::UnknownCalendar);
    assert_eq!(
        (unknown.code, unknown.field),
        (ErrorCodeDto::NotFound, Some(FieldDto::Calendar))
    );
    let unknown = code(CalendarShareFailure::UnknownEvent);
    assert_eq!(
        (unknown.code, unknown.field),
        (ErrorCodeDto::NotFound, Some(FieldDto::Event))
    );
    let none = code(CalendarShareFailure::NoAccount);
    assert_eq!(
        (none.code, none.field),
        (ErrorCodeDto::NotFound, Some(FieldDto::Account))
    );
    assert_eq!(
        code(CalendarShareFailure::Codec(
            CalendarCodecError::NotICalendar
        ))
        .code,
        ErrorCodeDto::Internal
    );
    let store = code(CalendarShareFailure::Store(StoreError("disque".to_owned())));
    assert_eq!((store.code, store.detail), (ErrorCodeDto::Storage, None));
}

#[test]
fn a_file_too_large_on_disk_keeps_its_code() {
    let too_large = std::io::Error::new(std::io::ErrorKind::FileTooLarge, "borne");
    assert_eq!(
        write_error(too_large).code,
        ErrorCodeDto::CalendarExportTooLarge
    );
    let denied = write_error(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "refusé",
    ));
    assert_eq!(denied.code, ErrorCodeDto::WriteFailed);
    assert!(denied.detail.is_some());
}

#[test]
fn the_event_is_attached_to_a_new_draft_of_the_sending_account() {
    let account = AccountId::new(3).unwrap_or_else(|_| panic!("compte"));
    let blob = BlobId::parse(&"a".repeat(64)).unwrap_or_else(|| panic!("blob"));
    let draft = event_draft(
        EventMail {
            account,
            subject: "Déjeuner d'équipe".to_owned(),
            file_name: "Déjeuner d'équipe.ics".to_owned(),
            bytes: b"BEGIN:VCALENDAR".to_vec(),
        },
        blob.clone(),
    );
    assert_eq!(draft.account, account);
    assert_eq!(draft.subject, "Déjeuner d'équipe");
    assert!(draft.to.is_empty(), "aucun destinataire choisi d'avance");
    assert_eq!(
        draft.attachments,
        vec![DraftAttachment {
            blob,
            file_name: "Déjeuner d'équipe.ics".to_owned(),
            content_type: "text/calendar".to_owned(),
            size: 15,
        }]
    );
}
