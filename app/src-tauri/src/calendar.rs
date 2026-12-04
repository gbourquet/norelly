//! Commandes IPC de l'agenda (ADR-018) : liste des agendas, agendas
//! principaux créés d'office, gestion des agendas (créer, renommer,
//! couleur, afficher ou masquer, supprimer), occurrences d'une période,
//! planning lu par pages (curseur revalidé par le domaine,
//! `PlanningCursor::parse`) ; événements (créer, lire, modifier,
//! supprimer) dans [`events`] ; rappels (planificateur, report,
//! acquittement) dans [`reminders`] ; actions proposées sur la carte
//! d'une invitation reçue dans [`invitation_actions`] ; import d'un
//! agenda (aperçu, confirmation) dans [`import`] ; export d'un agenda et
//! événement envoyé par mail dans [`export`] ; fichier d'agenda joint à
//! un mail dans [`attachment`] ; abonnements aux agendas publiés par lien
//! dans [`subscriptions`].
//!
//! Les dates, le fuseau de l'utilisateur et les noms des agendas
//! principaux reçus de l'interface sont revalidés par le domaine
//! (`Date::new`, `TimeZoneId::new`, `local_days`, `CalendarName::new`,
//! `LabelColor::parse`, `CalendarId::new`, `AccountId::new`) ;
//! les refus deviennent des codes, aucun texte destiné à l'utilisateur
//! (ADR-011).

pub mod agenda_tasks;
pub mod attachment;
pub mod availability;
pub mod events;
pub mod export;
pub mod from_mail;
pub mod import;
pub mod invitation_actions;
pub mod invitation_reply;
pub mod invitations;
pub mod notices;
pub mod occurrences;
pub mod online;
pub mod reminders;
pub mod scheduling;
pub mod search;
pub mod sharing;
pub mod subscriptions;

use std::sync::Arc;

use norelly_application::calendar::attachment::{
    CALENDAR_ATTACHMENT_READ_TIMEOUT, CalendarAttachmentReader,
};
use norelly_application::calendar::events::ReadOnlyCalendars;
use norelly_application::calendar::{
    CalendarFailure, CreateCalendar, EnsurePrimaryCalendars, ManageCalendar, Period,
    PlanningFailure, PrimaryCalendarNames, ReadPeriod, ReadPlanning,
};
use norelly_calendar::{CalcardExpander, JiffTimeZones};
use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::{
    CalendarError, CalendarId, CalendarName, CalendarOwner, StoredCalendar,
};
use norelly_domain::calendar::event::{Event, EventTime};
use norelly_domain::calendar::expansion::OccurrenceSource;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::period::{PeriodError, local_days};
use norelly_domain::calendar::planning::{PlanningCursor, PlanningPageSize, PlanningStart};
use norelly_domain::calendar::time::{Date, Instant, TimeZoneId};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarQuery, CalendarStoreError, CalendarSubscriptionStore, TimeZones,
};
use norelly_sqlite::calendar::SqliteCalendarStore;
use tauri::State;

use crate::ipc::{
    CalendarDto, CalendarObjectRefDto, CalendarOccurrenceDto, CalendarOwnerDto, CalendarPeriodDto,
    CalendarPlanningDto, CivilDateDto, ErrorCodeDto, EventTimeDto, FieldDto, IpcError,
    LabelColorDto, PrimaryCalendarNamesDto, id32,
};
use crate::state::AppState;

/// Agenda : stockage, fuseaux IANA embarqués, calcul des occurrences.
#[derive(Debug)]
pub struct CalendarServices {
    pub store: SqliteCalendarStore,
    pub zones: JiffTimeZones,
    pub expander: CalcardExpander,
    /// Aperçu d'import en attente de confirmation.
    pub imports: import::PendingCalendarImport,
    /// Lecture des fichiers d'agenda joints aux mails (bornée, gardée).
    pub attachments: CalendarAttachmentReader,
}

impl CalendarServices {
    #[must_use]
    pub fn new(store: SqliteCalendarStore) -> Self {
        Self {
            store,
            zones: JiffTimeZones,
            expander: CalcardExpander,
            imports: import::PendingCalendarImport::default(),
            attachments: CalendarAttachmentReader::new(
                Arc::new(crate::state::calendar_codec()),
                CALENDAR_ATTACHMENT_READ_TIMEOUT,
            ),
        }
    }
}

/// Période refusée par le domaine, en code : le fuseau, ou la période.
pub(crate) fn period_error(e: PeriodError) -> IpcError {
    match e {
        PeriodError::UnknownZone => IpcError::invalid(FieldDto::TimeZone),
        PeriodError::Empty | PeriodError::TooLong | PeriodError::OutOfRange => {
            IpcError::invalid(FieldDto::Period)
        }
    }
}

fn failure(e: CalendarFailure) -> IpcError {
    IpcError::storage(e)
}

fn date_of(dto: CivilDateDto) -> Result<Date, IpcError> {
    Date::new(dto.year, dto.month, dto.day).map_err(|_| IpcError::invalid(FieldDto::Period))
}

fn calendar_name(raw: &str) -> Result<CalendarName, IpcError> {
    CalendarName::new(raw).map_err(|_| IpcError::invalid(FieldDto::CalendarName))
}

pub(crate) fn calendar_dto(stored: &StoredCalendar) -> Result<CalendarDto, IpcError> {
    let calendar = &stored.calendar;
    Ok(CalendarDto {
        id: id32(stored.id.get())?,
        name: calendar.name.as_str().to_owned(),
        color: LabelColorDto {
            background: calendar.color.to_hex(),
            text: calendar.color.text().color().to_hex(),
        },
        visible: calendar.visible,
        primary: stored.primary,
        owner: match calendar.owner {
            CalendarOwner::ThisComputer => CalendarOwnerDto::ThisComputer,
            CalendarOwner::Account(account) => CalendarOwnerDto::Account {
                account: id32(account.get())?,
            },
        },
        read_only: false,
        subscription: None,
    })
}

pub(crate) fn event_time_dto(time: &EventTime) -> EventTimeDto {
    match time {
        EventTime::Date(date) => EventTimeDto::Date {
            date: date.to_string(),
        },
        EventTime::Floating(local) => EventTimeDto::Floating {
            local: local.to_string(),
        },
        EventTime::Utc(utc) => EventTimeDto::Utc {
            utc: utc.to_string(),
        },
        EventTime::Zoned { local, zone } => EventTimeDto::Zoned {
            local: local.to_string(),
            zone: zone.to_string(),
        },
    }
}

/// Événement qui porte une occurrence : la série, ou l'occurrence
/// modifiée qui la remplace.
fn event_of(object: &CalendarObject, source: OccurrenceSource) -> Option<&Event> {
    let chosen = match source {
        OccurrenceSource::Master => object.master(),
        OccurrenceSource::Override(rank) => object.overrides().get(rank),
    };
    chosen
        .or_else(|| object.master())
        .or_else(|| object.overrides().first())
}

/// Période lue, heures rendues dans le fuseau `zone` ; un objet dont une
/// heure sort des années 1 à 9999 dans ce fuseau rejoint les objets en
/// échec.
fn period_dto(
    period: Period,
    zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<CalendarPeriodDto, IpcError> {
    let local = |instant: Instant| {
        zones
            .to_local(zone, instant)
            .map(|time| time.local.to_string())
    };
    let mut failed: Vec<usize> = period.failed.clone();
    let mut occurrences = Vec::with_capacity(period.occurrences.len());
    for item in &period.occurrences {
        let Some(entry) = period.objects.get(item.object) else {
            continue;
        };
        let Some(event) = event_of(&entry.object, item.occurrence.source) else {
            continue;
        };
        let (Ok(start), Ok(end)) = (local(item.occurrence.start), local(item.occurrence.end))
        else {
            if !failed.contains(&item.object) {
                failed.push(item.object);
            }
            continue;
        };
        let input = event.input();
        occurrences.push(CalendarOccurrenceDto {
            calendar: id32(entry.calendar.get())?,
            uid: entry.object.uid().to_owned(),
            recurrence_id: item.occurrence.recurrence_id.as_ref().map(event_time_dto),
            title: input.title.clone(),
            location: input.location.clone(),
            start,
            end,
            all_day: event.is_all_day(),
            truncated: period.truncated.contains(&item.object),
            pending: event.is_pending_invitation(),
        });
    }
    let failed = failed
        .into_iter()
        .filter_map(|rank| period.objects.get(rank))
        .map(|entry| {
            Ok(CalendarObjectRefDto {
                calendar: id32(entry.calendar.get())?,
                uid: entry.object.uid().to_owned(),
                title: entry
                    .object
                    .master()
                    .or_else(|| entry.object.overrides().first())
                    .map(|e| e.input().title.clone())
                    .unwrap_or_default(),
            })
        })
        .collect::<Result<_, IpcError>>()?;
    Ok(CalendarPeriodDto {
        occurrences,
        failed,
    })
}

/// Agendas, cet ordinateur d'abord, puis les comptes ; chacun avec son
/// principal d'abord.
#[tauri::command]
#[specta::specta]
pub async fn list_calendars(state: State<'_, AppState>) -> Result<Vec<CalendarDto>, IpcError> {
    let store = &state.calendar.store;
    let subscriptions = store.subscriptions().await.map_err(IpcError::storage)?;
    let read_only = ReadOnlyCalendars::load(store)
        .await
        .map_err(IpcError::storage)?;
    store
        .calendars()
        .await
        .map_err(IpcError::storage)?
        .iter()
        .map(|summary| {
            let mut dto = calendar_dto(&summary.stored)?;
            dto.read_only = read_only.contains(summary.stored.id);
            dto.subscription = subscriptions
                .iter()
                .find(|s| s.calendar == summary.stored.id)
                .map(subscriptions::subscription_dto);
            Ok(dto)
        })
        .collect()
}

/// Crée l'agenda principal de cet ordinateur et de chaque compte qui n'en
/// a pas, avec les noms choisis par l'interface ; renvoie le nombre
/// d'agendas créés. Sans effet s'ils existent déjà : appelé au démarrage
/// et après l'ajout d'un compte.
#[tauri::command]
#[specta::specta]
pub async fn ensure_primary_calendars(
    state: State<'_, AppState>,
    names: PrimaryCalendarNamesDto,
) -> Result<u32, IpcError> {
    let names = PrimaryCalendarNames {
        this_computer: calendar_name(&names.this_computer)?,
        account: calendar_name(&names.account)?,
    };
    let created = EnsurePrimaryCalendars {
        accounts: &state.accounts,
        store: &state.calendar.store,
    }
    .execute(&names)
    .await
    .map_err(failure)?;
    u32::try_from(created.len()).map_err(|_| IpcError::internal("nombre d'agendas créés"))
}

/// Occurrences des agendas affichés du jour `first` (compris) au jour
/// `end` (exclu), de minuit à minuit dans le fuseau IANA `zone` de
/// l'utilisateur, heures rendues dans ce fuseau.
#[tauri::command]
#[specta::specta]
pub async fn read_calendar_period(
    state: State<'_, AppState>,
    first: CivilDateDto,
    end: CivilDateDto,
    zone: String,
) -> Result<CalendarPeriodDto, IpcError> {
    let zone = TimeZoneId::new(&zone).map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    let services = &state.calendar;
    let range =
        local_days(date_of(first)?, date_of(end)?, &zone, &services.zones).map_err(period_error)?;
    let period = ReadPeriod {
        query: &services.store,
        expander: &services.expander,
    }
    .execute(range, &zone)
    .await
    .map_err(IpcError::storage)?;
    period_dto(period, &zone, &services.zones)
}

/// Changement d'agenda refusé, en code : le nom pris, l'agenda principal,
/// l'agenda ou le compte inconnus ; le reste est une erreur de stockage.
fn change_error(e: CalendarFailure) -> IpcError {
    match e {
        CalendarFailure::Calendar(CalendarError::NameTaken) => IpcError {
            field: Some(FieldDto::CalendarName),
            ..IpcError::new(ErrorCodeDto::CalendarExists)
        },
        CalendarFailure::Calendar(_) => IpcError::invalid(FieldDto::CalendarName),
        CalendarFailure::UnknownOwner => IpcError::not_found(FieldDto::Account),
        CalendarFailure::Store(CalendarStoreError::UnknownCalendar) => {
            IpcError::not_found(FieldDto::Calendar)
        }
        CalendarFailure::Store(CalendarStoreError::PrimaryCalendar) => IpcError {
            field: Some(FieldDto::Calendar),
            ..IpcError::new(ErrorCodeDto::CalendarPrimary)
        },
        // Agenda abonné : rien ne s'y importe.
        CalendarFailure::Store(CalendarStoreError::ReadOnlyCalendar) => IpcError {
            field: Some(FieldDto::Calendar),
            ..IpcError::new(ErrorCodeDto::CalendarReadOnly)
        },
        other => failure(other),
    }
}

/// Identifiant d'agenda reçu de l'interface ; hors bornes : agenda
/// inconnu.
fn calendar_id(raw: u32) -> Result<CalendarId, IpcError> {
    CalendarId::new(i64::from(raw)).ok_or_else(|| IpcError::not_found(FieldDto::Calendar))
}

fn calendar_color(raw: &str) -> Result<LabelColor, IpcError> {
    LabelColor::parse(raw).ok_or_else(|| IpcError::invalid(FieldDto::CalendarColor))
}

fn calendar_owner(dto: CalendarOwnerDto) -> Result<CalendarOwner, IpcError> {
    match dto {
        CalendarOwnerDto::ThisComputer => Ok(CalendarOwner::ThisComputer),
        CalendarOwnerDto::Account { account } => AccountId::new(i64::from(account))
            .map(CalendarOwner::Account)
            .map_err(|_| IpcError::not_found(FieldDto::Account)),
    }
}

fn count(n: usize) -> Result<u32, IpcError> {
    u32::try_from(n).map_err(|_| IpcError::internal("nombre d'événements"))
}

/// Nouvel agenda de `owner` (cet ordinateur ou un compte), affiché ; nom
/// et couleur `#rrggbb` revalidés par le domaine, nom libre chez ce
/// propriétaire.
#[tauri::command]
#[specta::specta]
pub async fn create_calendar(
    state: State<'_, AppState>,
    owner: CalendarOwnerDto,
    name: String,
    color: String,
) -> Result<CalendarDto, IpcError> {
    let name = calendar_name(&name)?;
    let color = calendar_color(&color)?;
    let owner = calendar_owner(owner)?;
    let created = CreateCalendar {
        accounts: &state.accounts,
        store: &state.calendar.store,
    }
    .execute(owner, name, color)
    .await
    .map_err(change_error)?;
    calendar_dto(&created)
}

/// Renomme l'agenda ; le nom doit rester libre chez son propriétaire.
#[tauri::command]
#[specta::specta]
pub async fn rename_calendar(
    state: State<'_, AppState>,
    id: u32,
    name: String,
) -> Result<(), IpcError> {
    let id = calendar_id(id)?;
    let name = calendar_name(&name)?;
    ManageCalendar {
        store: &state.calendar.store,
    }
    .rename(id, name)
    .await
    .map_err(change_error)
}

/// Couleur `#rrggbb` de l'agenda.
#[tauri::command]
#[specta::specta]
pub async fn set_calendar_color(
    state: State<'_, AppState>,
    id: u32,
    color: String,
) -> Result<(), IpcError> {
    let id = calendar_id(id)?;
    let color = calendar_color(&color)?;
    ManageCalendar {
        store: &state.calendar.store,
    }
    .set_color(id, color)
    .await
    .map_err(change_error)
}

/// Affiche ou masque l'agenda : ses événements sont lus ou non.
#[tauri::command]
#[specta::specta]
pub async fn set_calendar_visible(
    state: State<'_, AppState>,
    id: u32,
    visible: bool,
) -> Result<(), IpcError> {
    let id = calendar_id(id)?;
    ManageCalendar {
        store: &state.calendar.store,
    }
    .set_visible(id, visible)
    .await
    .map_err(change_error)?;
    // Un agenda masqué ne sonne plus.
    state.calendar_changed(&[id]);
    Ok(())
}

/// Nombre d'événements de l'agenda, que sa suppression ferait
/// disparaître (dialogue de confirmation).
#[tauri::command]
#[specta::specta]
pub async fn calendar_event_count(state: State<'_, AppState>, id: u32) -> Result<u32, IpcError> {
    let id = calendar_id(id)?;
    let n = ManageCalendar {
        store: &state.calendar.store,
    }
    .object_count(id)
    .await
    .map_err(change_error)?;
    count(n)
}

/// Supprime l'agenda et ses événements ; renvoie leur nombre. Un agenda
/// principal ne se supprime pas. Un agenda abonné voit son lien effacé du
/// trousseau ensuite, sans attendre.
#[tauri::command]
#[specta::specta]
pub async fn delete_calendar(state: State<'_, AppState>, id: u32) -> Result<u32, IpcError> {
    let id = calendar_id(id)?;
    let n = ManageCalendar {
        store: &state.calendar.store,
    }
    .delete(id)
    .await
    .map_err(change_error)?;
    state.subscriptions.forget_links_later();
    state.calendar_changed(&[id]);
    count(n)
}

/// Une page du planning : au plus `limit` occurrences (ramené de 1 à
/// 200) des agendas affichés, à partir du jour `from` (occurrences déjà
/// commencées comprises), ou après le curseur `after` rendu par la page
/// précédente ; jours de minuit à minuit et heures dans le fuseau IANA
/// `zone` de l'utilisateur.
#[tauri::command]
#[specta::specta]
pub async fn read_calendar_planning(
    state: State<'_, AppState>,
    from: CivilDateDto,
    after: Option<String>,
    zone: String,
    limit: u32,
) -> Result<CalendarPlanningDto, IpcError> {
    let zone = TimeZoneId::new(&zone).map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    let start = match after {
        Some(raw) => PlanningStart::After(
            PlanningCursor::parse(&raw).map_err(|_| IpcError::invalid(FieldDto::Cursor))?,
        ),
        None => PlanningStart::From(date_of(from)?),
    };
    let services = &state.calendar;
    let page = ReadPlanning {
        query: &services.store,
        expander: &services.expander,
        zones: &services.zones,
    }
    .execute(start, PlanningPageSize::new(limit), &zone)
    .await
    .map_err(|e| match e {
        PlanningFailure::Store(e) => IpcError::storage(e),
        PlanningFailure::Period(e) => period_error(e),
    })?;
    let period = period_dto(page.period, &zone, &services.zones)?;
    Ok(CalendarPlanningDto {
        occurrences: period.occurrences,
        failed: period.failed,
        next: page.next.map(|cursor| cursor.encode()),
    })
}

#[cfg(test)]
mod tests;
