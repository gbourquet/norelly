//! Partage d'un agenda en ligne : possibilité de partager chaque agenda,
//! personnes qui ont accès, inviter, retirer un accès, invitations reçues
//! et réponse.
//!
//! Toute entrée est revalidée par le domaine (identifiants, adresse
//! invitée, nom de repli d'un agenda accepté). La personne à retirer et
//! l'invitation à accepter sont cherchées dans la réponse du serveur,
//! relue à chaque action : l'interface ne désigne jamais une adresse de
//! serveur. Les refus deviennent des codes (ADR-011).

use norelly_application::calendar::sharing::{
    CalendarSharingUseCases, ReceivedInvitation, ReplyOutcome, SharingError, SharingState,
    SharingView,
};
use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::remote::sharing::{
    ShareAccess, ShareError, ShareStatus, Sharee, SharingUnavailable, shared_calendar_name,
};
use norelly_domain::ports::CalDavError;
use norelly_sqlite::SqliteAccountRepository;
use norelly_sqlite::calendar::SqliteCalendarStore;
use norelly_webdav::WebDavClient;
use tauri::State;

use crate::ipc::{
    CalendarSharesDto, CalendarSharingDto, CalendarSharingStateDto, ErrorCodeDto, FieldDto,
    IpcError, ShareAccessDto, ShareInvitationDto, ShareReplyDto, ShareReplyOutcomeDto,
    ShareStatusDto, ShareeDto, id32,
};
use crate::state::{AppSecrets, AppState};

/// Client HTTPS du partage, ou la raison de son absence (TLS
/// indisponible), rendue comme un serveur injoignable.
#[derive(Debug)]
pub struct SharingServices {
    client: Result<WebDavClient, String>,
}

impl SharingServices {
    #[must_use]
    pub fn new(client: Result<WebDavClient, String>) -> Self {
        Self { client }
    }

    fn client(&self) -> Result<&WebDavClient, IpcError> {
        self.client
            .as_ref()
            .map_err(|e| IpcError::new(ErrorCodeDto::CalendarShareUnreachable).with_detail(e))
    }
}

type UseCases<'a> = CalendarSharingUseCases<
    'a,
    WebDavClient,
    WebDavClient,
    SqliteCalendarStore,
    SqliteAccountRepository,
    AppSecrets,
>;

fn use_cases<'a>(state: &'a AppState) -> Result<UseCases<'a>, IpcError> {
    let client = state.sharing.client()?;
    Ok(CalendarSharingUseCases {
        caldav: client,
        sharing: client,
        store: &state.calendar.store,
        accounts: &state.accounts,
        secrets: &state.secrets,
    })
}

fn calendar_of(raw: u32) -> Result<CalendarId, IpcError> {
    CalendarId::new(i64::from(raw)).ok_or_else(|| IpcError::invalid(FieldDto::Calendar))
}

fn account_of(raw: u32) -> Result<AccountId, IpcError> {
    AccountId::new(i64::from(raw)).map_err(|_| IpcError::invalid(FieldDto::Account))
}

const fn unavailable_code(reason: SharingUnavailable) -> ErrorCodeDto {
    match reason {
        SharingUnavailable::NotSynchronized => ErrorCodeDto::CalendarShareNotOnline,
        SharingUnavailable::NotOwner => ErrorCodeDto::CalendarShareNotOwner,
        SharingUnavailable::NotSupported => ErrorCodeDto::CalendarShareNotSupported,
    }
}

/// Échec d'une action de partage, en code.
pub(crate) fn sharing_error(e: SharingError) -> IpcError {
    match e {
        SharingError::Unavailable(reason) => IpcError::new(unavailable_code(reason)),
        SharingError::Share(ShareError::OwnAddress) => {
            IpcError::new(ErrorCodeDto::CalendarShareOwnAddress)
        }
        SharingError::Share(ShareError::TooManySharees) => {
            IpcError::new(ErrorCodeDto::CalendarShareTooMany)
        }
        SharingError::Share(ShareError::UnknownSharee) | SharingError::UnknownInvitation => {
            IpcError::new(ErrorCodeDto::CalendarShareUnknown)
        }
        SharingError::NoPassword => IpcError::new(ErrorCodeDto::CalendarShareNoPassword),
        SharingError::Refused => IpcError::new(ErrorCodeDto::CalendarShareForbidden),
        SharingError::Server(CalDavError::Unauthorized) => {
            IpcError::new(ErrorCodeDto::CalendarShareRefused)
        }
        SharingError::Server(CalDavError::Network(detail)) => {
            IpcError::new(ErrorCodeDto::CalendarShareUnreachable).with_detail(detail)
        }
        SharingError::Server(CalDavError::Timeout) => {
            IpcError::new(ErrorCodeDto::CalendarShareUnreachable)
        }
        SharingError::Server(CalDavError::Certificate(detail)) => {
            IpcError::new(ErrorCodeDto::CalendarShareCertificate).with_detail(detail)
        }
        SharingError::Server(other) => {
            IpcError::new(ErrorCodeDto::CalendarShareServerError).with_detail(other)
        }
        SharingError::Keyring(e) => {
            tracing::warn!(error = %e, "trousseau");
            IpcError::new(ErrorCodeDto::SecretStore)
        }
        SharingError::Store(e) => IpcError::storage(e),
        SharingError::Link(e) => IpcError::storage(e),
    }
}

const fn access_dto(access: ShareAccess) -> ShareAccessDto {
    match access {
        ShareAccess::Read => ShareAccessDto::Read,
        ShareAccess::ReadWrite => ShareAccessDto::ReadWrite,
    }
}

const fn access_of(dto: ShareAccessDto) -> ShareAccess {
    match dto {
        ShareAccessDto::Read => ShareAccess::Read,
        ShareAccessDto::ReadWrite => ShareAccess::ReadWrite,
    }
}

const fn status_dto(status: ShareStatus) -> ShareStatusDto {
    match status {
        ShareStatus::Accepted => ShareStatusDto::Accepted,
        ShareStatus::Pending => ShareStatusDto::Pending,
        ShareStatus::Declined => ShareStatusDto::Declined,
        ShareStatus::Invalid => ShareStatusDto::Invalid,
    }
}

fn sharee_dto(sharee: &Sharee) -> ShareeDto {
    ShareeDto {
        id: sharee.id.as_str().to_owned(),
        address: sharee.id.address().map(|a| a.to_string()),
        name: sharee.name.clone(),
        access: access_dto(sharee.access),
        status: status_dto(sharee.status),
    }
}

fn shares_dto(view: &SharingView) -> CalendarSharesDto {
    CalendarSharesDto {
        sharees: view.sharees.iter().map(sharee_dto).collect(),
        omitted: u32::try_from(view.omitted).unwrap_or(u32::MAX),
    }
}

const fn state_dto(state: SharingState) -> CalendarSharingStateDto {
    match state {
        SharingState::Available => CalendarSharingStateDto::Available,
        SharingState::Unavailable(SharingUnavailable::NotSynchronized) => {
            CalendarSharingStateDto::NotOnline
        }
        SharingState::Unavailable(SharingUnavailable::NotOwner) => {
            CalendarSharingStateDto::NotOwner
        }
        SharingState::Unavailable(SharingUnavailable::NotSupported) => {
            CalendarSharingStateDto::NotSupported
        }
        SharingState::Unknown => CalendarSharingStateDto::Unknown,
    }
}

fn invitation_dto(received: &ReceivedInvitation) -> Result<ShareInvitationDto, IpcError> {
    let invitation = &received.invitation;
    Ok(ShareInvitationDto {
        account_id: id32(received.account.get())?,
        uid: invitation.uid.as_str().to_owned(),
        calendar_name: invitation.name.clone(),
        owner_name: invitation.owner_name.clone(),
        owner_address: invitation.owner.as_ref().map(ToString::to_string),
        fallback_name: shared_calendar_name(invitation)
            .map(|name| name.as_str().to_owned())
            .unwrap_or_default(),
        access: access_dto(invitation.access),
    })
}

/// Possibilité de partager chaque agenda (un agenda en ligne est vérifié
/// auprès de son serveur).
#[tauri::command]
#[specta::specta]
pub async fn calendar_sharing_support(
    state: State<'_, AppState>,
) -> Result<Vec<CalendarSharingDto>, IpcError> {
    let states = use_cases(&state)?.support().await.map_err(sharing_error)?;
    states
        .into_iter()
        .map(|s| {
            Ok(CalendarSharingDto {
                calendar_id: id32(s.calendar.get())?,
                state: state_dto(s.state),
            })
        })
        .collect()
}

/// Personnes qui ont accès à l'agenda `calendar_id`.
#[tauri::command]
#[specta::specta]
pub async fn calendar_shares(
    state: State<'_, AppState>,
    calendar_id: u32,
) -> Result<CalendarSharesDto, IpcError> {
    let calendar = calendar_of(calendar_id)?;
    let view = use_cases(&state)?
        .shares(calendar)
        .await
        .map_err(sharing_error)?;
    Ok(shares_dto(&view))
}

/// Invite `address` à l'agenda avec le droit `access` (ou change son
/// droit) ; personnes qui ont accès ensuite.
#[tauri::command]
#[specta::specta]
pub async fn share_calendar(
    state: State<'_, AppState>,
    calendar_id: u32,
    address: String,
    access: ShareAccessDto,
) -> Result<CalendarSharesDto, IpcError> {
    let calendar = calendar_of(calendar_id)?;
    let address =
        EmailAddress::parse(&address).map_err(|_| IpcError::invalid(FieldDto::Address))?;
    let view = use_cases(&state)?
        .share(calendar, &address, access_of(access))
        .await
        .map_err(sharing_error)?;
    Ok(shares_dto(&view))
}

/// Retire le partage de la personne `sharee` (désignation reçue de
/// [`calendar_shares`]) ; personnes qui ont accès ensuite.
#[tauri::command]
#[specta::specta]
pub async fn unshare_calendar(
    state: State<'_, AppState>,
    calendar_id: u32,
    sharee: String,
) -> Result<CalendarSharesDto, IpcError> {
    let calendar = calendar_of(calendar_id)?;
    let view = use_cases(&state)?
        .unshare(calendar, &sharee)
        .await
        .map_err(sharing_error)?;
    Ok(shares_dto(&view))
}

/// Invitations à un agenda partagé, en attente, de tous les comptes.
#[tauri::command]
#[specta::specta]
pub async fn calendar_share_invitations(
    state: State<'_, AppState>,
) -> Result<Vec<ShareInvitationDto>, IpcError> {
    let received = use_cases(&state)?
        .invitations()
        .await
        .map_err(sharing_error)?;
    received.iter().map(invitation_dto).collect()
}

/// Accepte ou refuse l'invitation `uid` du compte `account_id` ;
/// acceptée, l'agenda est ajouté au compte (nommé par Rust d'après
/// l'invitant si ni le serveur ni l'invitation ne le nomment).
#[tauri::command]
#[specta::specta]
pub async fn reply_calendar_share(
    state: State<'_, AppState>,
    account_id: u32,
    uid: String,
    accept: bool,
) -> Result<ShareReplyDto, IpcError> {
    let account = account_of(account_id)?;
    let outcome = use_cases(&state)?
        .reply(account, &uid, accept)
        .await
        .map_err(sharing_error)?;
    Ok(match outcome {
        ReplyOutcome::Declined => ShareReplyDto {
            outcome: ShareReplyOutcomeDto::Declined,
            calendar_id: None,
        },
        ReplyOutcome::AcceptedNotLinked => ShareReplyDto {
            outcome: ShareReplyOutcomeDto::AcceptedNotLinked,
            calendar_id: None,
        },
        ReplyOutcome::Linked(calendar) => {
            // Agenda ajouté vide : synchronisation quelques secondes après.
            state.online.local_change(calendar);
            ShareReplyDto {
                outcome: ShareReplyOutcomeDto::Linked,
                calendar_id: Some(id32(calendar.get())?),
            }
        }
    })
}

#[cfg(test)]
mod tests;
