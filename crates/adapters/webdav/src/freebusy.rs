//! Disponibilités des participants (RFC 6638) sur le client CalDAV :
//! requête `VFREEBUSY` postée sur la boîte d'envoi annoncée par le serveur
//! pour l'envoi des invitations (déjà revalidée par le domaine,
//! `ServerScheduling`).
//!
//! La réponse (`schedule-response`) est bornée et rendue brute : le
//! domaine revalide destinataires, statuts et périodes.

use norelly_domain::calendar::freebusy::{
    FreeBusyAnswer, FreeBusyRequest, MAX_FREEBUSY_ATTENDEES, MAX_SCHEDULE_RESPONSE_BYTES,
};
use norelly_domain::calendar::remote::{DavCredentials, DavUrl};
use norelly_domain::ports::{CalDavError, FreeBusyClient};

use crate::caldav::{from_transport, status_error};
use crate::client::WebDavClient;
use crate::xml;

impl FreeBusyClient for WebDavClient {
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
