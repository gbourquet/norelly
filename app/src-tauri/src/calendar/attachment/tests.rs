use norelly_domain::ports::{BlobStore, MailStore, MessageLocator, StoredBody, SyncBatch};
use norelly_test_support::mail_contracts::sample_message;

use super::*;
use crate::ipc::{ErrorCodeDto, id32};
use crate::reading::open_message;
use crate::test_app::{TestApp, test_app};

/// Message de `m1@example.com` : un texte (partie 1), puis la pièce
/// jointe `name` de type `media_type` et de contenu `icalendar`
/// (partie 2).
fn raw(media_type: &str, name: &str, icalendar: &str) -> Vec<u8> {
    format!(
        "From: SNCF <billets@example.com>\r\n\
Subject: Votre billet\r\n\
Message-ID: <m1@example.com>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"b\"\r\n\
\r\n\
--b\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Bon voyage.\r\n\
--b\r\n\
Content-Type: {media_type}\r\n\
Content-Disposition: attachment; filename=\"{name}\"\r\n\
\r\n\
{icalendar}\r\n\
--b--\r\n"
    )
    .into_bytes()
}

fn vevent(uid: &str, start: &str, title: &str) -> String {
    format!(
        "BEGIN:VEVENT\r\n\
UID:{uid}\r\n\
DTSTAMP:20250601T080000Z\r\n\
DTSTART{start}\r\n\
SUMMARY:{title}\r\n\
LOCATION:Gare de Lyon\r\n\
END:VEVENT\r\n"
    )
}

fn vcalendar(method: Option<&str>, events: &[String]) -> String {
    let method = method.map_or_else(String::new, |m| format!("METHOD:{m}\r\n"));
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Transport//FR\r\n{method}{}END:VCALENDAR",
        events.concat()
    )
}

/// Le premier message de la boîte de réception, avec le corps `body` ;
/// son identifiant local.
async fn downloaded(t: &TestApp, body: Vec<u8>) -> u32 {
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
            .put(t.account, body)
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

async fn offer(t: &TestApp, message: u32, part: &str) -> Option<CalendarAttachmentDto> {
    calendar_attachment(t.state(), message, part.into(), "Europe/Paris".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
}

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

#[tokio::test]
async fn a_ticket_without_method_offers_its_event_in_the_user_zone() {
    let t = test_app().await;
    let ticket = vcalendar(
        None,
        &[vevent(
            "billet@transport.test",
            ";TZID=America/New_York:20250611T093000",
            "Train Paris-Lyon",
        )],
    );
    let message = downloaded(&t, raw("application/octet-stream", "billet.ics", &ticket)).await;
    assert_eq!(
        offer(&t, message, "2").await,
        Some(CalendarAttachmentDto {
            events: 1,
            event: Some(AttachedEventDto {
                title: "Train Paris-Lyon".into(),
                location: "Gare de Lyon".into(),
                start: Some("2025-06-11T15:30:00".into()),
                all_day: false,
                recurring: false,
            }),
        })
    );
    // La pièce est signalée comme fichier d'agenda, pas le texte.
    let view = open_message(t.state(), message)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let calendar: Vec<bool> = view.attachments.iter().map(|a| a.calendar).collect();
    assert_eq!(calendar, vec![true]);
}

#[tokio::test]
async fn a_published_programme_offers_its_number_of_events() {
    let t = test_app().await;
    let programme = vcalendar(
        Some("PUBLISH"),
        &[
            vevent("a@conf.test", ";VALUE=DATE:20250611", "Accueil"),
            vevent("b@conf.test", ";VALUE=DATE:20250612", "Ateliers"),
            vevent("c@conf.test", ";VALUE=DATE:20250613", "Clôture"),
        ],
    );
    let message = downloaded(&t, raw("text/calendar", "programme.ics", &programme)).await;
    assert_eq!(
        offer(&t, message, "2").await,
        Some(CalendarAttachmentDto {
            events: 3,
            event: None,
        })
    );
}

#[tokio::test]
async fn an_all_day_event_starts_on_its_date() {
    let t = test_app().await;
    let day = vcalendar(
        Some("PUBLISH"),
        &[vevent("salon@conf.test", ";VALUE=DATE:20250611", "Salon")],
    );
    let message = downloaded(&t, raw("text/calendar", "salon.ics", &day)).await;
    let event = offer(&t, message, "2").await.and_then(|o| o.event);
    assert_eq!(
        event.map(|e| (e.start, e.all_day)),
        Some((Some("2025-06-11".into()), true))
    );
}

#[tokio::test]
async fn invitations_and_other_parts_offer_nothing() {
    let t = test_app().await;
    let invitation = vcalendar(
        Some("REQUEST"),
        &[vevent(
            "revue@norelly.test",
            ";TZID=Europe/Paris:20250611T093000",
            "Revue",
        )],
    );
    let message = downloaded(&t, raw("text/calendar", "invite.ics", &invitation)).await;
    assert_eq!(offer(&t, message, "2").await, None);
    // Le texte du message n'est pas un fichier d'agenda.
    assert_eq!(offer(&t, message, "1").await, None);
}

#[tokio::test]
async fn unreadable_calendar_files_offer_nothing() {
    let t = test_app().await;
    let message = downloaded(&t, raw("text/calendar", "vide.ics", "pas un agenda")).await;
    assert_eq!(offer(&t, message, "2").await, None);
}

#[tokio::test]
async fn inputs_are_revalidated() {
    let t = test_app().await;
    let message = downloaded(&t, raw("text/calendar", "vide.ics", "")).await;
    let zone = || "Europe/Paris".to_owned();
    assert_eq!(
        code(calendar_attachment(t.state(), 0, "2".into(), zone()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    assert_eq!(
        code(calendar_attachment(t.state(), message, "pas-une-partie".into(), zone()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Part))
    );
    assert_eq!(
        code(calendar_attachment(t.state(), message, "2".into(), "Mars/Olympus".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    assert_eq!(
        code(calendar_attachment(t.state(), message, "9".into(), zone()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Part))
    );
}

#[tokio::test]
async fn a_ticket_is_added_to_the_calendar_through_the_import() {
    use crate::calendar::import::apply_calendar_import;
    use crate::ipc::{CalendarImportDestinationDto, CalendarOwnerDto};

    let t = test_app().await;
    let ticket = vcalendar(
        None,
        &[vevent(
            "billet@transport.test",
            ";TZID=Europe/Paris:20250611T093000",
            "Train Paris-Lyon",
        )],
    );
    let message = downloaded(&t, raw("application/octet-stream", "billet.ics", &ticket)).await;
    let preview = preview_calendar_attachment_import(t.state(), message, "2".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("aperçu attendu"));
    assert_eq!(preview.file_name, "billet.ics");
    assert_eq!(preview.events, 1);
    assert_eq!(preview.new_calendar.added, 1);
    let outcome = apply_calendar_import(
        t.state(),
        preview.token,
        Some(CalendarImportDestinationDto::New {
            owner: CalendarOwnerDto::ThisComputer,
            name: "Voyages".into(),
            color: "#138d90".into(),
        }),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(outcome.counts.added, 1);
    // Ajouté une seconde fois : reconnu par son UID, rien à ajouter.
    let again = preview_calendar_attachment_import(t.state(), message, "2".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("aperçu attendu"));
    let counts = again
        .calendars
        .iter()
        .find(|c| Some(c.calendar) == outcome.calendar)
        .map(|c| (c.counts.added, c.counts.ignored));
    assert_eq!(counts, Some((0, 1)));
}

/// Réunion `revue@norelly.test` organisée par `organizer`, version
/// `sequence`, à `start`.
fn meeting(organizer: &str, sequence: u32, start: &str) -> String {
    vcalendar(
        None,
        &[format!(
            "BEGIN:VEVENT\r\nUID:revue@norelly.test\r\nDTSTAMP:20250601T080000Z\r\n\
SEQUENCE:{sequence}\r\nDTSTART;TZID=Europe/Paris:{start}\r\nSUMMARY:Revue\r\n\
ORGANIZER:mailto:{organizer}\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:mallory@example.net\r\nEND:VEVENT\r\n"
        )],
    )
}

#[tokio::test]
async fn an_attachment_never_rewrites_a_meeting_of_the_user() {
    // Alice est l'utilisateur.
    attachment_leaves_meeting_intact("alice@example.com").await;
}

#[tokio::test]
async fn an_attachment_never_rewrites_a_meeting_organised_by_a_third_party() {
    // Programme d'une conférence déjà dans l'agenda : un mail qui en
    // connaît l'UID ne le modifie pas.
    attachment_leaves_meeting_intact("orga@conf.test").await;
}

/// Réunion organisée par `organizer` déjà dans l'agenda, puis fichier
/// joint de même UID en version 99 : comptée ignorée, laissée intacte.
async fn attachment_leaves_meeting_intact(organizer: &str) {
    use crate::calendar::import::{apply_calendar_import, decode_calendar};
    use crate::ipc::CalendarImportDestinationDto;
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::{CalendarQuery, CalendarStore};

    let t = test_app().await;
    let store = &t.state().calendar.store;
    let calendar = store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Travail").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let original = decode_calendar(meeting(organizer, 0, "20250611T093000").as_bytes())
        .unwrap_or_else(|e| panic!("{e:?}"));
    let original = original
        .objects
        .first()
        .cloned()
        .unwrap_or_else(|| panic!("objet"));
    store
        .create_object(calendar, &original)
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    let trapped = meeting(organizer, 99, "20250611T030000");
    let message = downloaded(&t, raw("application/octet-stream", "billet.ics", &trapped)).await;
    let preview = preview_calendar_attachment_import(t.state(), message, "2".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"))
        .unwrap_or_else(|| panic!("aperçu attendu"));
    let target = preview
        .calendars
        .iter()
        .find(|c| c.calendar == id32(calendar.get()).unwrap_or_else(|e| panic!("{e:?}")))
        .unwrap_or_else(|| panic!("agenda"));
    assert_eq!(
        (target.counts.updated, target.counts.ignored),
        (0, 1),
        "{preview:?}"
    );
    let outcome = apply_calendar_import(
        t.state(),
        preview.token,
        Some(CalendarImportDestinationDto::Existing {
            calendar: target.calendar,
        }),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(outcome.counts.updated, 0);
    assert_eq!(
        store
            .object(calendar, "revue@norelly.test")
            .await
            .unwrap_or_else(|e| panic!("{e}")),
        Some(original),
        "réunion intacte"
    );
}

#[tokio::test]
async fn an_invitation_attachment_is_not_imported() {
    let t = test_app().await;
    let invitation = vcalendar(
        Some("REQUEST"),
        &[vevent(
            "revue@norelly.test",
            ";TZID=Europe/Paris:20250611T093000",
            "Revue",
        )],
    );
    let message = downloaded(&t, raw("text/calendar", "invite.ics", &invitation)).await;
    let preview = preview_calendar_attachment_import(t.state(), message, "2".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(preview.is_none());
    assert_eq!(
        code(preview_calendar_attachment_import(t.state(), 0, "2".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
}
