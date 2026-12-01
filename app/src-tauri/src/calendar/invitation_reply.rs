//! Réponse à une invitation reçue depuis sa carte : Accepter, Peut-être
//! ou Refuser ([`respond_to_invitation`]), avec ou sans envoi d'un message
//! de réponse à l'organisateur.
//!
//! L'interface ne désigne que le message (revalidé par `MessageId::new`) :
//! Rust relit l'invitation qu'il porte et décide si l'utilisateur peut y
//! répondre (`can_respond`). La réponse part du compte qui a reçu
//! l'invitation ; son sujet et son texte, écrits par l'interface (ADR-011),
//! et le commentaire saisi sont revalidés par le domaine (`ItipMail::new`,
//! `ReplyComment::new`).

use std::sync::Arc;

use norelly_application::calendar::imip::SendItip;
use norelly_application::calendar::reply::{ReplyTexts, RespondFailure, RespondToInvitation};
use norelly_domain::calendar::reply::{ReplyComment, ReplyError, Response};
use norelly_domain::ports::{AccountRepository, InvitationStore, MessageId};
use norelly_render::compose::MimeComposer;
use tauri::State;

use crate::ipc::{ErrorCodeDto, FieldDto, InvitationReplyDto, InvitationResponseDto, IpcError};
use crate::state::AppState;
use norelly_application::account_actor::unix_now;

const fn response_of(dto: InvitationResponseDto) -> Response {
    match dto {
        InvitationResponseDto::Accept => Response::Accept,
        InvitationResponseDto::Tentative => Response::Tentative,
        InvitationResponseDto::Decline => Response::Decline,
    }
}

/// Code d'un refus de la réponse.
fn failure(error: RespondFailure) -> IpcError {
    match error {
        RespondFailure::Unavailable => IpcError::new(ErrorCodeDto::InvitationActionUnavailable),
        RespondFailure::NoPrimary => IpcError::new(ErrorCodeDto::CalendarNoPrimary),
        RespondFailure::Reply(ReplyError::InvalidComment) => {
            IpcError::invalid(FieldDto::InvitationComment)
        }
        RespondFailure::Store(e) => IpcError::storage(e),
        // Sujet ou texte écrits par l'interface refusés, message impossible
        // à construire : journalisés.
        error @ (RespondFailure::Reply(_) | RespondFailure::Send(_)) => IpcError::internal(error),
    }
}

/// Répond `response` à l'invitation du message `message` ; envoie le
/// message de réponse `reply` à l'organisateur, ou rien (`None` : réponse
/// silencieuse). La carte et l'agenda se relisent ensuite.
#[tauri::command]
#[specta::specta]
pub async fn respond_to_invitation(
    state: State<'_, AppState>,
    message: u32,
    response: InvitationResponseDto,
    reply: Option<InvitationReplyDto>,
) -> Result<(), IpcError> {
    let message =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let comment = match &reply {
        Some(reply) => ReplyComment::new(&reply.comment)
            .map_err(|_| IpcError::invalid(FieldDto::InvitationComment))?,
        None => ReplyComment::default(),
    };
    // Le compte qui a reçu l'invitation : la réponse part de lui.
    let Some(item) = state
        .mail
        .store
        .message_invitation(message)
        .await
        .map_err(IpcError::storage)?
    else {
        return Err(IpcError::new(ErrorCodeDto::InvitationActionUnavailable));
    };
    let account = state
        .accounts
        .get(item.account)
        .await
        .map_err(IpcError::storage)?
        .ok_or_else(|| IpcError::not_found(FieldDto::Account))?;
    let texts = reply.as_ref().map(|reply| ReplyTexts {
        name: account.display_name().as_str(),
        subject: &reply.subject,
        text: &reply.text,
        comment: comment.clone(),
    });
    let responded = RespondToInvitation {
        invitations: &*state.mail.store,
        calendars: &state.calendar.store,
        decoder: Arc::new(crate::state::calendar_codec()),
        sender: SendItip {
            codec: &crate::state::calendar_codec(),
            composer: &MimeComposer,
            outbox: &*state.mail.compose,
        },
    }
    .execute(
        message,
        std::slice::from_ref(account.address()),
        response_of(response),
        texts.as_ref(),
        unix_now(),
    )
    .await
    .map_err(failure)?;
    if responded.queued.is_some() {
        state.mail.compose_now(account.id()).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
