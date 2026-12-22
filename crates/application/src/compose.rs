//! Cas d'usage de la rédaction : brouillons, préparation d'une
//! réponse, mise en file, envoi SMTP, copies dans « Envoyés » et
//! « Brouillons ».
//!
//! Les règles (destinataires, sujets, fil, validation, états de la file,
//! politique de copie) sont dans `norelly_domain::compose` ; ce module
//! orchestre les ports. Les étapes qui demandent une session IMAP
//! ([`FileSentCopies`], [`SyncDrafts`]) sont regroupées par
//! [`crate::compose_worker`], qui n'ouvre une connexion que s'il y a du
//! travail.

use std::collections::BTreeMap;

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::compose::draft::{
    ComposeError, Draft, DraftAttachment, MAX_ATTACHMENTS, MAX_ATTACHMENTS_BYTES, Recipient,
    RemoteCopy, remote_drafts_supported,
};
use norelly_domain::compose::outbox::{
    OutboxEntry, OutboxState, SendFailure, next_send_connection, sent_copy_needed,
};
use norelly_domain::compose::{
    ReplyKind, Threading, forward_subject, quote, reply_recipients, reply_subject, reply_threading,
    resumed_threading,
};
use norelly_domain::connection::{ConnectionError, without_addresses};
use norelly_domain::fetch_policy::BodyFetch;
use norelly_domain::mailbox::{Correspondent, MailboxName, MailboxRole};
use norelly_domain::ports::{
    BlobStore, ComposeBuildError, ComposedAttachment, ComposedMessage, Composition, ConnectRequest,
    DraftId, DraftStore, FetchedBody, MailSender, MessageComposer, MessageId, MessageLocation,
    MessageLocator, OutboxId, OutboxStore, OutgoingMessage, PendingOpStore, RemoteBodyFetcher,
    RemoteMailboxSession, SendError, StoreError, StoredBody, StoredDraft,
};

/// Échec d'un cas d'usage de rédaction.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComposeFailure {
    #[error(transparent)]
    Invalid(#[from] ComposeError),
    /// Téléchargement du message impossible (hors ligne…).
    #[error("téléchargement impossible : {0}")]
    Download(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Build(#[from] ComposeBuildError),
    /// Message, brouillon ou pièce jointe introuvable.
    #[error("introuvable")]
    NotFound,
}

/// Cas d'usage : enregistrer un brouillon (même incomplet).
#[derive(Debug)]
pub struct SaveDraft<'a, D> {
    pub drafts: &'a D,
}

impl<D: DraftStore> SaveDraft<'_, D> {
    pub async fn execute(
        &self,
        id: Option<DraftId>,
        draft: &Draft,
        now: i64,
    ) -> Result<StoredDraft, ComposeFailure> {
        draft.check_storable()?;
        Ok(self.drafts.save_draft(id, draft, now).await?)
    }
}

/// Cas d'usage : mettre un message en file d'envoi (le brouillon `id`
/// éventuel est retiré dans la même transaction).
#[derive(Debug)]
pub struct QueueMessage<'a, S, B, M> {
    pub store: &'a S,
    pub blobs: &'a B,
    pub composer: &'a M,
}

impl<S, B, M> QueueMessage<'_, S, B, M>
where
    S: DraftStore + OutboxStore,
    B: BlobStore,
    M: MessageComposer,
{
    /// Envoi programmé à `at` (secondes Unix) : le brouillon est gardé
    /// avec le message pour pouvoir être repris avant l'échéance.
    pub async fn schedule(
        &self,
        id: Option<DraftId>,
        draft: &Draft,
        from: &Recipient,
        now: i64,
        at: i64,
    ) -> Result<OutboxId, ComposeFailure> {
        let entry = OutboxEntry::scheduled(now, at).map_err(|_| ComposeError::ScheduleTooFar)?;
        let built = self.build(draft, from, now).await?;
        Ok(self
            .store
            .schedule(
                draft.account,
                &built.outgoing,
                &built.local_copy,
                &draft.subject,
                id,
                draft,
                entry,
                now,
            )
            .await?)
    }

    /// Message construit (revalidé, pièces jointes relues).
    async fn build(
        &self,
        draft: &Draft,
        from: &Recipient,
        now: i64,
    ) -> Result<ComposedMessage, ComposeFailure> {
        draft.check_sendable()?;
        let attachments = load_attachments(self.blobs, draft).await?;
        let composition = Composition {
            from: from.clone(),
            draft: draft.clone(),
            attachments,
            date: now,
            message_id: self.composer.new_message_id(from.address())?,
        };
        Ok(self.composer.compose(&composition)?)
    }

    pub async fn execute(
        &self,
        id: Option<DraftId>,
        draft: &Draft,
        from: &Recipient,
        now: i64,
    ) -> Result<OutboxId, ComposeFailure> {
        let built = self.build(draft, from, now).await?;
        Ok(self
            .store
            .enqueue(
                draft.account,
                &built.outgoing,
                &built.local_copy,
                &draft.subject,
                id,
                now,
            )
            .await?)
    }
}

/// Cas d'usage : préparer une réponse, une réponse à tous ou un transfert.
#[derive(Debug)]
pub struct PrepareReply<'a, L, B, M, F> {
    pub locator: &'a L,
    pub blobs: &'a B,
    pub composer: &'a M,
    /// Téléchargement du message entier pour un transfert dont le corps
    /// n'est pas complet localement (pièces jointes différées).
    pub fetcher: &'a F,
}

impl<L, B, M, F> PrepareReply<'_, L, B, M, F>
where
    L: MessageLocator,
    B: BlobStore,
    M: MessageComposer + Clone + 'static,
    F: RemoteBodyFetcher,
{
    /// `own` : adresses de l'utilisateur ; `attribution` : en-tête de
    /// citation (ou de transfert), construit par l'interface dans la langue
    /// de l'utilisateur (ADR-011).
    pub async fn execute(
        &self,
        message: MessageId,
        kind: ReplyKind,
        own: &[EmailAddress],
        attribution: &str,
    ) -> Result<Draft, ComposeFailure> {
        let location = self
            .locator
            .locate(message)
            .await?
            .ok_or(ComposeFailure::NotFound)?;
        // Transfert : le message entier (pièces jointes comprises).
        let forwarding = kind == ReplyKind::Forward;
        let raw = self.message_raw(&location, forwarding).await?;
        let source = self
            .composer
            .reply_source(&raw)
            .ok_or(ComposeFailure::NotFound)?;
        let recipients = reply_recipients(&source, kind, own);
        let (subject, threading) = match kind {
            ReplyKind::Forward => (forward_subject(&source.subject), Threading::default()),
            ReplyKind::Reply | ReplyKind::ReplyAll => {
                (reply_subject(&source.subject), reply_threading(&source))
            }
        };
        let mut draft = Draft::empty(location.account);
        draft.to = valid_recipients(&recipients.to);
        draft.cc = valid_recipients(&recipients.cc);
        draft.subject = subject;
        draft.text = format!("\n\n{}", quote(&source.body, attribution));
        draft.html = Some(format!(
            "<p></p>{}",
            self.composer.quote_html(&source.body, attribution)
        ));
        draft.threading = threading;
        if forwarding {
            draft.attachments = self.forwarded_attachments(location.account, &raw).await?;
        }
        Ok(draft)
    }

    /// Message brut : complet (`full`, téléchargé s'il ne l'est pas
    /// localement), sinon ce qui est stocké (en-têtes d'un corps partiel).
    async fn message_raw(
        &self,
        location: &MessageLocation,
        full: bool,
    ) -> Result<Vec<u8>, ComposeFailure> {
        Ok(if full && !matches!(location.body, StoredBody::Full(_)) {
            // Borne avant téléchargement : un message bien plus gros que la
            // limite des pièces jointes ne peut pas être transféré avec
            // elles (encodage base64 compris).
            if u64::from(location.size) > 2 * MAX_ATTACHMENTS_BYTES {
                return Err(ComposeError::AttachmentsTooLarge.into());
            }
            match self
                .fetcher
                .fetch(
                    location.account,
                    &location.mailbox_name,
                    location.uid,
                    &BodyFetch::Full,
                )
                .await
                .map_err(|e| ComposeFailure::Download(e.to_string()))?
            {
                Some(FetchedBody::Full(raw)) => raw,
                _ => {
                    return Err(ComposeFailure::Download(
                        "message disparu du serveur".into(),
                    ));
                }
            }
        } else {
            // Message complet, sinon ses en-têtes (corps partiel : la
            // citation reste vide).
            let blob = match &location.body {
                StoredBody::Full(blob) => blob,
                StoredBody::Partial { header, .. } => header,
                StoredBody::Missing => return Err(ComposeFailure::NotFound),
            };
            self.blobs
                .get(location.account, blob)
                .await?
                .ok_or(ComposeFailure::NotFound)?
        })
    }

    /// Reprend un brouillon du dossier « Brouillons » (écrit par un autre
    /// client) : destinataires, sujet, fil, texte et pièces jointes, sans
    /// citation.
    pub async fn resume(&self, message: MessageId) -> Result<Draft, ComposeFailure> {
        let location = self
            .locator
            .locate(message)
            .await?
            .ok_or(ComposeFailure::NotFound)?;
        let raw = self.message_raw(&location, true).await?;
        let source = self
            .composer
            .reply_source(&raw)
            .ok_or(ComposeFailure::NotFound)?;
        let mut draft = Draft::empty(location.account);
        draft.to = valid_recipients(&source.to);
        draft.cc = valid_recipients(&source.cc);
        draft.subject = source.subject.clone();
        draft.text = source.body.clone();
        draft.html = Some(self.composer.text_html(&source.body));
        draft.threading = resumed_threading(&source);
        draft.attachments = self.forwarded_attachments(location.account, &raw).await?;
        Ok(draft)
    }

    /// Pièces jointes d'un message transféré, rangées dans les blobs ;
    /// mêmes bornes que l'envoi (nombre, taille totale).
    async fn forwarded_attachments(
        &self,
        account: AccountId,
        raw: &[u8],
    ) -> Result<Vec<DraftAttachment>, ComposeFailure> {
        // Borne avant l'analyse (encodage base64 compris), que le message
        // vienne du stockage local ou du serveur.
        if u64::try_from(raw.len()).unwrap_or(u64::MAX) > 2 * MAX_ATTACHMENTS_BYTES {
            return Err(ComposeError::AttachmentsTooLarge.into());
        }
        // Analyse MIME complète : hors du fil asynchrone.
        let composer = self.composer.clone();
        let raw = raw.to_vec();
        let found = tokio::task::spawn_blocking(move || composer.forwarded_attachments(&raw))
            .await
            .map_err(|e| ComposeBuildError::Mime(format!("analyse interrompue : {e}")))??;
        if found.len() > MAX_ATTACHMENTS {
            return Err(ComposeError::TooManyAttachments.into());
        }
        let total = found.iter().fold(0_u64, |acc, a| {
            acc.saturating_add(u64::try_from(a.bytes.len()).unwrap_or(u64::MAX))
        });
        if total > MAX_ATTACHMENTS_BYTES {
            return Err(ComposeError::AttachmentsTooLarge.into());
        }
        let mut out = Vec::with_capacity(found.len());
        for a in found {
            let size = u64::try_from(a.bytes.len()).unwrap_or(u64::MAX);
            out.push(DraftAttachment {
                blob: self.blobs.put(account, a.bytes).await?,
                file_name: a.file_name,
                content_type: a.content_type,
                size,
            });
        }
        Ok(out)
    }
}

/// Bilan d'un passage de la file d'envoi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeliveryReport {
    /// Messages acceptés par le serveur.
    pub sent: Vec<OutboxId>,
    /// Essais en échec (nouvelle tentative ou échec définitif).
    pub failed: Vec<(OutboxId, SendFailure)>,
    /// Prochain essai prévu (secondes Unix).
    pub next_attempt: Option<i64>,
}

/// Cas d'usage : envoyer les messages dus de la file d'un compte.
#[derive(Debug)]
pub struct DeliverOutbox<'a, O, S> {
    pub account: AccountId,
    pub outbox: &'a O,
    pub sender: &'a S,
}

impl<O: OutboxStore, S: MailSender> DeliverOutbox<'_, O, S> {
    pub async fn execute(
        &self,
        request: &ConnectRequest,
        now: i64,
    ) -> Result<DeliveryReport, StoreError> {
        let mut report = DeliveryReport::default();
        // Les connexions rapprochées allongent le passage : l'échéance d'un
        // nouvel essai part de la fin de l'essai, pas du début du passage.
        let pass_started = tokio::time::Instant::now();
        let provider = request.credentials.oauth().map(|b| b.provider);
        for item in self.outbox.outbox(self.account).await? {
            if !item.entry.is_due(now) {
                continue;
            }
            let Ok(started) = item.entry.start() else {
                continue;
            };
            // Réservé avant l'envoi : jamais deux envois du même message.
            if !self.outbox.transition(item.id, item.entry, started).await? {
                continue;
            }
            // Adresses ou contenu illisibles : échec définitif sans connexion.
            let errors = if item.readable {
                self.send_with_retries(request, &item.message).await
            } else {
                vec![SendError::InvalidAddress("illisible".into())]
            };
            let failure = SendFailure::of_attempt(&errors, provider);
            let next = match failure {
                None => started.succeeded(),
                Some(failure) => {
                    let elapsed = i64::try_from(pass_started.elapsed().as_secs()).unwrap_or(0);
                    started.failed(failure, now.saturating_add(elapsed))
                }
            };
            let Ok(next) = next else { continue };
            self.outbox.transition(item.id, started, next).await?;
            match (failure, errors.last()) {
                (Some(failure), Some(e)) => {
                    tracing::warn!(account = %self.account, error = %e.for_log(), ?failure, "envoi en échec");
                    report.failed.push((item.id, failure));
                    // Même cause pour tous les messages (hors ligne, serveur
                    // muet, identifiants ou connexion refusés) : inutile de
                    // tenter les suivants, ni d'enchaîner les échecs d'AUTH.
                    if matches!(
                        failure,
                        SendFailure::Unreachable
                            | SendFailure::Unresponsive
                            | SendFailure::EncryptionInterrupted
                            | SendFailure::Authentication
                            | SendFailure::AuthenticationInterrupted
                            | SendFailure::MicrosoftSmtpDisabled
                            | SendFailure::Security
                    ) {
                        break;
                    }
                }
                _ => {
                    tracing::debug!(account = %self.account, "message envoyé");
                    report.sent.push(item.id);
                }
            }
        }
        report.next_attempt = self
            .outbox
            .outbox(self.account)
            .await?
            .iter()
            .filter_map(|i| match i.entry.state {
                OutboxState::Queued { not_before } => Some(not_before),
                _ => None,
            })
            .min();
        Ok(report)
    }

    /// Un essai d'envoi : de nouvelles connexions rapprochées tant que
    /// l'échec est passager (règle du domaine : `next_send_connection`).
    /// Renvoie l'erreur de chaque connexion, dans l'ordre (aucune : envoyé).
    async fn send_with_retries(
        &self,
        request: &ConnectRequest,
        message: &OutgoingMessage,
    ) -> Vec<SendError> {
        let mut errors = Vec::new();
        loop {
            let Err(error) = self.sender.send(request, message).await else {
                return Vec::new();
            };
            let wait = next_send_connection(errors.len() + 1, &error);
            if wait.is_some() {
                tracing::debug!(account = %self.account, error = %error.for_log(), "connexion d'envoi refaite");
            }
            errors.push(error);
            let Some(wait) = wait else { return errors };
            tokio::time::sleep(wait).await;
        }
    }
}

/// Cas d'usage, au démarrage : un envoi resté « en cours » est incertain.
#[derive(Debug)]
pub struct RecoverOutbox<'a, O> {
    pub account: AccountId,
    pub outbox: &'a O,
}

impl<O: OutboxStore> RecoverOutbox<'_, O> {
    pub async fn execute(&self) -> Result<usize, StoreError> {
        let mut recovered = 0;
        for item in self.outbox.outbox(self.account).await? {
            let next = item.entry.recovered();
            if next != item.entry && self.outbox.transition(item.id, item.entry, next).await? {
                tracing::warn!(account = %self.account, "envoi interrompu : issue incertaine");
                recovered += 1;
            }
        }
        Ok(recovered)
    }
}

/// Échec d'une étape IMAP de la rédaction.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoteComposeFailure {
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Cas d'usage : déposer les copies des messages envoyés dans « Envoyés »
/// (sauf serveur qui le fait lui-même) puis les retirer de la file.
#[derive(Debug)]
pub struct FileSentCopies<'a, O, F> {
    pub account: AccountId,
    pub outbox: &'a O,
    /// Dossiers du compte (rôle `\Sent`).
    pub folders: &'a F,
}

impl<O: OutboxStore, F: PendingOpStore> FileSentCopies<'_, O, F> {
    pub async fn execute<R: RemoteMailboxSession>(
        &self,
        session: &mut R,
    ) -> Result<usize, RemoteComposeFailure> {
        let sent: Vec<_> = self
            .outbox
            .outbox(self.account)
            .await?
            .into_iter()
            .filter(|i| i.entry.state == OutboxState::Sent)
            .collect();
        if sent.is_empty() {
            return Ok(0);
        }
        let target = if sent_copy_needed(session.capabilities()) {
            folder_with_role(self.folders, self.account, MailboxRole::Sent).await?
        } else {
            None
        };
        let mut filed = 0;
        for item in sent {
            if item.sent_copy.is_empty() {
                // Illisible en base : rien à déposer, le message est parti.
                if target.is_some() {
                    tracing::warn!(account = %self.account, id = item.id.get(), "copie dans Envoyés illisible");
                }
            } else if let Some(name) = &target {
                match session.append(name, &item.sent_copy, false).await {
                    Ok(_) => filed += 1,
                    // Refus (quota…) : la copie est abandonnée, le message
                    // est bien parti.
                    Err(ConnectionError::Rejected(reason)) => {
                        tracing::warn!(account = %self.account, reason = %without_addresses(&reason), "copie dans Envoyés refusée");
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            self.outbox.remove(item.id).await?;
        }
        Ok(filed)
    }
}

/// Bilan d'une synchronisation des brouillons.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftSyncReport {
    /// Brouillons copiés sur le serveur.
    pub saved: usize,
    /// Anciennes copies supprimées du serveur (ou oubliées).
    pub removed: usize,
}

/// Cas d'usage : copier les brouillons modifiés dans « Brouillons »
/// (remplacement de l'ancienne copie, UIDPLUS) et supprimer les copies
/// périmées.
#[derive(Debug)]
pub struct SyncDrafts<'a, D, F, B, M> {
    pub account: AccountId,
    pub drafts: &'a D,
    pub folders: &'a F,
    pub blobs: &'a B,
    pub composer: &'a M,
}

impl<D, F, B, M> SyncDrafts<'_, D, F, B, M>
where
    D: DraftStore,
    F: PendingOpStore,
    B: BlobStore,
    M: MessageComposer,
{
    pub async fn execute<R: RemoteMailboxSession>(
        &self,
        session: &mut R,
        from: &Recipient,
        now: i64,
    ) -> Result<DraftSyncReport, RemoteComposeFailure> {
        let mut report = DraftSyncReport::default();
        if !remote_drafts_supported(session.capabilities()) {
            return Ok(report);
        }
        let Some(mailbox) =
            folder_with_role(self.folders, self.account, MailboxRole::Drafts).await?
        else {
            return Ok(report);
        };
        for stored in self.drafts.drafts(self.account).await? {
            if !stored.sync.remote_save_due(now) {
                continue;
            }
            let refused = stored.sync.clone().remote_refused(now);
            let raw = match self.local_copy(&stored.draft, from, now).await {
                Ok(raw) => raw,
                Err(e) => {
                    tracing::warn!(account = %self.account, error = %e, "brouillon non copié");
                    self.drafts
                        .set_remote(self.account, stored.id, refused, None)
                        .await?;
                    continue;
                }
            };
            let copy = match session.append(&mailbox, &raw, true).await {
                Ok(copy) => copy,
                // Refus pour ce seul brouillon (quota, message refusé) :
                // nouvel essai bien plus tard, les suivants continuent.
                Err(ConnectionError::Rejected(reason)) => {
                    tracing::warn!(account = %self.account, reason = %without_addresses(&reason), "copie du brouillon refusée");
                    self.drafts
                        .set_remote(self.account, stored.id, refused, None)
                        .await?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let revision = stored.sync.revision;
            let (next, old) = stored.sync.remote_saved(revision, copy, now);
            self.drafts
                .set_remote(self.account, stored.id, next, old)
                .await?;
            report.saved += 1;
        }
        // Chaque copie est supprimée dans la boîte où elle a été déposée.
        let mut trash: BTreeMap<MailboxName, Vec<RemoteCopy>> = BTreeMap::new();
        for copy in self.drafts.remote_trash(self.account).await? {
            trash.entry(copy.mailbox.clone()).or_default().push(copy);
        }
        for (name, copies) in trash {
            let selected = match session.select_writable(&name).await {
                Ok(selected) => Some(selected),
                // Boîte disparue ou refusée : ses copies sont oubliées (au
                // pire, une copie reste sur le serveur).
                Err(ConnectionError::Rejected(reason)) => {
                    tracing::warn!(account = %self.account, mailbox = %name, reason = %without_addresses(&reason), "corbeille des brouillons inaccessible");
                    None
                }
                Err(e) => return Err(e.into()),
            };
            for copy in copies {
                // UIDVALIDITY changée : l'UID désignerait un autre message.
                // Message sans \Draft : plus notre brouillon. Dans les deux
                // cas, rien n'est supprimé.
                if let Some(selected) = &selected
                    && selected.uid_validity == Some(copy.validity)
                    && session
                        .message_flags(copy.uid)
                        .await?
                        .is_some_and(|f| f.draft)
                {
                    session.mark_deleted(copy.uid).await?;
                    session.expunge_uid(copy.uid).await?;
                }
                self.drafts.forget_remote(self.account, copy).await?;
                report.removed += 1;
            }
        }
        Ok(report)
    }
}

impl<D, F, B, M> SyncDrafts<'_, D, F, B, M>
where
    D: DraftStore,
    F: PendingOpStore,
    B: BlobStore,
    M: MessageComposer,
{
    /// Copie locale (avec Cci et pièces jointes) d'un brouillon.
    async fn local_copy(
        &self,
        draft: &Draft,
        from: &Recipient,
        now: i64,
    ) -> Result<Vec<u8>, ComposeFailure> {
        let attachments = load_attachments(self.blobs, draft).await?;
        let composition = Composition {
            from: from.clone(),
            draft: draft.clone(),
            attachments,
            date: now,
            message_id: self.composer.new_message_id(from.address())?,
        };
        Ok(self.composer.compose(&composition)?.local_copy)
    }
}

/// Pièces jointes d'un brouillon relues dans les blobs. Leur taille réelle
/// est revérifiée : celle du brouillon est déclarée par l'interface.
async fn load_attachments<B: BlobStore>(
    blobs: &B,
    draft: &Draft,
) -> Result<Vec<ComposedAttachment>, ComposeFailure> {
    let mut attachments = Vec::with_capacity(draft.attachments.len());
    let mut total: u64 = 0;
    for a in &draft.attachments {
        let bytes = blobs
            .get(draft.account, &a.blob)
            .await?
            .ok_or(ComposeFailure::NotFound)?;
        total = total.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        if total > MAX_ATTACHMENTS_BYTES {
            return Err(ComposeError::AttachmentsTooLarge.into());
        }
        attachments.push(ComposedAttachment {
            file_name: a.file_name.clone(),
            content_type: a.content_type.clone(),
            bytes,
        });
    }
    Ok(attachments)
}

/// Nom du dossier d'un compte ayant ce rôle.
async fn folder_with_role<F: PendingOpStore>(
    folders: &F,
    account: AccountId,
    role: MailboxRole,
) -> Result<Option<MailboxName>, StoreError> {
    Ok(folders
        .action_folders(account)
        .await?
        .into_iter()
        .find(|f| f.role == role && f.selectable)
        .map(|f| f.name))
}

/// Destinataires proposés, revalidés (une adresse invalide est écartée).
fn valid_recipients(list: &[Correspondent]) -> Vec<Recipient> {
    list.iter()
        .filter_map(|c| {
            EmailAddress::parse(&c.address)
                .ok()
                .map(|a| Recipient::new(&c.name, a))
        })
        .collect()
}

#[cfg(test)]
mod tests;
