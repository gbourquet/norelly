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
fn the_host_to_confirm_carries_its_step() {
    let dto = search_dto(&DiscoveryStep::ConfirmHost {
        host: "dav.example.net".into(),
        step: 7,
    });
    assert_eq!(dto.confirm_host.as_deref(), Some("dav.example.net"));
    assert_eq!(dto.confirm_step.as_deref(), Some("7"));
    assert!(dto.calendars.is_empty());
    assert!(dto.task_lists.is_empty());
    let found = search_dto(&DiscoveryStep::Calendars(Vec::new(), Vec::new()));
    assert_eq!(found.confirm_step, None);
    // Identifiant rendu tel quel ; illisible : refusé sans effet.
    assert_eq!(step_of("7").ok(), Some(7));
    assert_eq!(step_of("00000000000000000007").ok(), Some(7));
    for unreadable in [
        "",
        "-1",
        "7a",
        " 7",
        "+7",
        "٧",
        "18446744073709551616",
        "000000000000000000007",
    ] {
        assert_eq!(
            step_of(unreadable).map_err(|e| e.code),
            Err(ErrorCodeDto::OnlineCalendarSearchExpired),
            "{unreadable}"
        );
    }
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

#[test]
fn found_task_lists_are_offered_beside_the_calendars() {
    let url =
        DavUrl::parse("https://dav.example.com/cal/taches/").unwrap_or_else(|e| panic!("{e}"));
    let list = RemoteCalendar {
        url: url.clone(),
        name: "Courses".into(),
        color: None,
        events: false,
        tasks: true,
        writable: false,
        supports_sync: true,
    };
    let dto = search_dto(&DiscoveryStep::Calendars(Vec::new(), vec![list]));
    assert!(dto.calendars.is_empty());
    assert_eq!(dto.task_lists.len(), 1);
    assert_eq!(dto.task_lists[0].url, url.to_string());
    assert_eq!(dto.task_lists[0].name, "Courses");
    assert!(!dto.task_lists[0].writable && !dto.task_lists[0].default);
}
