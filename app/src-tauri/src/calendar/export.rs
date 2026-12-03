//! Commandes IPC du partage de l'agenda : exporter un agenda entier dans
//! un fichier iCalendar ([`export_calendar`]), joindre un événement à un
//! nouveau message ([`prepare_event_mail`]).
//!
//! L'export est préparé avant d'ouvrir le sélecteur d'enregistrement du
//! système (agenda vide ou trop gros : refusé sans rien demander) ; le
//! fichier est écrit en Rust, à l'emplacement choisi dans ce sélecteur
//! (l'interface ne fournit jamais de chemin), de façon atomique comme un
//! export du carnet ([`ExportFile`]). L'événement envoyé par mail est
//! rangé dans le stockage des pièces jointes du compte qui envoie ; le
//! brouillon rendu s'ouvre dans l'éditeur.

use norelly_application::account_actor::unix_now;
use norelly_application::calendar::export::{
    CalendarShareFailure, EventForMail, EventMail, ExportCalendar,
};
use norelly_domain::calendar::export::{CALENDAR_FILE_EXTENSION, CalendarExportError};
use norelly_domain::calendar::time::Instant;
use norelly_domain::compose::draft::{Draft, DraftAttachment};
use norelly_domain::connection::server_text;
use norelly_domain::contact_export::export_label;
use norelly_domain::ports::{BlobId, BlobStore};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::events::{calendar_id, uid_of};
use crate::compose::{account_of, content_type_of, draft_dto};
use crate::contact_export::ExportFile;
use crate::ipc::{CalendarExportOutcomeDto, DraftDto, ErrorCodeDto, FieldDto, IpcError};
use crate::state::AppState;

/// Échec du partage, en code.
pub(crate) fn share_error(e: CalendarShareFailure) -> IpcError {
    match e {
        CalendarShareFailure::UnknownCalendar => IpcError::not_found(FieldDto::Calendar),
        CalendarShareFailure::UnknownEvent => IpcError::not_found(FieldDto::Event),
        CalendarShareFailure::NoAccount => IpcError::not_found(FieldDto::Account),
        CalendarShareFailure::Refused(CalendarExportError::Empty) => {
            IpcError::new(ErrorCodeDto::CalendarExportEmpty)
        }
        CalendarShareFailure::Refused(CalendarExportError::TooLarge) => {
            IpcError::new(ErrorCodeDto::CalendarExportTooLarge)
        }
        CalendarShareFailure::Codec(e) => IpcError::internal(e),
        CalendarShareFailure::Store(e) => IpcError::storage(e),
    }
}

/// Échec d'écriture sur le disque, en code : la borne de taille revérifiée
/// à l'écriture garde le code d'un fichier trop gros.
fn write_error(e: std::io::Error) -> IpcError {
    if e.kind() == std::io::ErrorKind::FileTooLarge {
        return IpcError::new(ErrorCodeDto::CalendarExportTooLarge);
    }
    IpcError::new(ErrorCodeDto::WriteFailed).with_detail(e)
}

/// Nouveau brouillon du compte qui envoie, l'événement `mail` joint (déjà
/// rangé dans le stockage sous `blob`), son titre en sujet.
pub(crate) fn event_draft(mail: EventMail, blob: BlobId) -> Draft {
    let mut draft = Draft::empty(mail.account);
    draft.subject = mail.subject;
    draft.attachments = vec![DraftAttachment {
        blob,
        content_type: content_type_of(&mail.file_name).to_owned(),
        size: u64::try_from(mail.bytes.len()).unwrap_or(u64::MAX),
        file_name: mail.file_name,
    }];
    draft
}

/// Exporte l'agenda `id` entier (affiché ou masqué) : prépare le fichier,
/// ouvre le sélecteur d'enregistrement du système (titre et nom du filtre
/// localisés par l'interface, nom proposé d'après le nom de l'agenda) et
/// l'écrit à l'emplacement choisi ; `None` si l'utilisateur annule.
#[tauri::command]
#[specta::specta]
pub async fn export_calendar(
    app: AppHandle,
    state: State<'_, AppState>,
    id: u32,
    title: String,
    filter: String,
) -> Result<Option<CalendarExportOutcomeDto>, IpcError> {
    let id = calendar_id(id)?;
    let codec = crate::state::calendar_codec();
    let file = ExportCalendar {
        query: &state.calendar.store,
        codec: &codec,
    }
    .execute(id, Instant::saturating_from_unix_seconds(unix_now()))
    .await
    .map_err(share_error)?;

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(server_text(export_label(&title).as_bytes()))
        .add_filter(
            server_text(export_label(&filter).as_bytes()),
            &[CALENDAR_FILE_EXTENSION],
        )
        .set_file_name(file.file_name.clone())
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = path
        .into_path()
        .map_err(|_| IpcError::invalid(FieldDto::Folder))?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let events = u32::try_from(file.events).unwrap_or(u32::MAX);
    tokio::task::spawn_blocking(move || {
        let mut out = ExportFile::create(&path)?;
        out.write(&file.bytes)?;
        out.commit()
    })
    .await
    .map_err(IpcError::internal)?
    .map_err(write_error)?;
    Ok(Some(CalendarExportOutcomeDto {
        events,
        file_name: server_text(file_name.as_bytes()),
    }))
}

/// Nouveau message portant l'événement `uid` de l'agenda `calendar` en
/// pièce jointe iCalendar (série et occurrences modifiées comprises),
/// envoyé par le compte de l'agenda ; pour un agenda « Sur cet
/// ordinateur », par le compte affiché `account` (revalidé), sinon le
/// premier. Le brouillon rendu s'ouvre dans l'éditeur, sans destinataire.
#[tauri::command]
#[specta::specta]
pub async fn prepare_event_mail(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    account: Option<u32>,
) -> Result<DraftDto, IpcError> {
    let calendar = calendar_id(calendar)?;
    let uid = uid_of(&uid)?;
    let shown = account.map(account_of).transpose()?;
    let codec = crate::state::calendar_codec();
    let mail = EventForMail {
        accounts: &state.accounts,
        query: &state.calendar.store,
        codec: &codec,
    }
    .execute(
        calendar,
        uid,
        shown,
        Instant::saturating_from_unix_seconds(unix_now()),
    )
    .await
    .map_err(share_error)?;
    let blob = state
        .mail
        .blobs
        .put(mail.account, mail.bytes.clone())
        .await
        .map_err(IpcError::storage)?;
    draft_dto(None, &event_draft(mail, blob))
}

#[cfg(test)]
mod tests;
