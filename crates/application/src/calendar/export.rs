//! Cas d'usage du partage de l'agenda : exporter un agenda entier dans un
//! fichier iCalendar ([`ExportCalendar`]), préparer l'envoi d'un
//! événement par mail en pièce jointe ([`EventForMail`]).
//!
//! Les règles (bornes, nom du fichier proposé, compte qui envoie) sont
//! dans `norelly_domain::calendar::export` ; la mise en forme passe par le
//! port [`CalendarCodec`]. Un agenda entier (jusqu'à 10 Mio) est mis en
//! forme hors du runtime async. Le lien vers un mail d'origine ne sort
//! jamais du poste : il est retiré avant la mise en forme.

use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::codec::CalendarCodecError;
use norelly_domain::calendar::export::{
    CalendarExportError, MAX_CALENDAR_EXPORT_EVENTS, calendar_file_name, check_calendar_export,
    check_export_size, event_mail_sender, event_mail_title,
};
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::mail_link::without_mail_links;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::time::Instant;
use norelly_domain::ports::{
    AccountRepository, AccountStoreError, CalendarCodec, CalendarQuery, StoreError,
};

/// Partage refusé.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarShareFailure {
    #[error("agenda inconnu")]
    UnknownCalendar,
    #[error("événement inconnu")]
    UnknownEvent,
    /// Aucun compte pour envoyer le mail.
    #[error("aucun compte pour envoyer l'événement")]
    NoAccount,
    #[error(transparent)]
    Refused(#[from] CalendarExportError),
    #[error(transparent)]
    Codec(CalendarCodecError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<CalendarCodecError> for CalendarShareFailure {
    fn from(e: CalendarCodecError) -> Self {
        match e {
            CalendarCodecError::TooLarge | CalendarCodecError::TooManyEvents => {
                Self::Refused(CalendarExportError::TooLarge)
            }
            CalendarCodecError::NotICalendar => Self::Codec(e),
        }
    }
}

impl From<AccountStoreError> for CalendarShareFailure {
    fn from(e: AccountStoreError) -> Self {
        Self::Store(match e {
            AccountStoreError::Store(e) => e,
            other => StoreError(other.to_string()),
        })
    }
}

/// Fichier iCalendar d'un agenda exporté.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarFile {
    /// Nom proposé dans le sélecteur d'enregistrement.
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Nombre d'événements écrits.
    pub events: usize,
}

/// Cas d'usage : le fichier iCalendar de l'agenda `calendar` entier
/// (affiché ou masqué), horodaté `stamp`.
#[derive(Debug)]
pub struct ExportCalendar<'a, Q, C> {
    pub query: &'a Q,
    pub codec: &'a C,
}

impl<Q, C> ExportCalendar<'_, Q, C>
where
    Q: CalendarQuery,
    C: CalendarCodec + Clone + 'static,
{
    pub async fn execute(
        &self,
        calendar: CalendarId,
        stamp: Instant,
    ) -> Result<CalendarFile, CalendarShareFailure> {
        let name = self
            .query
            .calendars()
            .await?
            .into_iter()
            .find(|summary| summary.stored.id == calendar)
            .ok_or(CalendarShareFailure::UnknownCalendar)?
            .stored
            .calendar
            .name;
        // Un objet de plus que la borne : savoir qu'elle est dépassée.
        let objects: Vec<CalendarObject> = self
            .query
            .calendar_objects(calendar, MAX_CALENDAR_EXPORT_EVENTS + 1)
            .await?
            .iter()
            .map(without_mail_links)
            .collect();
        let events = check_calendar_export(&objects)?;
        let codec = self.codec.clone();
        let file_name = calendar_file_name(name.as_str());
        let bytes =
            tokio::task::spawn_blocking(move || codec.encode_calendar(&name, &objects, stamp))
                .await
                .map_err(|e| StoreError(format!("export interrompu : {e}")))??;
        check_export_size(bytes.len())?;
        Ok(CalendarFile {
            file_name,
            bytes,
            events,
        })
    }
}

/// Événement prêt à joindre à un nouveau message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventMail {
    /// Compte qui envoie le message.
    pub account: AccountId,
    /// Sujet proposé : le titre de l'événement.
    pub subject: String,
    /// Nom de la pièce jointe.
    pub file_name: String,
    /// Pièce jointe : l'événement entier, publié (`METHOD:PUBLISH`).
    pub bytes: Vec<u8>,
}

/// Cas d'usage : l'événement `uid` de l'agenda `calendar` (série et
/// occurrences modifiées comprises) en pièce jointe iCalendar, envoyée
/// par le compte de l'agenda (« Sur cet ordinateur » : le compte affiché
/// `shown`, sinon le premier).
#[derive(Debug)]
pub struct EventForMail<'a, A, Q, C> {
    pub accounts: &'a A,
    pub query: &'a Q,
    pub codec: &'a C,
}

impl<A, Q, C> EventForMail<'_, A, Q, C>
where
    A: AccountRepository,
    Q: CalendarQuery,
    C: CalendarCodec,
{
    pub async fn execute(
        &self,
        calendar: CalendarId,
        uid: &str,
        shown: Option<AccountId>,
        stamp: Instant,
    ) -> Result<EventMail, CalendarShareFailure> {
        let owner = self
            .query
            .calendars()
            .await?
            .into_iter()
            .find(|summary| summary.stored.id == calendar)
            .ok_or(CalendarShareFailure::UnknownCalendar)?
            .stored
            .calendar
            .owner;
        let object = self
            .query
            .object(calendar, uid)
            .await?
            .ok_or(CalendarShareFailure::UnknownEvent)?;
        let accounts: Vec<AccountId> = self
            .accounts
            .list()
            .await?
            .iter()
            .map(norelly_domain::account::Account::id)
            .collect();
        let account =
            event_mail_sender(owner, shown, &accounts).ok_or(CalendarShareFailure::NoAccount)?;
        let bytes = self
            .codec
            .encode_itip(Method::Publish, &without_mail_links(&object), stamp)?;
        check_export_size(bytes.len())?;
        let title = event_mail_title(&object);
        Ok(EventMail {
            account,
            subject: title.to_owned(),
            file_name: calendar_file_name(title),
            bytes,
        })
    }
}

#[cfg(test)]
mod tests;
