//! Invitations envoyées par le serveur de l'agenda en ligne (RFC 6638,
//! ADR-019) : voie d'envoi d'une réunion, pour que le dialogue indique
//! qui envoie les invitations. La voie est décidée par le domaine ; les
//! cas d'usage des réunions la consultent eux-mêmes à l'enregistrement.

use norelly_application::calendar::scheduling::MeetingInvitationRoute;
use norelly_domain::account::AccountId;
use norelly_domain::calendar::remote::scheduling::InvitationRoute;
use norelly_domain::ports::AccountRepository;
use tauri::State;

use super::events::calendar_id;
use crate::ipc::{FieldDto, InvitationRouteDto, IpcError};
use crate::state::AppState;

/// Voie d'envoi des invitations d'une réunion de l'agenda `calendar`
/// organisée par le compte `account` : par mail, ou par le serveur de
/// l'agenda en ligne s'il les envoie lui-même.
#[tauri::command]
#[specta::specta]
pub async fn invitation_route(
    state: State<'_, AppState>,
    calendar: u32,
    account: u32,
) -> Result<InvitationRouteDto, IpcError> {
    let calendar = calendar_id(calendar)?;
    let account =
        AccountId::new(i64::from(account)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
    let found = state
        .accounts
        .get(account)
        .await
        .map_err(IpcError::storage)?
        .ok_or_else(|| IpcError::not_found(FieldDto::Account))?;
    let route = MeetingInvitationRoute {
        store: &state.calendar.store,
    }
    .execute(calendar, found.address())
    .await
    .map_err(IpcError::storage)?;
    Ok(route_dto(route))
}

fn route_dto(route: InvitationRoute) -> InvitationRouteDto {
    match route {
        InvitationRoute::Mail => InvitationRouteDto::Mail,
        InvitationRoute::Server => InvitationRouteDto::Server,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_traduite() {
        assert_eq!(route_dto(InvitationRoute::Mail), InvitationRouteDto::Mail);
        assert_eq!(
            route_dto(InvitationRoute::Server),
            InvitationRouteDto::Server
        );
    }
}
