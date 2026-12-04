//! Disponibilités des participants (RFC 6638) sur le client CalDAV :
//! boîte d'envoi annoncée par le principal, requête `VFREEBUSY` postée.
//!
//! - découverte comme celle des agendas : le mot de passe ne part
//!   qu'après un 401 ; principal et boîte d'envoi suivis seulement si
//!   l'origine du secret les admet ([`SecretOrigin::cite`]) ;
//! - réponse (`schedule-response`) bornée et rendue brute : le domaine
//!   revalide destinataires, statuts et périodes.

use norelly_domain::calendar::freebusy::{
    FreeBusyAnswer, FreeBusyRequest, MAX_FREEBUSY_ATTENDEES, MAX_SCHEDULE_RESPONSE_BYTES,
};
use norelly_domain::calendar::remote::{DavCredentials, DavUrl, SecretOrigin};
use norelly_domain::ports::{CalDavError, FreeBusyClient};

use crate::caldav::{from_transport, protocol, status_error};
use crate::client::WebDavClient;
use crate::xml;

impl FreeBusyClient for WebDavClient {
    async fn schedule_outbox(
        &self,
        server: &DavUrl,
        origin: &SecretOrigin,
        credentials: &DavCredentials,
    ) -> Result<Option<DavUrl>, CalDavError> {
        if !origin.allows(server) {
            return Err(protocol("adresse hors de l'origine"));
        }
        // Le mot de passe ne part qu'une fois demandé par le serveur.
        let mut confirmed = false;
        let (url, found) = self
            .caldav_discover_at(server, origin, credentials, &mut confirmed)
            .await?;
        if let Some(outbox) = &found.schedule_outbox {
            return Ok(origin.cite(&url, outbox));
        }
        let Some(cited) = &found.current_user_principal else {
            return Ok(None);
        };
        let principal = origin
            .cite(&url, cited)
            .ok_or_else(|| protocol("principal hors du serveur"))?;
        let (reached, props) = self
            .caldav_discover_at(&principal, origin, credentials, &mut confirmed)
            .await?;
        // Boîte d'envoi hors de l'origine : tenue pour absente, rien ne
        // part ailleurs.
        Ok(props
            .schedule_outbox
            .and_then(|outbox| origin.cite(&reached, &outbox)))
    }

    async fn query(
        &self,
        outbox: &DavUrl,
        credentials: &DavCredentials,
        request: &FreeBusyRequest,
    ) -> Result<Vec<FreeBusyAnswer>, CalDavError> {
        let originator = format!("mailto:{}", request.organizer());
        let recipients = request
            .attendees()
            .iter()
            .map(|a| format!("mailto:{a}"))
            .collect::<Vec<_>>()
            .join(", ");
        let answer = self
            .send(
                "POST",
                outbox,
                credentials,
                &[
                    ("Content-Type", "text/calendar; charset=utf-8"),
                    // Anciens serveurs (CalendarServer) : expéditeur et
                    // destinataires aussi en en-têtes.
                    ("Originator", &originator),
                    ("Recipient", &recipients),
                ],
                Some(request.to_ical()),
                MAX_SCHEDULE_RESPONSE_BYTES,
            )
            .await
            .map_err(from_transport)?;
        if !answer.status.is_success() {
            return Err(status_error(answer.status.as_u16()));
        }
        let answers = xml::parse_schedule_response(&answer.body, MAX_FREEBUSY_ATTENDEES)
            .map_err(from_transport)?;
        Ok(answers
            .into_iter()
            .map(|a| FreeBusyAnswer {
                recipient: a.recipient,
                status: a.status,
                data: a.calendar_data,
            })
            .collect())
    }
}
