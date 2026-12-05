//! Invitations envoyées par le serveur de l'agenda en ligne (RFC 6638,
//! ADR-019) : faux et suites de contrat.
//!
//! - le faux stockage de l'agenda ([`InMemoryCalendarStore`]) mémorise
//!   l'envoi annoncé par le serveur ([`ServerSchedulingStore`]) ;
//! - [`server_scheduling_store_contract`] : contrat de ce stockage, joué
//!   contre le faux et contre SQLite ;
//! - [`caldav_scheduling_contract`] : contrat du client pour l'envoi par le
//!   serveur et la boîte de réception d'agenda, joué contre le faux client
//!   et contre l'adaptateur `webdav` branché sur le faux serveur HTTPS.

use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::remote::scheduling::ServerScheduling;
use norelly_domain::calendar::remote::{
    DavUrl, Href, LinkTarget, PlannedLink, RemoteCalendar, SecretOrigin,
};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalDavClient, CalDavError, CalendarQuery, CalendarStore, CalendarSyncStore,
    CalendarSyncStoreError, ServerSchedulingStore, StoreError,
};

use crate::caldav_server::CalDavModel;
use crate::calendar_store_contracts::InMemoryCalendarStore;
use crate::calendar_sync_contracts::{credentials, dav_url, sample_event, sample_settings};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

// ---------------------------------------------------------------------------
// Faux stockage
// ---------------------------------------------------------------------------

impl ServerSchedulingStore for InMemoryCalendarStore {
    async fn save_scheduling(
        &self,
        account: AccountId,
        scheduling: &ServerScheduling,
    ) -> Result<(), CalendarSyncStoreError> {
        let mut state = self.state();
        if !state.remote.is_account_linked(account) {
            return Err(CalendarSyncStoreError::NotLinked);
        }
        state.remote.scheduling.insert(account, scheduling.clone());
        Ok(())
    }

    async fn scheduling(&self, account: AccountId) -> Result<Option<ServerScheduling>, StoreError> {
        let state = self.state();
        Ok(state
            .remote
            .is_account_linked(account)
            .then(|| state.remote.scheduling.get(&account).cloned())
            .flatten())
    }

    async fn calendar_scheduling(
        &self,
        calendar: CalendarId,
    ) -> Result<Option<ServerScheduling>, StoreError> {
        let state = self.state();
        Ok(match state.remote.linked_calendar(calendar) {
            Some((account, true)) => state.remote.scheduling.get(&account).cloned(),
            _ => None,
        })
    }
}

// ---------------------------------------------------------------------------
// Contrat du stockage
// ---------------------------------------------------------------------------

fn remote_calendar(path: &str, writable: bool) -> RemoteCalendar {
    RemoteCalendar {
        url: dav_url(&format!("https://dav.example.com{path}")),
        name: String::new(),
        color: None,
        events: true,
        tasks: false,
        writable,
        supports_sync: false,
    }
}

/// Envoi annoncé de test.
#[must_use]
pub fn sample_scheduling(own: &str) -> ServerScheduling {
    ServerScheduling::new(
        true,
        Some(dav_url("https://dav.example.com/dav/calendars/u/inbox/")),
        Some(dav_url("https://dav.example.com/dav/calendars/u/outbox/")),
        vec![address(own), address("autre@example.com")],
    )
}

/// Agenda principal du compte `account` (créé s'il manque), relié à un
/// agenda en ligne dont le serveur envoie les invitations de l'adresse
/// `own`.
pub async fn server_scheduled_calendar(
    store: &InMemoryCalendarStore,
    account: AccountId,
    own: &str,
) -> CalendarId {
    let existing = store
        .calendars()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|s| s.stored.primary && s.stored.calendar.owner == CalendarOwner::Account(account))
        .map(|s| s.stored.id);
    let primary = match existing {
        Some(id) => id,
        None => {
            store
                .create_calendar(
                    &Calendar {
                        name: CalendarName::new("En ligne").unwrap_or_else(|e| panic!("{e}")),
                        color: LabelColor::new(1, 2, 3),
                        visible: true,
                        owner: CalendarOwner::Account(account),
                    },
                    true,
                )
                .await
                .unwrap_or_else(|e| panic!("{e}"))
                .id
        }
    };
    store
        .link(
            account,
            &sample_settings(own),
            &[PlannedLink {
                remote: remote_calendar("/dav/calendars/u/home/", true),
                target: LinkTarget::Primary,
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    store
        .save_scheduling(account, &sample_scheduling(own))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    primary
}

/// Contrat : `account` est un compte sans agenda principal ni agenda en
/// ligne.
pub async fn server_scheduling_store_contract<S>(
    store: &S,
    account: AccountId,
) -> Result<(), CalendarSyncStoreError>
where
    S: ServerSchedulingStore + CalendarSyncStore + CalendarStore,
{
    let fail = |e: norelly_domain::ports::CalendarStoreError| {
        CalendarSyncStoreError::Store(StoreError(e.to_string()))
    };
    let scheduling = sample_scheduling("u@example.com");
    let calendar = |name: &str| Calendar {
        name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
        color: LabelColor::new(1, 2, 3),
        visible: true,
        owner: CalendarOwner::Account(account),
    };

    // Compte non relié : rien n'est mémorisé.
    assert_eq!(
        store.save_scheduling(account, &scheduling).await,
        Err(CalendarSyncStoreError::NotLinked)
    );
    assert_eq!(store.scheduling(account).await?, None);

    let primary = store
        .create_calendar(&calendar("Agenda"), true)
        .await
        .map_err(fail)?;
    let local = store
        .create_calendar(&calendar("Local"), false)
        .await
        .map_err(fail)?;
    let links = store
        .link(
            account,
            &sample_settings("u@example.com"),
            &[
                PlannedLink {
                    remote: remote_calendar("/cal/home/", true),
                    target: LinkTarget::Primary,
                },
                PlannedLink {
                    remote: remote_calendar("/cal/holidays/", false),
                    target: LinkTarget::New(calendar("Fériés")),
                },
            ],
        )
        .await?;
    let read_only = links[1].calendar;
    assert_eq!(links[0].calendar, primary.id);

    // Relié, envoi pas encore lu.
    assert_eq!(store.scheduling(account).await?, None);
    assert_eq!(store.calendar_scheduling(primary.id).await?, None);

    // Mémorisé, puis remplacé.
    store
        .save_scheduling(account, &ServerScheduling::default())
        .await?;
    store.save_scheduling(account, &scheduling).await?;
    assert_eq!(store.scheduling(account).await?, Some(scheduling.clone()));
    assert_eq!(
        store.calendar_scheduling(primary.id).await?,
        Some(scheduling.clone())
    );
    // Agenda en lecture seule, agenda local : aucun envoi par le serveur.
    assert_eq!(store.calendar_scheduling(read_only).await?, None);
    assert_eq!(store.calendar_scheduling(local.id).await?, None);

    // Délier oublie l'envoi.
    store.unlink(account).await?;
    assert_eq!(store.scheduling(account).await?, None);
    assert_eq!(store.calendar_scheduling(primary.id).await?, None);
    Ok(())
}

// ---------------------------------------------------------------------------
// Contrat du client
// ---------------------------------------------------------------------------

/// Contrat du client : `server` est la racine du serveur ; son modèle
/// (`model`) envoie les invitations du compte `user` d'adresse `own`
/// ([`CalDavModel::enable_scheduling`]) et a au moins un agenda.
pub async fn caldav_scheduling_contract<C: CalDavClient>(
    client: &C,
    model: &Arc<Mutex<CalDavModel>>,
    server: &DavUrl,
    (user, password): (&str, &str),
    own: &str,
) -> Result<(), CalDavError> {
    let ok = credentials(user, password);
    let origin = SecretOrigin::of(server);

    assert_eq!(
        client
            .scheduling(server, &origin, &credentials(user, "mauvais"))
            .await,
        Err(CalDavError::Unauthorized)
    );

    // Envoi annoncé, boîtes sur l'origine du serveur.
    let found = client.scheduling(server, &origin, &ok).await?;
    assert!(found.auto_schedule(), "{found:?}");
    assert!(found.sends_for(&address(own)), "{found:?}");
    let inbox = found
        .inbox()
        .cloned()
        .unwrap_or_else(|| panic!("boîte de réception absente : {found:?}"));
    assert!(inbox.same_origin(server));
    let inbox_path = lock(model).inbox.clone().unwrap_or_default();
    assert_eq!(inbox.path(), inbox_path);

    // La boîte de réception n'est pas un agenda proposé.
    let service = client.discover(server, &origin, &ok).await?;
    assert!(
        service.calendars.iter().all(|c| c.url.path() != inbox_path),
        "{service:?}"
    );

    // Elle se lit et se vide comme un agenda.
    let item = format!("{inbox_path}msg-1.ics");
    let data = sample_event("boite-1", "Invitation", None)
        .replace("VERSION:2.0\r\n", "VERSION:2.0\r\nMETHOD:REQUEST\r\n");
    lock(model).put(&item, &data);
    let listing = client.list(&inbox, &ok).await?;
    assert_eq!(listing.entries.len(), 1, "{listing:?}");
    let entry = listing.entries[0].clone();
    assert_eq!(entry.href.as_str(), item);
    let fetched = client
        .fetch(&inbox, &ok, std::slice::from_ref(&entry.href))
        .await?;
    assert_eq!(fetched.len(), 1);
    assert!(fetched[0].data.contains("METHOD:REQUEST"));
    client.delete(&inbox, &ok, &entry.href, &entry.etag).await?;
    assert!(client.list(&inbox, &ok).await?.entries.is_empty());
    assert!(
        Href::parse(&item).is_ok_and(|h| lock(model).object(h.as_str()).is_none()),
        "message supprimé du serveur"
    );

    // Serveur qui n'envoie plus : rien n'est annoncé.
    lock(model).auto_schedule = false;
    let found = client.scheduling(server, &origin, &ok).await?;
    assert!(!found.auto_schedule());
    assert!(!found.sends_for(&address(own)));
    lock(model).auto_schedule = true;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar_sync_contracts::FakeCalDavClient;

    #[tokio::test]
    async fn in_memory_store_passes_contract() -> Result<(), CalendarSyncStoreError> {
        let store = InMemoryCalendarStore::default();
        let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
        server_scheduling_store_contract(&store, account).await
    }

    #[tokio::test]
    async fn fake_client_passes_contract() -> Result<(), CalDavError> {
        let model = Arc::new(Mutex::new(CalDavModel::new()));
        {
            let mut m = lock(&model);
            m.add_calendar("/dav/calendars/u/home/", "Maison", true, true);
            m.enable_scheduling("u", "u@example.com");
        }
        let client = FakeCalDavClient::new(Arc::clone(&model), "u@example.com", "secret");
        caldav_scheduling_contract(
            &client,
            &model,
            &dav_url("https://dav.example.com/"),
            ("u@example.com", "secret"),
            "u@example.com",
        )
        .await
    }
}
