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

use norelly_application::calendar::attachment::{AttachmentContent, CalendarAttachment};
use norelly_application::calendar::import::CalendarImportOrigin;
use norelly_domain::calendar::attachment::{AttachedCalendar, is_calendar_attachment};
use norelly_domain::calendar::codec::MAX_ICALENDAR_BYTES;
use norelly_domain::calendar::event::{Event, EventTime};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::fetch_policy::PartPath;
use norelly_domain::ports::{MessageId, TimeZones};
use tauri::State;

use super::events::user_zone;
use super::import::preview_decoded;
use crate::ipc::{
    AttachedEventDto, CalendarAttachmentDto, CalendarImportPreviewDto, FieldDto, IpcError,
};
use crate::state::AppState;

/// Le fichier d'agenda joint `part` du message `message`, s'il propose
/// un ajout à l'agenda ; `None` sinon (autre pièce jointe, invitation,
/// contenu illisible ou démesuré, fichiers d'agenda du message déjà lus
/// en nombre maximal). Une partie différée est d'abord téléchargée ; une
/// partie déjà lue n'est ni relue ni décodée de nouveau (lecteur partagé,
/// `CalendarAttachmentReader`).
pub(crate) async fn read_calendar_attachment(
    state: &AppState,
    message: u32,
    part: &str,
) -> Result<Option<Arc<CalendarAttachment>>, IpcError> {
    let id =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let path = PartPath::parse(part).ok_or_else(|| IpcError::invalid(FieldDto::Part))?;
    let fetch = async {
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
        Ok(Some(AttachmentContent {
            name: content.name,
            bytes: content.bytes,
        }))
    };
    state.calendar.attachments.read(id, &path, fetch).await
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
        .map(|found| attachment_dto(&found.offer, &zone, &state.calendar.zones)))
}

/// Aperçu de l'import du fichier d'agenda joint `part` du message
/// `message`, comme celui d'un fichier choisi (même jeton, confirmé par
/// `apply_calendar_import`) ; `None` s'il ne propose rien.
#[tauri::command]
#[specta::specta]
pub async fn preview_calendar_attachment_import(
    state: State<'_, AppState>,
    message: u32,
    part: String,
) -> Result<Option<CalendarImportPreviewDto>, IpcError> {
    let Some(found) = read_calendar_attachment(&state, message, &part).await? else {
        return Ok(None);
    };
    // Le fichier déjà lu à l'ouverture du message est repris tel quel.
    let name = found.name.clone().unwrap_or_default();
    preview_decoded(
        &state,
        CalendarImportOrigin::MailAttachment,
        &name,
        found.decoded.clone(),
    )
    .await
    .map(Some)
}

#[cfg(test)]
mod tests;
