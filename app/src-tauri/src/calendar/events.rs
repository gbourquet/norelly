//! Commandes IPC des événements de l'agenda (ADR-018) : créer, lire,
//! modifier, supprimer un événement simple.
//!
//! Le brouillon reçu de l'interface est revalidé par le domaine
//! (`Date::new`, `Time::new`, `TimeZoneId::new`, `edit::new_event`,
//! `edit::edited_event`) ; les refus deviennent des codes, aucun texte
//! destiné à l'utilisateur (ADR-011).
//!
//! L'`UID` d'un nouvel événement est tiré ici, à l'entrée : le domaine ne
//! tire pas d'aléa, et cet identifiant n'a de sens qu'à la création.

use norelly_application::calendar::events::{
    CreateEvent, DeleteEvent, EventFailure, ReadEvent, UpdateEvent,
};
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::edit::{
    DraftTimes, EventDraft, EventEditError, draft_times, editable_event,
};
use norelly_domain::calendar::event::{
    Event, EventError, EventField, EventTime, Transparency, check_uid,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::repeat::repeat_view;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::ports::{CalendarStoreError, TimeZones};
use tauri::State;

use super::event_time_dto;
use super::occurrences::{repeat_dto, repeat_of};
use crate::calendar::from_mail::{link_dto, link_of};
use crate::calendar::reminders::{reminder_dto, reminder_of};

use crate::ipc::{
    CalendarEventDto, CalendarEventRefDto, CivilDateDto, CivilDateTimeDto, ErrorCodeDto,
    EventDraftDto, EventTimesDto, EventTimesInputDto, FieldDto, IpcError, RepeatDto,
    TransparencyDto, id32,
};
use crate::state::AppState;

/// Octets aléatoires d'un `UID` (128 bits : pas de collision à craindre).
const UID_RANDOM_BYTES: usize = 16;

/// `UID` d'un nouvel événement (RFC 5545 § 3.8.4.7 : unique au monde) :
/// 128 bits aléatoires en hexadécimal, suivis de `@norelly`.
pub(super) fn new_uid() -> Result<String, IpcError> {
    let mut bytes = [0_u8; UID_RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| IpcError::internal(format!("aléa : {e}")))?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{hex}@norelly"))
}

pub(super) fn calendar_id(raw: u32) -> Result<CalendarId, IpcError> {
    CalendarId::new(i64::from(raw)).ok_or_else(|| IpcError::invalid(FieldDto::Calendar))
}

pub(super) fn uid_of(raw: &str) -> Result<&str, IpcError> {
    check_uid(raw).map_err(|_| IpcError::invalid(FieldDto::Event))?;
    Ok(raw)
}

fn zone_of(raw: &str) -> Result<TimeZoneId, IpcError> {
    TimeZoneId::new(raw).map_err(|_| IpcError::invalid(FieldDto::TimeZone))
}

fn date_of(dto: CivilDateDto) -> Result<Date, IpcError> {
    Date::new(dto.year, dto.month, dto.day).map_err(|_| IpcError::invalid(FieldDto::EventTimes))
}

fn wall_of(dto: CivilDateTimeDto) -> Result<DateTime, IpcError> {
    let time =
        Time::new(dto.hour, dto.minute, 0).map_err(|_| IpcError::invalid(FieldDto::EventTimes))?;
    Ok(DateTime::new(date_of(dto.date)?, time))
}

/// Rappels au plus reçus avec un brouillon, avant leur revalidation (le
/// domaine en garde moins).
const MAX_DRAFT_REMINDERS: usize = 100;

/// Brouillon du domaine d'après la saisie : dates, heures, fuseaux et
/// rappels revalidés ici, le reste par le domaine.
pub(super) fn draft_of(dto: EventDraftDto) -> Result<EventDraft, IpcError> {
    if dto.reminders.len() > MAX_DRAFT_REMINDERS {
        return Err(IpcError::invalid(FieldDto::EventReminders));
    }
    let reminders = dto
        .reminders
        .iter()
        .map(reminder_of)
        .collect::<Result<Vec<_>, _>>()?;
    let times = match dto.times {
        EventTimesInputDto::AllDay { first, last } => DraftTimes::AllDay {
            first: date_of(first)?,
            last: date_of(last)?,
        },
        EventTimesInputDto::Timed {
            start,
            start_zone,
            end,
            end_zone,
        } => DraftTimes::Timed {
            start: wall_of(start)?,
            start_zone: zone_of(&start_zone)?,
            end: wall_of(end)?,
            end_zone: zone_of(&end_zone)?,
        },
    };
    Ok(EventDraft {
        title: dto.title,
        times,
        location: dto.location,
        description: dto.description,
        conference: dto.conference,
        transparency: match dto.transparency {
            TransparencyDto::Busy => Transparency::Busy,
            TransparencyDto::Free => Transparency::Free,
        },
        mail_link: dto.mail.as_ref().map(link_of).transpose()?,
        repeat: repeat_of(dto.repeat)?,
        reminders,
        participants: None,
    })
}

/// Refus du domaine en code : le champ en cause, ou une erreur propre.
fn event_error(e: EventError) -> IpcError {
    match e {
        EventError::EndBeforeStart => IpcError::new(ErrorCodeDto::EventEndBeforeStart),
        EventError::UnknownTimeZone => IpcError::invalid(FieldDto::TimeZone),
        EventError::NoUid => IpcError::invalid(FieldDto::Event),
        EventError::TooManyReminders => IpcError::invalid(FieldDto::EventReminders),
        EventError::TooLong(field) | EventError::InvalidCharacter(field) => {
            IpcError::invalid(match field {
                // Les participants ne se saisissent pas : seulement reçus.
                EventField::Uid | EventField::ParticipantName => FieldDto::Event,
                EventField::Title => FieldDto::EventTitle,
                EventField::Location => FieldDto::EventLocation,
                EventField::Description | EventField::Comment => FieldDto::EventDescription,
                EventField::Conference | EventField::Url => FieldDto::EventLink,
            })
        }
        _ => IpcError::invalid(FieldDto::EventTimes),
    }
}

pub(super) fn failure(e: EventFailure) -> IpcError {
    match e {
        EventFailure::NotFound => IpcError::not_found(FieldDto::Event),
        EventFailure::Edit(EventEditError::SeriesReadOnly) => {
            IpcError::new(ErrorCodeDto::EventSeriesReadOnly)
        }
        EventFailure::Edit(EventEditError::OccurrenceMove) => {
            IpcError::new(ErrorCodeDto::EventOccurrenceMove)
        }
        EventFailure::Edit(EventEditError::NotAnOccurrence) => IpcError::not_found(FieldDto::Event),
        EventFailure::Edit(EventEditError::Repeat) => IpcError::invalid(FieldDto::EventRepeat),
        EventFailure::Edit(EventEditError::ConferenceLink) => {
            IpcError::invalid(FieldDto::EventLink)
        }
        EventFailure::Edit(EventEditError::Event(e)) => event_error(e),
        EventFailure::Edit(EventEditError::NotOrganizer | EventEditError::TooManyAttendees) => {
            IpcError::invalid(FieldDto::Event)
        }
        EventFailure::Invitation(e) => IpcError::internal(e),
        EventFailure::Store(CalendarStoreError::UnknownCalendar) => {
            IpcError::not_found(FieldDto::Calendar)
        }
        EventFailure::Store(e) => IpcError::storage(e),
    }
}

fn times_dto(times: &DraftTimes) -> EventTimesDto {
    match times {
        DraftTimes::AllDay { first, last } => EventTimesDto::AllDay {
            first: first.to_string(),
            last: last.to_string(),
        },
        DraftTimes::Timed {
            start,
            start_zone,
            end,
            end_zone,
        } => EventTimesDto::Timed {
            start: start.to_string(),
            start_zone: start_zone.to_string(),
            end: end.to_string(),
            end_zone: end_zone.to_string(),
        },
    }
}

/// Crée un événement dans l'agenda `calendar` d'après le brouillon ;
/// renvoie son agenda et son `UID`, tiré au hasard.
#[tauri::command]
#[specta::specta]
pub async fn create_calendar_event(
    state: State<'_, AppState>,
    calendar: u32,
    draft: EventDraftDto,
) -> Result<CalendarEventRefDto, IpcError> {
    let id = calendar_id(calendar)?;
    let draft = draft_of(draft)?;
    let uid = new_uid()?;
    let services = &state.calendar;
    CreateEvent {
        store: &services.store,
        zones: &services.zones,
    }
    .execute(id, &uid, draft)
    .await
    .map_err(failure)?;
    state.reminders.changed();
    Ok(CalendarEventRefDto { calendar, uid })
}

/// Fuseau IANA `raw` de l'utilisateur, revalidé et connu (refusé avant
/// toute lecture).
pub(super) fn user_zone(state: &AppState, raw: &str) -> Result<TimeZoneId, IpcError> {
    let zone = zone_of(raw)?;
    state
        .calendar
        .zones
        .to_local(&zone, Instant::saturating_from_unix_seconds(0))
        .map_err(|_| IpcError::invalid(FieldDto::TimeZone))?;
    Ok(zone)
}

/// Fiche de l'événement `event` de l'objet `object`, heures rendues dans
/// le fuseau `zone` ; répétition de la série (aucune pour une occurrence
/// reçue sans sa série) ; `occurrence` : clé de l'occurrence présentée.
pub(super) fn event_dto(
    state: &AppState,
    calendar: CalendarId,
    view: (&CalendarObject, bool),
    event: &Event,
    occurrence: Option<&EventTime>,
    zone: &TimeZoneId,
) -> Result<CalendarEventDto, IpcError> {
    let (object, editable) = view;
    let zones = &state.calendar.zones;
    let times = draft_times(event, zone, zones).map_err(event_error)?;
    let input = event.input();
    Ok(CalendarEventDto {
        calendar: id32(calendar.get())?,
        uid: object.uid().to_owned(),
        title: input.title.clone(),
        times: times_dto(&times),
        location: input.location.clone(),
        description: input.description.clone(),
        conference: input.conference.clone(),
        url: input.url.clone(),
        transparency: match input.transparency {
            Transparency::Busy => TransparencyDto::Busy,
            Transparency::Free => TransparencyDto::Free,
        },
        mail: input
            .mail_link
            .as_ref()
            .or_else(|| object.master().and_then(|m| m.input().mail_link.as_ref()))
            .map(link_dto)
            .transpose()?,
        reminders: input.reminders.iter().map(reminder_dto).collect(),
        editable,
        occurrence: occurrence.map(event_time_dto),
        repeat: object.master().map_or(RepeatDto::Never, |master| {
            repeat_dto(repeat_view(master, zones))
        }),
    })
}

/// Événement `uid` de l'agenda `calendar`, heures UTC et flottantes
/// rendues dans le fuseau IANA `zone` de l'utilisateur. Une série est lue
/// par son événement principal ; une occurrence, par
/// `get_calendar_occurrence`.
#[tauri::command]
#[specta::specta]
pub async fn get_calendar_event(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    zone: String,
) -> Result<CalendarEventDto, IpcError> {
    let id = calendar_id(calendar)?;
    let uid = uid_of(&uid)?;
    let zone = user_zone(&state, &zone)?;
    let view = ReadEvent {
        query: &state.calendar.store,
    }
    .execute(id, uid)
    .await
    .map_err(failure)?;
    let event = editable_event(&view.object)
        .ok()
        .or_else(|| view.object.overrides().first())
        .ok_or_else(|| IpcError::not_found(FieldDto::Event))?;
    event_dto(
        &state,
        id,
        (&view.object, view.editable),
        event,
        None,
        &zone,
    )
}

/// Modifie l'événement `uid` de l'agenda `calendar` d'après le brouillon,
/// et le range dans l'agenda `target` (le même ou un autre).
#[tauri::command]
#[specta::specta]
pub async fn update_calendar_event(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    target: u32,
    draft: EventDraftDto,
) -> Result<CalendarEventRefDto, IpcError> {
    let id = calendar_id(calendar)?;
    let target_id = calendar_id(target)?;
    let checked = uid_of(&uid)?;
    let draft = draft_of(draft)?;
    let services = &state.calendar;
    UpdateEvent {
        store: &services.store,
        zones: &services.zones,
    }
    .execute(id, checked, target_id, draft)
    .await
    .map_err(failure)?;
    state.reminders.changed();
    Ok(CalendarEventRefDto {
        calendar: target,
        uid,
    })
}

/// Supprime l'événement `uid` de l'agenda `calendar`.
#[tauri::command]
#[specta::specta]
pub async fn delete_calendar_event(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
) -> Result<(), IpcError> {
    let id = calendar_id(calendar)?;
    let uid = uid_of(&uid)?;
    DeleteEvent {
        store: &state.calendar.store,
    }
    .execute(id, uid)
    .await
    .map_err(failure)?;
    state.reminders.changed();
    Ok(())
}

#[cfg(test)]
mod tests;
