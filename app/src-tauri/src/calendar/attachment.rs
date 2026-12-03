//! Fichier d'agenda joint à un mail (billet, réservation, programme) :
//! ce qu'il propose d'ajouter à l'agenda ([`calendar_attachment`]).
//!
//! L'interface ne fournit que le message, le chemin de la partie et le
//! fuseau de l'utilisateur, revalidés ici (`MessageId::new`,
//! `PartPath::parse`, port des fuseaux) ; la partie est lue en Rust, bornée
//! à la taille d'un fichier iCalendar ([`MAX_ICALENDAR_BYTES`]) ; ce qui
//! s'ajoute ou non est décidé par le domaine
//! (`norelly_domain::calendar::attachment`).

use std::sync::Arc;

use norelly_application::calendar::attachment::{
    CALENDAR_ATTACHMENT_READ_TIMEOUT, CalendarAttachment, ReadCalendarAttachment,
};
use norelly_domain::calendar::attachment::{AttachedCalendar, is_calendar_attachment};
use norelly_domain::calendar::codec::MAX_ICALENDAR_BYTES;
use norelly_domain::calendar::event::{Event, EventTime};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::fetch_policy::PartPath;
use norelly_domain::ports::{MessageId, TimeZones};
use tauri::State;

use super::events::user_zone;
use crate::ipc::{AttachedEventDto, CalendarAttachmentDto, FieldDto, IpcError};
use crate::state::AppState;

/// Le fichier d'agenda joint `part` du message `message`, s'il propose
/// un ajout à l'agenda ; `None` sinon (autre pièce jointe, invitation,
/// contenu illisible ou démesuré). Une partie différée est d'abord
/// téléchargée.
pub(crate) async fn read_calendar_attachment(
    state: &AppState,
    message: u32,
    part: &str,
) -> Result<Option<CalendarAttachment>, IpcError> {
    let id =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let path = PartPath::parse(part).ok_or_else(|| IpcError::invalid(FieldDto::Part))?;
    let content = state
        .mail
        .part(id, &path)
        .await?
        .ok_or_else(|| IpcError::not_found(FieldDto::Part))?;
    if !is_calendar_attachment(&content.media_type, content.name.as_deref())
        || content.bytes.len() > MAX_ICALENDAR_BYTES
    {
        return Ok(None);
    }
    Ok(ReadCalendarAttachment {
        codec: Arc::new(crate::state::calendar_codec()),
        timeout: CALENDAR_ATTACHMENT_READ_TIMEOUT,
    }
    .execute(content.bytes)
    .await)
}

/// Début de `event` : sa date pour une journée entière, sinon l'heure
/// murale dans le fuseau `zone` ; `None` si le fuseau de l'événement est
/// inconnu.
fn start_of(event: &Event, zone: &TimeZoneId, zones: &impl TimeZones) -> Option<String> {
    match &event.input().start {
        EventTime::Date(date) => Some(date.to_string()),
        start => {
            let instant = start.instant(zone, zones).ok()?;
            Some(zones.to_local(zone, instant).ok()?.local.to_string())
        }
    }
}

/// Ce que propose un fichier d'agenda joint, heures dans le fuseau `zone`.
pub(crate) fn attachment_dto(
    offer: &AttachedCalendar,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> CalendarAttachmentDto {
    match offer {
        AttachedCalendar::One(event) => CalendarAttachmentDto {
            events: 1,
            event: Some(AttachedEventDto {
                title: event.input().title.clone(),
                location: event.input().location.clone(),
                start: start_of(event, zone, zones),
                all_day: event.is_all_day(),
                recurring: event.is_recurring(),
            }),
        },
        AttachedCalendar::Several(count) => CalendarAttachmentDto {
            events: u32::try_from(*count).unwrap_or(u32::MAX),
            event: None,
        },
    }
}

/// Ce que propose le fichier d'agenda joint `part` du message `message`
/// (heures dans le fuseau `zone` de l'utilisateur) ; `None` s'il ne
/// propose rien.
#[tauri::command]
#[specta::specta]
pub async fn calendar_attachment(
    state: State<'_, AppState>,
    message: u32,
    part: String,
    zone: String,
) -> Result<Option<CalendarAttachmentDto>, IpcError> {
    let zone = user_zone(&state, &zone)?;
    Ok(read_calendar_attachment(&state, message, &part)
        .await?
        .map(|read| attachment_dto(&read.offer, &zone, &state.calendar.zones)))
}

#[cfg(test)]
mod tests;
