use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::subscription::FeedValidators;
use norelly_domain::calendar::time::Instant;
use norelly_test_support::calendar_store_contracts::{paris, single_event};

use super::*;
use crate::calendar::events::failure as event_failure;
use crate::calendar::list_calendars;
use crate::test_app::{TestApp, test_app};
use norelly_application::calendar::events::EventFailure;

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

const SECRET_LINK: &str = "webcal://example.org/prive-s3cr3t/basic.ics?token=s3cr3t";

/// Agenda abonné à `SECRET_LINK`, rafraîchi une fois avec un événement,
/// son lien rangé au trousseau (en mémoire, propre à `t`).
async fn subscribed(t: &TestApp) -> CalendarId {
    subscribed_with_link(t).await.0
}

async fn subscribed_with_link(
    t: &TestApp,
) -> (
    CalendarId,
    norelly_domain::calendar::subscription::FeedLinkId,
) {
    use norelly_domain::ports::{SecretKey, SecretStore};
    let store = &t.state().calendar.store;
    let url = FeedUrl::parse(SECRET_LINK).unwrap_or_else(|e| panic!("{e}"));
    let (stored, link) = store
        .create_subscription(
            &Calendar {
                name: CalendarName::new("Fériés").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x13, 0x8d, 0x90),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            &url,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let day =
        norelly_domain::calendar::time::Date::new(2025, 6, 2).unwrap_or_else(|e| panic!("{e}"));
    store
        .replace_feed(
            stored.id,
            &[single_event("feed@", paris(day, 10, 0))],
            &FeedValidators::default(),
            Instant::saturating_from_unix_seconds(1_748_851_200),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    t.state()
        .secrets
        .set(&SecretKey::for_calendar_feed(link), &url.expose())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    (stored.id, link)
}

/// Lien encore au trousseau de `t`.
async fn stored_link(
    t: &TestApp,
    link: norelly_domain::calendar::subscription::FeedLinkId,
) -> Option<String> {
    use norelly_domain::ports::{SecretKey, SecretStore};
    t.state()
        .secrets
        .get(&SecretKey::for_calendar_feed(link))
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .map(|s| s.expose().to_owned())
}

/// Attend (5 s au plus) que le lien `link` ait quitté le trousseau de `t`.
async fn link_erased(
    t: &TestApp,
    link: norelly_domain::calendar::subscription::FeedLinkId,
) -> bool {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while stored_link(t, link).await.is_some() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .is_ok()
}

/// Se désabonner ou supprimer l'agenda répond sans attendre le trousseau ;
/// le lien en est effacé ensuite, en tâche de fond.
#[tokio::test]
async fn unsubscribing_or_deleting_erases_the_link_afterwards() {
    let t = test_app().await;
    let (id, link) = subscribed_with_link(&t).await;
    assert!(stored_link(&t, link).await.is_some());
    let raw = u32::try_from(id.get()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(unsubscribe_calendar(t.state(), raw).await.ok(), Some(1));
    assert!(link_erased(&t, link).await, "lien resté au trousseau");

    let (id, link) = subscribed_with_link(&t).await;
    let raw = u32::try_from(id.get()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        crate::calendar::delete_calendar(t.state(), raw).await.ok(),
        Some(1)
    );
    assert!(link_erased(&t, link).await, "lien resté au trousseau");
}

#[tokio::test]
async fn links_and_colors_are_revalidated_before_any_request() {
    let t = test_app().await;
    for bad in [
        "",
        "http://example.org/f.ics",
        "https://moi:mdp@example.org/f.ics",
    ] {
        assert_eq!(
            code(subscribe_calendar(t.state(), bad.into(), String::new(), "#3366cc".into()).await),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarFeedUrl)),
            "{bad}"
        );
    }
    assert_eq!(
        code(
            subscribe_calendar(
                t.state(),
                "webcal://example.org/f.ics".into(),
                String::new(),
                "bleu".into()
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::CalendarColor))
    );
}

#[tokio::test]
async fn the_list_shows_the_subscription_without_its_link() {
    let t = test_app().await;
    let id = subscribed(&t).await;
    t.state()
        .calendar
        .store
        .record_feed_failure(
            id,
            FeedFailure::Unreachable,
            Instant::saturating_from_unix_seconds(1_748_851_300),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let listed = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    let dto = listed
        .iter()
        .find(|c| i64::from(c.id) == id.get())
        .unwrap_or_else(|| panic!("agenda abonné absent"));
    assert_eq!(
        dto.subscription,
        Some(CalendarSubscriptionDto {
            host: "example.org".into(),
            last_success: Some("2025-06-02T08:00:00".into()),
            failure: Some(CalendarFeedFailureDto::Unreachable),
        })
    );
    assert!(dto.read_only, "agenda abonné en lecture seule");
    let json = serde_json::to_string(&listed).unwrap_or_else(|e| panic!("{e}"));
    assert!(!json.contains("s3cr3t"), "{json}");
}

#[tokio::test]
async fn only_a_subscription_refreshes_or_unsubscribes() {
    let t = test_app().await;
    assert_eq!(
        code(refresh_calendar_subscription(t.state(), 999).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Calendar))
    );
    assert_eq!(
        code(unsubscribe_calendar(t.state(), 999).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Calendar))
    );
    let id = subscribed(&t).await;
    let raw = u32::try_from(id.get()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(unsubscribe_calendar(t.state(), raw).await.ok(), Some(1));
    let listed = list_calendars(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(listed.iter().all(|c| c.id != raw));
}

#[test]
fn failures_become_codes_without_the_link() {
    let cases = [
        (
            SubscriptionFailure::Feed(FeedError::Certificate("expiré".into())),
            ErrorCodeDto::CalendarFeedCertificate,
        ),
        (
            SubscriptionFailure::Feed(FeedError::Network("coupé".into())),
            ErrorCodeDto::CalendarFeedUnreachable,
        ),
        (
            SubscriptionFailure::Feed(FeedError::Timeout),
            ErrorCodeDto::CalendarFeedUnreachable,
        ),
        (
            SubscriptionFailure::Feed(FeedError::Redirect),
            ErrorCodeDto::CalendarFeedUnreachable,
        ),
        (
            SubscriptionFailure::Feed(FeedError::NotFound),
            ErrorCodeDto::CalendarFeedNotFound,
        ),
        (
            SubscriptionFailure::Feed(FeedError::Unauthorized),
            ErrorCodeDto::CalendarFeedRefused,
        ),
        (
            SubscriptionFailure::Feed(FeedError::Server(502)),
            ErrorCodeDto::CalendarFeedServerError,
        ),
        (
            SubscriptionFailure::Feed(FeedError::TooLarge),
            ErrorCodeDto::CalendarFeedInvalid,
        ),
        (
            SubscriptionFailure::Codec(CalendarCodecError::NotICalendar),
            ErrorCodeDto::CalendarFeedInvalid,
        ),
        (
            SubscriptionFailure::Subscription(SubscriptionError::AlreadySubscribed),
            ErrorCodeDto::CalendarAlreadySubscribed,
        ),
        (
            SubscriptionFailure::Calendar(CalendarError::NameTaken),
            ErrorCodeDto::CalendarExists,
        ),
        (
            SubscriptionFailure::Keyring(norelly_domain::ports::SecretStoreError::Unavailable(
                "verrouillé".into(),
            )),
            ErrorCodeDto::SecretStore,
        ),
        (
            SubscriptionFailure::LinkUnavailable,
            ErrorCodeDto::SecretStore,
        ),
    ];
    for (failure, expected) in cases {
        assert_eq!(
            subscription_error(failure.clone()).code,
            expected,
            "{failure:?}"
        );
    }
    assert_eq!(
        subscription_error(SubscriptionFailure::Feed(FeedError::Server(502))).detail,
        Some("502".into())
    );
}

#[test]
fn an_event_of_a_subscribed_calendar_is_read_only() {
    let e = event_failure(EventFailure::Store(CalendarStoreError::ReadOnlyCalendar));
    assert_eq!(
        (e.code, e.field),
        (ErrorCodeDto::CalendarReadOnly, Some(FieldDto::Calendar))
    );
}

#[test]
fn a_subscription_shows_its_host_and_a_lost_link() {
    let id = CalendarId::new(5).unwrap_or_else(|| panic!("identifiant"));
    let url = FeedUrl::parse("https://[2001:db8::1]:8443/f.ics?token=s3cr3t")
        .unwrap_or_else(|e| panic!("{e}"));
    let link = norelly_domain::calendar::subscription::FeedLinkId::new(2)
        .unwrap_or_else(|| panic!("lien"));
    let mut subscription = Subscription::new(id, link, url.origin().clone());
    subscription.failure = Some(FeedFailure::LinkUnavailable);
    let dto = subscription_dto(&subscription);
    assert_eq!(dto.host, "[2001:db8::1]:8443");
    assert_eq!(dto.failure, Some(CalendarFeedFailureDto::LinkUnavailable));
}

#[test]
fn background_updates_name_the_calendars() {
    let ids: Vec<CalendarId> = [3, 7].into_iter().filter_map(CalendarId::new).collect();
    assert_eq!(event_dto(&ids).calendars, vec![3, 7]);
}

#[test]
fn importing_into_a_subscribed_calendar_is_read_only() {
    let e = crate::calendar::change_error(norelly_application::calendar::CalendarFailure::Store(
        CalendarStoreError::ReadOnlyCalendar,
    ));
    assert_eq!(
        (e.code, e.field),
        (ErrorCodeDto::CalendarReadOnly, Some(FieldDto::Calendar))
    );
}
