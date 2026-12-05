//! Commandes IPC de l'import d'un agenda (ADR-018, sur le modèle de
//! l'import d'un carnet, ADR-012) : aperçu d'un fichier choisi dans le
//! sélecteur du système, puis import confirmé dans un agenda existant ou
//! un nouvel agenda. Les tâches du fichier (VTODO) ont leur propre partie
//! de l'aperçu et vont dans la liste choisie ; un fichier de tâches seules
//! ne demande ni ne crée aucun agenda.
//!
//! Le fichier est choisi et lu en Rust (taille bornée avant lecture) ;
//! l'interface ne reçoit qu'un aperçu chiffré (pour chaque agenda de
//! destination possible) et un jeton, qu'elle rend pour confirmer. Les
//! objets lus restent ici entre les deux, une seule fois : un jeton périmé
//! ou rejoué est refusé.
//!
//! L'aperçu d'un contenu déjà lu, quelle qu'en soit la source (fichier,
//! pièce jointe d'un mail) et le décodeur, passe par [`preview_decoded`] ;
//! la confirmation et l'abandon sont communs.

use std::path::Path;

use norelly_application::calendar::CalendarFailure;
use norelly_application::calendar::import::{
    ApplyCalendarImport, CalendarImportFailure, CalendarImportOrigin, CalendarImportPreview,
    ImportDestination, PreviewCalendarImport,
};
use norelly_application::tasks::import::{ApplyTaskImport, PreviewTaskImport, TaskImportPreview};
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedCalendar, MAX_ICALENDAR_BYTES};
use norelly_domain::calendar::import::{
    CalendarImportCounts, CalendarImportError, check_file_importable,
};
use norelly_domain::connection::server_text;
use norelly_domain::ports::{CalendarCodec, CalendarStoreError};
use norelly_domain::tasks::list::TaskListId;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::{calendar_color, calendar_id, calendar_name, calendar_owner, change_error};
use crate::contact_import::{PendingImport, read_bounded_file};
use crate::ipc::{
    CalendarImportCountsDto, CalendarImportDestinationDto, CalendarImportOutcomeDto,
    CalendarImportPreviewDto, CalendarImportTargetDto, ErrorCodeDto, FieldDto, IpcError,
    TaskImportPreviewDto, TaskImportTargetDto, id32,
};
use crate::state::{AppState, calendar_codec};

/// Objets lus d'un aperçu d'import d'agenda et leur source (fichier
/// choisi ou pièce jointe), en attente de confirmation.
pub type PendingCalendarImport = PendingImport<(DecodedCalendar, CalendarImportOrigin)>;

/// Extensions proposées par le sélecteur : iCalendar, et vCalendar 1.0
/// (`.vcs`, vieux Outlook et téléphones), traduit par le décodeur.
const CALENDAR_FILE_EXTENSIONS: &[&str] = &["ics", "ical", "icalendar", "ifb", "vcs"];

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn counts_dto(counts: CalendarImportCounts) -> CalendarImportCountsDto {
    CalendarImportCountsDto {
        added: count(counts.added),
        updated: count(counts.updated),
        ignored: count(counts.ignored),
    }
}

/// Aperçu chiffré pour l'interface.
pub(crate) fn preview_dto(
    token: u32,
    file_name: &str,
    preview: &CalendarImportPreview,
    tasks: Option<&TaskImportPreview>,
) -> Result<CalendarImportPreviewDto, IpcError> {
    Ok(CalendarImportPreviewDto {
        token,
        file_name: server_text(file_name.as_bytes()),
        events: count(preview.objects),
        invalid: count(preview.invalid),
        new_calendar: counts_dto(preview.new_calendar),
        calendars: preview
            .calendars
            .iter()
            .map(|target| {
                Ok(CalendarImportTargetDto {
                    calendar: id32(target.calendar.get())?,
                    counts: counts_dto(target.counts),
                    updated_titles: target
                        .updated_titles
                        .iter()
                        .map(|title| server_text(title.as_bytes()))
                        .collect(),
                })
            })
            .collect::<Result<_, IpcError>>()?,
        tasks: tasks.map(task_preview_dto).transpose()?,
    })
}

/// Partie tâches de l'aperçu.
fn task_preview_dto(preview: &TaskImportPreview) -> Result<TaskImportPreviewDto, IpcError> {
    Ok(TaskImportPreviewDto {
        tasks: count(preview.tasks),
        invalid: count(preview.invalid),
        lists: preview
            .lists
            .iter()
            .map(|target| {
                Ok(TaskImportTargetDto {
                    list: id32(target.list.get())?,
                    name: target.name.as_str().to_owned(),
                    is_default: target.default,
                    counts: counts_dto(target.counts),
                })
            })
            .collect::<Result<_, IpcError>>()?,
    })
}

/// Lecture refusée par le décodeur, en code.
fn codec_error(e: CalendarCodecError) -> IpcError {
    IpcError::new(match e {
        CalendarCodecError::TooLarge => ErrorCodeDto::CalendarImportTooLarge,
        CalendarCodecError::TooManyEvents => ErrorCodeDto::CalendarImportTooManyEvents,
        CalendarCodecError::NotICalendar => ErrorCodeDto::CalendarImportUnknownFormat,
    })
}

/// Échec d'un import, en code : fichier refusé, agenda modifié à chaque
/// tentative, agenda de destination refusé (nom pris, agenda ou compte
/// inconnus) ; le reste est une erreur de stockage.
pub(crate) fn import_error(e: CalendarImportFailure) -> IpcError {
    match e {
        CalendarImportFailure::Import(e) => IpcError::new(match e {
            CalendarImportError::NoEvents => ErrorCodeDto::CalendarImportNoEvents,
            CalendarImportError::TooManyEvents => ErrorCodeDto::CalendarImportTooManyEvents,
            CalendarImportError::NotAnAgenda => ErrorCodeDto::CalendarImportNotAnAgenda,
        }),
        CalendarImportFailure::Calendar(CalendarFailure::Store(
            CalendarStoreError::DuplicateUid | CalendarStoreError::UnknownObject,
        )) => IpcError::new(ErrorCodeDto::CalendarImportConflict),
        CalendarImportFailure::Calendar(e) => change_error(e),
    }
}

/// Contenu du fichier `path`, au plus [`MAX_ICALENDAR_BYTES`] octets
/// (fichier ordinaire, lecture bornée).
pub(crate) fn read_calendar_file(path: &Path) -> Result<Vec<u8>, IpcError> {
    read_bounded_file(
        path,
        MAX_ICALENDAR_BYTES,
        ErrorCodeDto::CalendarImportTooLarge,
        ErrorCodeDto::CalendarImportReadFailed,
    )
}

/// Objets d'un contenu lu, par le décodeur de son format (iCalendar ou
/// vCalendar 1.0).
pub(crate) fn decode_calendar(bytes: &[u8]) -> Result<DecodedCalendar, IpcError> {
    calendar_codec().decode(bytes).map_err(codec_error)
}

/// Agenda de destination reçu de l'interface, revalidé par le domaine.
fn destination(dto: CalendarImportDestinationDto) -> Result<ImportDestination, IpcError> {
    Ok(match dto {
        CalendarImportDestinationDto::Existing { calendar } => {
            ImportDestination::Existing(calendar_id(calendar)?)
        }
        CalendarImportDestinationDto::New { owner, name, color } => ImportDestination::New {
            owner: calendar_owner(owner)?,
            name: calendar_name(&name)?,
            color: calendar_color(&color)?,
        },
    })
}

/// Aperçu de l'import d'un contenu déjà lu, venu de `origin` (`file_name` :
/// nom du fichier ou de la pièce jointe) : chiffré pour chaque agenda et,
/// s'il porte des tâches, pour chaque liste de tâches ; gardé avec sa
/// source en attente de confirmation (l'aperçu précédent est périmé). Un
/// fichier qui ne porte que des tâches s'importe aussi
/// ([`check_file_importable`]).
pub(crate) async fn preview_decoded(
    state: &AppState,
    origin: CalendarImportOrigin,
    file_name: &str,
    decoded: DecodedCalendar,
) -> Result<CalendarImportPreviewDto, IpcError> {
    check_file_importable(&decoded).map_err(|e| import_error(e.into()))?;
    let preview = if decoded.objects.is_empty() {
        CalendarImportPreview::default()
    } else {
        PreviewCalendarImport {
            query: &state.calendar.store,
        }
        .execute(origin, &decoded)
        .await
        .map_err(import_error)?
    };
    let tasks = if decoded.tasks.tasks.is_empty() {
        None
    } else {
        Some(
            PreviewTaskImport {
                query: &state.tasks.store,
            }
            .execute(origin, &decoded.tasks)
            .await
            .map_err(IpcError::storage)?,
        )
    };
    let token = state.calendar.imports.remember((decoded, origin));
    preview_dto(token, file_name, &preview, tasks.as_ref())
}

/// Ouvre le sélecteur du système (titre et nom du filtre localisés par
/// l'interface), lit le fichier choisi et en chiffre l'import ; `None` si
/// l'utilisateur annule.
#[tauri::command]
#[specta::specta]
pub async fn preview_calendar_import(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    filter: String,
) -> Result<Option<CalendarImportPreviewDto>, IpcError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(server_text(title.as_bytes()))
        .add_filter(server_text(filter.as_bytes()), CALENDAR_FILE_EXTENSIONS)
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(path) = rx.await.ok().flatten().and_then(|f| f.into_path().ok()) else {
        return Ok(None);
    };
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Lecture et décodage hors des fils asynchrones.
    let decoded = tokio::task::spawn_blocking(move || decode_calendar(&read_calendar_file(&path)?))
        .await
        .map_err(IpcError::internal)??;
    preview_decoded(&state, CalendarImportOrigin::File, &file_name, decoded)
        .await
        .map(Some)
}

/// Importe l'aperçu `token` : ses événements dans `destination`, ses
/// tâches dans la liste `task_list`, chacun en une transaction, le plan
/// recalculé contre l'agenda et la liste du moment. Chacun n'est exigé
/// que si le fichier en porte (aucun agenda créé pour un fichier sans
/// événement) ; un refus rend l'aperçu, qui peut être confirmé de nouveau
/// (ce qui est déjà importé est alors reconnu et ignoré).
#[tauri::command]
#[specta::specta]
pub async fn apply_calendar_import(
    state: State<'_, AppState>,
    token: u32,
    destination: Option<CalendarImportDestinationDto>,
    task_list: Option<u32>,
) -> Result<CalendarImportOutcomeDto, IpcError> {
    let destination = destination.map(self::destination).transpose()?;
    let task_list = task_list.map(crate::tasks::list_id).transpose()?;
    let pending = &state.calendar.imports;
    let (decoded, origin) = pending
        .take(token)
        .ok_or_else(|| IpcError::new(ErrorCodeDto::CalendarImportExpired))?;
    let outcome = apply(&state, &decoded, origin, destination, task_list).await;
    if outcome.is_err() {
        pending.restore(token, (decoded, origin));
    }
    outcome
}

/// Écrit les événements puis les tâches de `decoded` ([`apply_calendar_import`]).
async fn apply(
    state: &AppState,
    decoded: &DecodedCalendar,
    origin: CalendarImportOrigin,
    destination: Option<ImportDestination>,
    task_list: Option<TaskListId>,
) -> Result<CalendarImportOutcomeDto, IpcError> {
    let has_events = !decoded.objects.is_empty();
    let has_tasks = !decoded.tasks.tasks.is_empty();
    let destination = match (has_events, destination) {
        (true, None) => return Err(IpcError::invalid(FieldDto::Calendar)),
        (true, destination) => destination,
        (false, _) => None,
    };
    let task_list = match (has_tasks, task_list) {
        (true, None) => return Err(IpcError::invalid(FieldDto::TaskList)),
        (true, list) => list,
        (false, _) => None,
    };
    let mut result = CalendarImportOutcomeDto {
        calendar: None,
        counts: counts_dto(CalendarImportCounts::default()),
        task_list: None,
        tasks: None,
    };
    if let Some(destination) = destination {
        let outcome = ApplyCalendarImport {
            accounts: &state.accounts,
            store: &state.calendar.store,
        }
        .execute(origin, decoded, destination)
        .await
        .map_err(import_error)?;
        state.calendar_changed(&[outcome.calendar]);
        result.calendar = Some(id32(outcome.calendar.get())?);
        result.counts = counts_dto(outcome.counts);
    }
    if let Some(list) = task_list {
        let counts = ApplyTaskImport {
            store: &state.tasks.store,
        }
        .execute(origin, &decoded.tasks, list)
        .await
        .map_err(crate::tasks::failure)?;
        if counts.added + counts.updated > 0 {
            state.task_list_changed(&[list]);
        }
        result.task_list = Some(id32(list.get())?);
        result.tasks = Some(counts_dto(counts));
    }
    Ok(result)
}

/// Oublie l'aperçu `token` (fenêtre fermée sans importer) : ses objets
/// sont libérés. Sans effet pour un jeton périmé ou inconnu.
#[tauri::command]
#[specta::specta]
pub async fn discard_calendar_import(
    state: State<'_, AppState>,
    token: u32,
) -> Result<(), IpcError> {
    state.calendar.imports.discard(token);
    Ok(())
}

#[cfg(test)]
mod tests;
