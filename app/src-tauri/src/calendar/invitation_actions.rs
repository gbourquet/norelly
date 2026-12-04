//! Commandes IPC des actions proposées sur la carte d'une invitation
//! reçue : ajouter à l'agenda l'événement d'une invitation qui n'y est pas
//! (ou plus), retirer de l'agenda l'événement qu'une invitation annule.
//!
//! L'interface ne désigne que le message : l'invitation, l'organisateur,
//! l'agenda et ce qui est proposé sont relus et décidés en Rust (domaine,
//! `itip::updates::review`) ; une action qui n'est pas (ou plus) proposée
//! est refusée.

use norelly_application::calendar::invitations::{
    AddInvitationToCalendar, InvitationActionFailure, RemoveCancelledEvent,
};
use norelly_domain::ports::{CalendarStoreError, MessageId};
use std::sync::Arc;

use tauri::State;

use crate::ipc::{ErrorCodeDto, FieldDto, IpcError, id32};
use crate::state::AppState;

fn message_of(raw: u32) -> Result<MessageId, IpcError> {
    MessageId::new(i64::from(raw)).ok_or_else(|| IpcError::invalid(FieldDto::Message))
}

pub(crate) fn failure(e: InvitationActionFailure) -> IpcError {
    match e {
        InvitationActionFailure::NotFound => IpcError::not_found(FieldDto::Message),
        InvitationActionFailure::NotProposed => {
            IpcError::new(ErrorCodeDto::InvitationActionUnavailable)
        }
        InvitationActionFailure::NoPrimaryCalendar => {
            IpcError::new(ErrorCodeDto::CalendarNoPrimary)
        }
        InvitationActionFailure::Calendar(e) => match e {
            norelly_application::calendar::CalendarFailure::Store(
                CalendarStoreError::UnknownCalendar | CalendarStoreError::UnknownObject,
            ) => IpcError::new(ErrorCodeDto::InvitationActionUnavailable),
            other => IpcError::storage(other),
        },
    }
}

/// Ajoute à l'agenda principal du compte l'événement de l'invitation du
/// message `message`, quand sa carte le propose ; renvoie l'agenda où il
/// entre.
#[tauri::command]
#[specta::specta]
pub async fn add_invitation_to_calendar(
    state: State<'_, AppState>,
    message: u32,
) -> Result<u32, IpcError> {
    let id = message_of(message)?;
    let calendar = AddInvitationToCalendar {
        invitations: &*state.mail.store,
        accounts: &state.accounts,
        calendars: &state.calendar.store,
        codec: Arc::new(crate::state::calendar_codec()),
    }
    .execute(id)
    .await
    .map_err(failure)?;
    state.calendar_changed(&[calendar]);
    id32(calendar.get())
}

/// Retire de l'agenda l'événement (ou les occurrences) qu'annule
/// l'invitation du message `message`, quand sa carte le propose.
#[tauri::command]
#[specta::specta]
pub async fn remove_cancelled_event(
    state: State<'_, AppState>,
    message: u32,
) -> Result<(), IpcError> {
    let id = message_of(message)?;
    let calendar = RemoveCancelledEvent {
        invitations: &*state.mail.store,
        accounts: &state.accounts,
        calendars: &state.calendar.store,
        codec: Arc::new(crate::state::calendar_codec()),
    }
    .execute(id)
    .await
    .map_err(failure)?;
    state.calendar_changed(&[calendar]);
    Ok(())
}

#[cfg(test)]
mod tests;
