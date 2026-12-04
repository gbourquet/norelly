use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use norelly_domain::calendar::agenda::{CalendarName, StoredCalendar};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::subscription::{REFRESH_INTERVAL_SECONDS, RETRY_INTERVAL_SECONDS};
use norelly_domain::calendar::time::Date;
use norelly_domain::credentials::Secret;
use norelly_test_support::calendar_contracts::FakeCalendarCodec;
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
use norelly_test_support::calendar_subscription_contracts::{FakeFeedFetcher, feed_url};

use super::*;

/// Faux trousseau : secrets en mémoire ; lectures, écritures ou
/// suppressions refusées sur demande.
#[derive(Debug, Default)]
struct Keyring {
    secrets: Mutex<BTreeMap<String, String>>,
    refuse_get: Mutex<bool>,
    refuse_set: Mutex<bool>,
    refuse_delete: Mutex<bool>,
    /// Écriture retenue (invite de déverrouillage sans réponse) : signale
    /// `entered`, puis attend `release`.
    held_set: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    /// Suppression retenue, comme `held_set`.
    held_delete: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    /// Erreur rendue par les suppressions (toutes, ou celle de la seule
    /// clé donnée).
    delete_failure: Mutex<Option<(SecretStoreError, Option<String>)>>,
    /// Suppressions demandées.
    delete_attempts: Mutex<usize>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keyring {
    fn link(&self, link: FeedLinkId) -> Option<String> {
        locked(&self.secrets)
            .get(SecretKey::for_calendar_feed(link).as_str())
            .cloned()
    }

    fn keys(&self) -> Vec<String> {
        locked(&self.secrets).keys().cloned().collect()
    }

    fn refuse(flag: &Mutex<bool>) -> Result<(), SecretStoreError> {
        if *locked(flag) {
            return Err(SecretStoreError::Unavailable("verrouillé".into()));
        }
        Ok(())
    }
}

impl SecretStore for Keyring {
    async fn get(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Self::refuse(&self.refuse_get)?;
        Ok(locked(&self.secrets)
            .get(key.as_str())
            .cloned()
            .map(Secret::new))
    }
    async fn set(&self, key: &SecretKey, secret: &Secret) -> Result<(), SecretStoreError> {
        let held = locked(&self.held_set).clone();
        if let Some((entered, release)) = held {
            entered.notify_one();
            release.notified().await;
        }
        Self::refuse(&self.refuse_set)?;
        locked(&self.secrets).insert(key.as_str().to_owned(), secret.expose().to_owned());
        Ok(())
    }
    async fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        *locked(&self.delete_attempts) += 1;
        let held = locked(&self.held_delete).clone();
        if let Some((entered, release)) = held {
            entered.notify_one();
            release.notified().await;
        }
        let failure = locked(&self.delete_failure).clone();
        if let Some((error, only)) = failure
            && only.is_none_or(|only| only == key.as_str())
        {
            return Err(error);
        }
        Self::refuse(&self.refuse_delete)?;
        locked(&self.secrets).remove(key.as_str());
        Ok(())
    }
}

/// Faux traducteur partagé (le décodage se fait hors du runtime async,
/// sur une copie).
#[derive(Debug, Clone)]
struct SharedCodec(Arc<FakeCalendarCodec>);

impl CalendarCodec for SharedCodec {
    fn decode(&self, bytes: &[u8]) -> Result<DecodedCalendar, CalendarCodecError> {
        self.0.decode(bytes)
    }

    fn encode(&self, objects: &[CalendarObject]) -> Result<Vec<u8>, CalendarCodecError> {
        self.0.encode(objects)
    }

    fn encode_itip(
        &self,
        method: norelly_domain::calendar::itip::Method,
        object: &CalendarObject,
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.0.encode_itip(method, object, stamp)
    }

    fn encode_resource(
        &self,
        object: &CalendarObject,
        stamp: Instant,
        agent: norelly_domain::calendar::remote::ScheduleAgent,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.0.encode_resource(object, stamp, agent)
    }

    fn encode_task(
        &self,
        task: &norelly_domain::tasks::task::Task,
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.0.encode_task(task, stamp)
    }

    fn encode_task_list(
        &self,
        name: &norelly_domain::tasks::list::TaskListName,
        tasks: &[norelly_domain::tasks::task::Task],
        stamp: Instant,
    ) -> Result<Vec<u8>, norelly_domain::calendar::codec::CalendarCodecError> {
        self.0.encode_task_list(name, tasks, stamp)
    }

    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.0.encode_calendar(name, objects, stamp)
    }
}

type Subject = Subscriptions<InMemoryCalendarStore, FakeFeedFetcher, SharedCodec, Keyring>;

const FEED: &str = "https://example.org/feries.ics?token=s3cr3t";

fn at(seconds: i64) -> Instant {
    Instant::saturating_from_unix_seconds(1_748_851_200 + seconds)
}

fn june(day: u8) -> Date {
    Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}"))
}

fn event(uid: &str) -> CalendarObject {
    single_event(uid, paris(june(2), 10, 0))
}

fn color() -> LabelColor {
    LabelColor::new(0x13, 0x8d, 0x90)
}

fn codec() -> SharedCodec {
    SharedCodec(Arc::new(FakeCalendarCodec::new(
        Vec::new(),
        DecodedCalendar {
            tasks: Default::default(),
            method: None,
            objects: Vec::new(),
            skipped: 0,
        },
    )))
}

fn subject() -> Subject {
    Subscriptions::new(
        InMemoryCalendarStore::default(),
        FakeFeedFetcher::default(),
        codec(),
        Keyring::default(),
    )
}

/// Publie, à `target` (chemin et requête), un flux des objets `uids`.
fn publish(s: &Subject, target: &str, uids: &[&str], etag: Option<&str>) {
    let objects: Vec<CalendarObject> = uids.iter().map(|uid| event(uid)).collect();
    let bytes = s.codec.encode(&objects).unwrap_or_else(|e| panic!("{e}"));
    let body = String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}"));
    publish_raw(s, target, &body, etag);
}

fn publish_raw(s: &Subject, target: &str, body: &str, etag: Option<&str>) {
    s.fetcher
        .model()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .publish(target, body, etag, None);
}

async fn uids(s: &Subject, calendar: CalendarId) -> Vec<String> {
    let mut found = Vec::new();
    for uid in ["a", "b", "c"] {
        if s.store
            .object(calendar, uid)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .is_some()
        {
            found.push(uid.to_owned());
        }
    }
    found
}

async fn subscription(s: &Subject, calendar: CalendarId) -> Subscription {
    s.store
        .subscriptions()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|sub| sub.calendar == calendar)
        .unwrap_or_else(|| panic!("abonnement absent"))
}

/// Identifiant du lien de l'agenda abonné `calendar`.
async fn link_of(s: &Subject, calendar: CalendarId) -> FeedLinkId {
    subscription(s, calendar).await.link
}

async fn calendars(s: &Subject) -> Vec<StoredCalendar> {
    s.store
        .calendars()
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|summary| summary.stored)
        .collect()
}

async fn subscribe(s: &Subject, name: &str) -> Result<StoredCalendar, SubscriptionFailure> {
    s.subscribe(feed_url(FEED), name, color(), at(0)).await
}

#[tokio::test]
async fn subscribing_reads_the_feed_into_a_new_local_calendar() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "b"], Some("\"1\""));
    let stored = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(stored.calendar.name.as_str(), "Fériés");
    assert_eq!(stored.calendar.owner, CalendarOwner::ThisComputer);
    assert_eq!(stored.calendar.color, color());
    assert!(stored.calendar.visible);
    assert!(!stored.primary);
    assert_eq!(uids(&s, stored.id).await, ["a", "b"]);
    let sub = subscription(&s, stored.id).await;
    assert_eq!(&sub.origin, feed_url(FEED).origin());
    assert_eq!(sub.validators.etag(), Some("\"1\""));
    assert_eq!(sub.last_success, Some(at(0)));
    assert_eq!(sub.failure, None);
    // Le lien complet, jeton compris, est rangé au trousseau.
    assert_eq!(s.links.link(sub.link).as_deref(), Some(FEED));
    assert_eq!(
        s.links.keys(),
        vec![format!("calendar-feed-link:{}", sub.link.get())]
    );
}

#[tokio::test]
async fn without_the_keyring_nothing_is_subscribed() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    *locked(&s.links.refuse_set) = true;
    assert!(matches!(
        subscribe(&s, "Fériés").await,
        Err(SubscriptionFailure::Keyring(SecretStoreError::Unavailable(
            _
        )))
    ));
    assert_eq!(calendars(&s).await, vec![]);
    assert_eq!(s.store.subscriptions().await, Ok(vec![]));
    // Le lien a pu être rangé malgré l'erreur : il reste à effacer.
    let attempted = s
        .store
        .forgotten_feed_links()
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(attempted.len(), 1);
    *locked(&s.links.refuse_set) = false;
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("réessai impossible : {e}"))
        .id;
    let link = link_of(&s, id).await;
    assert!(!attempted.contains(&link), "lien repris");
    assert_eq!(s.forget_links().await, Ok(1));
    assert_eq!(s.links.link(link).as_deref(), Some(FEED));
}

#[tokio::test]
async fn a_refresh_reads_the_link_from_the_keyring() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let asked = s.fetcher.fetched().len();

    // Trousseau verrouillé : échec gardé, rien n'est demandé au serveur.
    *locked(&s.links.refuse_get) = true;
    assert!(matches!(
        s.refresh(id, at(10)).await,
        Err(SubscriptionFailure::Keyring(_))
    ));
    assert_eq!(
        subscription(&s, id).await.failure,
        Some(FeedFailure::LinkUnavailable)
    );
    *locked(&s.links.refuse_get) = false;

    // Lien disparu du trousseau : même chose.
    locked(&s.links.secrets).clear();
    assert_eq!(
        s.refresh(id, at(20)).await,
        Err(SubscriptionFailure::LinkUnavailable)
    );
    let sub = subscription(&s, id).await;
    assert_eq!(sub.failure, Some(FeedFailure::LinkUnavailable));
    assert_eq!(sub.last_attempt, Some(at(20)));
    assert_eq!(s.fetcher.fetched().len(), asked);
    assert_eq!(uids(&s, id).await, ["a"], "dernière version gardée");

    // Lien illisible : même chose.
    let key = SecretKey::for_calendar_feed(link_of(&s, id).await);
    locked(&s.links.secrets).insert(
        key.as_str().to_owned(),
        "http://example.org/clair.ics".into(),
    );
    assert_eq!(
        s.refresh(id, at(30)).await,
        Err(SubscriptionFailure::LinkUnavailable)
    );
    assert_eq!(s.fetcher.fetched().len(), asked);
}

/// Stockage qui ne voit pas les abonnements des autres demandes (deux
/// abonnements simultanés au même lien).
struct Racing(InMemoryCalendarStore);

impl CalendarStore for Racing {
    fn create_calendar(
        &self,
        calendar: &Calendar,
        primary: bool,
    ) -> impl Future<Output = Result<StoredCalendar, CalendarStoreError>> + Send {
        self.0.create_calendar(calendar, primary)
    }
    fn rename_calendar(
        &self,
        id: CalendarId,
        name: &CalendarName,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.rename_calendar(id, name)
    }
    fn set_calendar_color(
        &self,
        id: CalendarId,
        color: LabelColor,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.set_calendar_color(id, color)
    }
    fn set_calendar_visible(
        &self,
        id: CalendarId,
        visible: bool,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.set_calendar_visible(id, visible)
    }
    fn delete_calendar(
        &self,
        id: CalendarId,
    ) -> impl Future<Output = Result<usize, CalendarStoreError>> + Send {
        self.0.delete_calendar(id)
    }
    fn create_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.create_object(calendar, object)
    }
    fn replace_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.replace_object(calendar, object)
    }
    fn delete_object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> impl Future<Output = Result<bool, CalendarStoreError>> + Send {
        self.0.delete_object(calendar, uid)
    }
    fn import_objects(
        &self,
        calendar: CalendarId,
        create: &[CalendarObject],
        replace: &[CalendarObject],
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.import_objects(calendar, create, replace)
    }
}

impl CalendarSubscriptionStore for Racing {
    fn create_subscription(
        &self,
        calendar: &Calendar,
        url: &FeedUrl,
    ) -> impl Future<Output = Result<(StoredCalendar, FeedLinkId), CalendarStoreError>> + Send {
        self.0.create_subscription(calendar, url)
    }
    async fn is_subscribed_to(&self, _: &FeedUrl) -> Result<bool, StoreError> {
        Ok(false)
    }
    fn subscriptions(&self) -> impl Future<Output = Result<Vec<Subscription>, StoreError>> + Send {
        self.0.subscriptions()
    }
    fn forgotten_feed_links(
        &self,
    ) -> impl Future<Output = Result<Vec<FeedLinkId>, StoreError>> + Send {
        self.0.forgotten_feed_links()
    }
    fn feed_link_forgotten(
        &self,
        link: FeedLinkId,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        self.0.feed_link_forgotten(link)
    }
    fn replace_feed(
        &self,
        calendar: CalendarId,
        objects: &[CalendarObject],
        validators: &FeedValidators,
        at: Instant,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.replace_feed(calendar, objects, validators, at)
    }
    fn record_feed_unchanged(
        &self,
        calendar: CalendarId,
        at: Instant,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.record_feed_unchanged(calendar, at)
    }
    fn record_feed_failure(
        &self,
        calendar: CalendarId,
        failure: FeedFailure,
        at: Instant,
    ) -> impl Future<Output = Result<(), CalendarStoreError>> + Send {
        self.0.record_feed_failure(calendar, failure, at)
    }
}

impl CalendarQuery for Racing {
    fn calendars(
        &self,
    ) -> impl Future<Output = Result<Vec<norelly_domain::ports::CalendarSummary>, StoreError>> + Send
    {
        self.0.calendars()
    }
    fn objects_in(
        &self,
        range: norelly_domain::calendar::expansion::ExpansionRange,
    ) -> impl Future<Output = Result<Vec<norelly_domain::ports::CalendarEntry>, StoreError>> + Send
    {
        self.0.objects_in(range)
    }
    fn entries_with_uids(
        &self,
        uids: &[String],
    ) -> impl Future<Output = Result<Vec<norelly_domain::ports::CalendarEntry>, StoreError>> + Send
    {
        self.0.entries_with_uids(uids)
    }
    fn account_object(
        &self,
        account: norelly_domain::account::AccountId,
        uid: &str,
    ) -> impl Future<Output = Result<Option<norelly_domain::ports::CalendarEntry>, StoreError>> + Send
    {
        self.0.account_object(account, uid)
    }
    fn object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> impl Future<Output = Result<Option<CalendarObject>, StoreError>> + Send {
        self.0.object(calendar, uid)
    }
    fn calendar_objects(
        &self,
        calendar: CalendarId,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<CalendarObject>, StoreError>> + Send {
        self.0.calendar_objects(calendar, limit)
    }
}

#[tokio::test]
async fn two_simultaneous_subscriptions_to_one_link_make_one_calendar() {
    let s = Subscriptions::new(
        Racing(InMemoryCalendarStore::default()),
        FakeFeedFetcher::default(),
        codec(),
        Keyring::default(),
    );
    let body = String::from_utf8(
        s.codec
            .encode(&[event("a")])
            .unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    s.fetcher
        .model()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .publish("/feries.ics?token=s3cr3t", &body, None, None);
    let first = s.subscribe(feed_url(FEED), "Fériés", color(), at(0)).await;
    assert!(first.is_ok(), "{first:?}");
    assert_eq!(
        s.subscribe(feed_url(FEED), "Autre", color(), at(0)).await,
        Err(SubscriptionFailure::Subscription(
            SubscriptionError::AlreadySubscribed
        ))
    );
    assert_eq!(s.store.0.calendars().await.map(|c| c.len()), Ok(1));
}

#[tokio::test]
async fn without_a_name_the_feed_host_names_the_calendar() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    let stored = subscribe(&s, "  ").await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(stored.calendar.name.as_str(), "example.org");
}

#[tokio::test]
async fn a_feed_that_cannot_be_read_creates_nothing() {
    let s = subject();
    assert_eq!(
        subscribe(&s, "Fériés").await,
        Err(SubscriptionFailure::Feed(FeedError::NotFound))
    );
    publish_raw(&s, "/feries.ics?token=s3cr3t", "pas un agenda", None);
    assert_eq!(
        subscribe(&s, "Fériés").await,
        Err(SubscriptionFailure::Codec(CalendarCodecError::NotICalendar))
    );
    assert_eq!(calendars(&s).await, vec![]);
    assert_eq!(s.store.subscriptions().await, Ok(vec![]));
}

#[tokio::test]
async fn a_link_is_subscribed_once_and_names_stay_unique() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    publish(&s, "/autre.ics", &["b"], None);
    subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        s.subscribe(
            feed_url("webcal://example.org/feries.ics?token=s3cr3t"),
            "Autre nom",
            color(),
            at(0)
        )
        .await,
        Err(SubscriptionFailure::Subscription(
            SubscriptionError::AlreadySubscribed
        ))
    );
    assert_eq!(
        s.subscribe(
            feed_url("https://example.org/autre.ics"),
            "FÉRIÉS",
            color(),
            at(0)
        )
        .await,
        Err(SubscriptionFailure::Calendar(CalendarError::NameTaken))
    );
    assert_eq!(calendars(&s).await.len(), 1);
    // Rien n'a été demandé au serveur pour un abonnement refusé d'office.
    assert_eq!(s.fetcher.fetched().len(), 1);
}

#[tokio::test]
async fn refreshing_replaces_the_content_or_keeps_it_when_unchanged() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "b"], Some("\"1\""));
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;

    // Inchangé : l'ETag est renvoyée, rien n'est réécrit.
    assert_eq!(s.refresh(id, at(10)).await, Ok(RefreshOutcome::Unchanged));
    let sent = s.fetcher.fetched();
    assert_eq!(sent.last().and_then(|(_, v)| v.etag()), Some("\"1\""));
    assert_eq!(subscription(&s, id).await.last_success, Some(at(10)));

    // Changé : b disparaît, c arrive.
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "c"], Some("\"2\""));
    assert_eq!(s.refresh(id, at(20)).await, Ok(RefreshOutcome::Updated));
    assert_eq!(uids(&s, id).await, ["a", "c"]);
    assert_eq!(subscription(&s, id).await.validators.etag(), Some("\"2\""));
}

#[tokio::test]
async fn a_failed_refresh_keeps_the_last_version() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "b"], Some("\"1\""));
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    s.fetcher.fail_next(FeedError::Network("coupé".into()));
    assert_eq!(
        s.refresh(id, at(10)).await,
        Err(SubscriptionFailure::Feed(FeedError::Network(
            "coupé".into()
        )))
    );
    let sub = subscription(&s, id).await;
    assert_eq!(sub.failure, Some(FeedFailure::Unreachable));
    assert_eq!(sub.last_attempt, Some(at(10)));
    assert_eq!(sub.last_success, Some(at(0)));
    assert_eq!(uids(&s, id).await, ["a", "b"]);

    // Contenu illisible : même chose, cause gardée.
    publish_raw(
        &s,
        "/feries.ics?token=s3cr3t",
        "page d'erreur",
        Some("\"2\""),
    );
    assert_eq!(
        s.refresh(id, at(20)).await,
        Err(SubscriptionFailure::Codec(CalendarCodecError::NotICalendar))
    );
    let sub = subscription(&s, id).await;
    assert_eq!(sub.failure, Some(FeedFailure::NotICalendar));
    assert_eq!(sub.validators.etag(), Some("\"1\""), "validateurs gardés");
    assert_eq!(uids(&s, id).await, ["a", "b"]);
}

#[tokio::test]
async fn only_subscribed_calendars_refresh_or_unsubscribe() {
    let s = subject();
    let local = s
        .store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Perso").unwrap_or_else(|e| panic!("{e}")),
                color: color(),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let not_subscribed = Err(SubscriptionFailure::Store(
        CalendarStoreError::NotSubscribed,
    ));
    assert_eq!(s.refresh(local.id, at(0)).await, not_subscribed);
    assert_eq!(
        s.unsubscribe(local.id).await,
        Err(SubscriptionFailure::Store(
            CalendarStoreError::NotSubscribed
        ))
    );
    assert_eq!(calendars(&s).await, vec![local]);
}

#[tokio::test]
async fn unsubscribing_removes_the_calendar_and_its_events() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "b"], None);
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let link = link_of(&s, id).await;
    assert_eq!(s.unsubscribe(id).await, Ok(2));
    assert_eq!(calendars(&s).await, vec![]);
    assert_eq!(s.store.subscriptions().await, Ok(vec![]));
    // Son lien reste à effacer, par l'effacement lancé ensuite.
    assert_eq!(s.store.forgotten_feed_links().await, Ok(vec![link]));
    assert_eq!(s.forget_links().await, Ok(1));
    assert_eq!(s.links.keys(), Vec::<String>::new());
    assert_eq!(s.store.forgotten_feed_links().await, Ok(vec![]));
}

#[tokio::test]
async fn deleting_a_subscribed_calendar_erases_its_link_now_or_later() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    publish(&s, "/matchs.ics", &["b"], None);
    let holidays = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let games = s
        .subscribe(
            feed_url("https://example.org/matchs.ics"),
            "Matchs",
            color(),
            at(0),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let (holidays_link, games_link) = (link_of(&s, holidays).await, link_of(&s, games).await);
    // Suppression ordinaire de l'agenda, hors du désabonnement.
    s.store
        .delete_calendar(holidays)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.forget_links().await, Ok(1));
    assert_eq!(s.links.link(holidays_link), None);
    assert_eq!(
        s.links.link(games_link).as_deref(),
        Some("https://example.org/matchs.ics"),
        "lien d'un autre abonnement gardé"
    );

    // Trousseau indisponible : le lien reste à effacer, au plus tard au
    // prochain démarrage.
    *locked(&s.links.refuse_delete) = true;
    assert_eq!(s.unsubscribe(games).await, Ok(1));
    assert!(matches!(
        s.forget_links().await,
        Err(SubscriptionFailure::Keyring(_))
    ));
    assert_eq!(calendars(&s).await, vec![], "désabonné malgré tout");
    assert_eq!(s.store.forgotten_feed_links().await, Ok(vec![games_link]));
    *locked(&s.links.refuse_delete) = false;
    assert_eq!(s.forget_links().await, Ok(1));
    assert_eq!(s.links.keys(), Vec::<String>::new());
    assert_eq!(s.store.forgotten_feed_links().await, Ok(vec![]));
}

#[tokio::test]
async fn only_due_subscriptions_are_refreshed() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    publish(&s, "/matchs.ics", &["b"], None);
    let holidays = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let games = s
        .subscribe(
            feed_url("https://example.org/matchs.ics"),
            "Matchs",
            color(),
            at(100),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    // Rien de dû avant l'échéance.
    assert_eq!(s.refresh_due(at(150)).await, Ok(vec![]));
    assert_eq!(
        s.next_wake(at(150)).await,
        Ok(Some(at(REFRESH_INTERVAL_SECONDS)))
    );
    // Le premier seulement, à son échéance ; en échec, réessayé plus tôt.
    s.fetcher.fail_next(FeedError::Timeout);
    let done = s
        .refresh_due(at(REFRESH_INTERVAL_SECONDS))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        done,
        vec![(holidays, Err(SubscriptionFailure::Feed(FeedError::Timeout)))]
    );
    assert_eq!(
        s.next_wake(at(REFRESH_INTERVAL_SECONDS)).await,
        Ok(Some(at(100 + REFRESH_INTERVAL_SECONDS)))
    );
    let retry = REFRESH_INTERVAL_SECONDS + RETRY_INTERVAL_SECONDS;
    let done = s
        .refresh_due(at(retry))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        done,
        vec![
            (holidays, Ok(RefreshOutcome::Updated)),
            (games, Ok(RefreshOutcome::Updated))
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_scheduler_refreshes_due_subscriptions_and_reports_updates() {
    let s = subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "b"], None);
    // Un agenda abonné supprimé avant un arrêt : son lien reste au
    // trousseau jusqu'au démarrage suivant.
    publish(&s, "/matchs.ics", &["c"], None);
    let gone = s
        .subscribe(
            feed_url("https://example.org/matchs.ics"),
            "Matchs",
            color(),
            at(0),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let (gone_link, kept_link) = (link_of(&s, gone).await, link_of(&s, id).await);
    s.store
        .delete_calendar(gone)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(s.links.link(gone_link).is_some());
    let subscriptions = Arc::new(s);
    let control = Arc::new(SubscriptionControl::default());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(run_subscription_scheduler(
        Arc::clone(&subscriptions),
        Arc::clone(&control),
        || at(REFRESH_INTERVAL_SECONDS),
        move |updated| {
            let _ = tx.send(updated);
        },
    ));
    let updated = rx.recv().await;
    // Le ménage se fait dans une tâche à part : attendu, sans fin.
    let mut erased = false;
    for _ in 0..100 {
        if subscriptions.links.link(gone_link).is_none() {
            erased = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    task.abort();
    assert_eq!(updated, Some(vec![id]));
    assert_eq!(uids(&subscriptions, id).await, ["a", "b"]);
    assert!(erased, "ménage au démarrage");
    assert!(subscriptions.links.link(kept_link).is_some());
}

/// Abonnements sur un stockage qui reprend les identifiants d'agenda
/// (comme SQLite).
fn reusing_subject() -> Subject {
    Subscriptions::new(
        InMemoryCalendarStore::reusing_ids(),
        FakeFeedFetcher::default(),
        codec(),
        Keyring::default(),
    )
}

#[tokio::test]
async fn a_failed_subscription_on_a_reused_id_leaves_no_old_link_behind() {
    let s = reusing_subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    publish(&s, "/matchs.ics", &["b"], None);
    let old = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    // Agenda supprimé sans que son lien soit encore effacé.
    s.store
        .delete_calendar(old)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // Nouvel abonnement sur le même identifiant, trousseau qui refuse le
    // nouveau lien.
    *locked(&s.links.refuse_set) = true;
    assert!(
        s.subscribe(
            feed_url("https://example.org/matchs.ics"),
            "Matchs",
            color(),
            at(0),
        )
        .await
        .is_err()
    );
    *locked(&s.links.refuse_set) = false;
    let _ = s.forget_links().await;
    assert_eq!(
        s.links.keys(),
        Vec::<String>::new(),
        "ancien lien resté au trousseau"
    );
}

#[tokio::test]
async fn a_subscription_interrupted_before_its_link_never_reads_an_old_link() {
    let s = reusing_subject();
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    publish(&s, "/matchs.ics", &["b"], None);
    let old = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    s.store
        .delete_calendar(old)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // Arrêt de l'application entre l'enregistrement de l'abonnement et le
    // rangement de son lien : seule la ligne existe.
    let created = s
        .store
        .create_subscription(
            &Calendar {
                name: CalendarName::new("Matchs").unwrap_or_else(|e| panic!("{e}")),
                color: color(),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            &feed_url("https://example.org/matchs.ics"),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .0;
    let asked = s.fetcher.fetched().len();
    assert_eq!(
        s.refresh(created.id, at(10)).await,
        Err(SubscriptionFailure::LinkUnavailable),
        "l'ancien lien a été relu"
    );
    assert_eq!(s.fetcher.fetched().len(), asked, "ancien flux demandé");
}

#[tokio::test]
async fn erasing_old_links_never_waits_for_a_subscription_held_by_the_keyring() {
    let s = Arc::new(subject());
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    publish(&s, "/matchs.ics", &["b"], None);
    let old = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    let old_link = link_of(&s, old).await;
    s.store
        .delete_calendar(old)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // Un abonnement attend que le trousseau soit déverrouillé.
    let (entered, release) = (
        Arc::new(tokio::sync::Notify::new()),
        Arc::new(tokio::sync::Notify::new()),
    );
    *locked(&s.links.held_set) = Some((Arc::clone(&entered), Arc::clone(&release)));
    let pending = tokio::spawn({
        let s = Arc::clone(&s);
        async move {
            s.subscribe(
                feed_url("https://example.org/matchs.ics"),
                "Matchs",
                color(),
                at(0),
            )
            .await
        }
    });
    entered.notified().await;
    // L'effacement lancé après une suppression n'attend pas cette invite.
    let forgotten = tokio::time::timeout(std::time::Duration::from_secs(5), s.forget_links()).await;
    assert_eq!(forgotten, Ok(Ok(1)), "effacement bloqué par l'abonnement");
    assert_eq!(s.links.link(old_link), None);
    *locked(&s.links.held_set) = None;
    release.notify_one();
    let created = pending
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        s.links.link(link_of(&s, created.id).await).as_deref(),
        Some("https://example.org/matchs.ics"),
        "lien du nouvel abonnement effacé"
    );
}

/// Abonne puis supprime un agenda par nom de `names` : autant de liens
/// à effacer, rendus dans l'ordre.
async fn forgotten_links(s: &Subject, names: &[&str]) -> Vec<FeedLinkId> {
    let mut links = Vec::new();
    for name in names {
        publish(s, &format!("/{name}.ics"), &["a"], None);
        let id = s
            .subscribe(
                feed_url(&format!("https://example.org/{name}.ics")),
                name,
                color(),
                at(0),
            )
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .id;
        links.push(link_of(s, id).await);
        s.store
            .delete_calendar(id)
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }
    links
}

/// Retient les suppressions du faux trousseau : rend (entrée, libération).
fn hold_deletes(s: &Subject) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
    let (entered, release) = (
        Arc::new(tokio::sync::Notify::new()),
        Arc::new(tokio::sync::Notify::new()),
    );
    *locked(&s.links.held_delete) = Some((Arc::clone(&entered), Arc::clone(&release)));
    (entered, release)
}

/// Trousseau verrouillé (invite refusée) ou indisponible : l'effacement
/// s'arrête au premier refus, qui vaut pour tous les liens, au lieu de
/// rouvrir une invite par lien ; tous restent à effacer.
#[tokio::test]
async fn a_locked_keyring_is_asked_once_for_all_links() {
    for error in [
        SecretStoreError::AccessDenied("refusé".into()),
        SecretStoreError::Unavailable("absent".into()),
    ] {
        let s = subject();
        let links = forgotten_links(&s, &["un", "deux", "trois", "quatre", "cinq"]).await;
        *locked(&s.links.delete_failure) = Some((error.clone(), None));
        assert_eq!(
            s.forget_links().await,
            Err(SubscriptionFailure::Keyring(error.clone()))
        );
        assert_eq!(*locked(&s.links.delete_attempts), 1, "{error}");
        assert_eq!(s.store.forgotten_feed_links().await.map(|l| l.len()), Ok(5));
        // Le trousseau revenu, tous sont effacés.
        *locked(&s.links.delete_failure) = None;
        assert_eq!(s.forget_links().await, Ok(5));
        for link in links {
            assert_eq!(s.links.link(link), None);
        }
    }
}

/// Une erreur propre à une clé n'empêche pas d'effacer les autres liens :
/// la première erreur est rendue, le lien en cause reste à effacer.
#[tokio::test]
async fn a_broken_key_does_not_hold_back_the_other_links() {
    let s = subject();
    let links = forgotten_links(&s, &["un", "deux", "trois", "quatre", "cinq"]).await;
    let broken = links[1];
    let key = SecretKey::for_calendar_feed(broken).as_str().to_owned();
    let error = SecretStoreError::Backend("clé abîmée".into());
    *locked(&s.links.delete_failure) = Some((error.clone(), Some(key)));
    assert_eq!(
        s.forget_links().await,
        Err(SubscriptionFailure::Keyring(error))
    );
    assert_eq!(*locked(&s.links.delete_attempts), 5);
    assert_eq!(s.store.forgotten_feed_links().await, Ok(vec![broken]));
    assert_eq!(s.links.keys().len(), 1);
}

/// Les demandes d'effacement arrivées pendant une passe ne l'attendent
/// pas : elles sont fusionnées en une seule passe de plus, faite par
/// l'effacement en cours, qui efface aussi le lien apparu entre-temps.
#[tokio::test]
async fn requests_during_an_erasure_are_merged_into_one_more_pass() {
    let s = Arc::new(subject());
    let first = forgotten_links(&s, &["un"]).await;
    let (entered, release) = hold_deletes(&s);
    let running = tokio::spawn({
        let s = Arc::clone(&s);
        async move { s.forget_links().await }
    });
    entered.notified().await;
    // Pendant l'invite : un autre agenda abonné supprimé, trois demandes.
    let second = forgotten_links(&s, &["deux"]).await;
    for _ in 0..3 {
        assert_eq!(
            tokio::time::timeout(std::time::Duration::from_secs(5), s.forget_links()).await,
            Ok(Ok(0)),
            "demande retenue par l'effacement en cours"
        );
    }
    *locked(&s.links.held_delete) = None;
    release.notify_one();
    assert_eq!(running.await.unwrap_or_else(|e| panic!("{e}")), Ok(2));
    assert_eq!(*locked(&s.links.delete_attempts), 2, "passes rejouées");
    assert_eq!(s.links.link(first[0]), None);
    assert_eq!(s.links.link(second[0]), None);
    assert_eq!(s.store.forgotten_feed_links().await, Ok(vec![]));
}

/// Une invite du trousseau laissée ouverte au démarrage (effacement des
/// anciens liens) ne retient pas les rafraîchissements dus.
#[tokio::test]
async fn a_keyring_prompt_at_startup_does_not_hold_back_refreshes() {
    let s = subject();
    forgotten_links(&s, &["vieux"]).await;
    publish(&s, "/feries.ics?token=s3cr3t", &["a"], None);
    let id = subscribe(&s, "Fériés")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .id;
    publish(&s, "/feries.ics?token=s3cr3t", &["a", "b"], None);
    let (entered, release) = hold_deletes(&s);
    let subscriptions = Arc::new(s);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(run_subscription_scheduler(
        Arc::clone(&subscriptions),
        Arc::new(SubscriptionControl::default()),
        || at(REFRESH_INTERVAL_SECONDS),
        move |updated| {
            let _ = tx.send(updated);
        },
    ));
    let updated = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv()).await;
    entered.notified().await;
    task.abort();
    release.notify_one();
    assert_eq!(updated, Ok(Some(vec![id])), "rafraîchissement retenu");
}

/// Après un abonnement raté par une erreur du trousseau propre à son lien,
/// l'effacement est relancé (le lien a pu être rangé en partie) ; pas
/// quand le trousseau est verrouillé ou indisponible (une nouvelle invite
/// s'ouvrirait), ni pour un autre échec.
#[test]
fn a_failed_subscription_relaunches_the_erasure_unless_the_keyring_is_locked() {
    let keyring = SubscriptionFailure::Keyring;
    assert!(keyring(SecretStoreError::Backend("x".into())).relaunches_forgetting());
    assert!(!keyring(SecretStoreError::AccessDenied("x".into())).relaunches_forgetting());
    assert!(!keyring(SecretStoreError::Unavailable("x".into())).relaunches_forgetting());
    assert!(!SubscriptionFailure::Feed(FeedError::Timeout).relaunches_forgetting());
    assert!(!SubscriptionFailure::LinkUnavailable.relaunches_forgetting());
}

/// Sans trousseau du système, les liens restent à effacer : l'avertissement
/// n'est journalisé qu'une fois par session ; les autres échecs, chaque
/// fois.
#[test]
fn an_unavailable_keyring_is_reported_once_per_session() {
    let s = subject();
    let unavailable = SubscriptionFailure::Keyring(SecretStoreError::Unavailable("x".into()));
    let denied = SubscriptionFailure::Keyring(SecretStoreError::AccessDenied("x".into()));
    assert!(s.worth_reporting(&unavailable));
    assert!(!s.worth_reporting(&unavailable));
    assert!(s.worth_reporting(&denied));
    assert!(s.worth_reporting(&denied));
}
