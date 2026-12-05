//! Client CalDAV contre le faux serveur HTTPS de `test-support` (aucun
//! conteneur) : suite de contrat du port, puis serveur hostile.

use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::calendar::remote::{DavUrl, Href, SecretOrigin, SyncToken};
use norelly_domain::ports::{CalDavClient, CalDavError};
use norelly_test_support::caldav_server::{CalDavModel, FakeCalDavServer, RawResponse};
use norelly_test_support::calendar_scheduling_contracts::caldav_scheduling_contract;
use norelly_test_support::calendar_sync_contracts::{
    caldav_client_contract, credentials, sample_event,
};
use norelly_test_support::certs::TestCa;
use norelly_tls::{TlsClientFactory, TrustRoots};
use norelly_webdav::WebDavClient;

const USER: &str = "alice";
const PASSWORD: &str = "mot-de-passe";

async fn setup() -> (TestCa, FakeCalDavServer, WebDavClient) {
    let ca = TestCa::new().unwrap_or_else(|e| panic!("{e}"));
    let model = Arc::new(Mutex::new(CalDavModel::new()));
    {
        let mut m = model.lock().unwrap_or_else(PoisonError::into_inner);
        m.add_calendar("/dav/calendars/alice/home/", "Maison", true, true);
        m.add_calendar("/dav/calendars/alice/tasks/", "Tâches", false, true);
        m.add_calendar("/dav/calendars/alice/holidays/", "Fériés", true, false);
        m.default_calendar = Some("/dav/calendars/alice/home/".into());
        if let Some(c) = m.calendars.get_mut("/dav/calendars/alice/home/") {
            c.color = Some("#3366CCFF".into());
        }
    }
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

fn multistatus(body: &str) -> RawResponse {
    RawResponse {
        status: 207,
        headers: vec![("Content-Type".into(), "application/xml".into())],
        body: format!(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">{body}</d:multistatus>"
        )
        .into_bytes(),
    }
}

#[tokio::test]
async fn the_client_honours_the_contract() {
    let (_ca, server, client) = setup().await;
    let result = caldav_client_contract(
        &client,
        &server.model(),
        &url(&server.url()),
        "/dav/calendars/alice/home/",
        USER,
        PASSWORD,
    )
    .await;
    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn discovery_reads_calendars_rights_colours_and_the_default() {
    let (_ca, server, client) = setup().await;
    let root = url(&server.url());
    let service = client
        .discover(
            &root,
            &SecretOrigin::of(&root),
            &credentials(USER, PASSWORD),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(service.principal, at(&server, "/dav/principals/alice/"));
    assert_eq!(
        service.default_calendar,
        Some(at(&server, "/dav/calendars/alice/home/"))
    );
    let names: Vec<&str> = service.calendars.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Fériés", "Maison", "Tâches"]);
    let holidays = &service.calendars[0];
    assert!(holidays.events && !holidays.writable && holidays.supports_sync);
    let home = &service.calendars[1];
    assert!(home.events && home.writable);
    assert_eq!(home.color.map(|c| c.to_hex()), Some("#3366cc".to_owned()));
    assert!(!service.calendars[2].events);
    // Collections qui acceptent les tâches (VTODO) : listes de tâches.
    assert!(service.calendars[2].tasks);
    assert!(home.tasks);
    // Le mot de passe n'est parti qu'après la demande du serveur.
    let first = server.requests().into_iter().next();
    assert_eq!(first.map(|r| r.authorized), Some(false));
}

#[tokio::test]
async fn the_probe_never_sends_credentials() {
    let (_ca, server, client) = setup().await;
    for path in ["/", "/.well-known/caldav"] {
        let start = at(&server, path);
        assert_eq!(
            client.probe(&start, &SecretOrigin::of(&start)).await,
            Ok(())
        );
    }
    // Redirection suivie sur la même origine, jusqu'à la demande
    // d'identifiants.
    server.override_response(
        "PROPFIND",
        "/.well-known/caldav",
        RawResponse {
            status: 301,
            headers: vec![("Location".into(), "/dav/".into())],
            body: Vec::new(),
        },
    );
    let start = at(&server, "/.well-known/caldav");
    assert_eq!(
        client.probe(&start, &SecretOrigin::of(&start)).await,
        Ok(())
    );
    let requests = server.requests();
    assert!(requests.iter().any(|r| r.path == "/dav/"), "{requests:?}");
    assert!(requests.iter().all(|r| !r.authorized), "{requests:?}");
}

#[tokio::test]
async fn the_probe_reports_an_address_that_is_not_a_calendar_server() {
    let (_ca, server, client) = setup().await;
    // Site web du domaine : rien à cette adresse.
    server.override_response(
        "PROPFIND",
        "/.well-known/caldav",
        RawResponse {
            status: 404,
            headers: Vec::new(),
            body: Vec::new(),
        },
    );
    let start = at(&server, "/.well-known/caldav");
    assert_eq!(
        client.probe(&start, &SecretOrigin::of(&start)).await,
        Err(CalDavError::NotFound)
    );
    // Identifiants demandés autrement qu'en HTTP Basic : jamais envoyés.
    server.override_response(
        "PROPFIND",
        "/",
        RawResponse {
            status: 401,
            headers: vec![("WWW-Authenticate".into(), "Bearer".into())],
            body: Vec::new(),
        },
    );
    let root = at(&server, "/");
    assert_eq!(
        client.probe(&root, &SecretOrigin::of(&root)).await,
        Err(CalDavError::Unauthorized)
    );
    assert!(server.requests().iter().all(|r| !r.authorized));
}

#[tokio::test]
async fn discovery_starts_from_the_well_known_address_or_a_calendar() {
    let (_ca, server, client) = setup().await;
    let well_known = at(&server, "/.well-known/caldav");
    let origin = SecretOrigin::of(&well_known);
    let service = client
        .discover(&well_known, &origin, &credentials(USER, PASSWORD))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(service.calendars.len(), 3);
    let calendar = at(&server, "/dav/calendars/alice/home/");
    let service = client
        .discover(&calendar, &origin, &credentials(USER, PASSWORD))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(service.calendars.len(), 1);
    assert_eq!(service.calendars[0].url, calendar);
}

#[tokio::test]
async fn a_server_certificate_from_an_unknown_authority_is_refused() {
    let (_ca, server, _) = setup().await;
    let client = WebDavClient::new(&TlsClientFactory::new(TrustRoots::Custom(vec![
        TestCa::new().unwrap_or_else(|e| panic!("{e}")).root(),
    ])))
    .unwrap_or_else(|e| panic!("{e}"));
    let root = url(&server.url());
    let result = client
        .discover(
            &root,
            &SecretOrigin::of(&root),
            &credentials(USER, PASSWORD),
        )
        .await;
    assert!(
        matches!(result, Err(CalDavError::Certificate(_))),
        "{result:?}"
    );
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn addresses_outside_the_origin_are_not_followed() {
    let (_ca, server, client) = setup().await;
    server.override_response(
        "PROPFIND",
        "/dav/",
        multistatus(
            "<d:response><d:href>/dav/</d:href><d:propstat><d:prop>\
             <d:current-user-principal><d:href>https://evil.example/p/</d:href></d:current-user-principal>\
             </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        ),
    );
    let start = at(&server, "/dav/");
    let result = client
        .discover(
            &start,
            &SecretOrigin::of(&start),
            &credentials(USER, PASSWORD),
        )
        .await;
    assert!(result.is_err(), "{result:?}");
    // Redirection vers un autre serveur : refusée.
    server.override_response(
        "PROPFIND",
        "/.well-known/caldav",
        RawResponse {
            status: 301,
            headers: vec![("Location".into(), "https://evil.example/dav/".into())],
            body: Vec::new(),
        },
    );
    let well_known = at(&server, "/.well-known/caldav");
    let result = client
        .discover(
            &well_known,
            &SecretOrigin::of(&well_known),
            &credentials(USER, PASSWORD),
        )
        .await;
    assert!(
        matches!(result, Err(CalDavError::Protocol(_))),
        "{result:?}"
    );
}

#[tokio::test]
async fn resources_outside_the_calendar_are_omitted() {
    let (_ca, server, client) = setup().await;
    let calendar = at(&server, "/dav/calendars/alice/home/");
    server.override_response(
        "PROPFIND",
        "/dav/calendars/alice/home/",
        multistatus(
            "<d:response><d:href>/dav/calendars/alice/home/</d:href><d:propstat><d:prop>\
             <d:resourcetype><d:collection/></d:resourcetype></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\
             <d:response><d:href>/dav/calendars/alice/home/a.ics</d:href><d:propstat><d:prop>\
             <d:getetag>\"1\"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\
             <d:response><d:href>/dav/calendars/bob/x.ics</d:href><d:propstat><d:prop>\
             <d:getetag>\"2\"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\
             <d:response><d:href>/dav/calendars/alice/home/sans-etag.ics</d:href><d:propstat><d:prop>\
             <d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        ),
    );
    let listing = client
        .list(&calendar, &credentials(USER, PASSWORD))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.omitted, 2);
    // Un objet cité hors de l'agenda n'est pas repris.
    let foreign = Href::parse("/dav/calendars/bob/x.ics").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        client
            .create(
                &calendar,
                &credentials(USER, PASSWORD),
                &foreign,
                &sample_event("x", "X", None)
            )
            .await
            .map(|_| ()),
        Err(CalDavError::Protocol("objet hors de l'agenda".into()))
    );
}

#[tokio::test]
async fn read_only_calendars_refuse_writes() {
    let (_ca, server, client) = setup().await;
    let calendar = at(&server, "/dav/calendars/alice/holidays/");
    let href = Href::parse("/dav/calendars/alice/holidays/a.ics").unwrap_or_else(|e| panic!("{e}"));
    let result = client
        .create(
            &calendar,
            &credentials(USER, PASSWORD),
            &href,
            &sample_event("a", "A", None),
        )
        .await;
    assert_eq!(result, Err(CalDavError::Unauthorized));
}

#[tokio::test]
async fn the_client_honours_the_scheduling_contract() {
    let (_ca, server, client) = setup().await;
    server
        .model()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .enable_scheduling(USER, "alice@example.com");
    let result = caldav_scheduling_contract(
        &client,
        &server.model(),
        &url(&server.url()),
        (USER, PASSWORD),
        "alice@example.com",
    )
    .await;
    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn scheduling_boxes_outside_the_server_are_ignored() {
    let (_ca, server, client) = setup().await;
    server
        .model()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .enable_scheduling(USER, "alice@example.com");
    server.override_response(
        "PROPFIND",
        "/dav/principals/alice/",
        multistatus(
            "<d:response><d:href>/dav/principals/alice/</d:href><d:propstat><d:prop>\
             <c:schedule-inbox-URL><d:href>https://ailleurs.example/inbox/</d:href></c:schedule-inbox-URL>\
             <c:schedule-outbox-URL><d:href>/dav/calendars/alice/outbox/</d:href></c:schedule-outbox-URL>\
             <c:calendar-user-address-set><d:href>mailto:alice@example.com</d:href>\
             <d:href>/dav/principals/alice/</d:href></c:calendar-user-address-set>\
             </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        ),
    );
    let root = url(&server.url());
    let found = client
        .scheduling(
            &root,
            &SecretOrigin::of(&root),
            &credentials(USER, PASSWORD),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(found.auto_schedule());
    assert_eq!(found.inbox(), None);
    assert_eq!(
        found.outbox(),
        Some(&at(&server, "/dav/calendars/alice/outbox/"))
    );
}

#[tokio::test]
async fn an_unknown_sync_token_asks_for_a_full_listing() {
    let (_ca, server, client) = setup().await;
    let calendar = at(&server, "/dav/calendars/alice/home/");
    let token = SyncToken::parse("https://norelly.test/sync/999").unwrap_or_else(|| panic!());
    let result = client
        .changes(&calendar, &credentials(USER, PASSWORD), &token)
        .await;
    assert_eq!(result, Err(CalDavError::InvalidSyncToken));
}
