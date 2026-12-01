//! Cas d'usage des événements de l'agenda (ADR-018) : créer, lire,
//! modifier, supprimer un événement simple.
//!
//! Les règles (brouillon validé, `SEQUENCE`, série en lecture seule) sont
//! dans `norelly_domain::calendar::edit` ; l'`UID` d'un nouvel événement
//! est tiré par l'appelant (le domaine ne tire pas d'aléa).

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::edit::{
    EventDraft, EventEditError, editable_event, edited_event, new_event,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::ports::{
    CalendarQuery, CalendarStore, CalendarStoreError, StoreError, TimeZones,
};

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
}

impl From<StoreError> for EventFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error.into())
    }
}

/// Un événement lu, et s'il se modifie (événement simple) ou non (série).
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

/// Cas d'usage : modifie un événement simple, éventuellement en le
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
        if target == calendar {
            self.store.replace_object(calendar, &edited).await?;
        } else {
            self.store.create_object(target, &edited).await?;
            self.store.delete_object(calendar, uid).await?;
        }
        Ok(edited)
    }
}

/// Cas d'usage : supprime un événement simple.
#[derive(Debug)]
pub struct DeleteEvent<'a, S> {
    pub store: &'a S,
}

impl<S: CalendarStore + CalendarQuery> DeleteEvent<'_, S> {
    /// Supprime l'événement `uid` de l'agenda `calendar` ; une série reste
    /// en place (`SeriesReadOnly`).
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

#[cfg(test)]
mod tests;
