//! Cas d'usage de l'import d'un agenda (ADR-018) : aperçu des objets lus
//! ([`PreviewCalendarImport`]) pour chaque agenda de destination possible,
//! puis import en une transaction ([`ApplyCalendarImport`]), dans un
//! agenda existant ou un nouvel agenda.
//!
//! Les deux prennent un fichier déjà lu ([`DecodedCalendar`]) : peu
//! importe d'où viennent les octets (fichier choisi, pièce jointe d'un
//! mail) et le décodeur qui les a lus. Le plan (ajoutés, mis à jour,
//! ignorés) est celui du domaine
//! ([`norelly_domain::calendar::import::plan_calendar_import`]), calculé
//! contre les objets de même `UID` de l'agenda de destination. L'import
//! recalcule le plan contre l'agenda du moment ; un agenda qui change
//! entre cette relecture et l'écriture
//! ([`norelly_domain::calendar::import::plan_outdated`]) est relu et le
//! plan recalculé, au plus [`MAX_CALENDAR_IMPORT_ATTEMPTS`] fois. Un
//! nouvel agenda dont l'import échoue est supprimé.
//!
//! La source des objets ([`CalendarImportOrigin`] : fichier choisi ou
//! pièce jointe d'un mail) est passée au domaine, qui en tire ce qu'un
//! import peut remplacer ; pour une pièce jointe, les adresses des
//! comptes de l'utilisateur sont lues pour cela.

use std::collections::HashMap;

use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::codec::DecodedCalendar;
use norelly_domain::calendar::import::{
    CalendarImportCounts, CalendarImportError, ImportSource, MAX_CALENDAR_IMPORT_ATTEMPTS,
    check_importable, count_calendar_import, import_uids, plan_calendar_import, plan_outdated,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    AccountRepository, CalendarQuery, CalendarStore, CalendarStoreError, StoreError,
};

use super::{CalendarFailure, CreateCalendar};

/// Échec d'un import.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarImportFailure {
    /// Fichier refusé par le domaine (vide, trop d'événements, message
    /// d'invitation) : rien n'est écrit.
    #[error(transparent)]
    Import(#[from] CalendarImportError),
    /// Agenda de destination refusé (inconnu, nom pris, compte inconnu)
    /// ou stockage : rien n'est écrit.
    #[error(transparent)]
    Calendar(#[from] CalendarFailure),
}

impl From<CalendarStoreError> for CalendarImportFailure {
    fn from(e: CalendarStoreError) -> Self {
        Self::Calendar(e.into())
    }
}

impl From<StoreError> for CalendarImportFailure {
    fn from(e: StoreError) -> Self {
        Self::Calendar(e.into())
    }
}

/// D'où viennent les objets importés : la règle du domaine en dépend
/// ([`ImportSource`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarImportOrigin {
    /// Fichier choisi par l'utilisateur.
    File,
    /// Pièce jointe d'un mail reçu.
    MailAttachment,
}

/// Adresses des comptes de l'utilisateur, dont la règle d'import d'une
/// pièce jointe a besoin ; aucune pour un fichier.
async fn own_addresses(
    accounts: &impl AccountRepository,
    origin: CalendarImportOrigin,
) -> Result<Vec<EmailAddress>, CalendarImportFailure> {
    Ok(match origin {
        CalendarImportOrigin::File => Vec::new(),
        CalendarImportOrigin::MailAttachment => accounts
            .list()
            .await
            .map_err(CalendarFailure::from)?
            .iter()
            .map(|account| account.address().clone())
            .collect(),
    })
}

/// La source du domaine pour `origin`, avec les adresses `own`.
fn source(origin: CalendarImportOrigin, own: &[EmailAddress]) -> ImportSource<'_> {
    match origin {
        CalendarImportOrigin::File => ImportSource::File,
        CalendarImportOrigin::MailAttachment => ImportSource::MailAttachment { own },
    }
}

/// Ce qu'un import ferait dans un agenda existant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarImportTarget {
    pub calendar: CalendarId,
    pub counts: CalendarImportCounts,
    /// Titres des objets de l'agenda que l'import modifierait (au plus
    /// [`norelly_domain::calendar::import::MAX_UPDATED_TITLES`]).
    pub updated_titles: Vec<String>,
}

/// Aperçu d'un import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarImportPreview {
    /// Objets lus (événements et séries).
    pub objects: usize,
    /// Événements du fichier écartés à la lecture (invalides).
    pub invalid: usize,
    /// Dans un nouvel agenda : tout est ajouté (hormis les `UID` répétés).
    pub new_calendar: CalendarImportCounts,
    /// Dans chaque agenda existant, dans l'ordre de la liste des agendas.
    pub calendars: Vec<CalendarImportTarget>,
}

/// Cas d'usage : aperçu de l'import d'un fichier lu, pour chaque agenda
/// de destination possible.
///
/// Les objets de l'agenda de même `UID` sont lus une fois, rangés par
/// agenda, puis comptés pour chacun par le domaine
/// ([`count_calendar_import`]) sans être copiés ni réécrits.
#[derive(Debug)]
pub struct PreviewCalendarImport<'a, A, Q> {
    pub accounts: &'a A,
    pub query: &'a Q,
}

impl<A: AccountRepository, Q: CalendarQuery> PreviewCalendarImport<'_, A, Q> {
    pub async fn execute(
        &self,
        origin: CalendarImportOrigin,
        decoded: &DecodedCalendar,
    ) -> Result<CalendarImportPreview, CalendarImportFailure> {
        check_importable(decoded)?;
        let own = own_addresses(self.accounts, origin).await?;
        let source = source(origin, &own);
        let entries = self.query.entries_with_uids(&import_uids(decoded)).await?;
        let mut by_calendar: HashMap<CalendarId, Vec<&CalendarObject>> = HashMap::new();
        for entry in &entries {
            by_calendar
                .entry(entry.calendar)
                .or_default()
                .push(&entry.object);
        }
        let mut calendars = Vec::new();
        for summary in self.query.calendars().await? {
            let calendar = summary.stored.id;
            let existing = by_calendar.get(&calendar).map_or(&[][..], Vec::as_slice);
            let summary = count_calendar_import(decoded, existing, source)?;
            calendars.push(CalendarImportTarget {
                calendar,
                counts: summary.counts,
                updated_titles: summary.updated_titles,
            });
        }
        Ok(CalendarImportPreview {
            objects: decoded.objects.len(),
            invalid: decoded.skipped,
            new_calendar: count_calendar_import(decoded, &[], source)?.counts,
            calendars,
        })
    }
}

/// Agenda où importer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportDestination {
    /// Un agenda existant.
    Existing(CalendarId),
    /// Un nouvel agenda, affiché, créé pour l'import
    /// ([`super::CreateCalendar`]).
    New {
        owner: CalendarOwner,
        name: CalendarName,
        color: LabelColor,
    },
}

/// Résultat d'un import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarImportOutcome {
    /// Agenda de destination (créé s'il était nouveau).
    pub calendar: CalendarId,
    pub counts: CalendarImportCounts,
}

/// Cas d'usage : importe un fichier lu dans un agenda, en une transaction.
#[derive(Debug)]
pub struct ApplyCalendarImport<'a, A, S> {
    pub accounts: &'a A,
    pub store: &'a S,
}

impl<A: AccountRepository, S: CalendarStore + CalendarQuery> ApplyCalendarImport<'_, A, S> {
    pub async fn execute(
        &self,
        origin: CalendarImportOrigin,
        decoded: &DecodedCalendar,
        destination: ImportDestination,
    ) -> Result<CalendarImportOutcome, CalendarImportFailure> {
        check_importable(decoded)?;
        let own = own_addresses(self.accounts, origin).await?;
        let source = source(origin, &own);
        let (calendar, created) = match destination {
            ImportDestination::Existing(id) => {
                let known = self.store.calendars().await?;
                if !known.iter().any(|summary| summary.stored.id == id) {
                    return Err(CalendarStoreError::UnknownCalendar.into());
                }
                (id, false)
            }
            ImportDestination::New { owner, name, color } => {
                let stored = CreateCalendar {
                    accounts: self.accounts,
                    store: self.store,
                }
                .execute(owner, name, color)
                .await?;
                (stored.id, true)
            }
        };
        let outcome = self.write(decoded, source, calendar).await;
        if outcome.is_err() && created {
            // Nouvel agenda vide laissé par un import échoué : retiré
            // (son échec n'efface pas celui de l'import).
            let _ = self.store.delete_calendar(calendar).await;
        }
        Ok(CalendarImportOutcome {
            calendar,
            counts: outcome?,
        })
    }

    /// Plan calculé contre l'agenda `calendar` relu, puis écrit d'un seul
    /// tenant ; relu et recalculé si l'agenda a changé entre-temps.
    async fn write(
        &self,
        decoded: &DecodedCalendar,
        source: ImportSource<'_>,
        calendar: CalendarId,
    ) -> Result<CalendarImportCounts, CalendarImportFailure> {
        let uids = import_uids(decoded);
        let mut attempt = 1;
        loop {
            let existing: Vec<CalendarObject> = self
                .store
                .entries_with_uids(&uids)
                .await?
                .into_iter()
                .filter(|entry| entry.calendar == calendar)
                .map(|entry| entry.object)
                .collect();
            let plan = plan_calendar_import(decoded, &existing, source)?;
            if plan.is_noop() {
                return Ok(plan.counts());
            }
            match self
                .store
                .import_objects(calendar, &plan.create, &plan.replace)
                .await
            {
                Ok(()) => return Ok(plan.counts()),
                Err(e) if plan_outdated(&e) && attempt < MAX_CALENDAR_IMPORT_ATTEMPTS => {
                    attempt += 1;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests;
