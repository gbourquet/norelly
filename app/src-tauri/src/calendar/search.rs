//! Commande IPC de la recherche dans l'agenda (ADR-018) : la requête est
//! analysée par le domaine (`EventQuery::parse`), le fuseau et le curseur
//! revalidés (`TimeZoneId::new`, `EventSearchCursor::parse`) ; les refus
//! deviennent des codes. L'instant qui sépare les résultats à venir des
//! passés est lu à la première page, puis gardé dans le curseur.

use norelly_application::account_actor::unix_now;
use norelly_application::calendar::search::SearchEvents;
use norelly_domain::calendar::search::{
    EventQuery, EventSearchCursor, EventSearchPageSize, EventSearchStart,
};
use norelly_domain::calendar::time::{Instant, TimeZoneId};
use norelly_domain::calendar::zone::TimeZoneError;
use norelly_domain::ports::TimeZones;
use tauri::State;

use super::period_dto;
use crate::ipc::{CalendarPlanningDto, FieldDto, IpcError};
use crate::state::AppState;

/// Une page des événements des agendas affichés qui correspondent à
/// `query` (titre, lieu, description) : au plus `limit` résultats (ramené
/// de 1 à 100), une occurrence par événement ou série (la prochaine, ou la
/// dernière si tout est passé), à venir d'abord puis passés ; après le
/// curseur `after` rendu par la page précédente. Heures rendues dans le
/// fuseau IANA `zone` de l'utilisateur.
#[tauri::command]
#[specta::specta]
pub async fn search_calendar_events(
    state: State<'_, AppState>,
    query: String,
    zone: String,
    after: Option<String>,
    limit: u32,
) -> Result<CalendarPlanningDto, IpcError> {
    let query = EventQuery::parse(&query).map_err(|_| IpcError::invalid(FieldDto::Query))?;
    let zone = TimeZoneId::new(&zone).map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    let start = match after {
        Some(raw) => EventSearchStart::After(
            EventSearchCursor::parse(&raw).map_err(|_| IpcError::invalid(FieldDto::Cursor))?,
        ),
        None => EventSearchStart::First(Instant::saturating_from_unix_seconds(unix_now())),
    };
    let services = &state.calendar;
    // Fuseau absent de la base des fuseaux : refusé, comme pour une
    // période.
    if let Err(TimeZoneError::UnknownZone) = services.zones.to_local(&zone, start.now()) {
        return Err(IpcError::invalid(FieldDto::TimeZone));
    }
    let page = SearchEvents {
        index: &services.store,
        expander: &services.expander,
    }
    .execute(&query, start, EventSearchPageSize::new(limit), &zone)
    .await
    .map_err(IpcError::storage)?;
    let period = period_dto(page.period, &zone, &services.zones)?;
    Ok(CalendarPlanningDto {
        occurrences: period.occurrences,
        failed: period.failed,
        next: page.next.map(|cursor| cursor.encode()),
    })
}

#[cfg(test)]
mod tests;
