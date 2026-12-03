//! Faux serveur de flux iCalendar (abonnements par lien) : flux publiés en
//! mémoire ([`FeedModel`]), servis en HTTPS par [`FakeFeedServer`]
//! (certificat d'une CA de test), ou lus directement par le faux client
//! ([`crate::calendar_subscription_contracts::FakeFeedFetcher`]).
//!
//! `GET` seulement ; un flux est désigné par son chemin et sa requête
//! (le jeton d'un lien privé). Rafraîchissement conditionnel :
//! `If-None-Match` (ETag) puis `If-Modified-Since` (comparé à l'identique
//! à la date publiée), `304` si le flux n'a pas changé. Des réponses
//! peuvent être imposées ([`FakeFeedServer::override_response`]) pour
//! exercer un serveur hostile ; chaque requête est journalisée avec ses
//! en-têtes.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::carddav_server::{RawResponse, read_request};
use crate::certs::{CertError, TestCa};

/// Flux publié.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedFeed {
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Réponse du modèle à une demande de flux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedAnswer {
    Feed(PublishedFeed),
    NotModified,
    NotFound,
    /// Redirection vers cette adresse (`Location`).
    Redirect(String),
}

/// Flux publiés en mémoire, partagés par le faux serveur HTTPS et le faux
/// client. Clé : chemin et requête (`/f.ics?token=…`).
#[derive(Debug, Default)]
pub struct FeedModel {
    feeds: BTreeMap<String, PublishedFeed>,
    redirects: BTreeMap<String, String>,
}

impl FeedModel {
    /// Publie (ou remplace) le flux `target`.
    pub fn publish(
        &mut self,
        target: &str,
        body: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) {
        self.feeds.insert(
            target.to_owned(),
            PublishedFeed {
                body: body.as_bytes().to_vec(),
                etag: etag.map(str::to_owned),
                last_modified: last_modified.map(str::to_owned),
            },
        );
    }

    /// Retire le flux `target`.
    pub fn unpublish(&mut self, target: &str) {
        self.feeds.remove(target);
    }

    /// `target` redirige vers `location`.
    pub fn redirect(&mut self, target: &str, location: &str) {
        self.redirects
            .insert(target.to_owned(), location.to_owned());
    }

    /// Réponse à la demande de `target`, avec les validateurs reçus.
    #[must_use]
    pub fn answer(
        &self,
        target: &str,
        if_none_match: Option<&str>,
        if_modified_since: Option<&str>,
    ) -> FeedAnswer {
        if let Some(location) = self.redirects.get(target) {
            return FeedAnswer::Redirect(location.clone());
        }
        let Some(feed) = self.feeds.get(target) else {
            return FeedAnswer::NotFound;
        };
        let unchanged = match (if_none_match, &feed.etag) {
            (Some(sent), Some(current)) => sent == current,
            (Some(_), None) => false,
            (None, _) => if_modified_since
                .zip(feed.last_modified.as_deref())
                .is_some_and(|(sent, current)| sent == current),
        };
        if unchanged {
            FeedAnswer::NotModified
        } else {
            FeedAnswer::Feed(feed.clone())
        }
    }
}

/// Requête reçue par le faux serveur (journal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedRequest {
    pub method: String,
    /// Chemin et requête.
    pub target: String,
    pub headers: Vec<(String, String)>,
}

impl FeedRequest {
    /// Valeur de l'en-tête `name`, s'il est présent.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
struct Shared {
    model: Arc<Mutex<FeedModel>>,
    overrides: Mutex<HashMap<String, RawResponse>>,
    log: Mutex<Vec<FeedRequest>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Faux serveur de flux en HTTPS sur `127.0.0.1`, nommé `localhost`.
#[derive(Debug, Clone)]
pub struct FakeFeedServer {
    shared: Arc<Shared>,
    port: u16,
}

impl FakeFeedServer {
    /// Démarre le serveur sur les flux de `model` ; son certificat est
    /// émis par `ca` pour `localhost`.
    pub async fn start(ca: &TestCa, model: Arc<Mutex<FeedModel>>) -> Result<Self, CertError> {
        let config = ca.issue(&["localhost"])?.server_config()?;
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| CertError::Rustls(rustls::Error::General(e.to_string())))?;
        let port = listener
            .local_addr()
            .map_err(|e| CertError::Rustls(rustls::Error::General(e.to_string())))?
            .port();
        let shared = Arc::new(Shared {
            model,
            overrides: Mutex::new(HashMap::new()),
            log: Mutex::new(Vec::new()),
        });
        let acceptor = TlsAcceptor::from(config);
        let server = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                let shared = Arc::clone(&server);
                tokio::spawn(async move {
                    if let Ok(stream) = acceptor.accept(tcp).await {
                        let _ = serve(stream, &shared).await;
                    }
                });
            }
        });
        Ok(Self { shared, port })
    }

    /// Origine du serveur (`https://localhost:<port>`).
    #[must_use]
    pub fn origin(&self) -> String {
        format!("https://localhost:{}", self.port)
    }

    /// Réponse imposée pour `target` (chemin et requête).
    pub fn override_response(&self, target: &str, response: RawResponse) {
        lock(&self.shared.overrides).insert(target.to_owned(), response);
    }

    /// Requêtes reçues.
    #[must_use]
    pub fn requests(&self) -> Vec<FeedRequest> {
        lock(&self.shared.log).clone()
    }
}

fn status(code: u16, headers: Vec<(String, String)>) -> RawResponse {
    RawResponse {
        status: code,
        headers,
        body: Vec::new(),
    }
}

fn handle(request: &FeedRequest, shared: &Shared) -> RawResponse {
    if let Some(response) = lock(&shared.overrides).get(&request.target) {
        return response.clone();
    }
    if request.method != "GET" {
        return status(405, Vec::new());
    }
    let answer = lock(&shared.model).answer(
        &request.target,
        request.header("if-none-match"),
        request.header("if-modified-since"),
    );
    match answer {
        FeedAnswer::NotFound => status(404, Vec::new()),
        FeedAnswer::NotModified => status(304, Vec::new()),
        FeedAnswer::Redirect(location) => status(302, vec![("Location".into(), location)]),
        FeedAnswer::Feed(feed) => {
            let mut headers = vec![(
                "Content-Type".to_owned(),
                "text/calendar; charset=utf-8".to_owned(),
            )];
            if let Some(etag) = feed.etag {
                headers.push(("ETag".into(), etag));
            }
            if let Some(date) = feed.last_modified {
                headers.push(("Last-Modified".into(), date));
            }
            RawResponse {
                status: 200,
                headers,
                body: feed.body,
            }
        }
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    shared: &Shared,
) -> std::io::Result<()> {
    while let Some(request) = read_request(&mut stream).await {
        let logged = FeedRequest {
            method: request.method.clone(),
            target: request.path.clone(),
            headers: request.headers.clone(),
        };
        lock(&shared.log).push(logged.clone());
        let response = handle(&logged, shared);
        let mut head = format!("HTTP/1.1 {} X\r\n", response.status);
        for (name, value) in &response.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if !response
            .headers
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        {
            head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(&response.body).await?;
        stream.flush().await?;
    }
    Ok(())
}
