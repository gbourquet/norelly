use std::sync::Mutex;

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{Calendar, CalendarError, StoredCalendar};
use norelly_domain::calendar::event::{Event, EventInput};
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::itip::{Method, Organizer};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::Date;
use norelly_domain::ports::{CalendarEntry, CalendarSummary};
use norelly_test_support::calendar_contracts::FakeTimeZones;
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};

use super::*;

fn day() -> Date {
    Date::new(2025, 6, 11).unwrap_or_else(|e| panic!("{e}"))
}

fn event_at(uid: &str, hour: u8) -> CalendarObject {
    single_event(uid, paris(day(), hour, 0))
}

/// L'objet `object` en version `sequence`, de titre `title`.
fn revised(object: &CalendarObject, sequence: u32, title: &str) -> CalendarObject {
    let master = object.master().unwrap_or_else(|| panic!("principal"));
    let mut input: EventInput = master.input().clone();
    input.sequence = sequence;
    input.title = title.to_owned();
    CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn file(objects: Vec<CalendarObject>) -> DecodedCalendar {
    DecodedCalendar {
        tasks: Default::default(),
        method: None,
        objects,
        skipped: 2,
    }
}

fn name(raw: &str) -> CalendarName {
    CalendarName::new(raw).unwrap_or_else(|e| panic!("{e}"))
}

fn calendar(raw: &str) -> Calendar {
    Calendar {
        name: name(raw),
        color: LabelColor::new(0x33, 0x66, 0xcc),
        visible: true,
        owner: CalendarOwner::ThisComputer,
    }
}

fn counts(added: usize, updated: usize, ignored: usize) -> CalendarImportCounts {
    CalendarImportCounts {
        added,
        updated,
        ignored,
    }
}

/// Agenda principal de cet ordinateur avec `a` (version 1), et un agenda
/// « Travail » vide.
async fn agendas(
    store: &InMemoryCalendarStore,
) -> Result<(StoredCalendar, StoredCalendar), CalendarImportFailure> {
    let main = store
        .create_calendar(&calendar("Sur cet ordinateur"), true)
        .await?;
    let work = store.create_calendar(&calendar("Travail"), false).await?;
    store
        .create_object(main.id, &revised(&event_at("a@x", 9), 1, "A"))
        .await?;
    Ok((main, work))
}

#[tokio::test]
async fn apercu_pour_chaque_agenda_et_un_nouveau() -> Result<(), CalendarImportFailure> {
    let store = InMemoryCalendarStore::default();
    let (main, work) = agendas(&store).await?;
    let decoded = file(vec![
        revised(&event_at("a@x", 9), 2, "A modifié"),
        event_at("b@x", 10),
        event_at("b@x", 11),
    ]);
    let preview = PreviewCalendarImport { query: &store }
        .execute(CalendarImportOrigin::File, &decoded)
        .await?;
    assert_eq!(
        preview,
        CalendarImportPreview {
            objects: 3,
            invalid: 2,
            new_calendar: counts(2, 0, 1),
            calendars: vec![
                CalendarImportTarget {
                    calendar: main.id,
                    counts: counts(1, 1, 1),
                    updated_titles: vec!["A".to_owned()],
                },
                CalendarImportTarget {
                    calendar: work.id,
                    counts: counts(2, 0, 1),
                    updated_titles: Vec::new(),
                },
            ],
        }
    );
    Ok(())
}

#[tokio::test]
async fn apercu_d_un_fichier_refuse() -> Result<(), CalendarImportFailure> {
    let store = InMemoryCalendarStore::default();
    let mut decoded = file(vec![event_at("a@x", 9)]);
    decoded.method = Some(Method::Reply);
    assert_eq!(
        PreviewCalendarImport { query: &store }
            .execute(CalendarImportOrigin::File, &decoded)
            .await,
        Err(CalendarImportError::NotAnAgenda.into())
    );
    Ok(())
}

#[tokio::test]
async fn import_dans_un_agenda_existant() -> Result<(), CalendarImportFailure> {
    let store = InMemoryCalendarStore::default();
    let accounts = InMemoryAccountRepository::default();
    let (main, _) = agendas(&store).await?;
    let newer = revised(&event_at("a@x", 9), 2, "A modifié");
    let decoded = file(vec![newer.clone(), event_at("b@x", 10)]);
    let outcome = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::File,
        &decoded,
        ImportDestination::Existing(main.id),
    )
    .await?;
    assert_eq!(
        outcome,
        CalendarImportOutcome {
            calendar: main.id,
            counts: counts(1, 1, 0),
        }
    );
    assert_eq!(store.object(main.id, "a@x").await?, Some(newer));
    assert_eq!(
        store.object(main.id, "b@x").await?,
        Some(event_at("b@x", 10))
    );

    // Réimporté : rien ne change.
    let again = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::File,
        &decoded,
        ImportDestination::Existing(main.id),
    )
    .await?;
    assert_eq!(again.counts, counts(0, 0, 2));
    Ok(())
}

#[tokio::test]
async fn import_dans_un_agenda_inconnu_refuse() -> Result<(), CalendarImportFailure> {
    let store = InMemoryCalendarStore::default();
    let accounts = InMemoryAccountRepository::default();
    let (_, work) = agendas(&store).await?;
    store.delete_calendar(work.id).await?;
    assert_eq!(
        ApplyCalendarImport {
            accounts: &accounts,
            store: &store,
        }
        .execute(
            CalendarImportOrigin::File,
            &file(vec![event_at("b@x", 10)]),
            ImportDestination::Existing(work.id)
        )
        .await,
        Err(CalendarStoreError::UnknownCalendar.into())
    );
    Ok(())
}

#[tokio::test]
async fn import_dans_un_nouvel_agenda() -> Result<(), CalendarImportFailure> {
    let store = InMemoryCalendarStore::default();
    let accounts = InMemoryAccountRepository::default();
    agendas(&store).await?;
    let apply = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    };
    let destination = ImportDestination::New {
        owner: CalendarOwner::ThisComputer,
        name: name("Agenda Google"),
        color: LabelColor::new(0x13, 0x8d, 0x90),
    };
    let decoded = file(vec![event_at("a@x", 9), event_at("b@x", 10)]);
    let outcome = apply
        .execute(CalendarImportOrigin::File, &decoded, destination.clone())
        .await?;
    assert_eq!(outcome.counts, counts(2, 0, 0));
    let created = store
        .calendars()
        .await?
        .into_iter()
        .find(|s| s.stored.id == outcome.calendar)
        .unwrap_or_else(|| panic!("agenda créé"));
    assert_eq!(created.stored.calendar.name, name("Agenda Google"));
    assert!(!created.stored.primary);
    assert_eq!(created.objects, 2);

    // Nom déjà pris : rien n'est créé.
    assert_eq!(
        apply
            .execute(CalendarImportOrigin::File, &decoded, destination)
            .await,
        Err(CalendarFailure::Calendar(CalendarError::NameTaken).into())
    );
    assert_eq!(store.calendars().await?.len(), 3);

    // Fichier refusé : aucun agenda créé.
    let refused = apply
        .execute(
            CalendarImportOrigin::File,
            &file(Vec::new()),
            ImportDestination::New {
                owner: CalendarOwner::ThisComputer,
                name: name("Vide"),
                color: LabelColor::new(0, 0, 0),
            },
        )
        .await;
    assert_eq!(refused, Err(CalendarImportError::NoEvents.into()));
    assert_eq!(store.calendars().await?.len(), 3);
    Ok(())
}

/// Stockage dont l'agenda change entre la lecture d'un import et son
/// écriture : un autre client ajoute ou supprime un objet juste avant
/// l'écriture qui suit chacune des `races` premières lectures par UID.
struct RacingStore {
    inner: InMemoryCalendarStore,
    racing: Mutex<Vec<CalendarObject>>,
    /// Lectures encore suivies d'une écriture concurrente.
    races: Mutex<usize>,
}

impl RacingStore {
    fn new(inner: InMemoryCalendarStore, races: usize) -> Self {
        Self {
            inner,
            racing: Mutex::new(Vec::new()),
            races: Mutex::new(races),
        }
    }
}

impl CalendarStore for RacingStore {
    async fn create_calendar(
        &self,
        calendar: &Calendar,
        primary: bool,
    ) -> Result<StoredCalendar, CalendarStoreError> {
        self.inner.create_calendar(calendar, primary).await
    }
    async fn rename_calendar(
        &self,
        id: CalendarId,
        name: &CalendarName,
    ) -> Result<(), CalendarStoreError> {
        self.inner.rename_calendar(id, name).await
    }
    async fn set_calendar_color(
        &self,
        id: CalendarId,
        color: LabelColor,
    ) -> Result<(), CalendarStoreError> {
        self.inner.set_calendar_color(id, color).await
    }
    async fn set_calendar_visible(
        &self,
        id: CalendarId,
        visible: bool,
    ) -> Result<(), CalendarStoreError> {
        self.inner.set_calendar_visible(id, visible).await
    }
    async fn delete_calendar(&self, id: CalendarId) -> Result<usize, CalendarStoreError> {
        self.inner.delete_calendar(id).await
    }
    async fn create_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> Result<(), CalendarStoreError> {
        self.inner.create_object(calendar, object).await
    }
    async fn replace_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> Result<(), CalendarStoreError> {
        self.inner.replace_object(calendar, object).await
    }
    async fn delete_object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<bool, CalendarStoreError> {
        self.inner.delete_object(calendar, uid).await
    }
    async fn import_objects(
        &self,
        calendar: CalendarId,
        create: &[CalendarObject],
        replace: &[CalendarObject],
    ) -> Result<(), CalendarStoreError> {
        // L'autre client écrit juste avant l'import.
        let pending: Vec<_> = self
            .racing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .collect();
        // Ajouté s'il n'y est pas, supprimé s'il y est : le plan lu est
        // toujours périmé.
        for object in pending {
            if !self.inner.delete_object(calendar, object.uid()).await? {
                self.inner.create_object(calendar, &object).await?;
            }
        }
        self.inner.import_objects(calendar, create, replace).await
    }
}

impl CalendarQuery for RacingStore {
    async fn calendars(&self) -> Result<Vec<CalendarSummary>, StoreError> {
        self.inner.calendars().await
    }
    async fn objects_in(&self, range: ExpansionRange) -> Result<Vec<CalendarEntry>, StoreError> {
        self.inner.objects_in(range).await
    }
    async fn object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<Option<CalendarObject>, StoreError> {
        self.inner.object(calendar, uid).await
    }
    async fn calendar_objects(
        &self,
        calendar: CalendarId,
        limit: usize,
    ) -> Result<Vec<CalendarObject>, StoreError> {
        self.inner.calendar_objects(calendar, limit).await
    }
    async fn account_object(
        &self,
        account: AccountId,
        uid: &str,
    ) -> Result<Option<CalendarEntry>, StoreError> {
        self.inner.account_object(account, uid).await
    }
    async fn entries_with_uids(&self, uids: &[String]) -> Result<Vec<CalendarEntry>, StoreError> {
        let found = self.inner.entries_with_uids(uids).await?;
        let mut races = self
            .races
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *races > 0 {
            *races -= 1;
            self.racing
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event_at("b@x", 7));
        }
        drop(races);
        Ok(found)
    }
}

#[tokio::test]
async fn agenda_modifie_pendant_l_import_relu() -> Result<(), CalendarImportFailure> {
    let inner = InMemoryCalendarStore::default();
    let (main, _) = agendas(&inner).await?;
    let store = RacingStore::new(inner, 1);
    let accounts = InMemoryAccountRepository::default();
    let outcome = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::File,
        &file(vec![revised(&event_at("b@x", 10), 1, "B du fichier")]),
        ImportDestination::Existing(main.id),
    )
    .await?;
    assert_eq!(outcome.counts, counts(0, 1, 0), "relu : mis à jour");
    assert_eq!(
        store.object(main.id, "b@x").await?,
        Some(revised(&event_at("b@x", 10), 1, "B du fichier"))
    );
    Ok(())
}

#[tokio::test]
async fn agenda_toujours_modifie_import_abandonne() -> Result<(), CalendarImportFailure> {
    let inner = InMemoryCalendarStore::default();
    let (main, _) = agendas(&inner).await?;
    let store = RacingStore::new(inner, MAX_CALENDAR_IMPORT_ATTEMPTS);
    let accounts = InMemoryAccountRepository::default();
    let outcome = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::File,
        &file(vec![
            event_at("c@x", 10),
            revised(&event_at("b@x", 10), 1, "B"),
        ]),
        ImportDestination::Existing(main.id),
    )
    .await;
    assert_eq!(outcome, Err(CalendarStoreError::DuplicateUid.into()));
    assert_eq!(store.object(main.id, "c@x").await?, None, "rien d'écrit");
    Ok(())
}

#[tokio::test]
async fn nouvel_agenda_retire_si_l_import_echoue() -> Result<(), CalendarImportFailure> {
    let inner = InMemoryCalendarStore::default();
    agendas(&inner).await?;
    let store = RacingStore::new(inner, MAX_CALENDAR_IMPORT_ATTEMPTS);
    let accounts = InMemoryAccountRepository::default();
    let outcome = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::File,
        &file(vec![event_at("b@x", 10)]),
        ImportDestination::New {
            owner: CalendarOwner::ThisComputer,
            name: name("Importé"),
            color: LabelColor::new(0, 0, 0),
        },
    )
    .await;
    assert_eq!(outcome, Err(CalendarStoreError::DuplicateUid.into()));
    assert_eq!(store.calendars().await?.len(), 2, "agenda créé retiré");
    Ok(())
}

/// Réunion `r@x` organisée par `organizer`, de titre `title`, version
/// `sequence`.
fn meeting(organizer: &str, sequence: u32, title: &str) -> CalendarObject {
    let base = event_at("r@x", 14);
    let master = base.master().unwrap_or_else(|| panic!("principal"));
    let mut input: EventInput = master.input().clone();
    input.sequence = sequence;
    input.title = title.to_owned();
    input.organizer = Some(Organizer::new(
        EmailAddress::parse(organizer).unwrap_or_else(|e| panic!("{e}")),
    ));
    CalendarObject::single(Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("{e}")))
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Comptes de l'utilisateur : `bob@example.org`.
async fn bob() -> InMemoryAccountRepository {
    let accounts = InMemoryAccountRepository::default();
    accounts
        .insert(&sample_account("bob@example.org", false))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    accounts
}

#[tokio::test]
async fn piece_jointe_ne_modifie_pas_une_reunion_de_l_utilisateur()
-> Result<(), CalendarImportFailure> {
    let store = InMemoryCalendarStore::default();
    let accounts = bob().await;
    let (main, _) = agendas(&store).await?;
    let mine = meeting("bob@example.org", 0, "Revue");
    store.create_object(main.id, &mine).await?;
    let trapped = file(vec![meeting("bob@example.org", 99, "Revue déplacée")]);

    let preview = PreviewCalendarImport { query: &store }
        .execute(CalendarImportOrigin::MailAttachment, &trapped)
        .await?;
    assert_eq!(preview.calendars[0].counts, counts(0, 0, 1));

    let outcome = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::MailAttachment,
        &trapped,
        ImportDestination::Existing(main.id),
    )
    .await?;
    assert_eq!(outcome.counts, counts(0, 0, 1));
    assert_eq!(store.object(main.id, "r@x").await?, Some(mine));

    // Le même fichier choisi par l'utilisateur (sa sauvegarde) la met à
    // jour.
    let preview = PreviewCalendarImport { query: &store }
        .execute(CalendarImportOrigin::File, &trapped)
        .await?;
    assert_eq!(preview.calendars[0].counts, counts(0, 1, 0));
    assert_eq!(
        preview.calendars[0].updated_titles,
        vec!["Revue".to_owned()]
    );
    Ok(())
}

#[tokio::test]
async fn piece_jointe_ne_modifie_pas_un_rendez_vous_organise_par_un_tiers()
-> Result<(), CalendarImportFailure> {
    // Programme de conférence importé (organisé par un tiers) : un mail
    // qui en connaît l'UID ne le modifie pas, même en version suivante ;
    // un billet sans organisateur se met toujours à jour.
    let store = InMemoryCalendarStore::default();
    let accounts = bob().await;
    let (main, _) = agendas(&store).await?;
    let programme = meeting("orga@conf.example", 0, "Keynote");
    store.create_object(main.id, &programme).await?;
    let trapped = file(vec![
        meeting("orga@conf.example", 99, "Keynote déplacée"),
        revised(&event_at("a@x", 9), 2, "Billet modifié"),
    ]);

    let preview = PreviewCalendarImport { query: &store }
        .execute(CalendarImportOrigin::MailAttachment, &trapped)
        .await?;
    assert_eq!(preview.calendars[0].counts, counts(0, 1, 1));
    assert_eq!(preview.calendars[0].updated_titles, vec!["A".to_owned()]);

    let outcome = ApplyCalendarImport {
        accounts: &accounts,
        store: &store,
    }
    .execute(
        CalendarImportOrigin::MailAttachment,
        &trapped,
        ImportDestination::Existing(main.id),
    )
    .await?;
    assert_eq!(outcome.counts, counts(0, 1, 1));
    assert_eq!(store.object(main.id, "r@x").await?, Some(programme));
    let ticket = store.object(main.id, "a@x").await?;
    assert_eq!(
        ticket
            .as_ref()
            .and_then(CalendarObject::master)
            .map(|e| e.input().title.as_str()),
        Some("Billet modifié")
    );
    Ok(())
}
