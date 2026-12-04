use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::event::{Event, EventInput, EventTime};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::period::PeriodError;
use norelly_domain::calendar::recurrence::{Frequency, RecurrenceEnd};
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::CalendarStore;
use norelly_test_support::calendar_store_contracts::{paris, series, single_event};

use super::*;
use crate::ipc::{CalendarOwnerDto, ErrorCodeDto, FieldDto};
use crate::test_app::{TestApp, test_app};

fn names() -> PrimaryCalendarNamesDto {
    PrimaryCalendarNamesDto {
        this_computer: "Sur cet ordinateur".into(),
        account: "Agenda".into(),
    }
}

fn day(year: i32, month: u8, day: u8) -> CivilDateDto {
    CivilDateDto { year, month, day }
}

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap_or_else(|_| panic!("date"))
}

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

/// Agendas principaux créés ; identifiant de celui de cet ordinateur.
async fn this_computer(t: &TestApp) -> CalendarId {
    ensure_primary_calendars(t.state(), names())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let calendars = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let id = calendars
        .iter()
        .find(|c| c.owner == CalendarOwnerDto::ThisComputer)
        .map(|c| c.id)
        .unwrap_or_else(|| panic!("agenda de cet ordinateur"));
    CalendarId::new(i64::from(id)).unwrap_or_else(|| panic!("identifiant"))
}

async fn store(t: &TestApp, calendar: CalendarId, object: &CalendarObject) {
    t.state()
        .calendar
        .store
        .create_object(calendar, object)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

#[tokio::test]
async fn primary_calendars_are_created_once_then_listed() {
    let t = test_app().await;
    assert_eq!(
        list_calendars(t.state()).await.map(|l| l.len()).ok(),
        Some(0)
    );
    let created = ensure_primary_calendars(t.state(), names())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(created, 2, "cet ordinateur et le compte");
    let again = ensure_primary_calendars(t.state(), names())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again, 0, "rien de plus au second appel");

    let calendars = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(calendars.len(), 2);
    let first = &calendars[0];
    assert_eq!(first.owner, CalendarOwnerDto::ThisComputer);
    assert_eq!(first.name, "Sur cet ordinateur");
    assert!(first.primary && first.visible);
    assert_eq!(first.color.background, "#3366cc");
    assert_eq!(first.color.text, "#ffffff");
    let account = u32::try_from(t.account.get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(calendars[1].owner, CalendarOwnerDto::Account { account });
    assert_eq!(calendars[1].name, "Agenda");
}

#[tokio::test]
async fn primary_names_are_revalidated() {
    let t = test_app().await;
    let blank = PrimaryCalendarNamesDto {
        this_computer: "  ".into(),
        account: "Agenda".into(),
    };
    assert_eq!(
        code(ensure_primary_calendars(t.state(), blank).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarName))
    );
    let control = PrimaryCalendarNamesDto {
        this_computer: "Ici".into(),
        account: "Agen\u{7}da".into(),
    };
    assert_eq!(
        code(ensure_primary_calendars(t.state(), control).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarName))
    );
    assert_eq!(
        list_calendars(t.state()).await.map(|l| l.len()).ok(),
        Some(0),
        "rien créé"
    );
}

#[tokio::test]
async fn a_pending_invitation_is_marked_in_the_period() {
    use norelly_domain::calendar::itip::ReceivedInvitation;
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    let plain = single_event("rdv", paris(date(2026, 12, 2), 9, 30));
    store(&t, calendar, &plain).await;
    let invited = plain
        .master()
        .unwrap_or_else(|| panic!("événement"))
        .clone()
        .into_input();
    let mut invited = invited;
    invited.uid = "invitation".into();
    invited.invitation = Some(ReceivedInvitation::default());
    let invited =
        Event::new(invited, &norelly_calendar::JiffTimeZones).unwrap_or_else(|e| panic!("{e}"));
    store(
        &t,
        calendar,
        &CalendarObject::single(invited).unwrap_or_else(|e| panic!("{e}")),
    )
    .await;
    let week = read_calendar_period(
        t.state(),
        day(2026, 11, 30),
        day(2026, 12, 7),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let mut pending: Vec<(String, bool)> = week
        .occurrences
        .iter()
        .map(|o| (o.uid.clone(), o.pending))
        .collect();
    pending.sort();
    assert_eq!(
        pending,
        [("invitation".to_owned(), true), ("rdv".to_owned(), false)]
    );
}

#[tokio::test]
async fn a_week_is_read_in_the_user_time_zone() {
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    store(
        &t,
        calendar,
        &single_event("rdv", paris(date(2026, 12, 2), 9, 30)),
    )
    .await;
    let mut all_day = EventInput::new("conge", EventTime::Date(date(2026, 12, 3)));
    all_day.title = "Congé".into();
    all_day.location = "Maison".into();
    let all_day =
        Event::new(all_day, &norelly_calendar::JiffTimeZones).unwrap_or_else(|e| panic!("{e}"));
    store(
        &t,
        calendar,
        &CalendarObject::single(all_day).unwrap_or_else(|e| panic!("{e}")),
    )
    .await;
    // Hors de la semaine.
    store(
        &t,
        calendar,
        &single_event("tard", paris(date(2026, 12, 9), 9, 0)),
    )
    .await;

    let week = read_calendar_period(
        t.state(),
        day(2026, 11, 30),
        day(2026, 12, 7),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(week.failed.is_empty());
    let id = u32::try_from(calendar.get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(
        week.occurrences,
        vec![
            CalendarOccurrenceDto {
                calendar: id,
                uid: "rdv".into(),
                recurrence_id: None,
                title: "Événement rdv".into(),
                location: String::new(),
                start: "2026-12-02T09:30:00".into(),
                end: "2026-12-02T10:30:00".into(),
                all_day: false,
                truncated: false,
                pending: false,
            },
            CalendarOccurrenceDto {
                calendar: id,
                uid: "conge".into(),
                recurrence_id: None,
                title: "Congé".into(),
                location: "Maison".into(),
                start: "2026-12-03T00:00:00".into(),
                end: "2026-12-04T00:00:00".into(),
                all_day: true,
                truncated: false,
                pending: false,
            },
        ]
    );

    // La même heure vue de New York : six heures plus tôt.
    let new_york = read_calendar_period(
        t.state(),
        day(2026, 12, 2),
        day(2026, 12, 3),
        "America/New_York".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let rdv = new_york
        .occurrences
        .iter()
        .find(|o| o.uid == "rdv")
        .unwrap_or_else(|| panic!("rdv"));
    assert_eq!(rdv.start, "2026-12-02T03:30:00");
}

#[tokio::test]
async fn recurring_occurrences_carry_their_recurrence_id() {
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    store(
        &t,
        calendar,
        &series(
            "hebdo",
            paris(date(2026, 11, 2), 10, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    let week = read_calendar_period(
        t.state(),
        day(2026, 11, 30),
        day(2026, 12, 7),
        "Europe/Paris".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(week.occurrences.len(), 1);
    let occurrence = &week.occurrences[0];
    assert_eq!(occurrence.start, "2026-11-30T10:00:00");
    assert_eq!(
        occurrence.recurrence_id,
        Some(EventTimeDto::Zoned {
            local: "2026-11-30T10:00:00".into(),
            zone: "Europe/Paris".into(),
        })
    );
}

#[tokio::test]
async fn period_inputs_are_revalidated() {
    let t = test_app().await;
    let read = |first: CivilDateDto, end: CivilDateDto, zone: &str| {
        read_calendar_period(t.state(), first, end, zone.to_owned())
    };
    let period = (ErrorCodeDto::InvalidInput, Some(FieldDto::Period));
    let zone = (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone));
    assert_eq!(
        code(read(day(2026, 13, 1), day(2026, 12, 7), "Europe/Paris").await),
        period
    );
    assert_eq!(
        code(read(day(2026, 12, 7), day(2026, 12, 1), "Europe/Paris").await),
        period
    );
    assert_eq!(
        code(read(day(2026, 1, 1), day(2027, 6, 1), "Europe/Paris").await),
        period
    );
    assert_eq!(
        code(read(day(2026, 12, 1), day(2026, 12, 8), "pas un fuseau").await),
        zone
    );
    assert_eq!(
        code(read(day(2026, 12, 1), day(2026, 12, 8), "Mars/Olympus").await),
        zone
    );
}

fn account_owner(t: &TestApp) -> CalendarOwnerDto {
    CalendarOwnerDto::Account {
        account: u32::try_from(t.account.get()).unwrap_or_else(|_| panic!("id")),
    }
}

#[tokio::test]
async fn a_calendar_is_created_renamed_colored_and_hidden() {
    let t = test_app().await;
    let created = create_calendar(
        t.state(),
        account_owner(&t),
        "  Travail ".into(),
        "#2E8540".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(created.name, "Travail");
    assert_eq!(created.color.background, "#2e8540");
    assert!(created.visible && !created.primary);
    assert_eq!(created.owner, account_owner(&t));

    rename_calendar(t.state(), created.id, "Bureau".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    set_calendar_color(t.state(), created.id, "#c0392b".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    set_calendar_visible(t.state(), created.id, false)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let listed = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let changed = listed
        .iter()
        .find(|c| c.id == created.id)
        .unwrap_or_else(|| panic!("agenda"));
    assert_eq!(changed.name, "Bureau");
    assert_eq!(changed.color.background, "#c0392b");
    assert!(!changed.visible);
}

#[tokio::test]
async fn calendar_inputs_are_revalidated() {
    let t = test_app().await;
    let owner = account_owner(&t);
    let name_field = (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarName));
    assert_eq!(
        code(create_calendar(t.state(), owner, " ".into(), "#3366cc".into()).await),
        name_field
    );
    assert_eq!(
        code(create_calendar(t.state(), owner, "Travail".into(), "bleu".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarColor))
    );
    assert_eq!(
        code(
            create_calendar(
                t.state(),
                CalendarOwnerDto::Account { account: 999 },
                "Travail".into(),
                "#3366cc".into()
            )
            .await
        ),
        (ErrorCodeDto::NotFound, Some(FieldDto::Account))
    );
    let work = create_calendar(t.state(), owner, "Travail".into(), "#3366cc".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(create_calendar(t.state(), owner, "travail".into(), "#3366cc".into()).await),
        (ErrorCodeDto::CalendarExists, Some(FieldDto::CalendarName))
    );
    assert_eq!(
        code(rename_calendar(t.state(), work.id, "Agen\u{7}da".into()).await),
        name_field
    );
    let unknown = (ErrorCodeDto::NotFound, Some(FieldDto::Calendar));
    assert_eq!(
        code(rename_calendar(t.state(), 999, "X".into()).await),
        unknown
    );
    assert_eq!(
        code(set_calendar_color(t.state(), work.id, "#33".into()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarColor))
    );
    assert_eq!(
        code(set_calendar_visible(t.state(), 999, false).await),
        unknown
    );
    assert_eq!(code(calendar_event_count(t.state(), 0).await), unknown);
}

#[tokio::test]
async fn deleting_a_calendar_tells_how_many_events_go_and_spares_a_primary() {
    let t = test_app().await;
    let primary = this_computer(&t).await;
    let family = create_calendar(
        t.state(),
        CalendarOwnerDto::ThisComputer,
        "Famille".into(),
        "#7d4cdb".into(),
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let family_id = CalendarId::new(i64::from(family.id)).unwrap_or_else(|| panic!("id"));
    store(
        &t,
        family_id,
        &single_event("a@", paris(date(2026, 3, 2), 9, 0)),
    )
    .await;
    store(
        &t,
        family_id,
        &single_event("b@", paris(date(2026, 3, 3), 9, 0)),
    )
    .await;

    assert_eq!(
        calendar_event_count(t.state(), family.id).await.ok(),
        Some(2)
    );
    let primary_id = u32::try_from(primary.get()).unwrap_or_else(|_| panic!("id"));
    assert_eq!(
        code(delete_calendar(t.state(), primary_id).await),
        (ErrorCodeDto::CalendarPrimary, Some(FieldDto::Calendar))
    );
    assert_eq!(delete_calendar(t.state(), family.id).await.ok(), Some(2));
    assert_eq!(
        code(delete_calendar(t.state(), family.id).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Calendar))
    );
}

#[test]
fn period_refusals_name_their_field() {
    assert_eq!(
        period_error(PeriodError::UnknownZone).field,
        Some(FieldDto::TimeZone)
    );
    for e in [
        PeriodError::Empty,
        PeriodError::TooLong,
        PeriodError::OutOfRange,
    ] {
        let e = period_error(e);
        assert_eq!(
            (e.code, e.field),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Period))
        );
    }
}

#[tokio::test]
async fn the_planning_is_read_page_by_page_from_a_day() {
    let t = test_app().await;
    let calendar = this_computer(&t).await;
    // Le lundi à 10 h (Paris), depuis le 2 novembre ; un rendez-vous déjà
    // passé, un autre le mercredi.
    store(
        &t,
        calendar,
        &series(
            "hebdo",
            paris(date(2026, 11, 2), 10, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await;
    store(
        &t,
        calendar,
        &single_event("passe", paris(date(2026, 11, 25), 9, 0)),
    )
    .await;
    store(
        &t,
        calendar,
        &single_event("mercredi", paris(date(2026, 12, 2), 9, 0)),
    )
    .await;

    let first = read_calendar_planning(t.state(), day(2026, 12, 1), None, "Europe/Paris".into(), 2)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let starts: Vec<(&str, &str)> = first
        .occurrences
        .iter()
        .map(|o| (o.uid.as_str(), o.start.as_str()))
        .collect();
    assert_eq!(
        starts,
        vec![
            ("mercredi", "2026-12-02T09:00:00"),
            ("hebdo", "2026-12-07T10:00:00"),
        ]
    );
    let next = first.next.unwrap_or_else(|| panic!("page suivante"));

    let second = read_calendar_planning(
        t.state(),
        day(2026, 12, 1),
        Some(next),
        "Europe/Paris".into(),
        2,
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let starts: Vec<&str> = second
        .occurrences
        .iter()
        .map(|o| o.start.as_str())
        .collect();
    assert_eq!(starts, vec!["2026-12-14T10:00:00", "2026-12-21T10:00:00"]);
    assert!(second.next.is_some());
}

#[tokio::test]
async fn planning_inputs_are_revalidated() {
    let t = test_app().await;
    let read = |from: CivilDateDto, after: Option<&str>, zone: &str| {
        read_calendar_planning(
            t.state(),
            from,
            after.map(str::to_owned),
            zone.to_owned(),
            50,
        )
    };
    assert_eq!(
        code(read(day(2026, 13, 1), None, "Europe/Paris").await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Period))
    );
    assert_eq!(
        code(read(day(2026, 12, 1), None, "Mars/Olympus").await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    assert_eq!(
        code(read(day(2026, 12, 1), None, "pas un fuseau").await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::TimeZone))
    );
    for cursor in ["", "pas un curseur", "20000;0;0;0;-;a@"] {
        assert_eq!(
            code(read(day(2026, 12, 1), Some(cursor), "Europe/Paris").await),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Cursor)),
            "{cursor}"
        );
    }
}

#[tokio::test]
async fn an_empty_planning_ends() {
    let t = test_app().await;
    this_computer(&t).await;
    let page = read_calendar_planning(t.state(), day(2026, 12, 1), None, "Europe/Paris".into(), 50)
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(page.occurrences.is_empty());
    assert_eq!(page.next, None);
}

#[tokio::test]
async fn read_only_calendars_are_marked_by_rust() {
    use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
    use norelly_domain::calendar::remote::{
        DavUrl, DavUsername, LinkTarget, PlannedLink, RemoteCalendar, RemoteCalendarSettings,
        RemoteService,
    };
    use norelly_domain::labels::LabelColor;
    use norelly_domain::ports::CalendarSyncStore;
    let t = test_app().await;
    let local = this_computer(&t).await;
    let url = |raw: &str| DavUrl::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    let remote = |path: &str, name: &str, writable| RemoteCalendar {
        url: url(&format!("https://dav.example.com{path}")),
        name: name.into(),
        color: None,
        events: true,
        tasks: false,
        writable,
        supports_sync: true,
    };
    t.state()
        .calendar
        .store
        .link(
            t.account,
            &RemoteCalendarSettings::new(
                RemoteService::CalDav,
                url("https://dav.example.com/"),
                DavUsername::parse("moi@example.com").unwrap_or_else(|e| panic!("{e}")),
            ),
            &[
                PlannedLink {
                    remote: remote("/cal/maison/", "Maison", true),
                    target: LinkTarget::Primary,
                },
                PlannedLink {
                    remote: remote("/cal/feries/", "Fériés", false),
                    target: LinkTarget::New(Calendar {
                        name: CalendarName::new("Fériés").unwrap_or_else(|e| panic!("{e}")),
                        color: LabelColor::new(0x33, 0x66, 0xcc),
                        visible: true,
                        owner: CalendarOwner::Account(t.account),
                    }),
                },
            ],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let listed = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let read_only = |name: &str| {
        listed
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.read_only)
            .unwrap_or_else(|| panic!("{name} absent"))
    };
    assert!(!read_only("Agenda"), "agenda en ligne modifiable");
    assert!(read_only("Fériés"), "agenda en ligne sans droit d'écriture");
    assert!(
        listed
            .iter()
            .filter(|c| i64::from(c.id) == local.get())
            .all(|c| !c.read_only),
        "agenda local"
    );
}
