//! Commande IPC de l'export d'une liste de tâches dans un fichier
//! iCalendar ([`export_task_list`]), sur le modèle de l'export d'un agenda :
//! fichier préparé avant d'ouvrir le sélecteur d'enregistrement du système
//! (liste vide ou trop grosse : refusée sans rien demander), écrit en Rust
//! à l'emplacement choisi, de façon atomique ([`ExportFile`]).

use norelly_application::account_actor::unix_now;
use norelly_application::tasks::export::{ExportTaskList, TaskExportFailure};
use norelly_domain::calendar::export::{CALENDAR_FILE_EXTENSION, CalendarExportError};
use norelly_domain::calendar::time::Instant;
use norelly_domain::connection::server_text;
use norelly_domain::contact_export::export_label;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::list_id;
use crate::contact_export::ExportFile;
use crate::ipc::{ErrorCodeDto, FieldDto, IpcError, TaskListExportOutcomeDto};
use crate::state::AppState;

/// Échec de l'export, en code.
fn export_failure(e: TaskExportFailure) -> IpcError {
    match e {
        TaskExportFailure::UnknownList => IpcError::not_found(FieldDto::TaskList),
        TaskExportFailure::Refused(CalendarExportError::Empty) => {
            IpcError::new(ErrorCodeDto::TaskListExportEmpty)
        }
        TaskExportFailure::Refused(CalendarExportError::TooLarge) => {
            IpcError::new(ErrorCodeDto::TaskListExportTooLarge)
        }
        TaskExportFailure::Codec(e) => IpcError::internal(e),
        TaskExportFailure::Store(e) => IpcError::storage(e),
    }
}

/// Échec d'écriture sur le disque, en code : la borne de taille revérifiée
/// à l'écriture garde le code d'une liste trop grosse.
fn write_error(e: std::io::Error) -> IpcError {
    if e.kind() == std::io::ErrorKind::FileTooLarge {
        return IpcError::new(ErrorCodeDto::TaskListExportTooLarge);
    }
    IpcError::new(ErrorCodeDto::WriteFailed).with_detail(e)
}

/// Exporte la liste de tâches `id` entière (faites comprises) : prépare le
/// fichier, ouvre le sélecteur d'enregistrement du système (titre et nom
/// du filtre localisés par l'interface, nom proposé d'après le nom de la
/// liste) et l'écrit à l'emplacement choisi ; `None` si l'utilisateur
/// annule.
#[tauri::command]
#[specta::specta]
pub async fn export_task_list(
    app: AppHandle,
    state: State<'_, AppState>,
    id: u32,
    title: String,
    filter: String,
) -> Result<Option<TaskListExportOutcomeDto>, IpcError> {
    let id = list_id(id)?;
    let codec = crate::state::calendar_codec();
    let file = ExportTaskList {
        query: &state.tasks.store,
        codec: &codec,
    }
    .execute(id, Instant::saturating_from_unix_seconds(unix_now()))
    .await
    .map_err(export_failure)?;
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
    let tasks = u32::try_from(file.tasks).unwrap_or(u32::MAX);
    tokio::task::spawn_blocking(move || {
        let mut out = ExportFile::create(&path)?;
        out.write(&file.bytes)?;
        out.commit()
    })
    .await
    .map_err(IpcError::internal)?
    .map_err(write_error)?;
    Ok(Some(TaskListExportOutcomeDto {
        tasks,
        file_name: server_text(file_name.as_bytes()),
    }))
}

#[cfg(test)]
mod tests {
    use norelly_domain::calendar::codec::CalendarCodecError;
    use norelly_domain::ports::StoreError;

    use super::*;

    fn code(e: IpcError) -> (ErrorCodeDto, Option<FieldDto>) {
        (e.code, e.field)
    }

    #[test]
    fn refus_de_l_export_en_codes() {
        assert_eq!(
            code(export_failure(TaskExportFailure::UnknownList)),
            (ErrorCodeDto::NotFound, Some(FieldDto::TaskList))
        );
        assert_eq!(
            code(export_failure(TaskExportFailure::Refused(
                CalendarExportError::Empty
            ))),
            (ErrorCodeDto::TaskListExportEmpty, None)
        );
        assert_eq!(
            code(export_failure(TaskExportFailure::Refused(
                CalendarExportError::TooLarge
            ))),
            (ErrorCodeDto::TaskListExportTooLarge, None)
        );
        assert_eq!(
            code(export_failure(TaskExportFailure::Codec(
                CalendarCodecError::NotICalendar
            ))),
            (ErrorCodeDto::Internal, None)
        );
        assert_eq!(
            code(export_failure(TaskExportFailure::Store(StoreError(
                "x".into()
            )))),
            (ErrorCodeDto::Storage, None)
        );
        assert_eq!(
            code(write_error(std::io::Error::from(
                std::io::ErrorKind::FileTooLarge
            ))),
            (ErrorCodeDto::TaskListExportTooLarge, None)
        );
    }
}
