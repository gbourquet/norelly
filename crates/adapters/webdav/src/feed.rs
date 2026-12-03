//! Client des agendas publiés par lien (abonnements) : récupération
//! conditionnelle d'un flux iCalendar en HTTPS.
//!
//! Même client HTTP que CardDAV : HTTPS seulement, certificats vérifiés
//! sans exception (ADR-002), ni cookie ni `Referer`, identifiant de
//! logiciel neutre (`Norelly`), aucun identifiant envoyé. Les
//! redirections ne sont jamais suivies automatiquement : chaque cible est
//! revalidée par le domaine ([`FeedUrl::redirect`] : HTTPS, nombre
//! borné, jamais d'un serveur public vers une adresse IP du réseau
//! local ni vers `localhost`), et les validateurs ne sont renvoyés qu'à
//! l'origine qui les a donnés ([`FeedValidators::toward`]). Quand le flux
//! est public ([`FeedUrl::redirects_stay_public`], d'après l'adresse qui a
//! servi la première réponse), les redirections passent par un second
//! client dont la résolution des noms ne rend que des adresses publiques
//! (un nom qui désigne le réseau local est refusé), sans mandataire (la
//! résolution s'y ferait hors de ce filtre). Derrière un mandataire
//! (indiqué à la construction), les redirections restent sur le premier
//! client, qui passe par lui : jamais de connexion directe qui dévoilerait
//! l'adresse réelle, au prix du filtre à la résolution (le domaine refuse
//! toujours une redirection vers une adresse IP locale ou `localhost`).
//! Le corps est lu par morceaux
//! et refusé au-delà de [`MAX_FEED_BYTES`]. L'adresse du flux (souvent un
//! jeton) n'apparaît dans aucune erreur.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use norelly_domain::calendar::subscription::{FeedUrl, FeedValidators, MAX_FEED_BYTES};
use norelly_domain::ports::{CalendarFeedFetcher, FeedError, FeedFetch};
use norelly_domain::reading::is_public_address;
use norelly_tls::TlsClientFactory;
use reqwest::StatusCode;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, LOCATION};

use crate::client::{WebDavSetupError, certificate_problem};

/// Délai de connexion.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Délai total d'une requête (un flux de taille maximale compris).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Types acceptés : iCalendar d'abord ; certains serveurs publient leurs
/// flux sous un autre type, le contenu est jugé par le décodeur.
const ACCEPTED: &str = "text/calendar, */*;q=0.1";

/// Client des flux d'agenda.
#[derive(Debug, Clone)]
pub struct CalendarFeedClient {
    http: reqwest::Client,
    /// Redirections d'un flux public : adresses publiques seulement.
    public_only: reqwest::Client,
    /// Un mandataire est configuré (choisi au point d'assemblage) : les
    /// redirections restent sur `http`, qui passe par lui.
    proxied: bool,
}

/// Adresses publiques parmi `found`.
fn public_addresses(found: impl Iterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    found.filter(|a| is_public_address(a.ip())).collect()
}

/// Résolution des noms qui ne rend que des adresses publiques : un nom
/// qui désigne le réseau local (ou dont les adresses changent pour y
/// mener) est refusé.
#[derive(Debug)]
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found = public_addresses(tokio::net::lookup_host((host.as_str(), 0)).await?);
            if found.is_empty() {
                return Err("aucune adresse publique".into());
            }
            let addrs: Addrs = Box::new(found.into_iter());
            Ok(addrs)
        })
    }
}

/// Erreur de transport, sans l'adresse.
fn transport_error(error: reqwest::Error) -> FeedError {
    if let Some(problem) = certificate_problem(&error) {
        return FeedError::Certificate(problem);
    }
    if error.is_timeout() {
        FeedError::Timeout
    } else {
        FeedError::Network(error.without_url().to_string())
    }
}

/// Erreur d'une réponse hors succès et hors redirection.
fn status_error(status: StatusCode) -> FeedError {
    match status.as_u16() {
        401 | 403 => FeedError::Unauthorized,
        404 | 410 => FeedError::NotFound,
        413 => FeedError::TooLarge,
        code => FeedError::Server(code),
    }
}

impl CalendarFeedClient {
    /// HTTPS seulement, sans redirection automatique, sans cookies ni
    /// `Referer`, vérification de `tls` sans exception. `proxied` : un
    /// mandataire est configuré pour HTTPS (les redirections passent alors
    /// par lui, sans filtre des adresses à la résolution).
    pub fn new(tls: &TlsClientFactory, proxied: bool) -> Result<Self, WebDavSetupError> {
        let builder = || -> Result<reqwest::ClientBuilder, WebDavSetupError> {
            let config = tls
                .standard_client_config()
                .map_err(|e| WebDavSetupError(e.to_string()))?;
            Ok(reqwest::Client::builder()
                .use_preconfigured_tls(config)
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .user_agent("Norelly")
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(REQUEST_TIMEOUT))
        };
        let http = builder()?
            .build()
            .map_err(|e| WebDavSetupError(e.to_string()))?;
        let public_only = builder()?
            .no_proxy()
            .dns_resolver(Arc::new(PublicOnly))
            .build()
            .map_err(|e| WebDavSetupError(e.to_string()))?;
        Ok(Self {
            http,
            public_only,
            proxied,
        })
    }

    /// Client des redirections du flux `first`, dont la première réponse
    /// vient du pair `peer`.
    fn redirect_client(&self, first: &FeedUrl, peer: Option<std::net::IpAddr>) -> &reqwest::Client {
        if first.redirects_stay_public(peer, self.proxied) {
            &self.public_only
        } else {
            &self.http
        }
    }

    /// Une requête `GET` de `url` par `http`, conditionnelle selon
    /// `validators`.
    async fn get(
        http: &reqwest::Client,
        url: &FeedUrl,
        validators: &FeedValidators,
    ) -> Result<reqwest::Response, FeedError> {
        let mut request = http.get(url.expose().expose()).header(ACCEPT, ACCEPTED);
        if let Some(etag) = validators.etag() {
            request = request.header(IF_NONE_MATCH, etag);
        }
        if let Some(date) = validators.last_modified() {
            request = request.header(IF_MODIFIED_SINCE, date);
        }
        request.send().await.map_err(transport_error)
    }
}

/// Corps de `response`, au plus [`MAX_FEED_BYTES`] octets.
async fn bounded_body(mut response: reqwest::Response) -> Result<Vec<u8>, FeedError> {
    if response
        .content_length()
        .is_some_and(|n| n > MAX_FEED_BYTES as u64)
    {
        return Err(FeedError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if body.len() + chunk.len() > MAX_FEED_BYTES {
            return Err(FeedError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

impl CalendarFeedFetcher for CalendarFeedClient {
    async fn fetch(
        &self,
        url: &FeedUrl,
        validators: &FeedValidators,
    ) -> Result<FeedFetch, FeedError> {
        let first = url;
        let mut url = url.clone();
        let mut followed = 0;
        let mut http = &self.http;
        loop {
            let response = Self::get(http, &url, &validators.toward(first, &url)).await?;
            if followed == 0 {
                http = self.redirect_client(first, response.remote_addr().map(|a| a.ip()));
            }
            let status = response.status();
            let header = |name| {
                response
                    .headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            match status.as_u16() {
                304 => return Ok(FeedFetch::NotModified),
                301 | 302 | 303 | 307 | 308 => {
                    let location = header(LOCATION).unwrap_or_default();
                    url = url
                        .redirect(&location, followed)
                        .ok_or(FeedError::Redirect)?;
                    followed += 1;
                }
                200..=299 => {
                    let validators = FeedValidators::new(
                        header(ETAG).as_deref(),
                        header(LAST_MODIFIED).as_deref(),
                    );
                    let body = bounded_body(response).await?;
                    return Ok(FeedFetch::Fetched { body, validators });
                }
                _ => return Err(status_error(status)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_kept() {
        let addr = |raw: &str| raw.parse::<SocketAddr>().unwrap_or_else(|e| panic!("{e}"));
        let found = [
            addr("127.0.0.1:0"),
            addr("93.184.216.34:0"),
            addr("10.0.0.2:0"),
            addr("[::1]:0"),
            addr("[fd00::1]:0"),
            addr("[::ffff:192.168.1.1]:0"),
            addr("[2606:2800:220:1:248:1893:25c8:1946]:0"),
        ];
        assert_eq!(
            public_addresses(found.into_iter()),
            [
                addr("93.184.216.34:0"),
                addr("[2606:2800:220:1:248:1893:25c8:1946]:0")
            ]
        );
    }

    /// `localhost` (résolu par le système) n'a aucune adresse publique.
    #[tokio::test]
    async fn a_name_of_the_local_machine_is_refused() {
        use std::str::FromStr;
        let name = Name::from_str("localhost").unwrap_or_else(|e| panic!("{e}"));
        assert!(PublicOnly.resolve(name).await.is_err());
    }

    fn client(proxied: bool) -> CalendarFeedClient {
        use norelly_test_support::certs::TestCa;
        use norelly_tls::TrustRoots;
        let ca = TestCa::new().unwrap_or_else(|e| panic!("{e}"));
        CalendarFeedClient::new(
            &TlsClientFactory::new(TrustRoots::Custom(vec![ca.root()])),
            proxied,
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Sans mandataire, les redirections d'un flux public passent par le
    /// client qui ne résout que des adresses publiques ; derrière un
    /// mandataire (adresse publique du mandataire comprise), elles restent
    /// sur le client du mandataire, jamais en direct.
    #[test]
    fn behind_a_proxy_redirects_never_go_direct() {
        let url = FeedUrl::parse("https://example.org/f.ics").unwrap_or_else(|e| panic!("{e}"));
        let peer = Some("93.184.216.34".parse().unwrap_or_else(|e| panic!("{e}")));
        let direct = client(false);
        assert!(std::ptr::eq(
            direct.redirect_client(&url, peer),
            &raw const direct.public_only
        ));
        let proxied = client(true);
        assert!(std::ptr::eq(
            proxied.redirect_client(&url, peer),
            &raw const proxied.http
        ));
        assert!(std::ptr::eq(
            proxied.redirect_client(&url, None),
            &raw const proxied.http
        ));
    }

    #[test]
    fn statuses_become_errors() {
        assert_eq!(
            status_error(StatusCode::UNAUTHORIZED),
            FeedError::Unauthorized
        );
        assert_eq!(status_error(StatusCode::FORBIDDEN), FeedError::Unauthorized);
        assert_eq!(status_error(StatusCode::GONE), FeedError::NotFound);
        assert_eq!(status_error(StatusCode::NOT_FOUND), FeedError::NotFound);
        assert_eq!(
            status_error(StatusCode::PAYLOAD_TOO_LARGE),
            FeedError::TooLarge
        );
        assert_eq!(
            status_error(StatusCode::BAD_GATEWAY),
            FeedError::Server(502)
        );
    }
}
