//! Commande IPC d'une tâche créée depuis un mail : préremplir sa fiche
//! d'après un message. Le mail d'origine se rouvre ensuite par
//! `find_linked_mail`, comme celui d'un événement.
//!
//! L'attribution des notes (« De … le … : »), construite par l'interface
//! dans la langue de l'utilisateur, est assainie comme un texte reçu.

use norelly_application::tasks::from_mail::{FromMailFailure, PrepareTaskFromMail};
use norelly_domain::connection::server_text;
use norelly_domain::ports::MessageId;
use norelly_render::compose::MimeComposer;
use tauri::State;

use crate::calendar::from_mail::link_dto;
use crate::ipc::{FieldDto, IpcError, TaskFromMailDto};
use crate::state::AppState;

/// Préremplit la fiche d'une nouvelle tâche d'après le message `message` :
/// titre (sujet sans préfixes), notes (`attribution`, puis début du texte
/// cité), lien vers le mail.
#[tauri::command]
#[specta::specta]
pub async fn prepare_task_from_message(
    state: State<'_, AppState>,
    message: u32,
    attribution: String,
) -> Result<TaskFromMailDto, IpcError> {
    let message =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let prefill = PrepareTaskFromMail {
        locator: &*state.mail.store,
        blobs: &*state.mail.blobs,
        composer: &MimeComposer,
    }
    .execute(message, &server_text(attribution.as_bytes()))
    .await
    .map_err(|e| match e {
        FromMailFailure::NotFound => IpcError::not_found(FieldDto::Message),
        FromMailFailure::Store(e) => IpcError::storage(e),
    })?;
    Ok(TaskFromMailDto {
        title: prefill.title,
        notes: prefill.notes,
        mail: prefill.link.as_ref().map(link_dto).transpose()?,
    })
}

#[cfg(test)]
mod tests;
