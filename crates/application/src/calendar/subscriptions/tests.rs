use std::sync::PoisonError;

use norelly_domain::calendar::agenda::{CalendarName, StoredCalendar};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::subscription::{REFRESH_INTERVAL_SECONDS, RETRY_INTERVAL_SECONDS};
use norelly_domain::calendar::time::Date;
use norelly_test_support::calendar_contracts::FakeCalendarCodec;
use norelly_test_support::calendar_store_contracts::{InMemoryCalendarStore, paris, single_event};
use norelly_test_support::calendar_subscription_contracts::{FakeFeedFetcher, feed_url};

use super::*;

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

    fn encode_calendar(
        &self,
        name: &CalendarName,
        objects: &[CalendarObject],
        stamp: Instant,
    ) -> Result<Vec<u8>, CalendarCodecError> {
        self.0.encode_calendar(name, objects, stamp)
    }
}

type Subject = Subscriptions<InMemoryCalendarStore, FakeFeedFetcher, SharedCodec>;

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

fn subject() -> Subject {
    Subscriptions {
        store: InMemoryCalendarStore::default(),
        fetcher: FakeFeedFetcher::default(),
        codec: SharedCodec(Arc::new(FakeCalendarCodec::new(
            Vec::new(),
            DecodedCalendar {
                method: None,
                objects: Vec::new(),
                skipped: 0,
            },
        ))),
    }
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
    assert_eq!(sub.url, feed_url(FEED));
    assert_eq!(sub.validators.etag(), Some("\"1\""));
    assert_eq!(sub.last_success, Some(at(0)));
    assert_eq!(sub.failure, None);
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
    assert_eq!(s.unsubscribe(id).await, Ok(2));
    assert_eq!(calendars(&s).await, vec![]);
    assert_eq!(s.store.subscriptions().await, Ok(vec![]));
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
    task.abort();
    assert_eq!(updated, Some(vec![id]));
    assert_eq!(uids(&subscriptions, id).await, ["a", "b"]);
}
