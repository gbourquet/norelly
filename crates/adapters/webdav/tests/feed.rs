//! Client des flux d'agenda contre le faux serveur HTTPS de
//! `test-support` (aucun conteneur) : suite de contrat du port, puis
//! garde-fous (en-têtes envoyés, certificat, réponses hostiles).

use std::sync::{Arc, Mutex};

use norelly_domain::calendar::subscription::{FeedValidators, MAX_FEED_BYTES};
use norelly_domain::ports::{CalendarFeedFetcher, FeedError, FeedFetch};
use norelly_test_support::calendar_subscription_contracts::{
    calendar_feed_fetcher_contract, feed_url, sample_feed,
};
use norelly_test_support::carddav_server::RawResponse;
use norelly_test_support::certs::TestCa;
use norelly_test_support::feed_server::{FakeFeedServer, FeedModel};
use norelly_tls::{TlsClientFactory, TrustRoots};
use norelly_webdav::CalendarFeedClient;

struct Setup {
    _ca: TestCa,
    model: Arc<Mutex<FeedModel>>,
    server: FakeFeedServer,
    client: CalendarFeedClient,
}

async fn setup() -> Setup {
    let ca = TestCa::new().unwrap_or_else(|e| panic!("{e}"));
    let model = Arc::new(Mutex::new(FeedModel::default()));
    let server = FakeFeedServer::start(&ca, Arc::clone(&model))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let client =
        CalendarFeedClient::new(&TlsClientFactory::new(TrustRoots::Custom(vec![ca.root()])))
            .unwrap_or_else(|e| panic!("{e}"));
    Setup {
        _ca: ca,
        model,
        server,
        client,
    }
}

fn publish(model: &Arc<Mutex<FeedModel>>, target: &str, uids: &[&str]) {
    model
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .publish(target, &sample_feed(uids), Some("\"1\""), None);
}

fn raw(status: u16, headers: &[(&str, &str)], body: &[u8]) -> RawResponse {
    RawResponse {
        status,
        headers: headers
            .iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect(),
        body: body.to_vec(),
    }
}

#[tokio::test]
async fn the_feed_client_honours_the_contract() {
    let s = setup().await;
    let result = calendar_feed_fetcher_contract(&s.client, &s.model, &s.server.origin()).await;
    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn requests_carry_neither_cookie_nor_referer_and_a_neutral_agent() {
    let s = setup().await;
    s.server.override_response(
        "/cookie.ics",
        raw(
            200,
            &[
                ("Set-Cookie", "suivi=1; Path=/"),
                ("Content-Type", "text/calendar"),
            ],
            sample_feed(&["a"]).as_bytes(),
        ),
    );
    let url = feed_url(&format!("{}/cookie.ics", s.server.origin()));
    let none = FeedValidators::default();
    for _ in 0..2 {
        assert!(matches!(
            s.client.fetch(&url, &none).await,
            Ok(FeedFetch::Fetched { .. })
        ));
    }
    let requests = s.server.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.method, "GET");
        assert_eq!(request.header("user-agent"), Some("Norelly"));
        assert_eq!(request.header("cookie"), None, "cookie renvoyé");
        assert_eq!(request.header("referer"), None);
        assert_eq!(request.header("authorization"), None);
        assert!(
            request
                .header("accept")
                .is_some_and(|a| a.contains("text/calendar")),
            "{request:?}"
        );
        assert_eq!(request.header("if-none-match"), None);
    }
}

#[tokio::test]
async fn validators_are_sent_back() {
    let s = setup().await;
    publish(&s.model, "/f.ics", &["a"]);
    let url = feed_url(&format!("{}/f.ics", s.server.origin()));
    let sent = FeedValidators::new(Some("\"0\""), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    assert!(matches!(
        s.client.fetch(&url, &sent).await,
        Ok(FeedFetch::Fetched { .. })
    ));
    let request = s
        .server
        .requests()
        .pop()
        .unwrap_or_else(|| panic!("requête"));
    assert_eq!(request.header("if-none-match"), Some("\"0\""));
    assert_eq!(
        request.header("if-modified-since"),
        Some("Wed, 21 Oct 2015 07:28:00 GMT")
    );
}

#[tokio::test]
async fn a_server_certificate_from_an_unknown_authority_is_refused() {
    let s = setup().await;
    publish(&s.model, "/f.ics", &["a"]);
    let other = TestCa::new().unwrap_or_else(|e| panic!("{e}"));
    let stranger = CalendarFeedClient::new(&TlsClientFactory::new(TrustRoots::Custom(vec![
        other.root(),
    ])))
    .unwrap_or_else(|e| panic!("{e}"));
    let url = feed_url(&format!("{}/f.ics", s.server.origin()));
    assert!(matches!(
        stranger.fetch(&url, &FeedValidators::default()).await,
        Err(FeedError::Certificate(_))
    ));
}

#[tokio::test]
async fn hostile_or_failing_answers_are_refused() {
    let s = setup().await;
    let origin = s.server.origin();
    let fetch = |target: &str| {
        let url = feed_url(&format!("{origin}{target}"));
        let client = s.client.clone();
        async move { client.fetch(&url, &FeedValidators::default()).await }
    };
    let declared = (MAX_FEED_BYTES + 1).to_string();
    s.server.override_response(
        "/annonce.ics",
        raw(200, &[("Content-Length", &declared)], b"BEGIN"),
    );
    assert_eq!(fetch("/annonce.ics").await, Err(FeedError::TooLarge));
    s.server
        .override_response("/gros.ics", raw(200, &[], &vec![b'x'; MAX_FEED_BYTES + 1]));
    assert_eq!(fetch("/gros.ics").await, Err(FeedError::TooLarge));
    s.server.override_response("/prive.ics", raw(403, &[], b""));
    assert_eq!(fetch("/prive.ics").await, Err(FeedError::Unauthorized));
    s.server.override_response("/parti.ics", raw(410, &[], b""));
    assert_eq!(fetch("/parti.ics").await, Err(FeedError::NotFound));
    s.server.override_response("/panne.ics", raw(503, &[], b""));
    assert_eq!(fetch("/panne.ics").await, Err(FeedError::Server(503)));
    s.server.override_response(
        "/clair.ics",
        raw(301, &[("Location", "http://localhost/f.ics")], b""),
    );
    assert_eq!(fetch("/clair.ics").await, Err(FeedError::Redirect));
    s.server
        .override_response("/sans-cible.ics", raw(302, &[], b""));
    assert_eq!(fetch("/sans-cible.ics").await, Err(FeedError::Redirect));
}

#[tokio::test]
async fn an_unreachable_server_error_never_shows_the_link() {
    let s = setup().await;
    // Port fermé : aucune réponse.
    let url = feed_url("https://localhost:9/prive-s3cr3t/f.ics?token=s3cr3t");
    let error = s
        .client
        .fetch(&url, &FeedValidators::default())
        .await
        .err()
        .unwrap_or_else(|| panic!("serveur fermé joint"));
    assert!(
        matches!(error, FeedError::Network(_) | FeedError::Timeout),
        "{error:?}"
    );
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("s3cr3t"), "{shown}");
}
