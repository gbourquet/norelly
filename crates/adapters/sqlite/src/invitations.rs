//! Invitations reçues par mail, liées à leur message
//! ([`InvitationStore`], table `message_invitations`), suite donnée à une
//! proposition d'horaire ([`CounterDecisionStore`], `counter_decisions`)
//! et réponse de l'utilisateur ([`InvitationResponseStore`],
//! `invitation_responses`).
//!
//! Une invitation est relue avec le message qui la porte (compte,
//! expéditeur, authentification, `Message-ID`) ; une ligne illisible
//! (base modifiée à la main) est écartée, signalée dans le journal sans
//! son contenu.

use norelly_domain::account::AccountId;
use norelly_domain::calendar::counter::CounterDecision;
use norelly_domain::calendar::itip::{Method, RawInvitation};
use norelly_domain::calendar::reply::{RecordedResponse, ReplyComment, Response};
use norelly_domain::mailbox::{Correspondent, MailboxId, MailboxRole, Uid};
use norelly_domain::ports::{
    CounterDecisionStore, InvitationResponseStore, InvitationStore, MessageId, MessageInvitation,
    StoreError,
};
use norelly_domain::sender_auth::SenderAuth;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::mail::SqliteMailStore;
use crate::store_error;

/// Invitation du message `?1`, avec son message.
const BY_MESSAGE: &str = "SELECT i.message_id, b.account_id, b.role, m.from_name, m.from_address, \
     m.sender_auth, m.message_id, i.method, i.uid, i.icalendar \
     FROM message_invitations i \
     JOIN messages m ON m.id = i.message_id \
     JOIN mailboxes b ON b.id = m.mailbox_id \
     WHERE i.message_id = ?1";

/// Invitations à appliquer du compte `?1`, au plus `?2`, dans l'ordre des
/// messages.
const UNAPPLIED: &str = "SELECT i.message_id, b.account_id, b.role, m.from_name, m.from_address, \
     m.sender_auth, m.message_id, i.method, i.uid, i.icalendar \
     FROM message_invitations i \
     JOIN messages m ON m.id = i.message_id \
     JOIN mailboxes b ON b.id = m.mailbox_id \
     WHERE i.applied = 0 AND b.account_id = ?1 \
     ORDER BY i.message_id LIMIT ?2";

/// Invitations du compte `?1` pour l'événement `?2`, au plus `?3`, du
/// dernier message au premier.
const BY_UID: &str = "SELECT i.message_id, b.account_id, b.role, m.from_name, m.from_address, \
     m.sender_auth, m.message_id, i.method, i.uid, i.icalendar \
     FROM message_invitations i \
     JOIN messages m ON m.id = i.message_id \
     JOIN mailboxes b ON b.id = m.mailbox_id \
     WHERE b.account_id = ?1 AND i.uid = ?2 \
     ORDER BY i.message_id DESC LIMIT ?3";

type InvitationRow = (
    i64,
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    Vec<u8>,
);

fn row_of(r: &Row<'_>) -> rusqlite::Result<InvitationRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
    ))
}

/// Invitation relue, revalidée par le domaine ; `None` (journalisé) si
/// la ligne est illisible.
fn invitation_of(row: InvitationRow) -> Option<MessageInvitation> {
    let (message, account, role, from_name, from_address, auth, message_id, method, uid, icalendar) =
        row;
    let invitation =
        Method::parse(&method).and_then(|method| RawInvitation::new(method, &uid, icalendar).ok());
    let (Some(id), Ok(account), Some(mailbox_role), Some(invitation)) = (
        MessageId::new(message),
        AccountId::new(account),
        MailboxRole::parse(&role),
        invitation,
    ) else {
        tracing::warn!(message, "invitation illisible écartée");
        return None;
    };
    Some(MessageInvitation {
        message: id,
        account,
        mailbox_role,
        from: if from_name.is_empty() && from_address.is_empty() {
            Vec::new()
        } else {
            vec![Correspondent::new(&from_name, &from_address)]
        },
        sender_auth: SenderAuth::from_code(&auth).unwrap_or_default(),
        message_id,
        invitation,
    })
}

fn record(
    c: &Connection,
    mailbox: MailboxId,
    uid: Uid,
    invitation: &RawInvitation,
) -> Result<bool, StoreError> {
    let message: Option<i64> = c
        .query_row(
            "SELECT id FROM messages WHERE mailbox_id = ?1 AND uid = ?2",
            params![mailbox.get(), i64::from(uid.get())],
            |r| r.get(0),
        )
        .optional()
        .map_err(store_error)?;
    let Some(message) = message else {
        return Ok(false);
    };
    c.execute(
        "INSERT INTO message_invitations (message_id, method, uid, icalendar, applied) \
         VALUES (?1, ?2, ?3, ?4, 0) \
         ON CONFLICT (message_id) DO UPDATE SET method = excluded.method, \
         uid = excluded.uid, icalendar = excluded.icalendar, \
         applied = CASE WHEN message_invitations.method = excluded.method \
         AND message_invitations.uid = excluded.uid \
         AND message_invitations.icalendar = excluded.icalendar \
         THEN message_invitations.applied ELSE 0 END",
        params![
            message,
            invitation.method().as_str(),
            invitation.uid(),
            invitation.icalendar()
        ],
    )
    .map_err(store_error)?;
    Ok(true)
}

impl InvitationStore for SqliteMailStore {
    async fn record_invitation(
        &self,
        mailbox: MailboxId,
        uid: Uid,
        invitation: &RawInvitation,
    ) -> Result<bool, StoreError> {
        let invitation = invitation.clone();
        self.db()
            .run(move |c| record(c, mailbox, uid, &invitation))
            .await
    }

    async fn message_invitation(
        &self,
        message: MessageId,
    ) -> Result<Option<MessageInvitation>, StoreError> {
        let row = self
            .db()
            .read(move |c| {
                c.query_row(BY_MESSAGE, params![message.get()], row_of)
                    .optional()
                    .map_err(store_error)
            })
            .await?;
        Ok(row.and_then(invitation_of))
    }

    async fn unapplied_invitations(
        &self,
        account: AccountId,
        limit: usize,
    ) -> Result<Vec<MessageInvitation>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = self
            .db()
            .read(move |c| {
                let mut stmt = c.prepare_cached(UNAPPLIED).map_err(store_error)?;
                let rows = stmt
                    .query_map(params![account.get(), limit], row_of)
                    .map_err(store_error)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(store_error)
            })
            .await?;
        Ok(rows.into_iter().filter_map(invitation_of).collect())
    }

    async fn uid_invitations(
        &self,
        account: AccountId,
        uid: &str,
        limit: usize,
    ) -> Result<Vec<MessageInvitation>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let uid = uid.to_owned();
        let rows = self
            .db()
            .read(move |c| {
                let mut stmt = c.prepare_cached(BY_UID).map_err(store_error)?;
                let rows = stmt
                    .query_map(params![account.get(), uid, limit], row_of)
                    .map_err(store_error)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(store_error)
            })
            .await?;
        Ok(rows.into_iter().filter_map(invitation_of).collect())
    }

    async fn mark_invitation_applied(&self, message: MessageId) -> Result<(), StoreError> {
        self.db()
            .run(move |c| {
                c.execute(
                    "UPDATE message_invitations SET applied = 1 WHERE message_id = ?1",
                    params![message.get()],
                )
                .map(|_| ())
                .map_err(store_error)
            })
            .await
    }
}

impl CounterDecisionStore for SqliteMailStore {
    async fn counter_decision(
        &self,
        message: MessageId,
    ) -> Result<Option<CounterDecision>, StoreError> {
        let raw: Option<String> = self
            .db()
            .read(move |c| {
                c.query_row(
                    "SELECT decision FROM counter_decisions WHERE message_id = ?1",
                    params![message.get()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(store_error)
            })
            .await?;
        Ok(raw.and_then(|raw| {
            let decision = CounterDecision::parse(&raw);
            if decision.is_none() {
                tracing::warn!(
                    message = message.get(),
                    "suite de proposition illisible écartée"
                );
            }
            decision
        }))
    }

    async fn record_counter_decision(
        &self,
        message: MessageId,
        decision: CounterDecision,
    ) -> Result<bool, StoreError> {
        self.db()
            .run(move |c| {
                c.execute(
                    "INSERT INTO counter_decisions (message_id, decision) \
                     SELECT id, ?2 FROM messages WHERE id = ?1 \
                     ON CONFLICT (message_id) DO UPDATE SET decision = excluded.decision",
                    params![message.get(), decision.as_str()],
                )
                .map(|changed| changed > 0)
                .map_err(store_error)
            })
            .await
    }
}

impl InvitationResponseStore for SqliteMailStore {
    async fn invitation_response(
        &self,
        message: MessageId,
    ) -> Result<Option<RecordedResponse>, StoreError> {
        let raw: Option<(String, String)> = self
            .db()
            .read(move |c| {
                c.query_row(
                    "SELECT response, comment FROM invitation_responses WHERE message_id = ?1",
                    params![message.get()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(store_error)
            })
            .await?;
        Ok(raw.and_then(|(response, comment)| {
            let recorded = Response::parse(&response).and_then(|response| {
                Some(RecordedResponse {
                    response,
                    comment: ReplyComment::new(&comment).ok()?,
                })
            });
            if recorded.is_none() {
                tracing::warn!(
                    message = message.get(),
                    "réponse à une invitation illisible écartée"
                );
            }
            recorded
        }))
    }

    async fn record_invitation_response(
        &self,
        message: MessageId,
        response: &RecordedResponse,
    ) -> Result<bool, StoreError> {
        let code = response.response.as_str();
        let comment = response.comment.as_str().to_owned();
        self.db()
            .run(move |c| {
                c.execute(
                    "INSERT INTO invitation_responses (message_id, response, comment) \
                     SELECT id, ?2, ?3 FROM messages WHERE id = ?1 \
                     ON CONFLICT (message_id) DO UPDATE SET \
                     response = excluded.response, comment = excluded.comment",
                    params![message.get(), code, comment],
                )
                .map(|changed| changed > 0)
                .map_err(store_error)
            })
            .await
    }
}
