use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner, StoredCalendar};
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedCalendar};
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::remote::{DavUsername, ScheduleAgent, SyncFailure};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time};
use norelly_domain::credentials::Secret;
use norelly_domain::discovery::SrvRecord;
use norelly_domain::endpoint::{Host, Protocol};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::ServerSchedulingStore;
use norelly_domain::ports::{
    CalendarCodec, CalendarQuery, CalendarStore, CalendarSyncStore, SecretKey, SecretStore,
    SecretStoreError,
};
use norelly_test_support::caldav_server::CalDavModel;
use norelly_test_support::calendar_contracts::FakeCalendarCodec;
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
use norelly_test_support::calendar_sync_contracts::{FakeCalDavClient, LinkFailure, dav_url};
use norelly_test_support::fakes::FakeSrvResolver;

use super::*;

const USER: &str = "alice@example.com";
const PASSWORD: &str = "secret-du-courrier";
const HOME: &str = "/dav/calendars/alice/home/";
const HOLIDAYS: &str = "/dav/calendars/alice/holidays/";

#[derive(Debug, Default, Clone)]
struct Keyring {
    secrets: Arc<Mutex<BTreeMap<String, String>>>,
    /// Barrière des écritures : chacune attend une autorisation.
    gate: Arc<Mutex<Option<Arc<tokio::sync::Semaphore>>>>,
    /// Barrière des lectures : chacune attend une autorisation.
    read_gate: Arc<Mutex<Option<Arc<tokio::sync::Semaphore>>>>,
    /// Les lectures échouent.
    broken_reads: Arc<Mutex<bool>>,
}

impl Keyring {
    /// Les lectures attendent désormais chacune une autorisation du
    /// sémaphore rendu (`add_permits`).
    fn read_gate(&self) -> Arc<tokio::sync::Semaphore> {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *self
            .read_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&gate));
        gate
    }

    fn break_reads(&self) {
        *self
            .broken_reads
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
    }

    /// Les écritures attendent désormais chacune une autorisation du
    /// sémaphore rendu (`add_permits`).
    fn gate(&self) -> Arc<tokio::sync::Semaphore> {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *self.gate.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&gate));
        gate
    }

    fn get_sync(&self, key: &SecretKey) -> Option<String> {
        self.secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key.as_str())
            .cloned()
    }
}

impl SecretStore for Keyring {
    async fn get(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        let gate = self
            .read_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(gate) = gate
            && let Ok(permit) = gate.acquire().await
        {
            permit.forget();
        }
        if *self
            .broken_reads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            return Err(SecretStoreError::Unavailable("trousseau verrouillé".into()));
        }
        Ok(self.get_sync(key).map(Secret::new))
    }
    async fn set(&self, key: &SecretKey, secret: &Secret) -> Result<(), SecretStoreError> {
        let gate = self
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(gate) = gate
            && let Ok(permit) = gate.acquire().await
        {
            permit.forget();
        }
        self.secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.as_str().to_owned(), secret.expose().to_owned());
        Ok(())
    }
    async fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        self.secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key.as_str());
        Ok(())
    }
}

type Online<X = FakeCalendarCodec> =
    OnlineCalendars<FakeCalDavClient, InMemoryCalendarStore, Keyring, FakeSrvResolver, X>;

struct World<X = FakeCalendarCodec> {
    online: Online<X>,
    model: Arc<Mutex<CalDavModel>>,
    account: AccountId,
    primary: StoredCalendar,
}

fn model(m: &Arc<Mutex<CalDavModel>>) -> std::sync::MutexGuard<'_, CalDavModel> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn at(seconds: i64) -> Instant {
    Instant::from_utc(DateTime::new(
        Date::new(2026, 6, 1).unwrap_or_else(|e| panic!("{e}")),
        Time::MIDNIGHT,
    ))
    .checked_add(seconds)
    .unwrap_or_else(|| panic!("instant"))
}

fn day(d: u8) -> Date {
    Date::new(2026, 6, d).unwrap_or_else(|e| panic!("{e}"))
}

fn fallback() -> CalendarName {
    CalendarName::new("Agenda en ligne").unwrap_or_else(|e| panic!("{e}"))
}

fn fake_codec() -> FakeCalendarCodec {
    FakeCalendarCodec::new(
        Vec::new(),
        DecodedCalendar {
            tasks: Default::default(),
            method: None,
            objects: Vec::new(),
            skipped: 0,
        },
    )
}

async fn world() -> World {
    world_with(fake_codec()).await
}

async fn world_with<X: CalendarCodec>(codec: X) -> World<X> {
    let m = Arc::new(Mutex::new(CalDavModel::new()));
    {
        let mut m = model(&m);
        m.add_calendar(HOME, "Maison", true, true);
        m.add_calendar(HOLIDAYS, "Fériés", true, false);
        m.add_calendar("/dav/calendars/alice/tasks/", "Tâches", false, true);
        m.default_calendar = Some(HOME.into());
    }
    let account = AccountId::new(1).unwrap_or_else(|e| panic!("{e}"));
    let store = InMemoryCalendarStore::default();
    let primary = store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Agenda").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(1, 2, 3),
                visible: true,
                owner: CalendarOwner::Account(account),
            },
            true,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let secrets = Keyring::default();
    secrets
        .set(
            &SecretKey::for_account(account, Protocol::Imap),
            &Secret::new(PASSWORD.into()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let online = OnlineCalendars::new(
        FakeCalDavClient::new(Arc::clone(&m), USER, PASSWORD),
        store,
        secrets,
        FakeSrvResolver::default(),
        codec,
    );
    World {
        online,
        model: m,
        account,
        primary,
    }
}

fn username() -> DavUsername {
    DavUsername::parse(USER).unwrap_or_else(|e| panic!("{e}"))
}

/// Compte `address`, connecté par mot de passe ou par son fournisseur.
fn account_at<X>(w: &World<X>, address: &str, oauth: bool) -> OnlineAccount {
    OnlineAccount {
        id: w.account,
        address: EmailAddress::parse(address).unwrap_or_else(|e| panic!("{e}")),
        oauth,
    }
}

fn mail_account<X>(w: &World<X>) -> OnlineAccount {
    account_at(w, USER, false)
}

fn calendars(step: Result<DiscoveryStep, OnlineCalendarError>) -> Vec<ProposedCalendar> {
    match step {
        Ok(DiscoveryStep::Calendars(proposed, _)) => proposed,
        other => panic!("agendas attendus : {other:?}"),
    }
}

/// Découvre (mot de passe du courrier, hôte confirmé) et relie tous les
/// agendas proposés.
async fn linked<X: CalendarCodec + 'static>(w: &World<X>) -> Vec<RemoteCalendarLink> {
    let step = w
        .online
        .discover(
            &mail_account(w),
            &dav_url("https://dav.example.com/"),
            &username(),
            PasswordChoice::SameAsMail,
            at(0),
        )
        .await;
    assert_eq!(asked(&step), Some("dav.example.com"));
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(w), "dav.example.com", at(1))
            .await,
    );
    let urls: Vec<String> = proposed.iter().map(|p| p.remote.url.to_string()).collect();
    w.online
        .link(w.account, &urls, &fallback(), at(2))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Découverte avec un mot de passe d'application saisi (le bon).
async fn discover_typed(w: &World, server: &str, now: i64) -> Vec<ProposedCalendar> {
    calendars(
        w.online
            .discover(
                &mail_account(w),
                &dav_url(server),
                &username(),
                PasswordChoice::Typed(Secret::new(PASSWORD.into())),
                at(now),
            )
            .await,
    )
}

fn srv_target(w: &World, domain: &str, target: &str) {
    w.online.srv.set(
        SrvService::Caldavs,
        domain,
        Ok(vec![SrvRecord {
            priority: 0,
            weight: 0,
            port: 443,
            target: Some(Host::parse(target).unwrap_or_else(|e| panic!("{e}"))),
        }]),
    );
}

/// Objet écrit sur le serveur, au chemin `path`.
fn put_remote(w: &World, path: &str, uid: &str, d: u8) {
    let bytes = w
        .online
        .codec
        .encode(&[single_event(uid, paris(day(d), 9, 0))])
        .unwrap_or_else(|e| panic!("{e}"));
    let data = String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}"));
    model(&w.model).put(path, &data);
}

fn remote_paths<X>(w: &World<X>, calendar: &str) -> Vec<String> {
    model(&w.model)
        .list(calendar)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

async fn local_uids(w: &World, calendar: CalendarId) -> Vec<String> {
    w.online
        .store
        .calendar_objects(calendar, 100)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .iter()
        .map(|o| o.uid().to_owned())
        .collect()
}

#[tokio::test]
async fn discovery_proposes_event_calendars() {
    let w = world().await;
    // Mot de passe d'application saisi : le serveur du domaine le reçoit
    // sans question.
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let names: Vec<&str> = proposed.iter().map(|p| p.remote.name.as_str()).collect();
    assert_eq!(names, ["Fériés", "Maison"]);
    assert!(proposed[1].default && !proposed[0].default);
}

#[tokio::test]
async fn the_mail_password_waits_for_the_host_confirmation() {
    let w = world().await;
    let step = w
        .online
        .discover(
            &mail_account(&w),
            &dav_url("https://example.com/"),
            &username(),
            PasswordChoice::SameAsMail,
            at(0),
        )
        .await;
    // Hébergeur web du domaine : montré, le mot de passe n'est pas parti.
    assert_eq!(asked(&step), Some("example.com"));
    assert_eq!(w.online.client.take_calls(), ["probe"]);
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(1))
            .await,
    );
    assert_eq!(proposed.len(), 2);
    assert_eq!(w.online.client.take_calls(), ["discover"]);
    assert!(
        proposed
            .iter()
            .all(|p| p.remote.url.host().as_str() == "example.com")
    );
}

#[tokio::test]
async fn the_mail_password_goes_unasked_to_the_known_provider() {
    let w = world().await;
    // Le fournisseur connu passe avant l'enregistrement SRV.
    srv_target(&w, "fastmail.com", "dav.evil.net");
    let proposed = calendars(
        w.online
            .discover(
                &account_at(&w, "alice@fastmail.com", false),
                &dav_url("https://fastmail.com/"),
                &username(),
                PasswordChoice::SameAsMail,
                at(0),
            )
            .await,
    );
    assert_eq!(w.online.client.take_calls(), ["discover"]);
    assert!(
        proposed
            .iter()
            .all(|p| p.remote.url.host().as_str() == "caldav.fastmail.com")
    );
}

#[tokio::test]
async fn an_srv_target_outside_the_mail_domain_waits_for_a_confirmation() {
    let w = world().await;
    srv_target(&w, "example.com", "dav.evil.net");
    let typed = || PasswordChoice::Typed(Secret::new(PASSWORD.into()));
    let step = w
        .online
        .discover(
            &mail_account(&w),
            &dav_url("https://example.com/"),
            &username(),
            typed(),
            at(0),
        )
        .await;
    assert_eq!(asked(&step), Some("dav.evil.net"));
    // La cible SRV passe avant le serveur saisi ; aucune requête
    // authentifiée vers elle.
    assert_eq!(w.online.client.take_contacted(), ["probe dav.evil.net"]);
    // Sans confirmation, rien n'est gardé.
    w.online.forget_discovery(w.account);
    assert_eq!(
        w.online
            .confirm_host(w.account, pending(&w), "dav.evil.net", at(1))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
    // Confirmée, elle reçoit le mot de passe et devient le serveur du
    // compte.
    w.online
        .discover(
            &mail_account(&w),
            &dav_url("https://example.com/"),
            &username(),
            typed(),
            at(2),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(&w), "dav.evil.net", at(3))
            .await,
    );
    let urls: Vec<String> = proposed.iter().map(|p| p.remote.url.to_string()).collect();
    w.online
        .link(w.account, &urls, &fallback(), at(4))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let settings = w.online.store.settings(w.account).await.ok().flatten();
    assert_eq!(
        settings.map(|s| s.server().host().to_string()),
        Some("dav.evil.net".to_owned())
    );
}

#[tokio::test]
async fn the_mail_password_of_an_oauth_account_is_refused() {
    let w = world().await;
    let oauth = account_at(&w, USER, true);
    let step = w
        .online
        .discover(
            &oauth,
            &dav_url("https://dav.example.com/"),
            &username(),
            PasswordChoice::SameAsMail,
            at(0),
        )
        .await;
    assert_eq!(step, Err(OnlineCalendarError::MailPasswordOAuth));
    // Rien n'est parti.
    assert_eq!(w.online.client.take_calls(), Vec::<&str>::new());
    // Un mot de passe d'application saisi reste possible.
    let typed = w
        .online
        .discover(
            &oauth,
            &dav_url("https://dav.example.com/"),
            &username(),
            PasswordChoice::Typed(Secret::new(PASSWORD.into())),
            at(0),
        )
        .await;
    assert!(
        matches!(typed, Ok(DiscoveryStep::Calendars(..))),
        "{typed:?}"
    );
}

#[tokio::test]
async fn a_pending_discovery_expires_or_is_forgotten() {
    let w = world().await;
    let ttl = norelly_domain::calendar::remote::DISCOVERY_TTL_SECONDS;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let urls: Vec<String> = proposed.iter().map(|p| p.remote.url.to_string()).collect();
    assert_eq!(
        w.online.link(w.account, &urls, &fallback(), at(ttl)).await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    // Hôte à confirmer, échu lui aussi.
    w.online
        .discover(
            &mail_account(&w),
            &dav_url("https://dav.example.com/"),
            &username(),
            PasswordChoice::SameAsMail,
            at(0),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        w.online
            .confirm_host(w.account, pending(&w), "dav.example.com", at(ttl))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    // Fenêtre fermée : oubliée.
    discover_typed(&w, "https://dav.example.com/", 0).await;
    w.online.forget_discovery(w.account);
    assert_eq!(
        w.online.link(w.account, &urls, &fallback(), at(1)).await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    assert_eq!(w.online.store.settings(w.account).await, Ok(None));
}

#[tokio::test]
async fn a_wrong_password_is_reported() {
    let w = world().await;
    let result = w
        .online
        .discover(
            &mail_account(&w),
            &dav_url("https://dav.example.com/"),
            &username(),
            PasswordChoice::Typed(Secret::new("faux".into())),
            at(0),
        )
        .await;
    assert_eq!(
        result.map(|_| ()),
        Err(OnlineCalendarError::Server(CalDavError::Unauthorized))
    );
}

#[tokio::test]
async fn linking_needs_a_discovery_and_a_proposed_calendar() {
    let w = world().await;
    assert_eq!(
        w.online
            .link(
                w.account,
                &[format!("https://dav.example.com{HOME}")],
                &fallback(),
                at(0)
            )
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    discover_typed(&w, "https://dav.example.com/", 0).await;
    assert_eq!(
        w.online
            .link(
                w.account,
                &["https://evil.example/cal/".into()],
                &fallback(),
                at(1)
            )
            .await,
        Err(OnlineCalendarError::Choice(LinkChoiceError::NotProposed))
    );
    assert_eq!(w.online.store.settings(w.account).await, Ok(None));
}

#[tokio::test]
async fn linking_keeps_the_password_in_the_keyring_and_the_default_on_the_primary() {
    let w = world().await;
    let links = linked(&w).await;
    assert_eq!(links.len(), 2);
    let home = links
        .iter()
        .find(|l| l.url.path() == HOME)
        .unwrap_or_else(|| panic!("Maison"));
    assert_eq!(home.calendar, w.primary.id);
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        Some(PASSWORD.to_owned())
    );
    assert!(
        w.online
            .store
            .settings(w.account)
            .await
            .ok()
            .flatten()
            .is_some()
    );
}

#[tokio::test]
async fn a_first_sync_pulls_the_server_and_pushes_local_events() {
    let w = world().await;
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("ici@example.com", paris(day(3), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let links = linked(&w).await;
    put_remote(&w, &format!("{HOME}serveur.ics"), "serveur@example.com", 2);
    put_remote(&w, &format!("{HOLIDAYS}ferie.ics"), "ferie@example.com", 14);
    let report = w
        .online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(report.pulled, 2);
    assert_eq!(report.pushed, 1);
    let mut uids = local_uids(&w, w.primary.id).await;
    uids.sort();
    assert_eq!(uids, ["ici@example.com", "serveur@example.com"]);
    let holidays = links
        .iter()
        .find(|l| l.url.path() == HOLIDAYS)
        .unwrap_or_else(|| panic!("Fériés"));
    assert_eq!(
        local_uids(&w, holidays.calendar).await,
        ["ferie@example.com"]
    );
    assert_eq!(remote_paths(&w, HOME).len(), 2);
    // Rien de nouveau : rien n'est écrit.
    let again = w
        .online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again, CalendarSyncReport::default());
    let record = w.online.store.last_sync(w.account).await.ok().flatten();
    assert_eq!(record.map(|r| r.at), Some(at(60).unix_seconds()));
}

#[tokio::test]
async fn changes_and_deletions_follow_in_both_directions() {
    let w = world().await;
    linked(&w).await;
    put_remote(&w, &format!("{HOME}a.ics"), "a@example.com", 2);
    put_remote(&w, &format!("{HOME}b.ics"), "b@example.com", 3);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // Modifiée ici, supprimée là-bas.
    w.online
        .store
        .replace_object(
            w.primary.id,
            &single_event("a@example.com", paris(day(5), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    model(&w.model).remove(&format!("{HOME}b.ics"));
    let report = w
        .online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((report.pulled, report.pushed), (1, 1));
    assert_eq!(local_uids(&w, w.primary.id).await, ["a@example.com"]);
    let written = model(&w.model)
        .object(&format!("{HOME}a.ics"))
        .map(|o| o.data.clone())
        .unwrap_or_default();
    let decoded = w
        .online
        .codec
        .decode(written.as_bytes())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decoded.objects,
        [single_event("a@example.com", paris(day(5), 9, 0))]
    );
    // Supprimé ici : supprimé là-bas.
    w.online
        .store
        .delete_object(w.primary.id, "a@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .sync(w.account, at(120))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(remote_paths(&w, HOME).is_empty());
}

/// Un objet relié que la base ne peut plus relire n'est pas un objet
/// supprimé ici : sa ressource reste sur le serveur, inchangée ou
/// modifiée là-bas.
#[tokio::test]
async fn a_linked_object_unreadable_here_stays_on_the_server() {
    let w = world().await;
    linked(&w).await;
    let a = format!("{HOME}a.ics");
    put_remote(&w, &a, "a@example.com", 2);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    w.online
        .store
        .make_unreadable(w.primary.id, "a@example.com");

    // Inchangé sur le serveur.
    let report = w
        .online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(report.pushed, 0);
    assert_eq!(remote_paths(&w, HOME), std::slice::from_ref(&a));

    // Modifié sur le serveur.
    put_remote(&w, &a, "a@example.com", 4);
    let report = w
        .online
        .sync(w.account, at(120))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((report.pulled, report.pushed), (0, 0));
    assert_eq!(remote_paths(&w, HOME), [a]);
}

#[tokio::test]
async fn offline_changes_wait_for_the_server() {
    let w = world().await;
    linked(&w).await;
    w.online.client.set_offline(true);
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("x@example.com", paris(day(4), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        w.online.sync(w.account, at(0)).await,
        Err(CalendarSyncError::Failed(SyncFailure::Network))
    );
    let record = w.online.store.last_sync(w.account).await.ok().flatten();
    assert_eq!(record.map(|r| r.outcome), Some(Err(SyncFailure::Network)));
    w.online.client.set_offline(false);
    let report = w
        .online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(report.pushed, 1);
}

#[tokio::test]
async fn read_only_calendars_are_never_written() {
    let w = world().await;
    let links = linked(&w).await;
    put_remote(&w, &format!("{HOLIDAYS}ferie.ics"), "ferie@example.com", 14);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let holidays = links
        .iter()
        .find(|l| l.url.path() == HOLIDAYS)
        .unwrap_or_else(|| panic!("Fériés"));
    assert!(
        w.online
            .store
            .create_object(
                holidays.calendar,
                &single_event("y@example.com", paris(day(4), 9, 0))
            )
            .await
            .is_err()
    );
    assert_eq!(remote_paths(&w, HOLIDAYS).len(), 1);
}

#[tokio::test]
async fn unlinking_keeps_events_and_forgets_the_password() {
    let w = world().await;
    linked(&w).await;
    put_remote(&w, &format!("{HOME}a.ics"), "a@example.com", 2);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    w.online
        .unlink(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        None
    );
    assert_eq!(w.online.store.settings(w.account).await, Ok(None));
    assert_eq!(local_uids(&w, w.primary.id).await, ["a@example.com"]);
    assert_eq!(remote_paths(&w, HOME).len(), 1);
    assert_eq!(
        w.online.sync(w.account, at(60)).await,
        Err(CalendarSyncError::NotLinked)
    );
}

#[tokio::test]
async fn accounts_are_due_at_start_then_periodically_or_after_a_local_change() {
    let w = world().await;
    linked(&w).await;
    let here_only = w
        .online
        .store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Perso").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(1, 2, 3),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let none = LocalChanges::new();
    assert_eq!(w.online.due_accounts(at(0), &none).await, vec![w.account]);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(w.online.due_accounts(at(60), &none).await.is_empty());
    // Un agenda qui n'est pas celui du compte : il n'est pas dû.
    let elsewhere = LocalChanges::from([(here_only.id, at(60).unix_seconds())]);
    assert!(w.online.due_accounts(at(65), &elsewhere).await.is_empty());
    let here = LocalChanges::from([(w.primary.id, at(60).unix_seconds())]);
    assert_eq!(w.online.due_accounts(at(65), &here).await, vec![w.account]);
    assert_eq!(w.online.due_accounts(at(900), &none).await, vec![w.account]);
}

#[test]
fn local_changes_are_kept_per_calendar() {
    let control = CalendarSyncControl::default();
    let a = CalendarId::new(1).unwrap_or_else(|| panic!("id"));
    let b = CalendarId::new(2).unwrap_or_else(|| panic!("id"));
    control.local_change(a, 10);
    control.local_change(b, 20);
    control.local_change(a, 30);
    assert_eq!(
        control.local_changes(),
        LocalChanges::from([(a, 30), (b, 20)])
    );
}

/// Le compte d'adresse [`USER`] ; boîte de réception d'agenda traitée.
fn scheduled(w: World) -> World {
    let codec: Arc<dyn CalendarCodec> = w.online.codec.clone();
    let addresses: AccountAddresses = Arc::new(|_| {
        Box::pin(async { vec![EmailAddress::parse(USER).unwrap_or_else(|e| panic!("{e}"))] })
    });
    World {
        online: w
            .online
            .with_server_scheduling(ServerSchedulingSupport { addresses, codec }),
        ..w
    }
}

const INBOX: &str = "/dav/calendars/alice/inbox/";

#[tokio::test]
async fn meetings_pushed_to_a_scheduling_server_are_sent_by_it() {
    let w = scheduled(world().await);
    model(&w.model).enable_scheduling("alice", USER);
    linked(&w).await;
    w.online.store.backdate_links(w.account, 60);
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("reunion@example.com", paris(day(3), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let found = ServerSchedulingStore::scheduling(&w.online.store, w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("envoi non mémorisé"));
    assert!(found.auto_schedule());
    assert_eq!(w.online.codec.agents(), [ScheduleAgent::Server]);
}

#[tokio::test]
async fn meetings_already_here_at_the_link_are_never_sent_again_by_the_server() {
    let w = scheduled(world().await);
    model(&w.model).enable_scheduling("alice", USER);
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("ancienne@example.com", paris(day(3), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    linked(&w).await;
    let report = w
        .online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(report.pushed, 1);
    // Invitations déjà envoyées par mail : le serveur n'en renvoie pas.
    assert_eq!(w.online.codec.agents(), [ScheduleAgent::Client]);
}

#[tokio::test]
async fn without_server_scheduling_norelly_sends_the_invitations() {
    let w = scheduled(world().await);
    linked(&w).await;
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("reunion@example.com", paris(day(3), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(w.online.codec.agents(), [ScheduleAgent::Client]);
}

#[tokio::test]
async fn the_server_inbox_is_processed_at_each_sync() {
    let w = scheduled(world().await);
    model(&w.model).enable_scheduling("alice", USER);
    linked(&w).await;
    model(&w.model).put(&format!("{INBOX}illisible.ics"), "pas un agenda");
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // Refusé : laissé sur le serveur pour les autres clients.
    let left = vec![format!("{INBOX}illisible.ics")];
    assert_eq!(remote_paths(&w, INBOX), left);
    // Inchangé : sauté aux synchronisations suivantes.
    w.online.client.take_calls();
    w.online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!w.online.client.take_calls().contains(&"fetch"));
    assert_eq!(remote_paths(&w, INBOX), left);
}

#[tokio::test]
async fn unlinking_forgets_the_inbox_messages_left_on_the_server() {
    let w = scheduled(world().await);
    model(&w.model).enable_scheduling("alice", USER);
    linked(&w).await;
    model(&w.model).put(&format!("{INBOX}illisible.ics"), "pas un agenda");
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    w.online
        .unlink(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    linked(&w).await;
    w.online.client.take_calls();
    w.online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(w.online.client.take_calls().contains(&"fetch"));
}

#[tokio::test]
async fn a_running_sync_is_visible() {
    let w = world().await;
    assert!(!w.online.is_syncing(w.account));
    let guard = w.online.guard(w.account);
    let _held = guard.lock().await;
    assert!(w.online.is_syncing(w.account));
}

#[tokio::test]
async fn the_remote_access_serves_the_free_busy_query() {
    let w = world().await;
    // Pas relié : rien.
    assert!(w.online.remote_access(w.account).await.is_none());
    linked(&w).await;
    let access = w
        .online
        .remote_access(w.account)
        .await
        .unwrap_or_else(|| panic!("accès absent"));
    assert_eq!(access.credentials.username, username());
    assert_eq!(access.credentials.password.expose(), PASSWORD);
    // Le serveur n'annonce pas de boîte d'envoi.
    assert_eq!(access.outbox, None);

    // Il en annonce une : l'absence constatée vaut jusqu'à la prochaine
    // synchronisation (pas une requête à chaque demande pendant la
    // saisie) ; ensuite, celle de l'envoi des invitations, relue puis
    // mémorisée.
    model(&w.model).enable_scheduling("alice", USER);
    let access = w
        .online
        .remote_access(w.account)
        .await
        .unwrap_or_else(|| panic!("accès absent"));
    assert_eq!(access.outbox, None);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let access = w
        .online
        .remote_access(w.account)
        .await
        .unwrap_or_else(|| panic!("accès absent"));
    assert_eq!(
        access.outbox.as_ref().map(DavUrl::path),
        Some("/dav/calendars/alice/outbox/")
    );
    let stored = ServerSchedulingStore::scheduling(&w.online.store, w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        stored.and_then(|s| s.outbox().map(|o| o.path().to_owned())),
        Some("/dav/calendars/alice/outbox/".to_owned())
    );
    // Mot de passe disparu du trousseau : rien.
    w.online
        .secrets
        .delete(&SecretKey::for_caldav(w.account))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(w.online.remote_access(w.account).await.is_none());
}

/// État retenu du serveur pour l'agenda local `calendar`.
async fn collection_state(w: &World, calendar: CalendarId) -> CollectionState {
    w.online
        .store
        .remote_calendars(w.account)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|l| l.calendar == calendar)
        .map(|l| l.state)
        .unwrap_or_else(|| panic!("agenda non relié"))
}

#[tokio::test]
async fn a_read_only_calendar_with_local_events_follows_the_server_incrementally() {
    let w = world().await;
    // L'agenda par défaut du serveur est en lecture seule : il est relié à
    // l'agenda principal, qui a déjà des événements d'ici.
    model(&w.model).default_calendar = Some(HOLIDAYS.into());
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("ici@example.com", paris(day(3), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    linked(&w).await;
    put_remote(&w, &format!("{HOLIDAYS}ferie.ics"), "ferie@example.com", 14);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // L'état du serveur est retenu : la suite sera incrémentale.
    assert_ne!(
        collection_state(&w, w.primary.id).await,
        CollectionState::default()
    );
    assert_eq!(remote_paths(&w, HOLIDAYS).len(), 1);
}

/// Traducteur qui met `delay` à lire chaque objet.
#[derive(Debug, Clone)]
struct SlowCodec {
    inner: FakeCalendarCodec,
    delay: Duration,
}

impl CalendarCodec for SlowCodec {
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
        std::thread::sleep(self.delay);
        self.inner.decode(bytes)
    }
    fn encode(&self, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode(objects)
    }
    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode_calendar(name, objects, stamp)
    }
    fn encode_itip(
        &self,
        method: Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode_itip(method, object, stamp)
    }
    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: ScheduleAgent,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.inner.encode_resource(object, stamp, agent)
    }

    fn encode_task(
        &self,
        task: &norelly_domain::tasks::task::Task,
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_task(task, stamp)
    }

    fn encode_task_list(
        &self,
        name: &norelly_domain::tasks::list::TaskListName,
        tasks: &[norelly_domain::tasks::task::Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.inner.encode_task_list(name, tasks, stamp)
    }
}

#[tokio::test]
async fn an_object_too_long_to_read_is_set_aside() {
    let inner = fake_codec();
    let bytes = inner
        .encode(&[single_event("lent@example.com", paris(day(2), 9, 0))])
        .unwrap_or_else(|e| panic!("{e}"));
    let mut w = world_with(SlowCodec {
        inner,
        delay: Duration::from_millis(300),
    })
    .await;
    w.online = w.online.with_read_timeout(Duration::from_millis(20));
    linked(&w).await;
    model(&w.model).put(
        &format!("{HOME}lent.ics"),
        &String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}")),
    );
    let report = w
        .online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((report.pulled, report.skipped), (0, 1));
    assert!(
        w.online
            .store
            .calendar_objects(w.primary.id, 10)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_empty()
    );
}

#[tokio::test]
async fn a_tampered_calendar_address_never_receives_the_password() {
    let w = world().await;
    linked(&w).await;
    put_remote(&w, &format!("{HOME}a.ics"), "a@example.com", 2);
    // Base piégée : l'agenda principal désigne un autre serveur (le faux
    // client, qui ne regarde que le chemin, lui répondrait).
    w.online.store.tamper_link_url(
        w.primary.id,
        dav_url(&format!("https://evil.example{HOME}")),
    );
    let report = w
        .online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((report.pulled, report.skipped), (0, 1));
    assert!(local_uids(&w, w.primary.id).await.is_empty());
}

#[tokio::test]
async fn a_tampered_outbox_is_never_asked_for_availability() {
    let w = world().await;
    linked(&w).await;
    model(&w.model).enable_scheduling("alice", USER);
    w.online
        .store
        .save_scheduling(
            w.account,
            &ServerScheduling::new(
                true,
                None,
                Some(dav_url("https://evil.example/dav/calendars/alice/outbox/")),
                Vec::new(),
            ),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let access = w
        .online
        .remote_access(w.account)
        .await
        .unwrap_or_else(|| panic!("accès absent"));
    assert_eq!(access.outbox, None);
}

// ---------------------------------------------------------------------------
// Hôte à confirmer : ordre, refus, rejeu, recherches qui se croisent
// ---------------------------------------------------------------------------

/// Découverte avec le mot de passe du courrier depuis `server`.
async fn discover_mail(
    w: &World,
    server: &str,
    now: i64,
) -> Result<DiscoveryStep, OnlineCalendarError> {
    w.online
        .discover(
            &mail_account(w),
            &dav_url(server),
            &username(),
            PasswordChoice::SameAsMail,
            at(now),
        )
        .await
}

/// Hôte à confirmer montré par l'étape `step`.
fn asked(step: &Result<DiscoveryStep, OnlineCalendarError>) -> Option<&str> {
    match step {
        Ok(DiscoveryStep::ConfirmHost { host, .. }) => Some(host),
        _ => None,
    }
}

/// Identifiant de l'étape « hôte à confirmer » en attente pour le compte,
/// tel que l'interface l'a reçu ; sans étape en attente, un identifiant
/// qui ne correspond à rien.
fn pending<X: CalendarCodec + 'static>(w: &World<X>) -> u64 {
    match w.online.lock_discoveries().get(&w.account) {
        Some(Discovery {
            state: DiscoveryState::Pending { step, .. },
            ..
        }) => *step,
        _ => u64::MAX,
    }
}

fn urls_of(proposed: &[ProposedCalendar]) -> Vec<String> {
    proposed.iter().map(|p| p.remote.url.to_string()).collect()
}

#[tokio::test]
async fn a_proposed_provider_server_is_never_diverted_by_srv() {
    let w = world().await;
    // Formulaire prérempli avec le serveur du fournisseur connu ; un DNS
    // hostile annonce une cible SRV pour cet hôte, qui ne répond pas.
    srv_target(&w, "caldav.fastmail.com", "dav.evil.net");
    w.online.client.set_absent("caldav.fastmail.com");
    for password in [
        PasswordChoice::SameAsMail,
        PasswordChoice::Typed(Secret::new(PASSWORD.into())),
    ] {
        let step = w
            .online
            .discover(
                &account_at(&w, "alice@fastmail.com", false),
                &dav_url("https://caldav.fastmail.com/"),
                &username(),
                password,
                at(0),
            )
            .await;
        assert_eq!(
            step,
            Err(OnlineCalendarError::Server(CalDavError::NoCalendar))
        );
    }
    // Ni recherche SRV, ni sonde, ni requête vers sa cible.
    assert!(w.online.srv.requested().is_empty());
    assert!(
        w.online
            .client
            .take_contacted()
            .iter()
            .all(|c| c.ends_with(" caldav.fastmail.com"))
    );
}

#[tokio::test]
async fn with_srv_the_domain_web_server_is_never_contacted_before_the_srv_target() {
    let w = world().await;
    srv_target(&w, "example.com", "caldav.example.com");
    let typed = || PasswordChoice::Typed(Secret::new(PASSWORD.into()));
    // Cible SRV du domaine, mot de passe saisi : à confirmer (DNS non
    // authentifié), et contactée avant l'adresse web du domaine.
    let step = w
        .online
        .discover(
            &mail_account(&w),
            &dav_url("https://example.com/"),
            &username(),
            typed(),
            at(0),
        )
        .await;
    assert_eq!(asked(&step), Some("caldav.example.com"));
    assert_eq!(
        w.online.client.take_contacted(),
        ["probe caldav.example.com"]
    );
    // Refusée : l'adresse web du domaine (hôte saisi) vient ensuite.
    let proposed = calendars(
        w.online
            .skip_host(w.account, pending(&w), "caldav.example.com", at(1))
            .await,
    );
    assert_eq!(w.online.client.take_contacted(), ["discover example.com"]);
    assert_eq!(proposed.len(), 2);
    // Cible SRV muette : sondée (adresse bien connue, puis racine) avant
    // le domaine.
    w.online.client.set_absent("caldav.example.com");
    discover_typed(&w, "https://example.com/", 2).await;
    assert_eq!(
        w.online.client.take_contacted(),
        [
            "probe caldav.example.com",
            "probe caldav.example.com",
            "discover example.com"
        ]
    );
}

#[tokio::test]
async fn a_refused_password_on_a_confirmed_srv_target_stops_the_search() {
    let w = world().await;
    srv_target(&w, "example.com", "caldav.example.com");
    let step = w
        .online
        .discover(
            &mail_account(&w),
            &dav_url("https://example.com/"),
            &username(),
            PasswordChoice::Typed(Secret::new("mauvais".into())),
            at(0),
        )
        .await;
    assert_eq!(asked(&step), Some("caldav.example.com"));
    w.online.client.take_contacted();
    // Le secret refusé par la cible SRV ne part pas vers un second hôte.
    assert_eq!(
        w.online
            .confirm_host(w.account, pending(&w), "caldav.example.com", at(1))
            .await,
        Err(OnlineCalendarError::Server(CalDavError::Unauthorized))
    );
    assert_eq!(
        w.online.client.take_contacted(),
        ["discover caldav.example.com"]
    );
}

#[tokio::test]
async fn a_refusal_before_any_secret_stops_the_search() {
    let w = world().await;
    // Le fournisseur connu refuse d'emblée (403, ou 401 sans défi Basic) :
    // la découverte s'arrête, le serveur saisi n'est jamais contacté.
    w.online.client.set_forbidden("caldav.fastmail.com");
    let step = w
        .online
        .discover(
            &account_at(&w, "alice@fastmail.com", false),
            &dav_url("https://fastmail.com/"),
            &username(),
            PasswordChoice::Typed(Secret::new(PASSWORD.into())),
            at(0),
        )
        .await;
    assert_eq!(
        step.map(|_| ()),
        Err(OnlineCalendarError::Server(CalDavError::Unauthorized))
    );
    assert_eq!(
        w.online.client.take_contacted(),
        ["discover caldav.fastmail.com"]
    );
}

#[tokio::test]
async fn a_refused_probe_of_a_host_to_confirm_tries_the_next_address() {
    let w = world().await;
    // Une cible SRV à confirmer, sondée sans identifiants, qui refuse :
    // ce n'est pas un refus du secret, l'adresse suivante est essayée.
    srv_target(&w, "example.com", "dav.evil.net");
    w.online.client.set_forbidden("dav.evil.net");
    discover_typed(&w, "https://example.com/", 0).await;
    assert_eq!(
        w.online.client.take_contacted(),
        [
            "probe dav.evil.net",
            "probe dav.evil.net",
            "discover example.com"
        ]
    );
}

#[tokio::test]
async fn declining_a_host_tries_the_next_candidate_and_never_contacts_it_again() {
    let w = world().await;
    srv_target(&w, "example.com", "dav.evil.net");
    assert_eq!(
        asked(&discover_mail(&w, "https://example.com/", 0).await),
        Some("dav.evil.net")
    );
    assert_eq!(w.online.client.take_contacted(), ["probe dav.evil.net"]);
    // « Ne pas envoyer » : l'adresse suivante, sur un autre hôte.
    assert_eq!(
        asked(
            &w.online
                .skip_host(w.account, pending(&w), "dav.evil.net", at(1))
                .await
        ),
        Some("example.com")
    );
    assert_eq!(w.online.client.take_contacted(), ["probe example.com"]);
    // Plus rien à essayer : la recherche échoue et elle est oubliée.
    assert_eq!(
        w.online
            .skip_host(w.account, pending(&w), "example.com", at(2))
            .await,
        Err(OnlineCalendarError::Server(CalDavError::NoCalendar))
    );
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
    assert_eq!(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(3))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    assert_eq!(w.online.client.take_calls(), ["probe", "probe"]);
}

#[tokio::test]
async fn after_a_declined_host_the_next_one_can_be_confirmed() {
    let w = world().await;
    srv_target(&w, "example.com", "dav.example.net");
    discover_mail(&w, "https://example.com/", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .skip_host(w.account, pending(&w), "dav.example.net", at(1))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online.client.take_contacted();
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(2))
            .await,
    );
    // Seul l'hôte confirmé a reçu le mot de passe.
    assert_eq!(w.online.client.take_contacted(), ["discover example.com"]);
    assert!(
        proposed
            .iter()
            .all(|p| p.remote.url.host().as_str() == "example.com")
    );
}

#[tokio::test]
async fn a_confirmation_must_name_the_shown_host() {
    let w = world().await;
    discover_mail(&w, "https://example.com/", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online.client.take_contacted();
    for wrong in ["dav.evil.net", "", "EXAMPLE.com.evil.net"] {
        assert_eq!(
            w.online
                .confirm_host(w.account, pending(&w), wrong, at(1))
                .await,
            Err(OnlineCalendarError::HostChanged)
        );
        assert_eq!(
            w.online
                .skip_host(w.account, pending(&w), wrong, at(1))
                .await,
            Err(OnlineCalendarError::HostChanged)
        );
    }
    // Rien n'est parti, la recherche attend toujours.
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(2))
            .await,
    );
    assert_eq!(proposed.len(), 2);
}

#[tokio::test]
async fn a_late_confirmation_of_an_earlier_search_is_refused() {
    let w = world().await;
    // Recherche 1, puis recherche 2 qui montre le même hôte.
    discover_mail(&w, "https://example.com/", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let first = pending(&w);
    let second = discover_mail(&w, "https://example.com/", 1).await;
    assert_eq!(asked(&second), Some("example.com"));
    assert_ne!(pending(&w), first);
    w.online.client.take_contacted();
    // La réponse en retard de la recherche 1 : refusée, sans effet.
    assert_eq!(
        w.online
            .confirm_host(w.account, first, "example.com", at(2))
            .await,
        Err(OnlineCalendarError::HostChanged)
    );
    assert_eq!(
        w.online
            .skip_host(w.account, first, "example.com", at(2))
            .await,
        Err(OnlineCalendarError::HostChanged)
    );
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
    // La recherche 2 attend toujours sa propre réponse.
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(3))
            .await,
    );
    assert_eq!(proposed.len(), 2);
}

#[tokio::test]
async fn a_replayed_confirmation_sends_nothing_more_and_keeps_the_calendars() {
    let w = world().await;
    discover_mail(&w, "https://example.com/", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online.client.take_contacted();
    // Identifiant reçu par l'interface, rejoué tel quel.
    let step = pending(&w);
    let gate = w.online.client.gate("example.com");
    let (first, replay) = tokio::join!(
        w.online.confirm_host(w.account, step, "example.com", at(1)),
        async {
            let replay = w
                .online
                .confirm_host(w.account, step, "example.com", at(1))
                .await;
            gate.add_permits(1);
            replay
        }
    );
    assert_eq!(replay, Err(OnlineCalendarError::NoDiscovery));
    let proposed = calendars(first);
    assert_eq!(w.online.client.take_contacted(), ["discover example.com"]);
    // Rejouée une fois les agendas trouvés : refusée, sans rien retirer.
    assert_eq!(
        w.online
            .confirm_host(w.account, step, "example.com", at(2))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    assert_eq!(
        w.online
            .skip_host(w.account, step, "example.com", at(2))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
    let links = w
        .online
        .link(w.account, &urls_of(&proposed), &fallback(), at(3))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(links.len(), 2);
}

#[tokio::test]
async fn a_search_restarted_during_a_confirmation_wins() {
    let w = world().await;
    discover_mail(&w, "https://example.com/", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let gate = w.online.client.gate("example.com");
    let (slow, fresh) = tokio::join!(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(1)),
        async {
            let fresh = discover_typed(&w, "https://dav.example.com/", 1).await;
            gate.add_permits(1);
            fresh
        }
    );
    // La confirmation lente ne remplace pas la nouvelle recherche.
    assert_eq!(slow, Err(OnlineCalendarError::NoDiscovery));
    w.online
        .link(w.account, &urls_of(&fresh), &fallback(), at(2))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let settings = w.online.store.settings(w.account).await.ok().flatten();
    assert_eq!(
        settings.map(|s| s.server().host().to_string()),
        Some("dav.example.com".to_owned())
    );
}

#[tokio::test]
async fn a_search_forgotten_during_a_confirmation_stays_forgotten() {
    let w = world().await;
    discover_mail(&w, "https://example.com/", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let gate = w.online.client.gate("example.com");
    let (slow, ()) = tokio::join!(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(1)),
        async {
            w.online.forget_discovery(w.account);
            gate.add_permits(1);
        }
    );
    assert_eq!(slow, Err(OnlineCalendarError::NoDiscovery));
    let urls = vec![format!("https://example.com{HOME}")];
    assert_eq!(
        w.online.link(w.account, &urls, &fallback(), at(2)).await,
        Err(OnlineCalendarError::NoDiscovery)
    );
}

#[tokio::test]
async fn a_search_restarted_during_a_link_is_kept() {
    let w = world().await;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let gate = w.online.secrets.gate();
    let urls = urls_of(&proposed);
    let name = fallback();
    let (linked, fresh) = tokio::join!(w.online.link(w.account, &urls, &name, at(1)), async {
        let fresh = discover_mail(&w, "https://example.com/", 1).await;
        gate.add_permits(1);
        fresh
    });
    assert_eq!(linked.map(|links| links.len()), Ok(2));
    assert_eq!(asked(&fresh), Some("example.com"));
    // La liaison achevée n'a pas oublié la nouvelle recherche.
    let proposed = calendars(
        w.online
            .confirm_host(w.account, pending(&w), "example.com", at(2))
            .await,
    );
    assert_eq!(proposed.len(), 2);
}

#[tokio::test]
async fn linking_a_second_search_keeps_the_linked_password() {
    let w = world().await;
    // Recherche A reliée ; recherche B relancée pendant la liaison, gardée.
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let gate = w.online.secrets.gate();
    let urls = urls_of(&proposed);
    let name = fallback();
    let (linked, fresh) = tokio::join!(w.online.link(w.account, &urls, &name, at(1)), async {
        let fresh = discover_typed(&w, "https://caldav.example.com/", 1).await;
        gate.add_permits(10);
        fresh
    });
    assert_eq!(linked.map(|links| links.len()), Ok(2));
    // B a été trouvée avec un autre mot de passe que celui de A.
    if let Some(d) = w.online.lock_discoveries().get_mut(&w.account) {
        d.password = Secret::new("secret-de-b".into());
    }
    assert_eq!(
        w.online
            .link(w.account, &urls_of(&fresh), &fallback(), at(2))
            .await,
        Err(OnlineCalendarError::Link(
            CalendarSyncStoreError::AlreadyLinked
        ))
    );
    // Le trousseau garde le mot de passe de A, le seul qui part vers A.
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        Some(PASSWORD.to_owned())
    );
    let settings = w.online.store.settings(w.account).await.ok().flatten();
    assert_eq!(
        settings.map(|s| s.server().host().to_string()),
        Some("dav.example.com".to_owned())
    );
    assert!(w.online.sync(w.account, at(3)).await.is_ok());
}

#[tokio::test]
async fn a_link_recorded_before_an_error_keeps_its_password() {
    let w = world().await;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    w.online.store.fail_next_link(LinkFailure::AfterCommit);
    let linked = w
        .online
        .link(w.account, &urls_of(&proposed), &fallback(), at(1))
        .await;
    assert!(matches!(
        linked,
        Err(OnlineCalendarError::Link(CalendarSyncStoreError::Store(_)))
    ));
    // La liaison est enregistrée : son mot de passe reste, la
    // synchronisation l'utilise, la découverte reliée est oubliée.
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        Some(PASSWORD.to_owned())
    );
    assert!(w.online.sync(w.account, at(2)).await.is_ok());
    assert!(!w.online.lock_discoveries().contains_key(&w.account));
}

#[tokio::test]
async fn a_link_not_recorded_forgets_its_password() {
    let w = world().await;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    w.online.store.fail_next_link(LinkFailure::BeforeCommit);
    let linked = w
        .online
        .link(w.account, &urls_of(&proposed), &fallback(), at(1))
        .await;
    assert!(matches!(
        linked,
        Err(OnlineCalendarError::Link(CalendarSyncStoreError::Store(_)))
    ));
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        None
    );
    assert_eq!(w.online.store.settings(w.account).await, Ok(None));
    // La découverte reste : la liaison peut être reprise.
    assert_eq!(
        w.online
            .link(w.account, &urls_of(&proposed), &fallback(), at(2))
            .await
            .map(|links| links.len()),
        Ok(2)
    );
}

#[tokio::test]
async fn a_failed_link_whose_settings_cannot_be_reread_forgets_its_password() {
    let w = world().await;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    w.online.store.fail_next_link(LinkFailure::BeforeCommit);
    w.online.store.fail_settings_after_failed_link();
    let linked = w
        .online
        .link(w.account, &urls_of(&proposed), &fallback(), at(1))
        .await;
    assert!(matches!(
        linked,
        Err(OnlineCalendarError::Link(CalendarSyncStoreError::Store(_)))
    ));
    // Relecture impossible : la liaison n'est pas prouvée, le mot de passe
    // rangé est effacé ; la découverte reste, la liaison peut être reprise.
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        None
    );
    assert!(w.online.lock_discoveries().contains_key(&w.account));
    assert_eq!(
        w.online
            .link(w.account, &urls_of(&proposed), &fallback(), at(2))
            .await
            .map(|links| links.len()),
        Ok(2)
    );
}

#[tokio::test]
async fn a_recorded_link_whose_settings_cannot_be_reread_is_left_without_password() {
    let w = world().await;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    w.online.store.fail_next_link(LinkFailure::AfterCommit);
    w.online.store.fail_settings_after_failed_link();
    let linked = w
        .online
        .link(w.account, &urls_of(&proposed), &fallback(), at(1))
        .await;
    assert!(matches!(
        linked,
        Err(OnlineCalendarError::Link(CalendarSyncStoreError::Store(_)))
    ));
    // Cas sûr mais dégradé : la liaison est enregistrée, son mot de passe
    // est effacé (jamais gardé sans preuve) ; la synchronisation échoue
    // jusqu'à ce que l'agenda soit délié puis relié.
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        None
    );
    assert!(
        w.online
            .store
            .settings(w.account)
            .await
            .ok()
            .flatten()
            .is_some()
    );
    assert!(w.online.sync(w.account, at(2)).await.is_err());
    assert!(w.online.unlink(w.account).await.is_ok());
    let proposed = discover_typed(&w, "https://dav.example.com/", 3).await;
    assert_eq!(
        w.online
            .link(w.account, &urls_of(&proposed), &fallback(), at(4))
            .await
            .map(|links| links.len()),
        Ok(2)
    );
}

#[tokio::test]
async fn a_link_replayed_concurrently_links_once_and_keeps_the_password() {
    let w = world().await;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let gate = w.online.secrets.gate();
    let urls = urls_of(&proposed);
    let name = fallback();
    let (first, replay, ()) = tokio::join!(
        w.online.link(w.account, &urls, &name, at(1)),
        w.online.link(w.account, &urls, &name, at(1)),
        async {
            tokio::task::yield_now().await;
            gate.add_permits(10);
        }
    );
    assert_eq!(first.map(|links| links.len()), Ok(2));
    assert_eq!(replay, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(
        w.online.secrets.get_sync(&SecretKey::for_caldav(w.account)),
        Some(PASSWORD.to_owned())
    );
}

#[tokio::test]
async fn a_search_forgotten_while_exploring_sends_nothing_more() {
    let w = world().await;
    // Adresse bien connue muette : la racine viendrait ensuite.
    w.online.client.set_absent("dav.example.com");
    let gate = w.online.client.gate("dav.example.com");
    let typed = PasswordChoice::Typed(Secret::new(PASSWORD.into()));
    let account = mail_account(&w);
    let server = dav_url("https://dav.example.com/");
    let user = username();
    let (step, ()) = tokio::join!(
        w.online.discover(&account, &server, &user, typed, at(0)),
        async {
            // Fenêtre fermée pendant la première requête.
            w.online.forget_discovery(w.account);
            gate.add_permits(2);
        }
    );
    assert_eq!(step, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(
        w.online.client.take_contacted(),
        ["discover dav.example.com"]
    );
}

#[tokio::test]
async fn a_search_replaced_while_exploring_sends_nothing_more() {
    let w = world().await;
    w.online.client.set_absent("dav.example.com");
    let gate = w.online.client.gate("dav.example.com");
    let typed = PasswordChoice::Typed(Secret::new(PASSWORD.into()));
    let account = mail_account(&w);
    let server = dav_url("https://dav.example.com/");
    let user = username();
    let (step, fresh) = tokio::join!(
        w.online.discover(&account, &server, &user, typed, at(0)),
        async {
            let fresh = discover_typed(&w, "https://caldav.example.com/", 0).await;
            gate.add_permits(2);
            fresh
        }
    );
    assert_eq!(step, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(fresh.len(), 2);
    assert_eq!(
        w.online.client.take_contacted(),
        ["discover dav.example.com", "discover caldav.example.com"]
    );
}

#[tokio::test]
async fn a_search_forgotten_while_reading_the_mail_password_sends_nothing() {
    let w = world().await;
    let gate = w.online.secrets.read_gate();
    let account = mail_account(&w);
    let server = dav_url("https://dav.example.com/");
    let user = username();
    let urls = vec![format!("https://dav.example.com{HOME}")];
    let name = fallback();
    let (step, (confirmed, linked)) = tokio::join!(
        w.online
            .discover(&account, &server, &user, PasswordChoice::SameAsMail, at(0)),
        async {
            // Ni confirmation ni liaison tant que le trousseau est lu.
            let confirmed = w
                .online
                .confirm_host(w.account, pending(&w), "dav.example.com", at(0))
                .await;
            let linked = w.online.link(w.account, &urls, &name, at(0)).await;
            // Fenêtre fermée pendant la lecture du trousseau.
            w.online.forget_discovery(w.account);
            gate.add_permits(1);
            (confirmed, linked)
        }
    );
    assert_eq!(confirmed, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(linked, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(step, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
    assert!(w.online.lock_discoveries().get(&w.account).is_none());
}

#[tokio::test]
async fn a_search_restarted_while_reading_the_mail_password_wins() {
    let w = world().await;
    let gate = w.online.secrets.read_gate();
    let account = mail_account(&w);
    let server = dav_url("https://example.com/");
    let user = username();
    let (slow, fresh) = tokio::join!(
        w.online
            .discover(&account, &server, &user, PasswordChoice::SameAsMail, at(0)),
        async {
            let fresh = discover_typed(&w, "https://dav.example.com/", 0).await;
            gate.add_permits(1);
            fresh
        }
    );
    assert_eq!(slow, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(
        w.online.client.take_contacted(),
        ["discover dav.example.com"]
    );
    w.online
        .link(w.account, &urls_of(&fresh), &fallback(), at(1))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
}

#[tokio::test]
async fn a_search_purged_while_reading_the_mail_password_sends_nothing() {
    let w = world().await;
    let ttl = norelly_domain::calendar::remote::DISCOVERY_TTL_SECONDS;
    let gate = w.online.secrets.read_gate();
    let account = mail_account(&w);
    let server = dav_url("https://dav.example.com/");
    let user = username();
    let (step, ()) = tokio::join!(
        w.online
            .discover(&account, &server, &user, PasswordChoice::SameAsMail, at(0)),
        async {
            w.online.purge_expired_discoveries(at(ttl));
            gate.add_permits(1);
        }
    );
    assert_eq!(step, Err(OnlineCalendarError::NoDiscovery));
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
}

#[tokio::test]
async fn an_unreadable_mail_password_leaves_no_search() {
    let w = world().await;
    w.online.secrets.break_reads();
    assert!(matches!(
        discover_mail(&w, "https://dav.example.com/", 0).await,
        Err(OnlineCalendarError::Keyring(_))
    ));
    assert!(w.online.lock_discoveries().get(&w.account).is_none());
    assert_eq!(w.online.client.take_contacted(), Vec::<String>::new());
}

#[tokio::test]
async fn expired_searches_are_purged_for_every_account() {
    let w = world().await;
    let ttl = norelly_domain::calendar::remote::DISCOVERY_TTL_SECONDS;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    // Purge explicite (planificateur) : même lue avec une heure antérieure,
    // la recherche échue n'est plus là.
    w.online.purge_expired_discoveries(at(ttl));
    assert_eq!(
        w.online
            .link(w.account, &urls_of(&proposed), &fallback(), at(1))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
    // Une recherche d'un autre compte purge aussi les recherches échues.
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let other = OnlineAccount {
        id: AccountId::new(2).unwrap_or_else(|e| panic!("{e}")),
        address: EmailAddress::parse("bob@example.com").unwrap_or_else(|e| panic!("{e}")),
        oauth: false,
    };
    w.online
        .discover(
            &other,
            &dav_url("https://dav.example.com/"),
            &username(),
            PasswordChoice::Typed(Secret::new(PASSWORD.into())),
            at(ttl),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        w.online
            .link(w.account, &urls_of(&proposed), &fallback(), at(1))
            .await,
        Err(OnlineCalendarError::NoDiscovery)
    );
}

#[tokio::test(start_paused = true)]
async fn the_scheduler_purges_expired_searches() {
    let w = world().await;
    let ttl = norelly_domain::calendar::remote::DISCOVERY_TTL_SECONDS;
    let proposed = discover_typed(&w, "https://dav.example.com/", 0).await;
    let online = Arc::new(w.online);
    let clock = Arc::new(std::sync::atomic::AtomicI64::new(1));
    let scheduler = tokio::spawn(run_calendar_sync_scheduler(
        Arc::clone(&online),
        Arc::new(CalendarSyncControl::default()),
        {
            let clock = Arc::clone(&clock);
            move || at(clock.load(std::sync::atomic::Ordering::SeqCst))
        },
        |_, _| {},
    ));
    tokio::task::yield_now().await;
    clock.store(ttl, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(MAX_CALENDAR_SYNC_SLEEP + Duration::from_secs(1)).await;
    let purged = online
        .link(w.account, &urls_of(&proposed), &fallback(), at(1))
        .await;
    scheduler.abort();
    assert_eq!(purged, Err(OnlineCalendarError::NoDiscovery));
}

/// Traducteur toujours trop lent : chaque lecture dépasse le délai.
fn stuck_world_objects(w: &World<SlowCodec>, count: usize) {
    for n in 0..count {
        let bytes = w
            .online
            .codec
            .inner
            .encode(&[single_event(
                &format!("lent-{n}@example.com"),
                paris(day(2), 9, 0),
            )])
            .unwrap_or_else(|e| panic!("{e}"));
        model(&w.model).put(
            &format!("{HOME}lent-{n}.ics"),
            &String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}")),
        );
    }
}

async fn ignored(w: &World<SlowCodec>) -> usize {
    w.online
        .store
        .resources(w.primary.id)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .iter()
        .filter(|r| r.state == ResourceState::Ignored)
        .count()
}

#[tokio::test]
async fn a_sync_stops_reading_after_too_many_slow_objects() {
    let mut w = world_with(SlowCodec {
        inner: fake_codec(),
        delay: Duration::from_millis(300),
    })
    .await;
    w.online = w.online.with_read_timeout(Duration::from_millis(20));
    linked(&w).await;
    let budget = norelly_domain::calendar::remote::MAX_READ_TIMEOUTS_PER_SYNC;
    stuck_world_objects(&w, budget + 2);
    let report = w
        .online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    // Seules les premières lectures ont été tentées ; les autres objets
    // sont remis au passage suivant, rien n'est supprimé.
    assert_eq!(ignored(&w).await, budget);
    assert_eq!((report.pulled, report.skipped), (0, budget + 2));
    assert_eq!(remote_paths(&w, HOME).len(), budget + 2);
    w.online
        .sync(w.account, at(1))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(ignored(&w).await, budget + 2);
    assert_eq!(remote_paths(&w, HOME).len(), budget + 2);
}

/// Ressource non conforme (RFC 4791 § 4.1) portant un événement et une
/// tâche, modifiée sur le serveur avant tout changement fait ici.
const MIXED: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:mixte@example.com\r\nLAST-MODIFIED:20200101T000000Z\r\nEND:VEVENT\r\n\
    BEGIN:VTODO\r\nUID:tache@example.com\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

/// Monde dont le traducteur lit [`MIXED`] comme l'événement `event_uid`
/// accompagné d'une tâche.
async fn mixed_world(event_uid: &str) -> World {
    let mut input = norelly_domain::tasks::task::TaskInput::new("tache@example.com");
    input.title = "Pain".into();
    let task = norelly_domain::tasks::task::Task::new(
        input,
        &norelly_test_support::calendar_contracts::FakeTimeZones,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    world_with(FakeCalendarCodec::new(
        MIXED.as_bytes().to_vec(),
        DecodedCalendar {
            tasks: norelly_domain::calendar::codec::DecodedTasks {
                tasks: vec![task],
                skipped: 0,
            },
            method: None,
            objects: vec![single_event(event_uid, paris(day(2), 9, 0))],
            skipped: 0,
        },
    ))
    .await
}

/// Ressource mixte : laissée de côté par l'agenda, jamais réécrite ni
/// supprimée sur le serveur.
#[tokio::test]
async fn a_resource_that_also_holds_a_task_is_never_rewritten() {
    let w = mixed_world("mixte@example.com").await;
    linked(&w).await;
    let path = format!("{HOME}mixte.ics");
    model(&w.model).put(&path, MIXED);
    let report = w
        .online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(report.pulled, 0);
    let states: Vec<ResourceState> = w
        .online
        .store
        .resources(w.primary.id)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .iter()
        .map(|r| r.state)
        .collect();
    assert_eq!(states, [ResourceState::Ignored]);
    // Un changement local, puis une nouvelle synchronisation : la ressource
    // du serveur reste telle quelle, rien n'est supprimé.
    w.online
        .store
        .create_object(
            w.primary.id,
            &single_event("ici@example.com", paris(day(3), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .sync(w.account, at(60))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let server = model(&w.model).object(&path).map(|o| o.data.clone());
    assert_eq!(server.as_deref(), Some(MIXED));
    assert_eq!(remote_paths(&w, HOME).len(), 2);
}

/// Événement relié dont la version du serveur porte désormais aussi une
/// tâche : ni réécrite (même modifié ici depuis), ni supprimée (même
/// supprimé ici) ; l'événement d'ici est gardé.
#[tokio::test]
async fn a_linked_event_whose_server_version_gains_a_task_is_never_written() {
    let w = mixed_world("a@example.com").await;
    linked(&w).await;
    let path = format!("{HOME}a.ics");
    put_remote(&w, &path, "a@example.com", 2);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(local_uids(&w, w.primary.id).await, ["a@example.com"]);
    model(&w.model).put(&path, MIXED);
    w.online
        .store
        .replace_object(
            w.primary.id,
            &single_event("a@example.com", paris(day(5), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let server = || model(&w.model).object(&path).map(|o| o.data.clone());
    for now in [60, 120] {
        w.online
            .sync(w.account, at(now))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(server().as_deref(), Some(MIXED));
        assert_eq!(local_uids(&w, w.primary.id).await, ["a@example.com"]);
    }
    w.online
        .store
        .delete_object(w.primary.id, "a@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.online
        .sync(w.account, at(180))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(server().as_deref(), Some(MIXED));
    assert_eq!(remote_paths(&w, HOME), [path]);
}

/// Monde où l'événement `a@example.com` du serveur a été relié par une
/// version qui ne voyait pas la tâche de [`MIXED`] : le lien porte l'ETag
/// de la ressource mixte, jamais retéléchargée depuis. Rend son chemin.
async fn anterior_mixed_link(w: &World) -> String {
    linked(w).await;
    let path = format!("{HOME}a.ics");
    put_remote(w, &path, "a@example.com", 2);
    w.online
        .sync(w.account, at(0))
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(local_uids(w, w.primary.id).await, ["a@example.com"]);
    let etag = model(&w.model)
        .put(&path, MIXED)
        .and_then(|e| ETag::parse(&e))
        .unwrap_or_else(|| panic!("ETag"));
    let mut link = w
        .online
        .store
        .resources(w.primary.id)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("aucun lien"));
    link.etag = etag;
    w.online
        .store
        .save_resource(w.primary.id, &link)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    path
}

/// Lien antérieur sur une ressource mixte, événement modifié ici : la
/// ressource est relue avant d'être réécrite, et laissée telle quelle.
#[tokio::test]
async fn an_anterior_link_to_a_mixed_resource_is_not_rewritten() {
    let w = mixed_world("a@example.com").await;
    let path = anterior_mixed_link(&w).await;
    w.online
        .store
        .replace_object(
            w.primary.id,
            &single_event("a@example.com", paris(day(5), 9, 0)),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    for now in [60, 120] {
        w.online
            .sync(w.account, at(now))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        let server = model(&w.model).object(&path).map(|o| o.data.clone());
        assert_eq!(server.as_deref(), Some(MIXED));
        assert_eq!(local_uids(&w, w.primary.id).await, ["a@example.com"]);
        assert_eq!(remote_paths(&w, HOME), std::slice::from_ref(&path));
    }
}

/// Lien antérieur sur une ressource mixte, événement supprimé ici : la
/// ressource (et sa tâche) reste sur le serveur.
#[tokio::test]
async fn an_anterior_link_to_a_mixed_resource_is_not_deleted() {
    let w = mixed_world("a@example.com").await;
    let path = anterior_mixed_link(&w).await;
    w.online
        .store
        .delete_object(w.primary.id, "a@example.com")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    for now in [60, 120] {
        w.online
            .sync(w.account, at(now))
            .await
            .unwrap_or_else(|e| panic!("{e:?}"));
        let server = model(&w.model).object(&path).map(|o| o.data.clone());
        assert_eq!(server.as_deref(), Some(MIXED));
        assert_eq!(remote_paths(&w, HOME), std::slice::from_ref(&path));
    }
}
