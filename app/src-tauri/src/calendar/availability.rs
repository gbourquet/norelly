//! Disponibilités d'une réunion et créneaux proposés : celles de
//! l'utilisateur lues dans l'agenda local, celles des participants
//! demandées au serveur de l'agenda en ligne du compte qui organise, s'il
//! est relié (RFC 6638).
//!
//! Toute entrée est revalidée par le domaine (fuseau, jours, durée,
//! adresses, `UID`) ; le mot de passe du serveur est lu au trousseau en
//! Rust, jamais reçu de l'interface. Les heures sont rendues en heures
//! locales du fuseau demandé.

use norelly_application::calendar::availability::{
    AttendeeSource, Availability, AvailabilityFailure, AvailabilityQuery, ReadAvailability,
};
use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::availability::{
    AvailabilityError, AvailabilityWindow, MeetingLength, TimeSlot,
};
use norelly_domain::calendar::freebusy::{MAX_FREEBUSY_ATTENDEES, ParticipantBusy};
use norelly_domain::calendar::time::{Date, TimeZoneId};
use norelly_domain::ports::{AccountRepository, TimeZones};
use tauri::State;

use super::events::uid_of;
use super::reminders::system_now;
use crate::ipc::{
    AttendeeAvailabilityDto, AvailabilityDto, AvailabilityRequestDto, AvailabilitySourceDto,
    ErrorCodeDto, FieldDto, IpcError, TimeSlotDto,
};
use crate::state::AppState;

#[cfg(test)]
mod tests;

/// Octets aléatoires de l'identifiant d'une requête au serveur.
const REQUEST_ID_BYTES: usize = 16;

/// Participants revalidés : au plus [`MAX_FREEBUSY_ATTENDEES`] adresses
/// valides.
fn attendees_of(raw: &[String]) -> Result<Vec<EmailAddress>, IpcError> {
    if raw.len() > MAX_FREEBUSY_ATTENDEES {
        return Err(IpcError::new(ErrorCodeDto::TooManyRecipients));
    }
    raw.iter()
        .map(|a| EmailAddress::parse(a.trim()).map_err(|_| IpcError::invalid(FieldDto::Address)))
        .collect()
}

fn source_dto(source: AttendeeSource) -> AvailabilitySourceDto {
    match source {
        AttendeeSource::NoAttendee => AvailabilitySourceDto::NoAttendee,
        AttendeeSource::NotLinked => AvailabilitySourceDto::NotLinked,
        AttendeeSource::NotSupported => AvailabilitySourceDto::NotSupported,
        AttendeeSource::Unavailable => AvailabilitySourceDto::Unavailable,
        AttendeeSource::Server => AvailabilitySourceDto::Server,
    }
}

/// Périodes en heures locales du fuseau `zone` ; une période hors des
/// années représentables est omise.
fn slots_dto(slots: &[TimeSlot], zone: &TimeZoneId, zones: &impl TimeZones) -> Vec<TimeSlotDto> {
    let local = |instant| {
        zones
            .to_local(zone, instant)
            .ok()
            .map(|t| t.local.to_string())
    };
    slots
        .iter()
        .filter_map(|slot| {
            Some(TimeSlotDto {
                start: local(slot.start())?,
                end: local(slot.end())?,
            })
        })
        .collect()
}

fn availability_dto(
    found: &Availability,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> AvailabilityDto {
    let slots = |s: &[TimeSlot]| slots_dto(s, zone, zones);
    AvailabilityDto {
        own: slots(&found.own),
        own_incomplete: found.own_incomplete,
        attendees: found
            .attendees
            .iter()
            .map(|(address, busy)| AttendeeAvailabilityDto {
                address: address.to_string(),
                busy: match busy {
                    ParticipantBusy::Known(periods) => Some(slots(periods)),
                    ParticipantBusy::Unknown => None,
                },
            })
            .collect(),
        source: source_dto(found.source),
        free: slots(&found.free),
        suggestions: slots(&found.suggestions),
    }
}

fn window_error(e: AvailabilityError) -> IpcError {
    match e {
        AvailabilityError::UnknownZone => IpcError::invalid(FieldDto::TimeZone),
        AvailabilityError::Empty | AvailabilityError::TooLong | AvailabilityError::OutOfRange => {
            IpcError::invalid(FieldDto::Period)
        }
    }
}

fn request_id() -> Result<String, IpcError> {
    let mut bytes = [0_u8; REQUEST_ID_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| IpcError::internal(format!("aléa : {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Disponibilités d'une réunion : celles de l'utilisateur, celles des
/// participants si le serveur du compte qui organise les donne, moments
/// libres pour tous et créneaux proposés.
#[tauri::command]
#[specta::specta]
pub async fn calendar_availability(
    state: State<'_, AppState>,
    request: AvailabilityRequestDto,
) -> Result<AvailabilityDto, IpcError> {
    let services = &state.calendar;
    let zone = TimeZoneId::new(&request.zone).map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    let first = Date::new(request.first.year, request.first.month, request.first.day)
        .map_err(|_| IpcError::invalid(FieldDto::Period))?;
    let window = AvailabilityWindow::new(first, request.days, zone.clone(), &services.zones)
        .map_err(window_error)?;
    let length =
        MeetingLength::new(request.minutes).ok_or_else(|| IpcError::invalid(FieldDto::Period))?;
    let attendees = attendees_of(&request.attendees)?;
    let exclude = request
        .exclude
        .as_deref()
        .map(|uid| uid_of(uid).map(str::to_owned))
        .transpose()?;
    let (organizer, remote) = match request.account {
        Some(raw) => {
            let account =
                AccountId::new(i64::from(raw)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
            let found = state
                .accounts
                .get(account)
                .await
                .map_err(IpcError::storage)?
                .ok_or_else(|| IpcError::not_found(FieldDto::Account))?;
            (
                Some(found.address().clone()),
                state.online.online().remote_access(account).await,
            )
        }
        None => (None, None),
    };
    let online = state.online.online();
    let found = ReadAvailability {
        query: &services.store,
        expander: &services.expander,
        zones: &services.zones,
        free_busy: &online.client,
    }
    .execute(&AvailabilityQuery {
        window,
        length,
        now: system_now(),
        organizer,
        attendees,
        remote,
        request_id: request_id()?,
        exclude,
    })
    .await
    .map_err(|e| match e {
        AvailabilityFailure::Window(e) => window_error(e),
        AvailabilityFailure::Store(e) => IpcError::storage(e),
    })?;
    Ok(availability_dto(&found, &zone, &services.zones))
}
