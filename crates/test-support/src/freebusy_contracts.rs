//! Disponibilités des participants (RFC 6638) : modèle du serveur, faux
//! client et suite de contrat.
//!
//! - [`FreeBusyModel`] : boîte d'envoi et disponibilités des utilisateurs
//!   connus d'un faux serveur d'agenda, partagé par le faux client et le
//!   faux serveur HTTPS ;
//! - [`FakeFreeBusyClient`] : faux client ([`FreeBusyClient`]) sur ce
//!   modèle ;
//! - [`free_busy_client_contract`] : contrat du client, joué contre le
//!   faux et contre l'adaptateur `webdav` branché sur le faux serveur.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::availability::TimeSlot;
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::freebusy::{
    FreeBusyAnswer, FreeBusyRequest, ParticipantBusy, read_answers,
};
use norelly_domain::calendar::remote::{DavCredentials, DavUrl, SecretOrigin};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{CalDavError, FreeBusyClient};

pub use crate::carddav_contracts::{credentials, dav_url};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Statut d'un destinataire inconnu du serveur (RFC 6638 § 3.2.9).
pub const UNKNOWN_RECIPIENT: &str = "3.7;Invalid calendar user";

/// Disponibilités servies par un faux serveur d'agenda.
#[derive(Debug, Default)]
pub struct FreeBusyModel {
    /// Chemin de la boîte d'envoi annoncée par le principal ; aucune si
    /// `None`.
    pub outbox: Option<String>,
    /// Périodes occupées (`AAAAMMJJTHHMMSSZ/AAAAMMJJTHHMMSSZ`) des
    /// utilisateurs connus du serveur, par adresse en minuscules.
    pub busy: BTreeMap<String, Vec<String>>,
    /// Requêtes reçues (texte iCalendar), dans l'ordre.
    pub requests: Vec<String>,
}

impl FreeBusyModel {
    /// Modèle d'un serveur dont la boîte d'envoi est `outbox`.
    #[must_use]
    pub fn with_outbox(outbox: &str) -> Self {
        Self {
            outbox: Some(outbox.to_owned()),
            ..Self::default()
        }
    }

    /// Rend `address` occupé sur les périodes `periods`.
    pub fn set_busy(&mut self, address: &str, periods: &[&str]) {
        self.busy.insert(
            address.to_ascii_lowercase(),
            periods.iter().map(|p| (*p).to_owned()).collect(),
        );
    }

    /// Réponse à la requête `request` (texte iCalendar), comme un
    /// serveur : un destinataire par `ATTENDEE`, ses disponibilités s'il
    /// est connu, [`UNKNOWN_RECIPIENT`] sinon.
    pub fn answer(&mut self, request: &str) -> Vec<FreeBusyAnswer> {
        self.requests.push(request.to_owned());
        let unfolded = request.replace("\r\n ", "");
        unfolded
            .split("\r\n")
            .filter_map(|line| line.strip_prefix("ATTENDEE:"))
            .map(|recipient| {
                let address = recipient.get(7..).unwrap_or_default().to_ascii_lowercase();
                match self.busy.get(&address) {
                    Some(periods) => FreeBusyAnswer {
                        recipient: recipient.to_owned(),
                        status: "2.0;Success".to_owned(),
                        data: Some(reply(recipient, periods)),
                    },
                    None => FreeBusyAnswer {
                        recipient: recipient.to_owned(),
                        status: UNKNOWN_RECIPIENT.to_owned(),
                        data: None,
                    },
                }
            })
            .collect()
    }
}

/// Réponse `VFREEBUSY` (`METHOD:REPLY`) de `recipient`.
fn reply(recipient: &str, periods: &[String]) -> String {
    let mut text = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Faux serveur//FR\r\nMETHOD:REPLY\r\n\
         BEGIN:VFREEBUSY\r\nUID:reponse\r\nDTSTAMP:20260101T000000Z\r\n\
         ATTENDEE:{recipient}\r\n"
    );
    for period in periods {
        text.push_str("FREEBUSY;FBTYPE=BUSY:");
        text.push_str(period);
        text.push_str("\r\n");
    }
    text.push_str("END:VFREEBUSY\r\nEND:VCALENDAR\r\n");
    text
}

/// Faux client sur un [`FreeBusyModel`] ; la boîte d'envoi est servie
/// sous l'origine de l'adresse demandée.
#[derive(Debug)]
pub struct FakeFreeBusyClient {
    model: Arc<Mutex<FreeBusyModel>>,
    user: String,
    password: String,
    offline: Mutex<bool>,
}

impl FakeFreeBusyClient {
    #[must_use]
    pub fn new(model: Arc<Mutex<FreeBusyModel>>, user: &str, password: &str) -> Self {
        Self {
            model,
            user: user.to_owned(),
            password: password.to_owned(),
            offline: Mutex::new(false),
        }
    }

    /// Serveur injoignable (`Network`) ou de nouveau joignable.
    pub fn set_offline(&self, offline: bool) {
        *lock(&self.offline) = offline;
    }

    fn check(&self, credentials: &DavCredentials) -> Result<(), CalDavError> {
        if *lock(&self.offline) {
            return Err(CalDavError::Network("hors connexion".into()));
        }
        if credentials.username.as_str() == self.user
            && credentials.password.expose() == self.password
        {
            Ok(())
        } else {
            Err(CalDavError::Unauthorized)
        }
    }
}

impl FreeBusyClient for FakeFreeBusyClient {
    async fn schedule_outbox(
        &self,
        server: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<Option<DavUrl>, CalDavError> {
        self.check(credentials)?;
        if !origin.allows(server) {
            return Err(CalDavError::Protocol("adresse hors de l'origine".into()));
        }
        let outbox = lock(&self.model).outbox.clone();
        Ok(outbox.and_then(|path| origin.cite(server, &path)))
    }

    async fn query(
        &self,
        outbox: &DavUrl,
        credentials: &DavCredentials,
        request: &FreeBusyRequest,
    ) -> Result<Vec<FreeBusyAnswer>, CalDavError> {
        self.check(credentials)?;
        let mut model = lock(&self.model);
        if model.outbox.as_deref() != Some(outbox.path()) {
            return Err(CalDavError::NotFound);
        }
        Ok(model.answer(&request.to_ical()))
    }
}

/// Contrat du client : `server` est la racine du serveur ; son modèle
/// (`model`) n'a encore ni boîte d'envoi ni disponibilités.
///
/// # Panics
/// Si le client ne suit pas le contrat.
pub async fn free_busy_client_contract<C: FreeBusyClient>(
    client: &C,
    model: &Arc<Mutex<FreeBusyModel>>,
    server: &DavUrl,
    user: &str,
    password: &str,
) -> Result<(), CalDavError> {
    let ok = credentials(user, password);
    let origin = SecretOrigin::of(server);

    // Mot de passe refusé.
    assert_eq!(
        client
            .schedule_outbox(server, &origin, &credentials(user, "mauvais"))
            .await,
        Err(CalDavError::Unauthorized)
    );

    // Pas de boîte d'envoi annoncée.
    assert_eq!(client.schedule_outbox(server, &origin, &ok).await?, None);

    // Boîte d'envoi annoncée, sous l'origine du serveur.
    lock(model).outbox = Some("/dav/outbox/u/".to_owned());
    let outbox = client
        .schedule_outbox(server, &origin, &ok)
        .await?
        .unwrap_or_else(|| panic!("boîte d'envoi absente"));
    assert_eq!(outbox.path(), "/dav/outbox/u/");
    assert!(outbox.same_origin(server));

    // Disponibilités d'un participant connu, inconnues pour les autres.
    lock(model).set_busy(
        "ana@exemple.fr",
        &[
            "20260602T090000Z/20260602T100000Z",
            "20260602T140000Z/20260602T150000Z",
        ],
    );
    let at = |seconds: i64| {
        Instant::from_unix_seconds(1_780_358_400 + seconds).unwrap_or_else(|e| panic!("{e}"))
    };
    let range = ExpansionRange::new(at(0), at(86_400)).unwrap_or_else(|e| panic!("{e}"));
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    let wanted = [address("ana@exemple.fr"), address("inconnu@exemple.fr")];
    let request = FreeBusyRequest::new(
        "contrat-1",
        address("moi@exemple.fr"),
        &wanted,
        range,
        at(-3600),
    )
    .unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(
        client
            .query(&outbox, &credentials(user, "mauvais"), &request)
            .await,
        Err(CalDavError::Unauthorized)
    );
    let answers = client.query(&outbox, &ok, &request).await?;
    let slot = |start: i64, end: i64| {
        TimeSlot::new(at(start), at(end)).unwrap_or_else(|| panic!("période"))
    };
    assert_eq!(
        read_answers(&wanted, &answers, range),
        vec![
            (
                address("ana@exemple.fr"),
                ParticipantBusy::Known(vec![slot(9 * 3600, 10 * 3600), slot(14 * 3600, 15 * 3600)])
            ),
            (address("inconnu@exemple.fr"), ParticipantBusy::Unknown),
        ]
    );
    let sent = lock(model).requests.last().cloned().unwrap_or_default();
    assert!(sent.contains("METHOD:REQUEST\r\n"), "{sent}");
    assert!(
        sent.contains("ATTENDEE:mailto:ana@exemple.fr\r\n"),
        "{sent}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn faux_client_suit_le_contrat() {
        let model = Arc::new(Mutex::new(FreeBusyModel::default()));
        let client = FakeFreeBusyClient::new(Arc::clone(&model), "u", "secret");
        let server = dav_url("https://dav.exemple.fr/");
        free_busy_client_contract(&client, &model, &server, "u", "secret")
            .await
            .unwrap_or_else(|e| panic!("{e}"));
    }

    #[tokio::test]
    async fn faux_client_hors_connexion() {
        let model = Arc::new(Mutex::new(FreeBusyModel::with_outbox("/dav/outbox/u/")));
        let client = FakeFreeBusyClient::new(model, "u", "secret");
        client.set_offline(true);
        let server = dav_url("https://dav.exemple.fr/");
        assert!(matches!(
            client
                .schedule_outbox(
                    &server,
                    &SecretOrigin::of(&server),
                    &credentials("u", "secret")
                )
                .await,
            Err(CalDavError::Network(_))
        ));
    }
}
