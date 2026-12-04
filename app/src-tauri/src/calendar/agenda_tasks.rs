//! Tâches à échéance dans l'agenda : la lecture d'une période des vues
//! (jour, semaine, mois, planning) est complétée par les tâches dont
//! l'échéance y tombe, lues par le port de requête des tâches ; elles ne
//! sont jamais copiées en événements. Les jours et le fuseau reçus sont
//! revalidés par le domaine ; aucun texte destiné à l'utilisateur
//! (ADR-011).

use norelly_application::tasks::agenda::ReadAgendaTasks;
use norelly_calendar::JiffTimeZones;
use norelly_domain::calendar::period::local_days;
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::ports::TimeZones;
use norelly_domain::tasks::agenda::AgendaTask;
use tauri::State;

use super::{date_of, period_error};
use crate::ipc::{CalendarTaskDto, CivilDateDto, FieldDto, IpcError, id32};
use crate::state::AppState;

/// Tâche placée pour l'interface, échéance en heure murale de `zone`.
fn task_dto(item: &AgendaTask, zone: &TimeZoneId) -> Result<CalendarTaskDto, IpcError> {
    let due = JiffTimeZones
        .to_local(zone, item.due)
        .map_err(|_| IpcError::invalid(FieldDto::TimeZone))?
        .local;
    Ok(CalendarTaskDto {
        id: id32(item.stored.id.get())?,
        list: id32(item.stored.list.get())?,
        title: item.stored.task.input().title.clone(),
        due: due.to_string(),
        all_day: item.all_day,
        done: item.stored.task.is_done(),
    })
}

/// Tâches, faites ou non, dont l'échéance tombe du jour `first` (compris)
/// au jour `end` (exclu), de minuit à minuit dans le fuseau IANA `zone` de
/// l'utilisateur ; échéances rendues dans ce fuseau, dans l'ordre de
/// l'agenda (par échéance, les journées entières d'abord).
#[tauri::command]
#[specta::specta]
pub async fn read_calendar_tasks(
    state: State<'_, AppState>,
    first: CivilDateDto,
    end: CivilDateDto,
    zone: String,
) -> Result<Vec<CalendarTaskDto>, IpcError> {
    let zone = TimeZoneId::new(&zone).map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    let range =
        local_days(date_of(first)?, date_of(end)?, &zone, &JiffTimeZones).map_err(period_error)?;
    let tasks = ReadAgendaTasks {
        query: &state.reminders.reminders.tasks,
        zones: &JiffTimeZones,
    }
    .execute(range, &zone)
    .await
    .map_err(IpcError::storage)?;
    tasks.iter().map(|item| task_dto(item, &zone)).collect()
}

#[cfg(test)]
pub(crate) mod tests;
