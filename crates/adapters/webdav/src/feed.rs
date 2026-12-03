//! Client des agendas publiés par lien (abonnements) : récupération
//! conditionnelle d'un flux iCalendar en HTTPS.
//!
//! Même client HTTP que CardDAV : HTTPS seulement, certificats vérifiés
//! sans exception (ADR-002), ni cookie ni `Referer`, identifiant de
//! logiciel neutre (`Norelly`), aucun identifiant envoyé. Les
//! redirections ne sont jamais suivies automatiquement : chaque cible est
//! revalidée par le domaine ([`FeedUrl::redirect`] : HTTPS, nombre
//! borné, jamais d'un serveur public vers une adresse IP du réseau
//! local), et les validateurs ne sont renvoyés qu'à l'origine qui les a
//! donnés ([`FeedValidators::toward`]). Le corps est lu par morceaux et refusé au-delà de
//! [`MAX_FEED_BYTES`]. L'adresse du flux (souvent un jeton) n'apparaît
//! dans aucune erreur.

use std::time::Duration;

use norelly_domain::calendar::subscription::{FeedUrl, FeedValidators, MAX_FEED_BYTES};
use norelly_domain::ports::{CalendarFeedFetcher, FeedError, FeedFetch};
use norelly_tls::TlsClientFactory;
use reqwest::StatusCode;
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
    /// `Referer`, vérification de `tls` sans exception.
    pub fn new(tls: &TlsClientFactory) -> Result<Self, WebDavSetupError> {
        let config = tls
            .standard_client_config()
            .map_err(|e| WebDavSetupError(e.to_string()))?;
        let http = reqwest::Client::builder()
            .use_preconfigured_tls(config)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .user_agent("Norelly")
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| WebDavSetupError(e.to_string()))?;
        Ok(Self { http })
    }

    /// Une requête `GET` de `url`, conditionnelle selon `validators`.
    async fn get(
        &self,
        url: &FeedUrl,
        validators: &FeedValidators,
    ) -> Result<reqwest::Response, FeedError> {
        let mut request = self
            .http
            .get(url.expose().expose())
            .header(ACCEPT, ACCEPTED);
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
        loop {
            let response = self.get(&url, &validators.toward(first, &url)).await?;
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
