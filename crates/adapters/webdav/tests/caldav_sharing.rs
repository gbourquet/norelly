//! Partage d'un agenda contre le faux serveur CalDAV HTTPS de
//! `test-support` (aucun conteneur) : suite de contrat du port, dans les
//! deux formes de l'extension, puis serveur hostile.

use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::calendar::remote::sharing::{ShareAccess, ShareDialect, ShareStatus};
use norelly_domain::calendar::remote::{DavUrl, SecretOrigin};
use norelly_domain::ports::{CalDavError, CalendarSharing};
use norelly_test_support::caldav_server::{CalDavModel, FakeCalDavServer, RawResponse};
use norelly_test_support::caldav_sharing::{ModelInvite, calendar_sharing_contract};
use norelly_test_support::calendar_sync_contracts::credentials;
use norelly_test_support::certs::TestCa;
use norelly_tls::{TlsClientFactory, TrustRoots};
use norelly_webdav::WebDavClient;

const USER: &str = "alice";
const PASSWORD: &str = "mot-de-passe";
const HOME: &str = "/dav/calendars/alice/home/";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn setup() -> (TestCa, FakeCalDavServer, WebDavClient) {
    let ca = TestCa::new().unwrap_or_else(|e| panic!("{e}"));
    let model = Arc::new(Mutex::new(CalDavModel::new()));
    lock(&model).add_calendar(HOME, "Maison", true, true);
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

fn xml(status: u16, body: &str) -> RawResponse {
    RawResponse {
        status,
        headers: vec![("Content-Type".into(), "application/xml".into())],
        body: body.as_bytes().to_vec(),
    }
}

#[tokio::test]
async fn the_client_honours_the_contract_in_both_forms() {
    for dialect in [ShareDialect::CalendarServer, ShareDialect::OwnCloud] {
        let (_ca, server, client) = setup().await;
        let result = calendar_sharing_contract(
            &client,
            &server.model(),
            &url(&server.url()),
            HOME,
            dialect,
            USER,
            PASSWORD,
        )
        .await;
        assert_eq!(result, Ok(()), "{dialect:?}");
    }
}

fn invite(uid: &str, host: &str) -> ModelInvite {
    ModelInvite {
        uid: uid.to_owned(),
        host: host.to_owned(),
        sharee: format!("mailto:{USER}@example.com"),
        owner: "mailto:anne@example.com".to_owned(),
        owner_name: "Anne".to_owned(),
        name: "Famille".to_owned(),
        access: ShareAccess::Read,
        status: ShareStatus::Pending,
    }
}

/// Une invitation qui désigne un agenda d'un autre serveur est omise ;
/// une notification citée hors de la boîte n'est pas lue.
#[tokio::test]
async fn invitations_citing_other_servers_are_omitted() {
    let (_ca, server, client) = setup().await;
    {
        let model = server.model();
        let mut m = lock(&model);
        m.sharing.dialect = Some(ShareDialect::CalendarServer);
        m.sharing.inbox = true;
        m.sharing
            .invites
            .push(invite("ok", "/dav/calendars/anne/famille/"));
        m.sharing
            .invites
            .push(invite("ailleurs", "https://evil.example/cal/"));
    }
    let root = url(&server.url());
    let origin = SecretOrigin::of(&root);
    let principal = at(&server, "/dav/principals/alice/");
    let inbox = client
        .inbox(&principal, &origin, &credentials(USER, PASSWORD))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let uids: Vec<&str> = inbox.invitations.iter().map(|i| i.uid.as_str()).collect();
    assert_eq!(uids, ["ok"]);

    // Liste qui cite une notification d'un autre chemin ou d'un autre hôte.
    server.override_response(
        "PROPFIND",
        "/dav/notifications/alice/",
        xml(
            207,
            "<d:multistatus xmlns:d=\"DAV:\">\
             <d:response><d:href>/dav/calendars/alice/home/x.ics</d:href></d:response>\
             <d:response><d:href>https://evil.example/n/1.xml</d:href></d:response>\
             </d:multistatus>",
        ),
    );
    let inbox = client
        .inbox(&principal, &origin, &credentials(USER, PASSWORD))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(inbox.invitations.is_empty(), "{inbox:?}");
    assert!(
        !server
            .requests()
            .iter()
            .any(|r| r.path == "/dav/calendars/alice/home/x.ics"),
        "ressource hors de la boîte jamais lue"
    );
}

/// Principal hors de l'origine du secret : rien n'est envoyé.
#[tokio::test]
async fn foreign_principal_is_refused_without_request() {
    let (_ca, server, client) = setup().await;
    let origin = SecretOrigin::of(&url(&server.url()));
    let before = server.requests().len();
    assert!(matches!(
        client
            .inbox(
                &url("https://evil.example/p/"),
                &origin,
                &credentials(USER, PASSWORD)
            )
            .await,
        Err(CalDavError::Protocol(_))
    ));
    assert_eq!(server.requests().len(), before);
}

/// Réponses hostiles : DTD, statut d'erreur, `shared-as` hors serveur.
#[tokio::test]
async fn hostile_answers_are_refused() {
    let (_ca, server, client) = setup().await;
    let calendar = at(&server, HOME);
    let ok = credentials(USER, PASSWORD);
    server.override_response(
        "PROPFIND",
        HOME,
        xml(
            207,
            "<?xml version=\"1.0\"?><!DOCTYPE m [<!ENTITY x \"y\">]><d:multistatus xmlns:d=\"DAV:\"/>",
        ),
    );
    assert!(matches!(
        client.shares(&calendar, &ok).await,
        Err(CalDavError::Protocol(_))
    ));
    server.override_response("PROPFIND", HOME, xml(403, ""));
    assert_eq!(
        client.shares(&calendar, &ok).await,
        Err(CalDavError::Unauthorized)
    );

    {
        let model = server.model();
        let mut m = lock(&model);
        m.sharing.dialect = Some(ShareDialect::CalendarServer);
        m.sharing.inbox = true;
        m.sharing
            .invites
            .push(invite("i", "/dav/calendars/anne/famille/"));
    }
    let root = url(&server.url());
    let origin = SecretOrigin::of(&root);
    let inbox = client
        .inbox(&at(&server, "/dav/principals/alice/"), &origin, &ok)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let home = inbox.home.clone().unwrap_or_else(|| panic!("{inbox:?}"));
    server.override_response(
        "POST",
        "/dav/calendars/alice/",
        xml(
            200,
            "<cs:shared-as xmlns:d=\"DAV:\" xmlns:cs=\"http://calendarserver.org/ns/\">\
             <d:href>https://evil.example/cal/</d:href></cs:shared-as>",
        ),
    );
    assert_eq!(
        client
            .reply(&home, &origin, &ok, &inbox.invitations[0], true)
            .await,
        Ok(None),
        "adresse hors serveur ignorée"
    );
}

/// Agenda partagé avec l'utilisateur en lecture-écriture, à la manière de
/// Nextcloud : sans marque `shared`, mais d'un propriétaire (`DAV:owner`)
/// qui n'est pas l'utilisateur (`current-user-principal`).
#[tokio::test]
async fn a_calendar_owned_by_another_principal_is_shared_with_me() {
    let (_ca, server, client) = setup().await;
    let calendar = at(&server, HOME);
    let ok = credentials(USER, PASSWORD);
    let answer = |owner: &str| {
        xml(
            207,
            &format!(
                "<d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\">\
                 <d:response><d:href>{HOME}</d:href><d:propstat><d:prop>\
                 <d:resourcetype><d:collection/></d:resourcetype><oc:invite/>\
                 <d:owner><d:href>{owner}</d:href></d:owner>\
                 <d:current-user-principal><d:href>/dav/principals/alice/</d:href>\
                 </d:current-user-principal>\
                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>\
                 </d:multistatus>"
            ),
        )
    };
    server.override_response("PROPFIND", HOME, answer("/dav/principals/anne"));
    let shares = client
        .shares(&calendar, &ok)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(shares.shared_with_me, "{shares:?}");

    // Son propre agenda : même principal.
    server.override_response("PROPFIND", HOME, answer("/dav/principals/alice"));
    let shares = client
        .shares(&calendar, &ok)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!shares.shared_with_me, "{shares:?}");
    assert_eq!(shares.dialect, Some(ShareDialect::OwnCloud));
}
