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

use norelly_application::account_actor::unix_now;
use norelly_application::calendar::events::{
    CreateEvent, DeleteEvent, EventFailure, ReadEvent, UpdateEvent,
};
use norelly_application::calendar::imip::{ItipSendFailure, MeetingInvitations, SendItip};
use norelly_calendar::ICalendarCodec;
use norelly_domain::account::AccountId;
use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::edit::{
    DraftTimes, EventDraft, EventEditError, draft_times, editable_event,
};
use norelly_domain::calendar::event::{
    Event, EventError, EventField, EventTime, Transparency, check_uid,
};
use norelly_domain::calendar::imip::{DraftParticipants, ItipMailError};
use norelly_domain::calendar::itip::{
    MAX_ATTENDEES, PartStat, same_address, shown_participant_name,
};
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::repeat::repeat_view;
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::ports::AccountRepository;
use norelly_domain::ports::{CalendarStoreError, TimeZones};
use norelly_render::compose::MimeComposer;
use norelly_sqlite::compose::SqliteComposeStore;
use tauri::State;

use super::event_time_dto;
use super::occurrences::{repeat_dto, repeat_of};
use crate::calendar::from_mail::{link_dto, link_of};
use crate::calendar::reminders::{reminder_dto, reminder_of};
use crate::compose::recipients_of;

use crate::calendar::notices::{Organizing, notices, organizing_event};
use crate::ipc::{
    AttendeeDto, AttendeeNoticeDto, AttendeeResponseDto, CalendarEventDto, CalendarEventRefDto,
    CivilDateDto, CivilDateTimeDto, ErrorCodeDto, EventDraftDto, EventTimesDto, EventTimesInputDto,
    FieldDto, IpcError, MeetingDto, RecipientDto, RepeatDto, TransparencyDto, id32,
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
    Ok(EventDraft {
        title: dto.title,
        times: times_of(dto.times)?,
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

/// Début et fin saisis, dates, heures et fuseaux revalidés.
pub(super) fn times_of(dto: EventTimesInputDto) -> Result<DraftTimes, IpcError> {
    Ok(match dto {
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
    })
}

/// Traducteur iCalendar des invitations envoyées, celui de l'assemblage.
static CODEC: ICalendarCodec = ICalendarCodec;

/// Réunion saisie, revalidée : le compte qui l'organise et envoie les
/// invitations, ses invités, l'invitation écrite par l'interface.
struct Meeting {
    account: AccountId,
    from: Recipient,
    participants: DraftParticipants,
    subject: String,
    text: String,
}

impl Meeting {
    /// Invitations de la réunion, par la file d'envoi du compte.
    fn invitations<'a>(
        &'a self,
        state: &'a AppState,
    ) -> MeetingInvitations<'a, ICalendarCodec, MimeComposer, SqliteComposeStore> {
        MeetingInvitations {
            sender: SendItip {
                // Le traducteur de l'assemblage (`state::calendar_codec`).
                codec: &CODEC,
                composer: &MimeComposer,
                outbox: &state.mail.compose,
            },
            account: self.account,
            from: self.from.clone(),
            subject: &self.subject,
            text: &self.text,
            now: unix_now(),
        }
    }
}

/// Réunion d'après la saisie : compte connu, invités revalidés par le
/// domaine (au plus [`MAX_ATTENDEES`]) ; sujet et texte revalidés par
/// le domaine à la construction de l'invitation.
async fn meeting_of(state: &AppState, dto: MeetingDto) -> Result<Meeting, IpcError> {
    if dto.attendees.len() > MAX_ATTENDEES {
        return Err(IpcError::new(ErrorCodeDto::TooManyRecipients));
    }
    let account =
        AccountId::new(i64::from(dto.account)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
    let found = state
        .accounts
        .get(account)
        .await
        .map_err(IpcError::storage)?
        .ok_or_else(|| IpcError::not_found(FieldDto::Account))?;
    let from = Recipient::new(found.display_name().as_str(), found.address().clone());
    let attendees = recipients_of(&dto.attendees)?;
    Ok(Meeting {
        account,
        participants: DraftParticipants {
            organizer: from.clone(),
            attendees,
        },
        from,
        subject: dto.subject,
        text: dto.text,
    })
}

/// Invitation refusée ou impossible, en code.
fn invitation_error(e: ItipSendFailure) -> IpcError {
    match e {
        ItipSendFailure::Mail(e) => match e {
            ItipMailError::NotOrganizer | ItipMailError::NotAttendee => {
                IpcError::new(ErrorCodeDto::EventNotOrganizer)
            }
            ItipMailError::NoRecipient => IpcError::new(ErrorCodeDto::NoRecipient),
            ItipMailError::TooManyRecipients => IpcError::new(ErrorCodeDto::TooManyRecipients),
            ItipMailError::UnknownRecipient => IpcError::invalid(FieldDto::Address),
            ItipMailError::InvalidSubject => IpcError::new(ErrorCodeDto::InvalidSubject),
            ItipMailError::BodyTooLarge => IpcError::new(ErrorCodeDto::BodyTooLarge),
            ItipMailError::NoOrganizer => IpcError::invalid(FieldDto::Event),
        },
        ItipSendFailure::Store(e) => IpcError::storage(e),
        ItipSendFailure::Codec(e) => IpcError::internal(e),
        ItipSendFailure::Build(e) => IpcError::internal(e),
    }
}

/// Refus du domaine en code : le champ en cause, ou une erreur propre.
pub(super) fn event_error(e: EventError) -> IpcError {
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
        EventFailure::Edit(EventEditError::NotOrganizer) => {
            IpcError::new(ErrorCodeDto::EventNotOrganizer)
        }
        EventFailure::Edit(EventEditError::TooManyAttendees) => {
            IpcError::new(ErrorCodeDto::TooManyRecipients)
        }
        EventFailure::Invitation(e) => invitation_error(e),
        EventFailure::Store(CalendarStoreError::UnknownCalendar) => {
            IpcError::not_found(FieldDto::Calendar)
        }
        EventFailure::Store(CalendarStoreError::ReadOnlyCalendar) => IpcError {
            field: Some(FieldDto::Calendar),
            ..IpcError::new(ErrorCodeDto::CalendarReadOnly)
        },
        EventFailure::Store(e) => IpcError::storage(e),
    }
}

pub(super) fn times_dto(times: &DraftTimes) -> EventTimesDto {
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
    meeting: Option<MeetingDto>,
) -> Result<CalendarEventRefDto, IpcError> {
    let id = calendar_id(calendar)?;
    let mut draft = draft_of(draft)?;
    let meeting = match meeting {
        Some(dto) => Some(meeting_of(&state, dto).await?),
        None => None,
    };
    let uid = new_uid()?;
    let services = &state.calendar;
    let create = CreateEvent {
        store: &services.store,
        zones: &services.zones,
    };
    match meeting {
        None => {
            create.execute(id, &uid, draft).await.map_err(failure)?;
        }
        Some(meeting) => {
            draft.participants = Some(meeting.participants.clone());
            let (_, queued) = create
                .execute_inviting(id, &uid, draft, &meeting.invitations(&state))
                .await
                .map_err(failure)?;
            if queued.is_some() {
                state.mail.compose_now(meeting.account).await;
            }
        }
    }
    state.calendar_changed(&[id]);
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
pub(super) async fn event_dto(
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
    let organizer_account = match &input.organizer {
        Some(organizer) => state
            .accounts
            .list()
            .await
            .map_err(IpcError::storage)?
            .iter()
            .find(|a| same_address(a.address(), &organizer.address))
            .map(|a| id32(a.id().get()))
            .transpose()?,
        None => None,
    };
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
        // Noms reçus qui imitent une adresse : jamais montrés, l'interface
        // affiche alors l'adresse.
        organizer: input.organizer.as_ref().map(|o| RecipientDto {
            name: shown_participant_name(&o.name),
            address: o.address.to_string(),
        }),
        organizer_account,
        attendees: input
            .attendees
            .iter()
            .map(|a| AttendeeDto {
                name: shown_participant_name(&a.name),
                address: a.address.to_string(),
                response: match a.partstat {
                    PartStat::NeedsAction => AttendeeResponseDto::NeedsAction,
                    PartStat::Accepted => AttendeeResponseDto::Accepted,
                    PartStat::Declined => AttendeeResponseDto::Declined,
                    PartStat::Tentative => AttendeeResponseDto::Tentative,
                    PartStat::Delegated => AttendeeResponseDto::Delegated,
                },
            })
            .collect(),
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
    .await
}

/// Modifie l'événement `uid` de l'agenda `calendar` d'après le brouillon,
/// et le range dans l'agenda `target` (le même ou un autre). Avec
/// `notice`, les participants d'une réunion que l'utilisateur organise
/// sont prévenus : mise à jour à tous, annulation aux participants
/// retirés ; sans, seuls les participants ajoutés reçoivent l'invitation.
#[tauri::command]
#[specta::specta]
pub async fn update_calendar_event(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    target: u32,
    draft: EventDraftDto,
    meeting: Option<MeetingDto>,
    notice: Option<AttendeeNoticeDto>,
) -> Result<CalendarEventRefDto, IpcError> {
    let id = calendar_id(calendar)?;
    let target_id = calendar_id(target)?;
    let checked = uid_of(&uid)?;
    let mut draft = draft_of(draft)?;
    let meeting = match meeting {
        Some(dto) => Some(meeting_of(&state, dto).await?),
        None => None,
    };
    let services = &state.calendar;
    let update = UpdateEvent {
        store: &services.store,
        zones: &services.zones,
    };
    let notifying = organizing_event(&state, (id, checked), notice.as_ref()).await?;
    match (meeting, notifying) {
        (meeting, Some((organizer, texts))) => {
            let organizer = match meeting {
                Some(meeting) => {
                    draft.participants = Some(meeting.participants);
                    Organizing {
                        account: meeting.account,
                        from: meeting.from,
                    }
                }
                None => organizer,
            };
            let account = organizer.account;
            let (_, queued) = update
                .execute_notifying(
                    (id, checked),
                    target_id,
                    draft,
                    &notices(&state, organizer, texts),
                )
                .await
                .map_err(failure)?;
            if !queued.is_empty() {
                state.mail.compose_now(account).await;
            }
        }
        (None, None) => {
            update
                .execute(id, checked, target_id, draft)
                .await
                .map_err(failure)?;
        }
        (Some(meeting), None) => {
            draft.participants = Some(meeting.participants.clone());
            let (_, queued) = update
                .execute_inviting(
                    (id, checked),
                    target_id,
                    draft,
                    &meeting.invitations(&state),
                )
                .await
                .map_err(failure)?;
            if queued.is_some() {
                state.mail.compose_now(meeting.account).await;
            }
        }
    }
    state.calendar_changed(&[id, target_id]);
    Ok(CalendarEventRefDto {
        calendar: target,
        uid,
    })
}

/// Supprime l'événement `uid` de l'agenda `calendar`. Avec `notice`, les
/// participants d'une réunion que l'utilisateur organise reçoivent
/// l'annulation.
#[tauri::command]
#[specta::specta]
pub async fn delete_calendar_event(
    state: State<'_, AppState>,
    calendar: u32,
    uid: String,
    notice: Option<AttendeeNoticeDto>,
) -> Result<(), IpcError> {
    let id = calendar_id(calendar)?;
    let uid = uid_of(&uid)?;
    let delete = DeleteEvent {
        store: &state.calendar.store,
    };
    match organizing_event(&state, (id, uid), notice.as_ref()).await? {
        Some((organizer, texts)) => {
            let account = organizer.account;
            let queued = delete
                .execute_notifying(id, uid, &notices(&state, organizer, texts))
                .await
                .map_err(failure)?;
            if !queued.is_empty() {
                state.mail.compose_now(account).await;
            }
        }
        None => delete.execute(id, uid).await.map_err(failure)?,
    }
    state.calendar_changed(&[id]);
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod meeting_tests;
