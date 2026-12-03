//! Commandes IPC de l'import d'un agenda (ADR-018, sur le modèle de
//! l'import d'un carnet, ADR-012) : aperçu d'un fichier choisi dans le
//! sélecteur du système, puis import confirmé dans un agenda existant ou
//! un nouvel agenda.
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
use norelly_domain::calendar::codec::{CalendarCodecError, DecodedCalendar, MAX_ICALENDAR_BYTES};
use norelly_domain::calendar::import::{CalendarImportCounts, CalendarImportError};
use norelly_domain::connection::server_text;
use norelly_domain::ports::{CalendarCodec, CalendarStoreError};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::{calendar_color, calendar_id, calendar_name, calendar_owner, change_error};
use crate::contact_import::{PendingImport, read_bounded_file};
use crate::ipc::{
    CalendarImportCountsDto, CalendarImportDestinationDto, CalendarImportOutcomeDto,
    CalendarImportPreviewDto, CalendarImportTargetDto, ErrorCodeDto, IpcError, id32,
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
/// nom du fichier ou de la pièce jointe) : chiffré pour chaque agenda,
/// gardé avec sa source en attente de confirmation (l'aperçu précédent est
/// périmé).
pub(crate) async fn preview_decoded(
    state: &AppState,
    origin: CalendarImportOrigin,
    file_name: &str,
    decoded: DecodedCalendar,
) -> Result<CalendarImportPreviewDto, IpcError> {
    let preview = PreviewCalendarImport {
        accounts: &state.accounts,
        query: &state.calendar.store,
    }
    .execute(origin, &decoded)
    .await
    .map_err(import_error)?;
    let token = state.calendar.imports.remember((decoded, origin));
    preview_dto(token, file_name, &preview)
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

/// Importe les objets de l'aperçu `token` dans `destination`, en une
/// transaction ; le plan est recalculé contre l'agenda du moment.
#[tauri::command]
#[specta::specta]
pub async fn apply_calendar_import(
    state: State<'_, AppState>,
    token: u32,
    destination: CalendarImportDestinationDto,
) -> Result<CalendarImportOutcomeDto, IpcError> {
    let destination = self::destination(destination)?;
    let pending = &state.calendar.imports;
    let (decoded, origin) = pending
        .take(token)
        .ok_or_else(|| IpcError::new(ErrorCodeDto::CalendarImportExpired))?;
    let outcome = ApplyCalendarImport {
        accounts: &state.accounts,
        store: &state.calendar.store,
    }
    .execute(origin, &decoded, destination)
    .await;
    match outcome {
        Ok(outcome) => {
            state.reminders.changed();
            Ok(CalendarImportOutcomeDto {
                calendar: id32(outcome.calendar.get())?,
                counts: counts_dto(outcome.counts),
            })
        }
        Err(e) => {
            pending.restore(token, (decoded, origin));
            Err(import_error(e))
        }
    }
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
