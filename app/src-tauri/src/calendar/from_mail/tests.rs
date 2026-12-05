use norelly_domain::ports::{BlobStore, MailStore, StoredBody, SyncBatch};
use norelly_test_support::mail_contracts::sample_message;

use super::*;
use crate::calendar::events::{create_calendar_event, get_calendar_event};
use crate::calendar::{ensure_primary_calendars, list_calendars};
use crate::ipc::{
    CivilDateDto, CivilDateTimeDto, ErrorCodeDto, EventDraftDto, EventTimesInputDto,
    PrimaryCalendarNamesDto, RepeatInputDto, TransparencyDto,
};
use crate::test_app::{TestApp, test_app};

const RAW: &[u8] = b"From: Alice <alice@example.com>\r\n\
Subject: Re: Fwd: Dejeuner jeudi\r\n\
Message-ID: <m1@example.com>\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
On se voit jeudi ?\r\n";

pub(crate) fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

pub(crate) fn link(t: &TestApp, message_id: &str) -> MailLinkDto {
    MailLinkDto {
        account: id32(t.account.get()).unwrap_or_else(|e| panic!("{e:?}")),
        message_id: message_id.into(),
    }
}

/// Le premier message de la boîte de réception, avec son corps complet ;
/// son identifiant local.
pub(crate) async fn downloaded(t: &TestApp) -> u32 {
    let store = &t.state().mail.store;
    let found = store
        .find_message(t.account, "m1@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("m1"));
    let mut message = sample_message(1, 1_000, false);
    message.body = StoredBody::Full(
        t.state()
            .mail
            .blobs
            .put(t.account, RAW.to_vec())
            .await
            .unwrap_or_else(|e| panic!("{e}")),
    );
    store
        .apply_sync(
            found.mailbox,
            &SyncBatch {
                new: vec![message],
                ..SyncBatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let id = store
        .find_message(t.account, "m1@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("m1"))
        .id;
    id32(id.get()).unwrap_or_else(|e| panic!("{e:?}"))
}

#[tokio::test]
async fn the_dialog_is_prefilled_from_a_message() {
    let t = test_app().await;
    let message = downloaded(&t).await;
    let prefill = prepare_event_from_message(t.state(), message, "De Alice :".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        prefill,
        EventFromMailDto {
            title: "Dejeuner jeudi".into(),
            description: "De Alice :\n> On se voit jeudi ?".into(),
            mail: Some(link(&t, "m1@example.com")),
        }
    );
    assert_eq!(
        code(prepare_event_from_message(t.state(), 0, String::new()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    // Pas encore téléchargé, ou inconnu : introuvable.
    let missing = id32(t.messages[1].get()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(prepare_event_from_message(t.state(), missing, String::new()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Message))
    );
    assert_eq!(
        code(prepare_event_from_message(t.state(), 999_999, String::new()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Message))
    );
}

async fn primary(t: &TestApp) -> u32 {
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
        .first()
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("agenda"))
}

fn draft(mail: Option<MailLinkDto>) -> EventDraftDto {
    let at = |hour| CivilDateTimeDto {
        date: CivilDateDto {
            year: 2026,
            month: 12,
            day: 3,
        },
        hour,
        minute: 0,
    };
    EventDraftDto {
        title: "Déjeuner".into(),
        times: EventTimesInputDto::Timed {
            start: at(12),
            start_zone: "Europe/Paris".into(),
            end: at(13),
            end_zone: "Europe/Paris".into(),
        },
        location: String::new(),
        description: String::new(),
        conference: String::new(),
        transparency: TransparencyDto::Busy,
        mail,
        repeat: RepeatInputDto::Never,
        reminders: Vec::new(),
    }
}

#[tokio::test]
async fn an_event_keeps_the_link_to_its_mail() {
    let t = test_app().await;
    let calendar = primary(&t).await;
    let created = create_calendar_event(
        t.state(),
        calendar,
        draft(Some(link(&t, "<m1@example.com>"))),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let event = get_calendar_event(t.state(), calendar, created.uid, "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(event.mail, Some(link(&t, "m1@example.com")));

    // Lien revalidé par le domaine.
    assert_eq!(
        code(create_calendar_event(t.state(), calendar, draft(Some(link(&t, "a b"))), None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    let mut no_account = link(&t, "m1@example.com");
    no_account.account = 0;
    assert_eq!(
        code(create_calendar_event(t.state(), calendar, draft(Some(no_account)), None).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
}

#[tokio::test]
async fn the_linked_mail_is_found_or_reported_missing() {
    let t = test_app().await;
    let found = find_linked_mail(t.state(), link(&t, "m2@example.com"))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("m2 retrouvé"));
    assert_eq!(found.account, link(&t, "x").account);
    assert_eq!(found.subject, "Sujet 2");
    assert_eq!(found.messages, 1);
    assert_eq!(found.unread, 1);
    assert_eq!(
        found.senders.first().map(|s| s.address.as_str()),
        Some("e2@example.com")
    );
    // Supprimé : rien, sans erreur.
    assert!(
        find_linked_mail(t.state(), link(&t, "parti@example.com"))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"))
            .is_none()
    );
    assert_eq!(
        code(find_linked_mail(t.state(), link(&t, "")).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
}
