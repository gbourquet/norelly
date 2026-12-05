//! Commandes IPC d'un événement créé depuis un mail (ADR-018) :
//! préremplir le dialogue d'après un message, retrouver le mail d'origine
//! d'un événement pour le rouvrir.
//!
//! Le lien reçu de l'interface est revalidé par le domaine
//! (`MailLink::new`) ; l'attribution de la citation (« De … le … : »),
//! construite par l'interface dans la langue de l'utilisateur, est
//! assainie comme un texte reçu.

use norelly_application::calendar::from_mail::{FromMailFailure, PrepareEventFromMail};
use norelly_application::contacts::NameSenders;
use norelly_domain::account::AccountId;
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::connection::server_text;
use norelly_domain::ports::{MessageId, MessageLocator};
use norelly_render::compose::MimeComposer;
use tauri::State;

use crate::ipc::{
    ConversationDto, CorrespondentDto, EventFromMailDto, FieldDto, IpcError, MailLinkDto, date_dto,
    id32,
};
use crate::labels::HiddenLabels;
use crate::state::AppState;

/// Lien du domaine d'après celui de l'interface.
pub(crate) fn link_of(dto: &MailLinkDto) -> Result<MailLink, IpcError> {
    let account =
        AccountId::new(i64::from(dto.account)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
    MailLink::new(account, &dto.message_id).map_err(|_| IpcError::invalid(FieldDto::Message))
}

/// Lien pour l'interface.
pub(crate) fn link_dto(link: &MailLink) -> Result<MailLinkDto, IpcError> {
    Ok(MailLinkDto {
        account: id32(link.account().get())?,
        message_id: link.message_id().to_owned(),
    })
}

/// Préremplit le dialogue d'un nouvel événement d'après le message
/// `message` : titre (sujet sans préfixes), description (citation du
/// début du texte, précédée de `attribution`), lien vers le mail.
#[tauri::command]
#[specta::specta]
pub async fn prepare_event_from_message(
    state: State<'_, AppState>,
    message: u32,
    attribution: String,
) -> Result<EventFromMailDto, IpcError> {
    let message =
        MessageId::new(i64::from(message)).ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let prefill = PrepareEventFromMail {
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
    Ok(EventFromMailDto {
        title: prefill.title,
        description: prefill.description,
        mail: prefill.link.as_ref().map(link_dto).transpose()?,
    })
}

/// Conversation à ouvrir pour rouvrir le mail d'origine `link` d'un
/// événement ; `None` si le mail n'est plus là (supprimé), sans erreur.
#[tauri::command]
#[specta::specta]
pub async fn find_linked_mail(
    state: State<'_, AppState>,
    link: MailLinkDto,
) -> Result<Option<ConversationDto>, IpcError> {
    let link = link_of(&link)?;
    let Some(hit) = state
        .mail
        .store
        .find_message(link.account(), link.message_id())
        .await
        .map_err(IpcError::storage)?
    else {
        return Ok(None);
    };
    // Pas encore rattaché à une conversation : rien à ouvrir pour l'instant.
    let Some(conversation) = hit.conversation else {
        return Ok(None);
    };
    let names = NameSenders {
        directory: &state.contacts,
    }
    .execute(hit.from.iter())
    .await;
    let hidden = HiddenLabels::of(&state, std::collections::BTreeSet::from([hit.account])).await?;
    Ok(Some(ConversationDto {
        id: id32(conversation.get())?,
        account: id32(hit.account.get())?,
        mailbox: id32(hit.mailbox.get())?,
        date: date_dto(hit.date),
        subject: hit.subject.clone(),
        senders: hit
            .from
            .iter()
            .map(|f| CorrespondentDto::named(&names, f))
            .collect(),
        messages: 1,
        unread: u32::from(!hit.flags.seen),
        flagged: hit.flags.flagged,
        has_attachments: hit.has_attachments,
        labels: hidden.visible(hit.account, hit.flags.keywords()),
    }))
}

#[cfg(test)]
pub(crate) mod tests;
