//! Disponibilités d'une réunion et créneaux proposés : celles de
//! l'utilisateur, lues dans l'agenda local (occurrences des séries
//! comprises), et celles des participants, demandées au serveur d'agenda
//! en ligne du compte qui organise (RFC 6638) quand il est relié et le
//! permet ; sinon, seulement celles de l'utilisateur.
//!
//! Les règles (ce qui occupe, heures de travail, créneaux, lecture des
//! réponses du serveur) sont dans `norelly_domain::calendar::availability`
//! et `norelly_domain::calendar::freebusy`.

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::availability::{
    AvailabilityError, AvailabilityWindow, MAX_SUGGESTIONS, MeetingLength, TimeSlot, WorkingHours,
    busy_periods, free_slots, merge_busy, suggest_slots,
};
use norelly_domain::calendar::freebusy::{
    FreeBusyError, FreeBusyRequest, ParticipantBusy, combined_busy, read_answers,
};
use norelly_domain::calendar::remote::{DavCredentials, RemoteCalendarSettings};
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{
    CalendarQuery, FreeBusyClient, RecurrenceExpander, StoreError, TimeZones,
};

use super::ReadPeriod;

#[cfg(test)]
mod tests;

/// Lecture des disponibilités impossible.
#[derive(Debug, thiserror::Error)]
pub enum AvailabilityFailure {
    /// Jours examinés refusés (fuseau retiré de la base).
    #[error(transparent)]
    Window(#[from] AvailabilityError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Accès à l'agenda en ligne du compte qui organise : réglages et
/// identifiants (secret lu au trousseau par l'appelant).
#[derive(Debug, Clone)]
pub struct RemoteAccess {
    pub settings: RemoteCalendarSettings,
    pub credentials: DavCredentials,
}

/// Disponibilités demandées.
#[derive(Debug, Clone)]
pub struct AvailabilityQuery {
    /// Jours examinés, dans le fuseau de l'utilisateur.
    pub window: AvailabilityWindow,
    /// Durée de la réunion.
    pub length: MeetingLength,
    /// Instant courant : aucun créneau avant.
    pub now: Instant,
    /// Adresse du compte qui organise ; sans elle, les participants ne
    /// sont pas interrogés.
    pub organizer: Option<EmailAddress>,
    /// Participants à interroger.
    pub attendees: Vec<EmailAddress>,
    /// Agenda en ligne du compte qui organise, s'il est relié.
    pub remote: Option<RemoteAccess>,
    /// Identifiant de la requête au serveur, tiré au hasard par
    /// l'appelant.
    pub request_id: String,
    /// `UID` de la réunion modifiée : elle n'occupe pas son propre
    /// créneau.
    pub exclude: Option<String>,
}

/// D'où viennent les disponibilités des participants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttendeeSource {
    /// Aucun participant à interroger.
    NoAttendee,
    /// Le compte qui organise n'a pas d'agenda en ligne relié.
    NotLinked,
    /// Le serveur ne propose pas les disponibilités (pas de boîte
    /// d'envoi).
    NotSupported,
    /// Le serveur n'a pas répondu (injoignable, refus, réponse
    /// illisible).
    Unavailable,
    /// Le serveur a répondu (certains participants peuvent rester
    /// inconnus).
    Server,
}

/// Disponibilités d'une réunion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Availability {
    /// Périodes où l'utilisateur est occupé, triées et fusionnées.
    pub own: Vec<TimeSlot>,
    /// Une partie de l'agenda n'a pas pu être lue (série impossible à
    /// développer) : l'utilisateur peut être occupé ailleurs.
    pub own_incomplete: bool,
    /// Disponibilités de chaque participant, dans l'ordre demandé.
    pub attendees: Vec<(EmailAddress, ParticipantBusy)>,
    pub source: AttendeeSource,
    /// Moments libres pour tous ceux dont les disponibilités sont
    /// connues, pendant les heures de travail.
    pub free: Vec<TimeSlot>,
    /// Créneaux proposés.
    pub suggestions: Vec<TimeSlot>,
}

/// Cas d'usage : disponibilités d'une réunion et créneaux proposés.
#[derive(Debug)]
pub struct ReadAvailability<'a, Q, X, Z, F> {
    pub query: &'a Q,
    pub expander: &'a X,
    pub zones: &'a Z,
    pub free_busy: &'a F,
}

impl<Q, X, Z, F> ReadAvailability<'_, Q, X, Z, F>
where
    Q: CalendarQuery,
    X: RecurrenceExpander + Clone + 'static,
    Z: TimeZones,
    F: FreeBusyClient,
{
    /// Disponibilités de `request`. Un échec du serveur ne fait pas
    /// échouer la lecture : les participants restent inconnus.
    pub async fn execute(
        &self,
        request: &AvailabilityQuery,
    ) -> Result<Availability, AvailabilityFailure> {
        let range = request.window.range();
        let period = ReadPeriod {
            query: self.query,
            expander: self.expander,
        }
        .execute(range, request.window.zone())
        .await?;
        let own = merge_busy(busy_periods(
            period
                .occurrences
                .iter()
                .map(|o| (&period.objects[o.object].object, &o.occurrence))
                .filter(|(object, _)| request.exclude.as_deref() != Some(object.uid())),
        ));
        let (source, attendees) = self.attendees(request).await;
        let busy = combined_busy(&own, &attendees);
        let free = free_slots(
            &request.window,
            &WorkingHours::default(),
            &busy,
            request.now,
            request.length,
            self.zones,
        )?;
        let suggestions = suggest_slots(&free, request.length, MAX_SUGGESTIONS);
        Ok(Availability {
            own,
            own_incomplete: !period.failed.is_empty(),
            attendees,
            source,
            free,
            suggestions,
        })
    }

    /// Disponibilités des participants, demandées au serveur du compte
    /// qui organise ; inconnues s'il n'est pas relié ou ne répond pas.
    async fn attendees(
        &self,
        request: &AvailabilityQuery,
    ) -> (AttendeeSource, Vec<(EmailAddress, ParticipantBusy)>) {
        let unknown = |source| {
            let all = request
                .attendees
                .iter()
                .map(|a| (a.clone(), ParticipantBusy::Unknown))
                .collect();
            (source, all)
        };
        if request.attendees.is_empty() {
            return unknown(AttendeeSource::NoAttendee);
        }
        let (Some(organizer), Some(remote)) = (&request.organizer, &request.remote) else {
            return unknown(AttendeeSource::NotLinked);
        };
        let range = request.window.range();
        let freebusy = match FreeBusyRequest::new(
            &request.request_id,
            organizer.clone(),
            &request.attendees,
            range,
            request.now,
        ) {
            Ok(freebusy) => freebusy,
            // Seul l'organisateur est invité.
            Err(FreeBusyError::NoAttendee) => return unknown(AttendeeSource::NoAttendee),
            Err(FreeBusyError::InvalidId) => return unknown(AttendeeSource::Unavailable),
        };
        let server = remote.settings.server();
        let outbox = match self
            .free_busy
            .schedule_outbox(server, &remote.settings.origin(), &remote.credentials)
            .await
        {
            Ok(Some(outbox)) => outbox,
            Ok(None) => return unknown(AttendeeSource::NotSupported),
            Err(error) => {
                tracing::info!(%error, "boîte d'envoi de l'agenda en ligne introuvable");
                return unknown(AttendeeSource::Unavailable);
            }
        };
        match self
            .free_busy
            .query(&outbox, &remote.credentials, &freebusy)
            .await
        {
            Ok(answers) => (
                AttendeeSource::Server,
                read_answers(&request.attendees, &answers, range),
            ),
            Err(error) => {
                tracing::info!(%error, "disponibilités des participants indisponibles");
                unknown(AttendeeSource::Unavailable)
            }
        }
    }
}
