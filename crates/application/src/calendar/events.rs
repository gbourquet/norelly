//! Cas d'usage des événements de l'agenda (ADR-018) : créer, lire,
//! modifier, supprimer un événement, une occurrence d'une série, elle et
//! les suivantes, ou toute la série.
//!
//! Les règles (brouillon validé, `SEQUENCE`, répétition, découpage d'une
//! série, exceptions) sont dans `norelly_domain::calendar::edit` et
//! `norelly_domain::calendar::series` ; l'`UID` d'un nouvel événement ou
//! d'une nouvelle série est tiré par l'appelant (le domaine ne tire pas
//! d'aléa).
//!
//! Les invitations d'une réunion partent par mail, sauf pour un agenda
//! dont le serveur les envoie lui-même : la voie est décidée par le
//! domaine (`norelly_domain::calendar::remote::scheduling`) d'après ce que
//! le serveur de l'agenda annonce ([`ServerSchedulingStore`]).

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::edit::{
    EventDraft, EventEditError, editable_event, edited_event, new_event,
};
use norelly_domain::calendar::event::{Event, EventTime};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::remote::{RemoteCalendarLink, is_read_only as is_remote_read_only};
use norelly_domain::calendar::series::{
    EditScope, OccurrenceChoice, SeriesChange, check_target, delete_occurrence, edit_occurrence,
    shown_occurrence,
};
use norelly_domain::calendar::subscription::{Subscription, is_read_only as is_subscribed};
use norelly_domain::calendar::time::TimeZoneId;
use norelly_domain::ports::{
    CalendarCodec, CalendarQuery, CalendarStore, CalendarStoreError, CalendarSubscriptionStore,
    CalendarSyncStore, ItipComposer, OutboxId, OutboxStore, RecurrenceExpander,
    ServerSchedulingStore, StoreError, TimeZones,
};

use norelly_domain::calendar::notices::{
    Deletion, deletion_notices, rescheduled, rescheduled_change, update_notices,
};

use super::imip::{ItipSendFailure, MeetingInvitations};
use super::notices::AttendeeNotices;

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

/// Agendas en lecture seule : abonnés par lien, ou reliés à un agenda
/// du serveur sans droit d'écriture (ADR-019). Leurs événements se lisent
/// mais ne se créent, ne se modifient et ne se déplacent pas ici.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadOnlyCalendars {
    subscriptions: Vec<Subscription>,
    links: Vec<RemoteCalendarLink>,
}

impl ReadOnlyCalendars {
    /// Abonnements et agendas reliés de tous les comptes, lus du stockage.
    pub async fn load<S: CalendarSubscriptionStore + CalendarSyncStore>(
        store: &S,
    ) -> Result<Self, StoreError> {
        let subscriptions = store.subscriptions().await?;
        let mut links = Vec::new();
        for account in store.linked_accounts().await? {
            links.extend(store.remote_calendars(account).await?);
        }
        Ok(Self {
            subscriptions,
            links,
        })
    }

    /// L'agenda `calendar` est en lecture seule.
    #[must_use]
    pub fn contains(&self, calendar: CalendarId) -> bool {
        is_subscribed(calendar, &self.subscriptions) || is_remote_read_only(calendar, &self.links)
    }
}

/// Aucun des agendas `calendars` n'est en lecture seule
/// ([`ReadOnlyCalendars`]) ; sinon `ReadOnlyCalendar`, avant toute
/// écriture.
async fn check_writable<S: CalendarSubscriptionStore + CalendarSyncStore>(
    store: &S,
    calendars: &[CalendarId],
) -> Result<(), EventFailure> {
    let read_only = ReadOnlyCalendars::load(store).await?;
    if calendars
        .iter()
        .any(|calendar| read_only.contains(*calendar))
    {
        return Err(CalendarStoreError::ReadOnlyCalendar.into());
    }
    Ok(())
}

/// L'événement `object` de l'agenda `calendar` se modifie : événement ou
/// série (pas une occurrence modifiée reçue sans sa série), d'un agenda
/// qui n'est pas en lecture seule.
async fn editable_in<Q: CalendarSubscriptionStore + CalendarSyncStore>(
    query: &Q,
    calendar: CalendarId,
    object: &CalendarObject,
) -> Result<bool, EventFailure> {
    Ok(editable_event(object).is_ok() && !ReadOnlyCalendars::load(query).await?.contains(calendar))
}

/// Un événement lu, et s'il se modifie (événement ou série) ou non
/// (occurrence modifiée reçue sans sa série, agenda abonné).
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
        S: ServerSchedulingStore,
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let object = new_event(uid, draft, self.zones)?;
        let scheduling = self.store.calendar_scheduling(calendar).await?;
        let prepared = invitations.prepare_for(None, &object, scheduling.as_ref())?;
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

impl<Q: CalendarQuery + CalendarSubscriptionStore + CalendarSyncStore> ReadEvent<'_, Q> {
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
        let editable = editable_in(self.query, calendar, &object).await?;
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

impl<S: CalendarStore + CalendarQuery + CalendarSubscriptionStore + CalendarSyncStore, Z: TimeZones>
    UpdateEvent<'_, S, Z>
{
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
        check_writable(self.store, &[calendar, target]).await?;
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
        S: ServerSchedulingStore,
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
        let scheduling = self.store.calendar_scheduling(target).await?;
        let prepared = invitations.prepare_for(Some(&current), &edited, scheduling.as_ref())?;
        self.store_edited(calendar, uid, target, &edited).await?;
        let queued = match &prepared {
            Some(prepared) => Some(invitations.queue(prepared).await?),
            None => None,
        };
        Ok((edited, queued))
    }
}

impl<S: CalendarStore + CalendarQuery + CalendarSubscriptionStore + CalendarSyncStore, Z: TimeZones>
    UpdateEvent<'_, S, Z>
{
    /// Comme [`Self::execute`], en prévenant les participants de la
    /// réunion (`notices` : mise à jour à tous, annulation aux
    /// participants retirés), messages préparés avant l'enregistrement
    /// (refusés : rien n'est enregistré) et mis en file après.
    pub async fn execute_notifying<C, M, O>(
        &self,
        (calendar, uid): (CalendarId, &str),
        target: CalendarId,
        draft: EventDraft,
        notices: &AttendeeNotices<'_, C, M, O>,
    ) -> Result<(CalendarObject, Vec<OutboxId>), EventFailure>
    where
        S: ServerSchedulingStore,
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        let edited = rescheduled(
            &current,
            &edited_event(&current, draft, self.zones)?,
            self.zones,
        );
        let scheduling = self.store.calendar_scheduling(target).await?;
        let prepared =
            notices.prepare_for(update_notices(&current, &edited, None), scheduling.as_ref())?;
        self.store_edited(calendar, uid, target, &edited).await?;
        let queued = notices.queue(&prepared).await?;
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
        self.delete(calendar, uid).await
    }

    async fn delete(&self, calendar: CalendarId, uid: &str) -> Result<(), EventFailure> {
        if self.store.delete_object(calendar, uid).await? {
            Ok(())
        } else {
            Err(EventFailure::NotFound)
        }
    }

    /// Comme [`Self::execute`], en prévenant les participants de
    /// l'annulation de la réunion (voir [`UpdateEvent::execute_notifying`]).
    pub async fn execute_notifying<C, M, O>(
        &self,
        calendar: CalendarId,
        uid: &str,
        notices: &AttendeeNotices<'_, C, M, O>,
    ) -> Result<Vec<OutboxId>, EventFailure>
    where
        S: ServerSchedulingStore,
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        editable_event(&current)?;
        let scheduling = self.store.calendar_scheduling(calendar).await?;
        let prepared = notices.prepare_for(
            deletion_notices(&current, Deletion::Whole),
            scheduling.as_ref(),
        )?;
        self.delete(calendar, uid).await?;
        Ok(notices.queue(&prepared).await?)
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

impl<
    Q: CalendarQuery + CalendarSubscriptionStore + CalendarSyncStore,
    Z: TimeZones,
    X: RecurrenceExpander,
> ReadOccurrence<'_, Q, Z, X>
{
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
        let editable = editable_in(self.query, calendar, &object).await?;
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
        let target = request.target;
        let (_, change) = self.change(calendar, uid, request).await?;
        self.store_change(calendar, uid, target, &change).await?;
        Ok(change)
    }

    /// Comme [`Self::execute`], en prévenant les participants (voir
    /// [`UpdateEvent::execute_notifying`]) ; la nouvelle série d'un
    /// découpage leur est envoyée aussi.
    pub async fn execute_notifying<C, M, O>(
        &self,
        calendar: CalendarId,
        uid: &str,
        request: OccurrenceUpdate<'_>,
        notices: &AttendeeNotices<'_, C, M, O>,
    ) -> Result<(SeriesChange, Vec<OutboxId>), EventFailure>
    where
        S: ServerSchedulingStore,
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let target = request.target;
        let key = request.key;
        let (current, change) = self.change(calendar, uid, request).await?;
        let change = rescheduled_change(&current, key, change, self.zones);
        let scheduling = self.store.calendar_scheduling(target).await?;
        let prepared = notices.prepare_for(
            update_notices(&current, &change.object, change.split.as_ref()),
            scheduling.as_ref(),
        )?;
        self.store_change(calendar, uid, target, &change).await?;
        let queued = notices.queue(&prepared).await?;
        Ok((change, queued))
    }

    /// L'objet actuel et sa modification, sans effet.
    async fn change(
        &self,
        calendar: CalendarId,
        uid: &str,
        request: OccurrenceUpdate<'_>,
    ) -> Result<(CalendarObject, SeriesChange), EventFailure> {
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
        Ok((current, change))
    }

    /// Range la modification : la nouvelle série est créée avant que
    /// l'ancienne soit coupée ; vers un autre agenda, créée puis retirée
    /// de l'ancien.
    async fn store_change(
        &self,
        calendar: CalendarId,
        uid: &str,
        target: CalendarId,
        change: &SeriesChange,
    ) -> Result<(), EventFailure> {
        match &change.split {
            Some(split) => {
                self.store.create_object(target, split).await?;
                self.store.replace_object(calendar, &change.object).await?;
            }
            None if target == calendar => {
                self.store.replace_object(calendar, &change.object).await?;
            }
            None => {
                self.store.create_object(target, &change.object).await?;
                self.store.delete_object(calendar, uid).await?;
            }
        }
        Ok(())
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
        let rest = delete_occurrence(
            &current,
            OccurrenceChoice { key, scope },
            self.zones,
            self.expander,
        )?;
        self.store_rest(calendar, uid, rest.as_ref()).await
    }

    /// Range ce qui reste de la série, ou la supprime.
    async fn store_rest(
        &self,
        calendar: CalendarId,
        uid: &str,
        rest: Option<&CalendarObject>,
    ) -> Result<(), EventFailure> {
        match rest {
            Some(rest) => self.store.replace_object(calendar, rest).await?,
            None => {
                if !self.store.delete_object(calendar, uid).await? {
                    return Err(EventFailure::NotFound);
                }
            }
        }
        Ok(())
    }

    /// Comme [`Self::execute`], en prévenant les participants (voir
    /// [`UpdateEvent::execute_notifying`]) : annulation de toute la
    /// réunion ou de l'occurrence seule, ou série écourtée.
    pub async fn execute_notifying<C, M, O>(
        &self,
        (calendar, uid): (CalendarId, &str),
        key: &EventTime,
        scope: EditScope,
        notices: &AttendeeNotices<'_, C, M, O>,
    ) -> Result<Vec<OutboxId>, EventFailure>
    where
        S: ServerSchedulingStore,
        C: CalendarCodec,
        M: ItipComposer,
        O: OutboxStore,
    {
        let current = self
            .store
            .object(calendar, uid)
            .await?
            .ok_or(EventFailure::NotFound)?;
        let rest = delete_occurrence(
            &current,
            OccurrenceChoice { key, scope },
            self.zones,
            self.expander,
        )?;
        let planned = match (&rest, scope) {
            (None, _) => deletion_notices(&current, Deletion::Whole),
            (Some(rest), EditScope::This) => {
                let occurrence = shown_occurrence(&current, key, self.zones, self.expander)?;
                deletion_notices(
                    &current,
                    Deletion::Occurrence {
                        rest,
                        occurrence: &occurrence,
                    },
                )
            }
            (Some(rest), _) => deletion_notices(&current, Deletion::Following { rest }),
        };
        let scheduling = self.store.calendar_scheduling(calendar).await?;
        let prepared = notices.prepare_for(planned, scheduling.as_ref())?;
        self.store_rest(calendar, uid, rest.as_ref()).await?;
        Ok(notices.queue(&prepared).await?)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod meeting_tests;

#[cfg(test)]
mod notice_tests;
