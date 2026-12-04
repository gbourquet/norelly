//! Disponibilités des participants (RFC 6638) contre le faux serveur
//! CalDAV HTTPS de `test-support` (aucun conteneur) : suite de contrat du
//! port, puis serveur hostile.

use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::freebusy::FreeBusyRequest;
use norelly_domain::calendar::remote::{DavUrl, SecretOrigin};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{CalDavError, FreeBusyClient};
use norelly_test_support::caldav_server::{CalDavModel, FakeCalDavServer, RawResponse};
use norelly_test_support::certs::TestCa;
use norelly_test_support::freebusy_contracts::{credentials, free_busy_client_contract};
use norelly_tls::{TlsClientFactory, TrustRoots};
use norelly_webdav::WebDavClient;

const USER: &str = "alice";
const PASSWORD: &str = "mot-de-passe";

async fn setup() -> (TestCa, FakeCalDavServer, WebDavClient) {
    let ca = TestCa::new().unwrap_or_else(|e| panic!("{e}"));
    let model = Arc::new(Mutex::new(CalDavModel::new()));
    let server = FakeCalDavServer::start(&ca, USER, PASSWORD, model)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let client = WebDavClient::new(&TlsClientFactory::new(TrustRoots::Custom(vec![ca.root()])))
        .unwrap_or_else(|e| panic!("{e}"));
    (ca, server, client)
}

fn url(raw: &str) -> DavUrl {
    DavUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn at(server: &FakeCalDavServer, path: &str) -> DavUrl {
    url(&format!("{}{path}", server.url().trim_end_matches('/')))
}

fn request() -> FreeBusyRequest {
    let instant =
        |s: i64| Instant::from_unix_seconds(1_780_358_400 + s).unwrap_or_else(|e| panic!("{e}"));
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    FreeBusyRequest::new(
        "essai-1",
        address("alice@exemple.fr"),
        &[address("ana@exemple.fr")],
        ExpansionRange::new(instant(0), instant(86_400)).unwrap_or_else(|e| panic!("{e}")),
        instant(-60),
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

fn set_outbox(server: &FakeCalDavServer, outbox: &str) {
    server
        .free_busy()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .outbox = Some(outbox.to_owned());
}

#[tokio::test]
async fn the_client_honours_the_contract() {
    let (_ca, server, client) = setup().await;
    let result = free_busy_client_contract(
        &client,
        &server.free_busy(),
        &url(&server.url()),
        USER,
        PASSWORD,
    )
    .await;
    assert_eq!(result, Ok(()));
    // Le mot de passe n'est parti qu'après la demande du serveur.
    let first = server.requests().into_iter().next();
    assert_eq!(first.map(|r| r.authorized), Some(false));
}

#[tokio::test]
async fn an_outbox_outside_the_origin_is_not_followed() {
    let (_ca, server, client) = setup().await;
    set_outbox(&server, "https://evil.example/outbox/");
    let root = url(&server.url());
    let found = client
        .schedule_outbox(
            &root,
            &SecretOrigin::of(&root),
            &credentials(USER, PASSWORD),
        )
        .await;
    assert_eq!(found, Ok(None));
    assert!(server.requests().iter().all(|r| r.method != "POST"));
}

#[tokio::test]
async fn hostile_or_failed_answers_are_refused() {
    let (_ca, server, client) = setup().await;
    set_outbox(&server, "/dav/outbox/alice/");
    let outbox = at(&server, "/dav/outbox/alice/");
    let ok = credentials(USER, PASSWORD);

    // Réponse démesurée.
    server.override_response(
        "POST",
        "/dav/outbox/alice/",
        RawResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "application/xml".into())],
            body: vec![b' '; 5 * 1024 * 1024],
        },
    );
    assert_eq!(
        client.query(&outbox, &ok, &request()).await,
        Err(CalDavError::TooLarge)
    );

    // Requête refusée par le serveur.
    server.override_response(
        "POST",
        "/dav/outbox/alice/",
        RawResponse {
            status: 403,
            headers: Vec::new(),
            body: Vec::new(),
        },
    );
    assert_eq!(
        client.query(&outbox, &ok, &request()).await,
        Err(CalDavError::Unauthorized)
    );

    // XML illisible.
    server.override_response(
        "POST",
        "/dav/outbox/alice/",
        RawResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "application/xml".into())],
            body: b"<c:schedule-response xmlns:c=\"x\">".to_vec(),
        },
    );
    assert!(matches!(
        client.query(&outbox, &ok, &request()).await,
        Err(CalDavError::Protocol(_))
    ));
}
