use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::account::{Account, AccountId};
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::remote::sharing::{
    ShareAccess, ShareDialect, ShareStatus, SharingUnavailable,
};
use norelly_domain::calendar::remote::{
    DavUrl, DavUsername, LinkTarget, PlannedLink, RemoteCalendar, RemoteCalendarSettings,
    RemoteService,
};
use norelly_domain::credentials::Secret;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    AccountRepository, CalDavError, CalendarQuery, CalendarStore, CalendarSyncStore, SecretKey,
    SecretStore, SecretStoreError,
};
use norelly_test_support::caldav_server::CalDavModel;
use norelly_test_support::caldav_sharing::{FakeCalendarSharing, ModelInvite};
use norelly_test_support::calendar_store_contracts::InMemoryCalendarStore;
use norelly_test_support::calendar_sync_contracts::FakeCalDavClient;
use norelly_test_support::contracts::{InMemoryAccountRepository, sample_account};

use super::*;

const USER: &str = "moi@example.com";
const PASSWORD: &str = "secret";
const HOME: &str = "/dav/calendars/moi@example.com/home/";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn url(raw: &str) -> DavUrl {
    DavUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

/// Faux trousseau en mémoire.
#[derive(Debug, Default)]
struct Keyring(Mutex<BTreeMap<String, String>>);

impl SecretStore for Keyring {
    async fn get(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Ok(lock(&self.0).get(key.as_str()).cloned().map(Secret::new))
    }

    async fn set(&self, key: &SecretKey, secret: &Secret) -> Result<(), SecretStoreError> {
        lock(&self.0).insert(key.as_str().to_owned(), secret.expose().to_owned());
        Ok(())
    }

    async fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        lock(&self.0).remove(key.as_str());
        Ok(())
    }
}

struct World {
    model: Arc<Mutex<CalDavModel>>,
    caldav: FakeCalDavClient,
    sharing: FakeCalendarSharing,
    store: InMemoryCalendarStore,
    accounts: InMemoryAccountRepository,
    keyring: Keyring,
    account: AccountId,
    /// Agenda principal du compte, relié à `HOME`.
    primary: CalendarId,
    /// Agenda « Sur cet ordinateur ».
    local: CalendarId,
}

impl World {
    fn use_cases(
        &self,
    ) -> CalendarSharingUseCases<
        '_,
        FakeCalDavClient,
        FakeCalendarSharing,
        InMemoryCalendarStore,
        InMemoryAccountRepository,
        Keyring,
    > {
        CalendarSharingUseCases {
            caldav: &self.caldav,
            sharing: &self.sharing,
            store: &self.store,
            accounts: &self.accounts,
            secrets: &self.keyring,
        }
    }

    fn invite(&self, uid: &str, host: &str, name: &str, access: ShareAccess) {
        lock(&self.model).sharing.invites.push(ModelInvite {
            uid: uid.to_owned(),
            host: host.to_owned(),
            sharee: format!("mailto:{USER}"),
            owner: "mailto:anne@example.com".to_owned(),
            owner_name: "Anne".to_owned(),
            name: name.to_owned(),
            access,
            status: ShareStatus::Pending,
        });
    }
}

fn calendar(name: &str, owner: CalendarOwner) -> Calendar {
    Calendar {
        name: CalendarName::new(name).unwrap_or_else(|e| panic!("{e}")),
        color: LabelColor::new(1, 2, 3),
        visible: true,
        owner,
    }
}

async fn world(dialect: Option<ShareDialect>) -> World {
    let model = Arc::new(Mutex::new(CalDavModel::new()));
    {
        let mut m = lock(&model);
        m.add_calendar(HOME, "Maison", true, true);
        m.sharing.dialect = dialect;
        m.sharing.inbox = true;
    }
    let accounts = InMemoryAccountRepository::default();
    let account: Account = accounts
        .insert(&sample_account(USER, false))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let store = InMemoryCalendarStore::default();
    let primary = store
        .create_calendar(
            &calendar("Agenda", CalendarOwner::Account(account.id())),
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let local = store
        .create_calendar(&calendar("Perso", CalendarOwner::ThisComputer), false)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let settings = RemoteCalendarSettings::new(
        RemoteService::CalDav,
        url("https://dav.example.com/"),
        DavUsername::parse(USER).unwrap_or_else(|e| panic!("{e}")),
    );
    store
        .link(
            account.id(),
            &settings,
            &[PlannedLink {
                remote: RemoteCalendar {
                    url: url(&format!("https://dav.example.com{HOME}")),
                    name: "Maison".into(),
                    color: None,
                    events: true,
                    tasks: false,
                    writable: true,
                    supports_sync: true,
                },
                target: LinkTarget::Primary,
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let keyring = Keyring::default();
    keyring
        .set(
            &SecretKey::for_caldav(account.id()),
            &Secret::new(PASSWORD.into()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    World {
        caldav: FakeCalDavClient::new(Arc::clone(&model), USER, PASSWORD),
        sharing: FakeCalendarSharing::new(Arc::clone(&model), USER, PASSWORD),
        model,
        store,
        accounts,
        keyring,
        account: account.id(),
        primary,
        local,
    }
}

fn state_of(states: &[CalendarSharingState], calendar: CalendarId) -> SharingState {
    states
        .iter()
        .find(|s| s.calendar == calendar)
        .map(|s| s.state)
        .unwrap_or_else(|| panic!("agenda {calendar:?} absent de {states:?}"))
}

#[tokio::test]
async fn a_tampered_calendar_address_is_never_asked() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    // Base piégée : l'agenda relié désigne un autre serveur (le faux, qui
    // ne regarde que le chemin, lui répondrait).
    w.store
        .tamper_link_url(w.primary, url(&format!("https://evil.example{HOME}")));
    let states = w
        .use_cases()
        .support()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state_of(&states, w.primary),
        SharingState::Unavailable(SharingUnavailable::NotSynchronized)
    );
    assert_eq!(
        w.use_cases().shares(w.primary).await.map(|_| ()),
        Err(SharingError::Unavailable(
            SharingUnavailable::NotSynchronized
        ))
    );
}

#[tokio::test]
async fn support_explains_why_each_calendar_cannot_be_shared() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    let states = w
        .use_cases()
        .support()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state_of(&states, w.primary), SharingState::Available);
    assert_eq!(
        state_of(&states, w.local),
        SharingState::Unavailable(SharingUnavailable::NotSynchronized)
    );

    let w = world(None).await;
    let states = w
        .use_cases()
        .support()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state_of(&states, w.primary),
        SharingState::Unavailable(SharingUnavailable::NotSupported)
    );

    // Serveur injoignable : état inconnu, l'action n'est pas proposée.
    w.sharing.set_offline(true);
    let states = w
        .use_cases()
        .support()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state_of(&states, w.primary), SharingState::Unknown);
}

#[tokio::test]
async fn invite_change_and_remove_a_person() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    let uc = w.use_cases();
    let view = uc
        .share(w.primary, &address("bob@example.com"), ShareAccess::Read)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view.sharees.len(), 1);
    assert_eq!(view.sharees[0].id.as_str(), "mailto:bob@example.com");
    assert_eq!(view.sharees[0].status, ShareStatus::Pending);

    let view = uc
        .share(
            w.primary,
            &address("BOB@example.com"),
            ShareAccess::ReadWrite,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view.sharees.len(), 1);
    assert_eq!(view.sharees[0].access, ShareAccess::ReadWrite);
    assert_eq!(
        uc.shares(w.primary).await.unwrap_or_else(|e| panic!("{e}")),
        view
    );

    assert_eq!(
        uc.unshare(w.primary, "mailto:mallory@example.com").await,
        Err(SharingError::Share(ShareError::UnknownSharee))
    );
    let view = uc
        .unshare(w.primary, "mailto:bob@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(view.sharees.is_empty());
}

#[tokio::test]
async fn own_address_and_unavailable_calendars_are_refused() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    let uc = w.use_cases();
    assert_eq!(
        uc.share(w.primary, &address(USER), ShareAccess::Read).await,
        Err(SharingError::Share(ShareError::OwnAddress))
    );
    assert_eq!(
        uc.share(w.local, &address("bob@example.com"), ShareAccess::Read)
            .await,
        Err(SharingError::Unavailable(
            SharingUnavailable::NotSynchronized
        ))
    );
    assert!(lock(&w.model).sharing.sharees.is_empty(), "rien envoyé");

    let w = world(None).await;
    assert_eq!(
        w.use_cases()
            .share(w.primary, &address("bob@example.com"), ShareAccess::Read)
            .await,
        Err(SharingError::Unavailable(SharingUnavailable::NotSupported))
    );
}

#[tokio::test]
async fn missing_password_is_reported() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    w.keyring
        .delete(&SecretKey::for_caldav(w.account))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        w.use_cases().shares(w.primary).await,
        Err(SharingError::NoPassword)
    );
}

#[tokio::test]
async fn server_errors_are_reported() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    w.sharing.set_offline(true);
    assert!(matches!(
        w.use_cases().shares(w.primary).await,
        Err(SharingError::Server(CalDavError::Network(_)))
    ));
}

/// Le serveur refuse le changement alors que le partage se lisait avec les
/// mêmes identifiants (agenda partagé avec l'utilisateur, sans marque) :
/// refus du partage, pas un mot de passe faux.
#[tokio::test]
async fn a_change_refused_by_the_server_is_not_a_wrong_password() {
    let w = world(Some(ShareDialect::OwnCloud)).await;
    lock(&w.model).sharing.refused.insert(HOME.to_owned());
    let uc = w.use_cases();
    assert_eq!(
        uc.share(w.primary, &address("bob@example.com"), ShareAccess::Read)
            .await,
        Err(SharingError::Refused)
    );
    assert!(lock(&w.model).sharing.sharees.is_empty(), "rien de changé");
}

#[tokio::test]
async fn pending_invitations_are_listed_per_account() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    w.invite(
        "inv-1",
        "/dav/calendars/anne/famille/",
        "Famille",
        ShareAccess::ReadWrite,
    );
    let received = w
        .use_cases()
        .invitations()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].account, w.account);
    assert_eq!(received[0].invitation.uid.as_str(), "inv-1");
    assert_eq!(received[0].invitation.name, "Famille");

    // Compte injoignable : ses invitations sont omises, sans échec.
    w.caldav.set_offline(true);
    assert!(
        w.use_cases()
            .invitations()
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn accepting_links_the_shared_calendar_to_the_account() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    w.invite(
        "inv-1",
        "/dav/calendars/anne/famille/",
        "Famille",
        ShareAccess::Read,
    );
    let outcome = w
        .use_cases()
        .reply(w.account, "inv-1", true)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let ReplyOutcome::Linked(calendar) = outcome else {
        panic!("{outcome:?}");
    };
    let links = w
        .store
        .remote_calendars(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let link = links
        .iter()
        .find(|l| l.calendar == calendar)
        .unwrap_or_else(|| panic!("{links:?}"));
    assert!(!link.writable, "partagé en lecture seule");
    let listed = w.store.calendars().await.unwrap_or_else(|e| panic!("{e}"));
    let created = listed
        .iter()
        .find(|c| c.stored.id == calendar)
        .unwrap_or_else(|| panic!("agenda créé"));
    assert_eq!(created.stored.calendar.name.as_str(), "Famille");
    assert_eq!(
        created.stored.calendar.owner,
        CalendarOwner::Account(w.account)
    );

    // Partagé avec moi : pas de partage possible.
    let states = w
        .use_cases()
        .support()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state_of(&states, calendar),
        SharingState::Unavailable(SharingUnavailable::NotOwner)
    );
    // Plus d'invitation en attente.
    assert!(
        w.use_cases()
            .invitations()
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn an_unnamed_shared_calendar_is_named_after_its_inviter_in_rust() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    // Ni le serveur ni l'invitation ne nomment l'agenda, et l'invitant a
    // un nom de 100 caractères avec une longue adresse.
    let owner = format!("{}@{}.example.com", "a".repeat(40), "b".repeat(30));
    lock(&w.model).sharing.invites.push(ModelInvite {
        uid: "inv-3".to_owned(),
        host: "/dav/calendars/anne/sans-nom/".to_owned(),
        sharee: format!("mailto:{USER}"),
        owner: format!("mailto:{owner}"),
        owner_name: "A".repeat(100),
        name: String::new(),
        access: ShareAccess::Read,
        status: ShareStatus::Pending,
    });
    let outcome = w
        .use_cases()
        .reply(w.account, "inv-3", true)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let ReplyOutcome::Linked(calendar) = outcome else {
        panic!("{outcome:?}");
    };
    let listed = w.store.calendars().await.unwrap_or_else(|e| panic!("{e}"));
    let created = listed
        .iter()
        .find(|c| c.stored.id == calendar)
        .unwrap_or_else(|| panic!("agenda créé"));
    let name = created.stored.calendar.name.as_str();
    assert_eq!(name.chars().count(), 100, "{name}");
    assert!(name.ends_with(&format!("… ({owner})")), "{name}");
}

#[tokio::test]
async fn declining_links_nothing_and_unknown_invitations_are_refused() {
    let w = world(Some(ShareDialect::CalendarServer)).await;
    w.invite(
        "inv-2",
        "/dav/calendars/anne/travail/",
        "Travail",
        ShareAccess::Read,
    );
    let uc = w.use_cases();
    assert_eq!(
        uc.reply(w.account, "inconnue", true).await,
        Err(SharingError::UnknownInvitation)
    );
    assert_eq!(
        uc.reply(w.account, "inv-2", false).await,
        Ok(ReplyOutcome::Declined)
    );
    assert_eq!(
        w.store
            .remote_calendars(w.account)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .len(),
        1
    );
    // Déjà répondue : plus en attente.
    assert_eq!(
        uc.reply(w.account, "inv-2", true).await,
        Err(SharingError::UnknownInvitation)
    );
}
