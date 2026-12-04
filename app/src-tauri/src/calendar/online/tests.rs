use norelly_domain::calendar::remote::{CalendarSyncReport, SyncFailure};

use super::*;

#[test]
fn server_refusals_become_codes() {
    assert_eq!(
        remote_error(CalDavError::Unauthorized).code,
        ErrorCodeDto::OnlineCalendarUnauthorized
    );
    let unreachable = remote_error(CalDavError::Network("dns".into()));
    assert_eq!(unreachable.code, ErrorCodeDto::OnlineCalendarUnreachable);
    assert_eq!(unreachable.detail.as_deref(), Some("dns"));
    assert_eq!(
        remote_error(CalDavError::Certificate("expiré".into())).code,
        ErrorCodeDto::OnlineCalendarCertificate
    );
    assert_eq!(
        remote_error(CalDavError::NoCalendar).code,
        ErrorCodeDto::OnlineCalendarNotFound
    );
    assert_eq!(
        remote_error(CalDavError::Server(502)).code,
        ErrorCodeDto::OnlineCalendarServerError
    );
}

#[test]
fn link_refusals_become_codes() {
    assert_eq!(
        online_error(OnlineCalendarError::NoDiscovery).code,
        ErrorCodeDto::OnlineCalendarSearchExpired
    );
    // Hôte confirmé ou écarté différent de celui gardé : la recherche est
    // à reprendre, rien n'est parti.
    assert_eq!(
        online_error(OnlineCalendarError::HostChanged).code,
        ErrorCodeDto::OnlineCalendarSearchExpired
    );
    assert_eq!(
        online_error(OnlineCalendarError::MailPasswordUnavailable).code,
        ErrorCodeDto::OnlineCalendarMailPasswordUnavailable
    );
    assert_eq!(
        online_error(OnlineCalendarError::MailPasswordOAuth).code,
        ErrorCodeDto::OnlineCalendarMailPasswordOauth
    );
    assert_eq!(
        online_error(OnlineCalendarError::Link(
            CalendarSyncStoreError::AlreadyLinked
        ))
        .code,
        ErrorCodeDto::OnlineCalendarAlreadyLinked
    );
    let choice = online_error(OnlineCalendarError::Choice(
        norelly_domain::calendar::remote::LinkChoiceError::NotProposed,
    ));
    assert_eq!(choice.code, ErrorCodeDto::InvalidInput);
    assert_eq!(choice.field, Some(FieldDto::OnlineCalendarChoice));
}

#[test]
fn sync_outcomes_become_codes_and_reports() {
    assert_eq!(
        sync_error(CalendarSyncError::NotLinked).code,
        ErrorCodeDto::OnlineCalendarNotLinked
    );
    assert_eq!(
        sync_error(CalendarSyncError::Failed(SyncFailure::Network)).code,
        ErrorCodeDto::OnlineCalendarUnreachable
    );
    let record = CalendarSyncRecord {
        at: 42,
        outcome: Ok(CalendarSyncReport {
            pulled: 1,
            pushed: 2,
            skipped: 3,
        }),
    };
    let dto = sync_dto(&record);
    assert_eq!(dto.at, 42);
    assert_eq!(
        dto.report.map(|r| (r.pulled, r.pushed, r.skipped)),
        Some((1, 2, 3))
    );
    let failed = sync_dto(&CalendarSyncRecord {
        at: 43,
        outcome: Err(SyncFailure::Keyring),
    });
    assert_eq!(failed.failure, Some(OnlineCalendarFailureDto::Keyring));
}
