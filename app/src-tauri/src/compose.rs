//! Commandes IPC de la rédaction.
//!
//! Toute entrée de l'interface est revalidée ici par le domaine (adresses,
//! identifiants de contenus, sujet, tailles) ; le HTML de l'éditeur est
//! réassaini en Rust avant tout envoi (ADR-010). Les chemins des fichiers
//! joints ne viennent jamais de l'interface : sélecteur ouvert par Rust,
//! ou fichiers déposés sur la fenêtre (événement natif) désignés par un
//! jeton.

use std::path::PathBuf;

use norelly_application::account_actor::unix_now;
use norelly_application::compose::{ComposeFailure, PrepareReply, QueueMessage, SaveDraft};
use norelly_application::contacts::SuggestRecipients;
use norelly_domain::compose::ReplyKind;
use norelly_domain::compose::draft::MAX_ATTACHMENTS_BYTES;
use norelly_domain::connection::server_text;
use norelly_domain::ports::{AccountRepository, BlobStore, DraftStore, MessageId, OutboxStore};
use norelly_render::compose::MimeComposer;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::state::AppState;
use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::compose::Threading;
use norelly_domain::compose::draft::{
    ComposeError, Draft, DraftAttachment, Recipient, check_recipient_count,
};
use norelly_domain::compose::outbox::{OutboxState, SendFailure};
use norelly_domain::mailbox::MailboxRole;
use norelly_domain::ports::{
    BlobId, DraftId, MessageListQuery, MessageLocator, OutboxItem, PendingOpStore,
};

use crate::ipc::{
    ComposeKindDto, DraftAttachmentDto, DraftDto, DraftSummaryDto, DraftsDto, ErrorCodeDto,
    FieldDto, IpcError, OutboxItemDto, OutboxStateDto, RecipientDto, RecipientSuggestionDto,
    RemoteDraftDto, SavedDraftDto, SendFailureDto, date_dto, id32,
};

pub(crate) fn recipients_of(list: &[RecipientDto]) -> Result<Vec<Recipient>, IpcError> {
    list.iter()
        .map(|r| {
            EmailAddress::parse(&r.address)
                .map(|a| Recipient::new(&r.name, a))
                .map_err(|_| IpcError::invalid(FieldDto::Address))
        })
        .collect()
}

fn recipients_dto(list: &[Recipient]) -> Vec<RecipientDto> {
    list.iter()
        .map(|r| RecipientDto {
            name: r.name().to_owned(),
            address: r.address().to_string(),
        })
        .collect()
}

/// Compte d'un identifiant de l'interface.
pub fn account_of(raw: u32) -> Result<AccountId, IpcError> {
    AccountId::new(i64::from(raw)).map_err(|_| IpcError::invalid(FieldDto::Account))
}

/// Brouillon d'un identifiant de l'interface.
pub fn draft_id_of(raw: u32) -> Result<DraftId, IpcError> {
    DraftId::new(i64::from(raw)).ok_or_else(|| IpcError::invalid(FieldDto::Draft))
}

/// Brouillon du domaine d'un DTO de l'éditeur, revalidé.
pub fn draft_of(dto: &DraftDto) -> Result<(Option<DraftId>, Draft), IpcError> {
    let id = dto.id.map(draft_id_of).transpose()?;
    let account = account_of(dto.account)?;
    check_recipient_count(dto.to.len() + dto.cc.len() + dto.bcc.len())
        .map_err(ComposeFailure::from)?;
    let mut draft = Draft::empty(account);
    draft.to = recipients_of(&dto.to)?;
    draft.cc = recipients_of(&dto.cc)?;
    draft.bcc = recipients_of(&dto.bcc)?;
    draft.subject.clone_from(&dto.subject);
    draft.html = (!dto.html.is_empty()).then(|| dto.html.clone());
    draft.threading = Threading {
        in_reply_to: dto.in_reply_to.clone(),
        references: dto.references.clone(),
    };
    draft.attachments = dto
        .attachments
        .iter()
        .map(|a| {
            Ok(DraftAttachment {
                blob: BlobId::parse(&a.blob)
                    .ok_or_else(|| IpcError::invalid(FieldDto::Attachment))?,
                file_name: a.file_name.clone(),
                // Type recalculé en Rust : celui de l'interface est ignoré.
                content_type: content_type_of(&a.file_name).to_owned(),
                size: u64::from(a.size),
            })
        })
        .collect::<Result<_, IpcError>>()?;
    Ok((id, draft))
}

/// DTO d'un brouillon.
pub fn draft_dto(id: Option<DraftId>, draft: &Draft) -> Result<DraftDto, IpcError> {
    Ok(DraftDto {
        id: id.map(|i| id32(i.get())).transpose()?,
        account: id32(draft.account.get())?,
        to: recipients_dto(&draft.to),
        cc: recipients_dto(&draft.cc),
        bcc: recipients_dto(&draft.bcc),
        subject: draft.subject.clone(),
        html: draft.html.clone().unwrap_or_default(),
        in_reply_to: draft.threading.in_reply_to.clone(),
        references: draft.threading.references.clone(),
        attachments: draft
            .attachments
            .iter()
            .map(|a| DraftAttachmentDto {
                blob: a.blob.as_str().to_owned(),
                file_name: a.file_name.clone(),
                content_type: a.content_type.clone(),
                size: u32::try_from(a.size).unwrap_or(u32::MAX),
            })
            .collect(),
    })
}

const fn failure_dto(f: SendFailure) -> SendFailureDto {
    match f {
        SendFailure::Unreachable => SendFailureDto::Unreachable,
        SendFailure::Temporary => SendFailureDto::Temporary,
        SendFailure::Rejected => SendFailureDto::Rejected,
        SendFailure::Authentication => SendFailureDto::Authentication,
        SendFailure::Security => SendFailureDto::Security,
        SendFailure::Uncertain => SendFailureDto::Uncertain,
        SendFailure::TooManyAttempts => SendFailureDto::TooManyAttempts,
        SendFailure::EncryptionInterrupted => SendFailureDto::EncryptionInterrupted,
        SendFailure::AuthenticationInterrupted => SendFailureDto::AuthenticationInterrupted,
        SendFailure::Unresponsive => SendFailureDto::Unresponsive,
        SendFailure::MicrosoftSmtpDisabled => SendFailureDto::MicrosoftSmtpDisabled,
    }
}

/// DTO d'un message de la file.
pub fn outbox_dto(item: &OutboxItem) -> Result<OutboxItemDto, IpcError> {
    Ok(OutboxItemDto {
        id: id32(item.id.get())?,
        subject: item.subject.clone(),
        recipients: item.message.recipients.clone(),
        state: match item.entry.state {
            OutboxState::Queued { not_before } => OutboxStateDto::Queued {
                not_before: date_dto(not_before),
            },
            OutboxState::Sending => OutboxStateDto::Sending,
            OutboxState::Sent => OutboxStateDto::Sent,
            OutboxState::Failed(f) => OutboxStateDto::Failed {
                failure: failure_dto(f),
            },
        },
        attempts: item.entry.attempts,
        queued_at: date_dto(item.queued_at),
    })
}

impl From<ComposeFailure> for IpcError {
    fn from(e: ComposeFailure) -> Self {
        match e {
            ComposeFailure::Invalid(e) => match e {
                ComposeError::NoRecipient => Self::new(ErrorCodeDto::NoRecipient),
                ComposeError::TooManyRecipients => Self::new(ErrorCodeDto::TooManyRecipients),
                ComposeError::InvalidSubject => Self::new(ErrorCodeDto::InvalidSubject),
                ComposeError::BodyTooLarge => Self::new(ErrorCodeDto::BodyTooLarge),
                ComposeError::AttachmentsTooLarge => Self::new(ErrorCodeDto::AttachmentsTooLarge),
                ComposeError::TooManyAttachments => Self::new(ErrorCodeDto::TooManyAttachments),
                ComposeError::ScheduleTooFar => Self::new(ErrorCodeDto::ScheduleTooFar),
                ComposeError::InvalidThreading => Self::invalid(FieldDto::Message),
            },
            ComposeFailure::Store(e) => Self::storage(e),
            ComposeFailure::Build(e) => Self::internal(e),
            ComposeFailure::NotFound => Self::not_found(FieldDto::Message),
            ComposeFailure::Download(detail) => {
                Self::new(ErrorCodeDto::DownloadFailed).with_detail(detail)
            }
        }
    }
}

/// Type MIME d'un fichier d'après son extension (sinon
/// `application/octet-stream`).
#[must_use]
pub fn content_type_of(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    }
}

/// Lit au plus `limit` octets d'un fichier ; `None` s'il est plus long
/// (même s'il a grossi depuis `metadata`, ou si sa taille annoncée est
/// fausse, comme celle d'un pseudo-fichier).
pub fn read_bounded(path: &std::path::Path, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok((u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= limit).then_some(bytes))
}

/// Suggestions d'adresses demandées par l'éditeur.
const SUGGESTIONS: usize = 8;

/// Adresses de tous les comptes (jamais reprises dans une réponse).
async fn own_addresses(state: &AppState) -> Result<Vec<EmailAddress>, IpcError> {
    Ok(state
        .accounts
        .list()
        .await
        .map_err(IpcError::storage)?
        .iter()
        .map(|a| a.address().clone())
        .collect())
}

/// Brouillon de départ : nouveau message, réponse, réponse à tous ou
/// transfert de `message`. `attribution` : en-tête de citation construit
/// par l'interface dans la langue de l'utilisateur (ADR-011), nettoyé ici.
#[tauri::command]
#[specta::specta]
pub async fn prepare_compose(
    state: State<'_, AppState>,
    account: u32,
    kind: ComposeKindDto,
    message: Option<u32>,
    attribution: String,
) -> Result<DraftDto, IpcError> {
    let kind = match kind {
        ComposeKindDto::New => return draft_dto(None, &Draft::empty(account_of(account)?)),
        ComposeKindDto::Reply => ReplyKind::Reply,
        ComposeKindDto::ReplyAll => ReplyKind::ReplyAll,
        ComposeKindDto::Forward => ReplyKind::Forward,
        ComposeKindDto::Resume => {
            let message = message
                .and_then(|m| MessageId::new(i64::from(m)))
                .ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
            // Avant tout téléchargement : message du compte demandé, dans
            // son dossier « Brouillons ».
            let account = account_of(account)?;
            let location = state
                .mail
                .store
                .locate(message)
                .await
                .map_err(IpcError::storage)?
                .ok_or_else(|| IpcError::not_found(FieldDto::Message))?;
            let drafts_folder = state
                .mail
                .store
                .action_folders(account)
                .await
                .map_err(IpcError::storage)?
                .into_iter()
                .find(|f| f.role == MailboxRole::Drafts)
                .map(|f| f.id);
            if location.account != account || Some(location.mailbox) != drafts_folder {
                return Err(IpcError::invalid(FieldDto::Message));
            }
            let draft = PrepareReply {
                locator: &*state.mail.store,
                blobs: &*state.mail.blobs,
                composer: &MimeComposer,
                fetcher: &state.mail,
            }
            .resume(message)
            .await?;
            return draft_dto(None, &draft);
        }
    };
    let message = message
        .and_then(|m| MessageId::new(i64::from(m)))
        .ok_or_else(|| IpcError::invalid(FieldDto::Message))?;
    let own = own_addresses(&state).await?;
    let draft = PrepareReply {
        locator: &*state.mail.store,
        blobs: &*state.mail.blobs,
        composer: &MimeComposer,
        fetcher: &state.mail,
    }
    .execute(message, kind, &own, &server_text(attribution.as_bytes()))
    .await?;
    draft_dto(None, &draft)
}

/// Enregistre un brouillon (même incomplet).
#[tauri::command]
#[specta::specta]
pub async fn save_draft(
    state: State<'_, AppState>,
    draft: DraftDto,
) -> Result<SavedDraftDto, IpcError> {
    let (id, draft) = draft_of(&draft)?;
    let saved = SaveDraft {
        drafts: &*state.mail.compose,
    }
    .execute(id, &draft, unix_now())
    .await?;
    state.mail.compose_soon(draft.account).await;
    Ok(SavedDraftDto {
        id: id32(saved.id.get())?,
        revision: u32::try_from(saved.sync.revision).unwrap_or(u32::MAX),
    })
}

/// Met le message en file d'envoi (le brouillon enregistré est retiré) ;
/// renvoie son identifiant dans la file.
#[tauri::command]
#[specta::specta]
pub async fn send_draft(state: State<'_, AppState>, draft: DraftDto) -> Result<u32, IpcError> {
    let (id, draft) = draft_of(&draft)?;
    let account = state
        .accounts
        .get(draft.account)
        .await
        .map_err(IpcError::storage)?
        .ok_or_else(|| IpcError::not_found(FieldDto::Account))?;
    let from = Recipient::new(account.display_name().as_str(), account.address().clone());
    let queued = QueueMessage {
        store: &*state.mail.compose,
        blobs: &*state.mail.blobs,
        composer: &MimeComposer,
    }
    .execute(id, &draft, &from, unix_now())
    .await?;
    state.mail.compose_now(draft.account).await;
    id32(queued.get())
}

/// Programme l'envoi d'un brouillon à `at` (secondes Unix) ; renvoie son
/// identifiant dans la file. Le brouillon reste récupérable avant
/// l'échéance (`unschedule_send`).
#[tauri::command]
#[specta::specta]
pub async fn schedule_draft(
    state: State<'_, AppState>,
    draft: DraftDto,
    at: u32,
) -> Result<u32, IpcError> {
    let (id, draft) = draft_of(&draft)?;
    let account = state
        .accounts
        .get(draft.account)
        .await
        .map_err(IpcError::storage)?
        .ok_or_else(|| IpcError::not_found(FieldDto::Account))?;
    let from = Recipient::new(account.display_name().as_str(), account.address().clone());
    let queued = QueueMessage {
        store: &*state.mail.compose,
        blobs: &*state.mail.blobs,
        composer: &MimeComposer,
    }
    .schedule(id, &draft, &from, unix_now(), i64::from(at))
    .await?;
    state.mail.compose_soon(draft.account).await;
    id32(queued.get())
}

/// Reprend un message programmé pour le modifier : retiré de la file, son
/// brouillon est recréé et renvoyé.
#[tauri::command]
#[specta::specta]
pub async fn unschedule_send(
    state: State<'_, AppState>,
    account: u32,
    id: u32,
) -> Result<DraftDto, IpcError> {
    let account = account_of(account)?;
    let item = outbox_item(&state, account, id).await?;
    let back = state
        .mail
        .compose
        .unschedule(item.id, unix_now())
        .await
        .map_err(IpcError::storage)?
        // Envoi en cours ou déjà fait, ou message mis en file sans échéance.
        .ok_or_else(|| IpcError::new(ErrorCodeDto::OutboxBusy))?;
    state.mail.compose_soon(account).await;
    draft_dto(Some(back.id), &back.draft)
}

/// Brouillons enregistrés d'un compte, du plus récent au plus ancien.
#[tauri::command]
#[specta::specta]
pub async fn list_drafts(state: State<'_, AppState>, account: u32) -> Result<DraftsDto, IpcError> {
    let account = account_of(account)?;
    let drafts = state
        .mail
        .compose
        .drafts(account)
        .await
        .map_err(IpcError::storage)?;
    let local = drafts
        .iter()
        .map(|d| {
            Ok(DraftSummaryDto {
                id: id32(d.id.get())?,
                subject: d.draft.subject.clone(),
                to: d.draft.to.iter().map(|r| r.address().to_string()).collect(),
                updated_at: date_dto(d.updated_at),
            })
        })
        .collect::<Result<Vec<_>, IpcError>>()?;
    // Copies distantes des brouillons locaux : déjà listées.
    let copies: Vec<(String, u32)> = drafts
        .iter()
        .filter_map(|d| d.sync.remote.as_ref())
        .map(|c| (c.mailbox.as_str().to_owned(), c.uid.get()))
        .collect();
    let mut remote = Vec::new();
    let folders = state
        .mail
        .store
        .action_folders(account)
        .await
        .map_err(IpcError::storage)?;
    if let Some(folder) = folders.iter().find(|f| f.role == MailboxRole::Drafts) {
        let page = state
            .mail
            .store
            .page(folder.id, None, 100)
            .await
            .map_err(IpcError::storage)?;
        for item in page.items {
            if copies.contains(&(folder.name.as_str().to_owned(), item.uid.get())) {
                continue;
            }
            remote.push(RemoteDraftDto {
                message: id32(item.id.get())?,
                subject: item.subject,
                date: date_dto(item.date),
            });
        }
    }
    Ok(DraftsDto { local, remote })
}

/// Rouvre un brouillon enregistré.
#[tauri::command]
#[specta::specta]
pub async fn open_draft(state: State<'_, AppState>, id: u32) -> Result<DraftDto, IpcError> {
    let stored = state
        .mail
        .compose
        .draft(draft_id_of(id)?)
        .await
        .map_err(IpcError::storage)?
        .ok_or_else(|| IpcError::not_found(FieldDto::Draft))?;
    draft_dto(Some(stored.id), &stored.draft)
}

/// Abandonne un brouillon (sa copie sur le serveur sera supprimée).
#[tauri::command]
#[specta::specta]
pub async fn discard_draft(state: State<'_, AppState>, id: u32) -> Result<(), IpcError> {
    let removed = state
        .mail
        .compose
        .delete_draft(draft_id_of(id)?)
        .await
        .map_err(IpcError::storage)?;
    if let Some(removed) = removed {
        state.mail.compose_soon(removed.draft.account).await;
    }
    Ok(())
}

/// File d'envoi d'un compte.
#[tauri::command]
#[specta::specta]
pub async fn outbox(
    state: State<'_, AppState>,
    account: u32,
) -> Result<Vec<OutboxItemDto>, IpcError> {
    state
        .mail
        .compose
        .outbox(account_of(account)?)
        .await
        .map_err(IpcError::storage)?
        .iter()
        .map(outbox_dto)
        .collect()
}

async fn outbox_item(
    state: &AppState,
    account: AccountId,
    id: u32,
) -> Result<OutboxItem, IpcError> {
    state
        .mail
        .compose
        .outbox(account)
        .await
        .map_err(IpcError::storage)?
        .into_iter()
        .find(|i| i.id.get() == i64::from(id))
        .ok_or_else(|| IpcError::not_found(FieldDto::Outbox))
}

/// Relance un envoi en échec (décision de l'utilisateur, y compris pour un
/// envoi incertain).
#[tauri::command]
#[specta::specta]
pub async fn retry_send(state: State<'_, AppState>, account: u32, id: u32) -> Result<(), IpcError> {
    let account = account_of(account)?;
    let item = outbox_item(&state, account, id).await?;
    let next = item
        .entry
        .retry(unix_now())
        .map_err(|_| IpcError::new(ErrorCodeDto::OutboxBusy))?;
    if !state
        .mail
        .compose
        .transition(item.id, item.entry, next)
        .await
        .map_err(IpcError::storage)?
    {
        return Err(IpcError::new(ErrorCodeDto::OutboxBusy));
    }
    state.mail.compose_now(account).await;
    Ok(())
}

/// Retire un message de la file, seulement s'il n'est pas en cours
/// d'envoi : en attente, ou en échec.
#[tauri::command]
#[specta::specta]
pub async fn cancel_send(
    state: State<'_, AppState>,
    account: u32,
    id: u32,
) -> Result<(), IpcError> {
    let account = account_of(account)?;
    let item = outbox_item(&state, account, id).await?;
    cancel_item(&*state.mail.compose, &item).await
}

/// Retire `item`, tel qu'il vient d'être lu.
async fn cancel_item(outbox: &impl OutboxStore, item: &OutboxItem) -> Result<(), IpcError> {
    if !matches!(
        item.entry.state,
        OutboxState::Queued { .. } | OutboxState::Failed(_)
    ) {
        return Err(IpcError::new(ErrorCodeDto::OutboxBusy));
    }
    // Seulement s'il est encore dans l'état lu : le travailleur ou une
    // relance ne peut pas le prendre entre-temps.
    if !outbox
        .remove_if(item.id, item.entry)
        .await
        .map_err(IpcError::storage)?
    {
        return Err(IpcError::new(ErrorCodeDto::OutboxBusy));
    }
    Ok(())
}

/// Destinataire saisi ou collé dans l'éditeur, lu et validé par le
/// domaine ([`Recipient::parse`]) : un nom qui imite une adresse est
/// écarté.
#[tauri::command]
#[specta::specta]
pub fn parse_recipient(raw: String) -> Result<RecipientDto, IpcError> {
    let r = Recipient::parse(&raw).map_err(|_| IpcError::invalid(FieldDto::Address))?;
    Ok(RecipientDto {
        name: r.name().to_owned(),
        address: r.address().to_string(),
    })
}

/// Un message peut-il compter `count` destinataires (tous champs
/// confondus), décidé par le domaine ([`check_recipient_count`]) :
/// l'éditeur le demande avant d'ajouter des puces, pour prévenir tout de
/// suite plutôt qu'à l'enregistrement ou à l'envoi. Refus :
/// `TooManyRecipients` (la limite est exportée dans les bindings,
/// `MAX_RECIPIENTS`, pour le texte du message seulement).
#[tauri::command]
#[specta::specta]
pub fn check_recipients(count: u32) -> Result<(), IpcError> {
    // u32 tient dans usize sur les cibles visées ; sinon, au-delà de toute
    // limite.
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    check_recipient_count(count).map_err(|e| ComposeFailure::from(e).into())
}

/// Destinataires proposés pour la saisie : contacts du carnet, puis
/// adresses connues du compte.
#[tauri::command]
#[specta::specta]
pub async fn suggest_contacts(
    state: State<'_, AppState>,
    account: u32,
    text: String,
) -> Result<Vec<RecipientSuggestionDto>, IpcError> {
    let found = SuggestRecipients {
        collected: &*state.mail.store,
        directory: &state.contacts,
    }
    .execute(account_of(account)?, &text, SUGGESTIONS)
    .await
    .map_err(IpcError::storage)?;
    Ok(found
        .into_iter()
        .map(|s| RecipientSuggestionDto {
            name: s.name,
            address: s.address,
            // Identifiant hors de 32 bits : proposée comme adresse simple.
            contact: s.contact.and_then(|id| id32(id.get()).ok()),
        })
        .collect())
}

/// Lit des fichiers choisis (chemins venus du sélecteur ou de l'événement
/// de dépôt, jamais de l'interface) et les range dans le stockage.
async fn store_files(
    state: &AppState,
    account: AccountId,
    paths: Vec<PathBuf>,
) -> Result<Vec<DraftAttachmentDto>, IpcError> {
    let files = tauri::async_runtime::spawn_blocking(move || {
        let mut total = 0_u64;
        let mut files = Vec::new();
        for path in paths {
            let meta = std::fs::metadata(&path)
                .map_err(|e| IpcError::new(ErrorCodeDto::OpenFailed).with_detail(e))?;
            if !meta.is_file() {
                continue;
            }
            let remaining = MAX_ATTACHMENTS_BYTES.saturating_sub(total);
            let bytes = read_bounded(&path, remaining)
                .map_err(|e| IpcError::new(ErrorCodeDto::OpenFailed).with_detail(e))?
                .ok_or_else(|| {
                    IpcError::from(ComposeFailure::from(ComposeError::AttachmentsTooLarge))
                })?;
            total = total.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push((name, bytes));
        }
        Ok::<_, IpcError>(files)
    })
    .await
    .map_err(IpcError::internal)??;
    let mut out = Vec::with_capacity(files.len());
    for (name, bytes) in files {
        let size = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        let blob = state
            .mail
            .blobs
            .put(account, bytes)
            .await
            .map_err(IpcError::storage)?;
        out.push(DraftAttachmentDto {
            blob: blob.as_str().to_owned(),
            content_type: content_type_of(&name).to_owned(),
            file_name: name,
            size,
        });
    }
    Ok(out)
}

/// Joint des fichiers choisis dans le sélecteur du système (titre
/// localisé par l'interface) ; liste vide si l'utilisateur annule.
#[tauri::command]
#[specta::specta]
pub async fn pick_attachments(
    app: AppHandle,
    state: State<'_, AppState>,
    account: u32,
    title: String,
) -> Result<Vec<DraftAttachmentDto>, IpcError> {
    let account = account_of(account)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(server_text(title.as_bytes()))
        .pick_files(move |files| {
            let _ = tx.send(files);
        });
    let Some(files) = rx.await.ok().flatten() else {
        return Ok(Vec::new());
    };
    let paths = files
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .collect();
    store_files(&state, account, paths).await
}

/// Joint les fichiers déposés sur la fenêtre, désignés par leur jeton
/// (événement `files_dropped`).
#[tauri::command]
#[specta::specta]
pub async fn attach_dropped(
    state: State<'_, AppState>,
    account: u32,
    token: u32,
) -> Result<Vec<DraftAttachmentDto>, IpcError> {
    let account = account_of(account)?;
    let paths = state
        .mail
        .take_dropped(token)
        .ok_or_else(|| IpcError::not_found(FieldDto::Attachment))?;
    store_files(&state, account, paths).await
}

#[cfg(test)]
mod tests {
    use norelly_domain::compose::outbox::OutboxEntry;
    use norelly_domain::ports::{OutboxId, OutgoingMessage, StoreError};

    use super::*;
    use norelly_domain::compose::draft::MAX_RECIPIENTS;

    /// Message relancé, puis pris par le travailleur, après la lecture faite
    /// par l'annulation : il reste en file, l'utilisateur en est averti.
    #[tokio::test]
    async fn a_message_relaunched_meanwhile_is_not_cancelled() -> Result<(), StoreError> {
        let store = norelly_test_support::compose_contracts::InMemoryComposeStore::default();
        let account = AccountId::new(1).map_err(|e| StoreError(e.to_string()))?;
        let message = OutgoingMessage {
            from: "alice@example.com".into(),
            recipients: vec!["bob@example.com".into()],
            raw: b"corps".to_vec(),
        };
        let id = store
            .enqueue(account, &message, b"copie", "Sujet", None, 10)
            .await?;
        let failed = OutboxEntry {
            state: OutboxState::Failed(SendFailure::Rejected),
            attempts: 1,
        };
        assert!(
            store
                .transition(id, OutboxEntry::queued(10), failed)
                .await?
        );
        let read = store.outbox(account).await?.remove(0);
        let sending = OutboxEntry {
            state: OutboxState::Sending,
            attempts: 1,
        };
        assert!(store.transition(id, failed, sending).await?);
        assert_eq!(
            cancel_item(&store, &read).await.map_err(|e| e.code),
            Err(ErrorCodeDto::OutboxBusy)
        );
        assert_eq!(store.outbox(account).await?.len(), 1, "gardé en file");
        Ok(())
    }

    fn dto() -> DraftDto {
        DraftDto {
            id: Some(4),
            account: 2,
            to: vec![RecipientDto {
                name: "Bob\r\nBcc: x@y".into(),
                address: " bob@Example.COM ".into(),
            }],
            cc: vec![],
            bcc: vec![RecipientDto {
                name: String::new(),
                address: "cache@example.com".into(),
            }],
            subject: "Bonjour".into(),
            html: "<p>Salut</p>".into(),
            in_reply_to: Some("m1@example.com".into()),
            references: vec!["m0@example.com".into(), "m1@example.com".into()],
            attachments: vec![DraftAttachmentDto {
                blob: "ab".repeat(32),
                file_name: "a.pdf".into(),
                content_type: "application/pdf".into(),
                size: 12,
            }],
        }
    }

    fn code(r: Result<(Option<DraftId>, Draft), IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
        match r {
            Err(e) => (e.code, e.field),
            Ok(_) => panic!("refus attendu"),
        }
    }

    #[test]
    fn drafts_are_revalidated_and_round_trip() {
        let (id, draft) = draft_of(&dto()).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(id.map(DraftId::get), Some(4));
        assert_eq!(draft.account.get(), 2);
        assert_eq!(draft.to[0].address().to_string(), "bob@example.com");
        assert!(!draft.to[0].name().contains(['\r', '\n']), "nom assaini");
        assert_eq!(draft.html.as_deref(), Some("<p>Salut</p>"));
        assert_eq!(draft.threading.references.len(), 2);
        assert_eq!(draft.attachments[0].size, 12);
        let back = draft_dto(id, &draft).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(back.to[0].address, "bob@example.com");
        assert_eq!(back.attachments, dto().attachments);
        assert_eq!((back.id, back.account), (Some(4), 2));
    }

    #[test]
    fn attachment_types_are_recomputed_in_rust() {
        let mut d = dto();
        d.attachments[0].content_type = "text/html".into();
        let (_, draft) = draft_of(&d).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(draft.attachments[0].content_type, "application/pdf");
    }

    #[test]
    fn invalid_editor_input_is_refused() {
        let mut d = dto();
        d.to[0].address = "pas une adresse".into();
        assert_eq!(
            code(draft_of(&d)),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Address))
        );
        let mut d = dto();
        d.attachments[0].blob = "../../etc/passwd".into();
        assert_eq!(
            code(draft_of(&d)),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Attachment))
        );
        let mut d = dto();
        d.account = 0;
        assert_eq!(
            code(draft_of(&d)),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
        );
        let mut d = dto();
        d.id = Some(0);
        assert_eq!(
            code(draft_of(&d)),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Draft))
        );
        let mut d = dto();
        d.to = (0..1000)
            .map(|n| RecipientDto {
                name: String::new(),
                address: format!("a{n}@example.com"),
            })
            .collect();
        assert_eq!(code(draft_of(&d)).0, ErrorCodeDto::TooManyRecipients);
    }

    #[test]
    fn recipient_count_is_checked_by_the_domain() {
        assert!(check_recipients(0).is_ok());
        let max = u32::try_from(MAX_RECIPIENTS).unwrap_or(0);
        assert!(check_recipients(max).is_ok());
        assert_eq!(
            check_recipients(max + 1).err().map(|e| e.code),
            Some(ErrorCodeDto::TooManyRecipients)
        );
        assert_eq!(
            check_recipients(u32::MAX).err().map(|e| e.code),
            Some(ErrorCodeDto::TooManyRecipients)
        );
    }

    #[test]
    fn compose_failures_have_their_codes() {
        let c = |e: ComposeFailure| IpcError::from(e).code;
        assert_eq!(
            c(ComposeError::NoRecipient.into()),
            ErrorCodeDto::NoRecipient
        );
        assert_eq!(
            c(ComposeError::TooManyRecipients.into()),
            ErrorCodeDto::TooManyRecipients
        );
        assert_eq!(
            c(ComposeError::InvalidSubject.into()),
            ErrorCodeDto::InvalidSubject
        );
        assert_eq!(
            c(ComposeError::BodyTooLarge.into()),
            ErrorCodeDto::BodyTooLarge
        );
        assert_eq!(
            c(ComposeError::AttachmentsTooLarge.into()),
            ErrorCodeDto::AttachmentsTooLarge
        );
        assert_eq!(c(ComposeFailure::NotFound), ErrorCodeDto::NotFound);
        assert_eq!(c(StoreError("x".into()).into()), ErrorCodeDto::Storage);
    }

    #[test]
    fn attached_files_are_read_within_the_limit() {
        let dir = std::env::temp_dir().join(format!("norelly-borne-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("f.bin");
        std::fs::write(&path, b"0123456789").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            read_bounded(&path, 10).unwrap_or_else(|e| panic!("{e}")),
            Some(b"0123456789".to_vec())
        );
        assert_eq!(
            read_bounded(&path, 9).unwrap_or_else(|e| panic!("{e}")),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_types_follow_extensions() {
        assert_eq!(content_type_of("Rapport.PDF"), "application/pdf");
        assert_eq!(content_type_of("photo.jpeg"), "image/jpeg");
        assert_eq!(
            content_type_of("sans-extension"),
            "application/octet-stream"
        );
        assert_eq!(content_type_of("piège.exe"), "application/octet-stream");
        // Événement d'agenda joint (envoyé par mail, ou fichier choisi).
        assert_eq!(content_type_of("Réunion.ics"), "text/calendar");
        assert_eq!(content_type_of("AGENDA.ICS"), "text/calendar");
    }

    #[test]
    fn outbox_items_are_projected() {
        let item = |state| OutboxItem {
            id: OutboxId::new(7).unwrap_or_else(|| panic!("id")),
            account: AccountId::new(1).unwrap_or_else(|_| panic!("compte")),
            message: OutgoingMessage {
                from: "moi@example.com".into(),
                recipients: vec!["bob@example.com".into()],
                raw: vec![],
            },
            readable: true,
            sent_copy: vec![],
            subject: "Sujet".into(),
            entry: OutboxEntry { state, attempts: 2 },
            queued_at: 100,
        };
        let dto = outbox_dto(&item(OutboxState::Failed(SendFailure::Uncertain)))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            dto,
            OutboxItemDto {
                id: 7,
                subject: "Sujet".into(),
                recipients: vec!["bob@example.com".into()],
                state: OutboxStateDto::Failed {
                    failure: SendFailureDto::Uncertain
                },
                attempts: 2,
                queued_at: 100,
            }
        );
        let queued = outbox_dto(&item(OutboxState::Queued { not_before: -5 }))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(queued.state, OutboxStateDto::Queued { not_before: 0 });
        let cut = outbox_dto(&item(OutboxState::Failed(
            SendFailure::EncryptionInterrupted,
        )))
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            cut.state,
            OutboxStateDto::Failed {
                failure: SendFailureDto::EncryptionInterrupted
            }
        );
        let interrupted = outbox_dto(&item(OutboxState::Failed(
            SendFailure::AuthenticationInterrupted,
        )))
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            interrupted.state,
            OutboxStateDto::Failed {
                failure: SendFailureDto::AuthenticationInterrupted
            }
        );
        for (failure, dto) in [
            (SendFailure::Unresponsive, SendFailureDto::Unresponsive),
            (
                SendFailure::MicrosoftSmtpDisabled,
                SendFailureDto::MicrosoftSmtpDisabled,
            ),
        ] {
            let item =
                outbox_dto(&item(OutboxState::Failed(failure))).unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(item.state, OutboxStateDto::Failed { failure: dto });
        }
    }
}
