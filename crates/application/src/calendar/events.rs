//! Cas d'usage des événements de l'agenda (ADR-018) : créer, lire,
//! modifier, supprimer un événement, une occurrence d'une série, elle et
//! les suivantes, ou toute la série.
//!
//! Les règles (brouillon validé, `SEQUENCE`, répétition, découpage d'une
//! série, exceptions) sont dans `norelly_domain::calendar::edit` et
//! `norelly_domain::calendar::series` ; l'`UID` d'un nouvel événement ou
//! d'une nouvelle série est tiré par l'appelant (le domaine ne tire pas
//! d'aléa).

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::edit::{
    EventDraft, EventEditError, editable_event, edited_event, new_event,
};
use norelly_domain::calendar::event::{Event, EventTime};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::series::{
    EditScope, OccurrenceChoice, SeriesChange, check_target, delete_occurrence, edit_occurrence,
    shown_occurrence,
};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::ports::{
    CalendarCodec, CalendarQuery, CalendarStore, CalendarStoreError, ItipComposer, OutboxId,
    OutboxStore, RecurrenceExpander, StoreError, TimeZones,
};

use super::imip::{ItipSendFailure, MeetingInvitations};

/// Échec d'un cas d'usage d'événement, sans effet.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EventFailure {
    /// Aucun événement de cet `UID` dans cet agenda.
    #[error("événement inconnu")]
    NotFound,
    /// Saisie refusée par le domaine, ou série en lecture seule.
    #[error(transparent)]
    Edit(#[from] EventEditError),
    #[error(transparent)]
    Store(#[from] CalendarStoreError),
    /// Invitations de la réunion impossibles à préparer ou à mettre en
    /// file.
    #[error(transparent)]
    Invitation(#[from] ItipSendFailure),
}

impl From<StoreError> for EventFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

/// Un événement lu, et s'il se modifie (événement ou série) ou non
/// (occurrence modifiée reçue sans sa série).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventView {
    pub object: CalendarObject,
    pub editable: bool,
}

/// Cas d'usage : crée un événement dans un agenda.
#[derive(Debug)]
pub struct CreateEvent<'a, S, Z> {
    pub store: &'a S,
    pub zones: &'a Z,
}

impl<S: CalendarStore, Z: TimeZones> CreateEvent<'_, S, Z> {
    /// Enregistre dans l'agenda `calendar` l'événement `uid` (nouveau,
    /// tiré par l'appelant) d'après le brouillon ; le rend.
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
        draft: EventDraft,
    ) -> Result<CalendarObject, EventFailure> {
        let object = new_event(uid, draft, self.zones)?;
        self.store.create_object(calendar, &object).await?;
        Ok(object)
    }

    /// Comme [`Self::execute`], pour une réunion : ses participants
    /// reçoivent l'invitation `invitations`, préparée avant
    /// l'enregistrement (refusée : rien n'est enregistré) et mise en file
    /// après. Rend aussi le message en file (`None` sans participant).
    pub async fn execute_inviting<C, M, O>(
        &self,
        calendar: CalendarId,
        uid: &str,
        draft: EventDraft,
        invitations: &MeetingInvitations<'_, C, M, O>,
    ) -> Result<(CalendarObject, Option<OutboxId>), EventFailure>
    where
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let object = new_event(uid, draft, self.zones)?;
        let prepared = invitations.prepare(None, &object)?;
        self.store.create_object(calendar, &object).await?;
        let queued = match &prepared {
            Some(prepared) => Some(invitations.queue(prepared).await?),
            None => None,
        };
        Ok((object, queued))
    }
}

/// Cas d'usage : lit un événement pour l'afficher ou le modifier.
#[derive(Debug)]
pub struct ReadEvent<'a, Q> {
    pub query: &'a Q,
}

impl<Q: CalendarQuery> ReadEvent<'_, Q> {
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<EventView, EventFailure> {
        let object = self
            .query
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        let editable = editable_event(&object).is_ok();
        Ok(EventView { object, editable })
    }
}

/// Cas d'usage : modifie un événement (une série en entier), éventuellement en le
/// déplaçant dans un autre agenda.
#[derive(Debug)]
pub struct UpdateEvent<'a, S, Z> {
    pub store: &'a S,
    pub zones: &'a Z,
}

impl<S: CalendarStore + CalendarQuery, Z: TimeZones> UpdateEvent<'_, S, Z> {
    /// Remplace l'événement `uid` de l'agenda `calendar` d'après le
    /// brouillon, dans l'agenda `target` ; le rend. Vers un autre agenda,
    /// l'événement y est d'abord créé, puis retiré de l'ancien : un échec
    /// de la création laisse tout en l'état.
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
        target: CalendarId,
        draft: EventDraft,
    ) -> Result<CalendarObject, EventFailure> {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        let edited = edited_event(&current, draft, self.zones)?;
        self.store_edited(calendar, uid, target, &edited).await?;
        Ok(edited)
    }

    /// Range l'événement modifié dans `target` : à sa place, ou créé
    /// dans l'autre agenda puis retiré de l'ancien.
    async fn store_edited(
        &self,
        calendar: CalendarId,
        uid: &str,
        target: CalendarId,
        edited: &CalendarObject,
    ) -> Result<(), EventFailure> {
        if target == calendar {
            self.store.replace_object(calendar, edited).await?;
        } else {
            self.store.create_object(target, edited).await?;
            self.store.delete_object(calendar, uid).await?;
        }
        Ok(())
    }

    /// Comme [`Self::execute`], pour une réunion : les participants
    /// ajoutés reçoivent l'invitation `invitations` (voir
    /// [`CreateEvent::execute_inviting`]).
    pub async fn execute_inviting<C, M, O>(
        &self,
        (calendar, uid): (CalendarId, &str),
        target: CalendarId,
        draft: EventDraft,
        invitations: &MeetingInvitations<'_, C, M, O>,
    ) -> Result<(CalendarObject, Option<OutboxId>), EventFailure>
    where
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        let edited = edited_event(&current, draft, self.zones)?;
        let prepared = invitations.prepare(Some(&current), &edited)?;
        self.store_edited(calendar, uid, target, &edited).await?;
        let queued = match &prepared {
            Some(prepared) => Some(invitations.queue(prepared).await?),
            None => None,
        };
        Ok((edited, queued))
    }
}

/// Cas d'usage : supprime un événement (une série en entier).
#[derive(Debug)]
pub struct DeleteEvent<'a, S> {
    pub store: &'a S,
}

impl<S: CalendarStore + CalendarQuery> DeleteEvent<'_, S> {
    /// Supprime l'événement `uid` de l'agenda `calendar`, série entière comprise ;
    /// une occurrence modifiée reçue sans sa série reste (`SeriesReadOnly`).
    pub async fn execute(&self, calendar: CalendarId, uid: &str) -> Result<(), EventFailure> {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        editable_event(&current)?;
        if self.store.delete_object(calendar, uid).await? {
            Ok(())
        } else {
            Err(EventFailure::NotFound)
        }
    }
}

/// Une occurrence lue, avec l'objet qui la porte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OccurrenceView {
    pub object: CalendarObject,
    /// L'occurrence telle que la fiche la présente.
    pub event: Event,
    pub editable: bool,
}

/// Cas d'usage : lit une occurrence d'une série, désignée par sa clé
/// (`RECURRENCE-ID`), revalidée par le domaine.
#[derive(Debug)]
pub struct ReadOccurrence<'a, Q, Z, X> {
    pub query: &'a Q,
    pub zones: &'a Z,
    pub expander: &'a X,
}

impl<Q: CalendarQuery, Z: TimeZones, X: RecurrenceExpander> ReadOccurrence<'_, Q, Z, X> {
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
        key: &EventTime,
    ) -> Result<OccurrenceView, EventFailure> {
        let object = self
            .query
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        let event = shown_occurrence(&object, key, self.zones, self.expander)?;
        let editable = editable_event(&object).is_ok();
        Ok(OccurrenceView {
            object,
            event,
            editable,
        })
    }
}

/// Modification d'une occurrence demandée par l'interface.
#[derive(Debug, Clone)]
pub struct OccurrenceUpdate<'a> {
    /// Clé de l'occurrence (`RECURRENCE-ID`).
    pub key: &'a EventTime,
    pub scope: EditScope,
    /// Agenda où ranger l'événement (le même ou un autre).
    pub target: CalendarId,
    pub draft: EventDraft,
    /// `UID` d'une nouvelle série (« celui-ci et les suivants »), tiré par
    /// l'appelant.
    pub split_uid: &'a str,
    /// Fuseau dans lequel le dialogue présente les heures.
    pub user_zone: &'a TimeZoneId,
}

/// Cas d'usage : modifie une occurrence d'une série, elle et les
/// suivantes, ou toute la série.
#[derive(Debug)]
pub struct UpdateOccurrence<'a, S, Z, X> {
    pub store: &'a S,
    pub zones: &'a Z,
    pub expander: &'a X,
}

impl<S: CalendarStore + CalendarQuery, Z: TimeZones, X: RecurrenceExpander>
    UpdateOccurrence<'_, S, Z, X>
{
    /// Enregistre la modification ; rend l'objet modifié et la nouvelle
    /// série éventuelle. La nouvelle série est créée (dans `target`)
    /// avant que l'ancienne soit coupée : un échec de la création laisse
    /// tout en l'état. Toute la série vers un autre agenda : créée, puis
    /// retirée de l'ancien.
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
        request: OccurrenceUpdate<'_>,
    ) -> Result<SeriesChange, EventFailure> {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        check_target(request.scope, request.target == calendar)?;
        let change = edit_occurrence(
            &current,
            OccurrenceChoice {
                key: request.key,
                scope: request.scope,
            },
            request.draft,
            request.split_uid,
            request.user_zone,
            self.zones,
            self.expander,
        )?;
        match &change.split {
            Some(split) => {
                self.store.create_object(request.target, split).await?;
                self.store.replace_object(calendar, &change.object).await?;
            }
            None if request.target == calendar => {
                self.store.replace_object(calendar, &change.object).await?;
            }
            None => {
                self.store
                    .create_object(request.target, &change.object)
                    .await?;
                self.store.delete_object(calendar, uid).await?;
            }
        }
        Ok(change)
    }
}

/// Cas d'usage : supprime une occurrence d'une série, elle et les
/// suivantes, ou toute la série.
#[derive(Debug)]
pub struct DeleteOccurrence<'a, S, Z, X> {
    pub store: &'a S,
    pub zones: &'a Z,
    pub expander: &'a X,
}

impl<S: CalendarStore + CalendarQuery, Z: TimeZones, X: RecurrenceExpander>
    DeleteOccurrence<'_, S, Z, X>
{
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
        key: &EventTime,
        scope: EditScope,
    ) -> Result<(), EventFailure> {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        match delete_occurrence(
            &current,
            OccurrenceChoice { key, scope },
            self.zones,
            self.expander,
        )? {
            Some(rest) => self.store.replace_object(calendar, &rest).await?,
            None => {
                if !self.store.delete_object(calendar, uid).await? {
                    return Err(EventFailure::NotFound);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod meeting_tests;
