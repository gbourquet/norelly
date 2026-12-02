//! Participants prévenus d'une réunion modifiée ou supprimée.

use super::*;
use crate::calendar::events::{
    create_calendar_event, delete_calendar_event, update_calendar_event,
};
use crate::calendar::occurrences::delete_calendar_occurrence;
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::compose::outbox;
use crate::ipc::{
    CalendarOwnerDto, CivilDateDto, CivilDateTimeDto, EditScopeDto, EventDraftDto, EventTimeDto,
    EventTimesInputDto, MeetingDto, OccurrenceScopeDto, PrimaryCalendarNamesDto, RecipientDto,
    RepeatEndDto, RepeatFrequencyDto, RepeatInputDto, SimpleRepeatDto, TransparencyDto,
};
use crate::test_app::{TestApp, test_app};

const UPDATE: &str = "Mise à jour : Revue";
const CANCEL: &str = "Annulé : Revue";

/// Agenda « Sur cet ordinateur ».
async fn here(t: &TestApp) -> u32 {
    ensure_primary_calendars(
        t.state(),
        PrimaryCalendarNamesDto {
            this_computer: "Sur cet ordinateur".into(),
            account: "Agenda".into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .iter()
        .find(|c| c.owner == CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("cet ordinateur"))
}

fn draft(title: &str, repeat: RepeatInputDto) -> EventDraftDto {
    let at = |hour| CivilDateTimeDto {
        date: CivilDateDto {
            year: 2026,
            month: 12,
            day: 7,
        },
        hour,
        minute: 0,
    };
    EventDraftDto {
        title: title.into(),
        times: EventTimesInputDto::Timed {
            start: at(10),
            start_zone: "Europe/Paris".into(),
            end: at(11),
            end_zone: "Europe/Paris".into(),
        },
        location: String::new(),
        description: String::new(),
        conference: String::new(),
        transparency: TransparencyDto::Busy,
        mail: None,
        repeat,
        reminders: vec![],
    }
}

fn weekly() -> RepeatInputDto {
    RepeatInputDto::Simple {
        repeat: SimpleRepeatDto {
            frequency: RepeatFrequencyDto::Weekly,
            interval: 1,
            weekdays: vec![],
            end: RepeatEndDto::After { count: 4 },
        },
    }
}

fn account(t: &TestApp) -> u32 {
    u32::try_from(t.account.get()).unwrap_or_else(|_| panic!("compte"))
}

fn meeting(t: &TestApp, attendees: &[&str]) -> MeetingDto {
    MeetingDto {
        account: account(t),
        attendees: attendees
            .iter()
            .map(|a| RecipientDto {
                name: String::new(),
                address: (*a).into(),
            })
            .collect(),
        subject: "Invitation : Revue".into(),
        text: "Revue".into(),
    }
}

fn notice() -> AttendeeNoticeDto {
    AttendeeNoticeDto {
        update_subject: UPDATE.into(),
        update_text: "Revue modifiée".into(),
        cancel_subject: CANCEL.into(),
        cancel_text: "Revue annulée".into(),
    }
}

/// Réunion d'Alice (le compte) avec Bob et Carol ; file d'envoi vidée de
/// ses invitations.
async fn organized(t: &TestApp, repeat: RepeatInputDto) -> (u32, String) {
    let calendar = here(t).await;
    let created = create_calendar_event(
        t.state(),
        calendar,
        draft("Revue", repeat),
        Some(meeting(t, &["bob@example.org", "carol@example.net"])),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    (calendar, created.uid)
}

/// Sujet et destinataires des messages en file après l'invitation.
async fn sent(t: &TestApp) -> Vec<(String, Vec<String>)> {
    outbox(t.state(), account(t))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .into_iter()
        .skip(1)
        .map(|q| (q.subject, q.recipients))
        .collect()
}

fn to(subject: &str, recipients: &[&str]) -> (String, Vec<String>) {
    (
        subject.to_owned(),
        recipients.iter().map(|r| (*r).to_owned()).collect(),
    )
}

#[tokio::test]
async fn a_modified_meeting_is_sent_to_all_and_cancelled_for_the_removed() {
    let t = test_app().await;
    let (calendar, uid) = organized(&t, RepeatInputDto::Never).await;
    update_calendar_event(
        t.state(),
        calendar,
        uid,
        calendar,
        draft("Revue", RepeatInputDto::Keep),
        Some(meeting(&t, &["bob@example.org", "dave@example.com"])),
        Some(notice()),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        sent(&t).await,
        [
            to(UPDATE, &["bob@example.org", "dave@example.com"]),
            to(CANCEL, &["carol@example.net"]),
        ]
    );
}

#[tokio::test]
async fn a_moved_meeting_is_sent_without_meeting_input() {
    let t = test_app().await;
    let (calendar, uid) = organized(&t, RepeatInputDto::Never).await;
    update_calendar_event(
        t.state(),
        calendar,
        uid,
        calendar,
        draft("Revue déplacée", RepeatInputDto::Keep),
        None,
        Some(notice()),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        sent(&t).await,
        [to(UPDATE, &["bob@example.org", "carol@example.net"])]
    );
}

#[tokio::test]
async fn without_notice_nothing_more_is_sent() {
    let t = test_app().await;
    let (calendar, uid) = organized(&t, RepeatInputDto::Never).await;
    update_calendar_event(
        t.state(),
        calendar,
        uid.clone(),
        calendar,
        draft("Revue déplacée", RepeatInputDto::Keep),
        None,
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    delete_calendar_event(t.state(), calendar, uid, None)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(sent(&t).await.is_empty());
}

#[tokio::test]
async fn a_deleted_meeting_is_cancelled() {
    let t = test_app().await;
    let (calendar, uid) = organized(&t, RepeatInputDto::Never).await;
    delete_calendar_event(t.state(), calendar, uid, Some(notice()))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        sent(&t).await,
        [to(CANCEL, &["bob@example.org", "carol@example.net"])]
    );
}

#[tokio::test]
async fn a_notice_on_a_plain_event_sends_nothing() {
    let t = test_app().await;
    let calendar = here(&t).await;
    let created = create_calendar_event(
        t.state(),
        calendar,
        draft("Seul", RepeatInputDto::Never),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    delete_calendar_event(t.state(), calendar, created.uid, Some(notice()))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        outbox(t.state(), account(&t))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_empty()
    );
}

#[tokio::test]
async fn a_deleted_occurrence_is_cancelled_alone() {
    let t = test_app().await;
    let (calendar, uid) = organized(&t, weekly()).await;
    delete_calendar_occurrence(
        t.state(),
        calendar,
        uid,
        OccurrenceScopeDto {
            occurrence: EventTimeDto::Zoned {
                local: "2026-12-14T10:00:00".into(),
                zone: "Europe/Paris".into(),
            },
            scope: EditScopeDto::This,
        },
        Some(notice()),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        sent(&t).await,
        [to(CANCEL, &["bob@example.org", "carol@example.net"])]
    );
}
