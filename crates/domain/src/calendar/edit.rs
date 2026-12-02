//! Saisie d'un événement par l'utilisateur (ADR-018) : création et
//! modification d'un événement, simple ou répété.
//!
//! L'interface envoie un brouillon ([`EventDraft`]) : textes, heures de
//! début et de fin dans leurs fuseaux (ou jours d'une journée entière),
//! lien de visioconférence, disponibilité, répétition. Le domaine en fait un
//! événement validé, avec l'`UID` reçu en paramètre (le domaine ne tire
//! pas d'aléa) ou celui de l'événement modifié, dont il incrémente la
//! `SEQUENCE` et garde les propriétés inconnues.
//!
//! Une série se modifie en entier ici ; une de ses occurrences, ou elle
//! et les suivantes, par [`super::series`]. Seule une occurrence modifiée
//! reçue sans sa série reste en lecture seule
//! ([`EventEditError::SeriesReadOnly`]).

use super::event::{Event, EventEnd, EventError, EventInput, EventTime, Transparency};
use super::imip::{DraftParticipants, OrganizeError, organize};
use super::mail_link::MailLink;
use super::object::CalendarObject;
use super::reminder::Reminder;
use super::repeat::{Repeat, RepeatView, repeat_view, retimed_rule};
use super::time::{Date, DateTime, SECONDS_PER_DAY, TimeZoneId};
use crate::ports::TimeZones;
use crate::reading::{ExternalLink, LinkScheme};

/// Début et fin saisis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftTimes {
    /// Journée entière, du jour `first` au jour `last` compris.
    AllDay { first: Date, last: Date },
    /// Heures murales du début et de la fin, chacune dans son fuseau IANA
    /// (le même le plus souvent).
    Timed {
        start: DateTime,
        start_zone: TimeZoneId,
        end: DateTime,
        end_zone: TimeZoneId,
    },
}

/// Événement saisi dans l'interface, non validé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDraft {
    pub title: String,
    pub times: DraftTimes,
    pub location: String,
    pub description: String,
    /// Lien de visioconférence (`http` ou `https`) ; vide s'il n'y en a pas.
    pub conference: String,
    pub transparency: Transparency,
    /// Mail d'où l'événement est créé ; pris à la création seulement (une
    /// modification garde le lien de l'événement).
    pub mail_link: Option<MailLink>,
    pub repeat: Repeat,
    /// Rappels affichés ; remplacent ceux de l'événement modifié (les
    /// rappels par courriel ou par son, opaques, restent).
    pub reminders: Vec<Reminder>,
    /// Réunion organisée : le compte organisateur et les invités ; `None`
    /// garde l'organisateur et les participants de l'événement modifié.
    pub participants: Option<DraftParticipants>,
}

impl EventDraft {
    /// Brouillon d'une création rapide : un titre et des heures, occupé,
    /// sans autre texte ni rappel ; répétition gardée (aucune pour un nouvel
    /// événement).
    #[must_use]
    pub fn new(title: impl Into<String>, times: DraftTimes) -> Self {
        Self {
            title: title.into(),
            times,
            location: String::new(),
            description: String::new(),
            conference: String::new(),
            transparency: Transparency::Busy,
            mail_link: None,
            repeat: Repeat::Keep,
            reminders: Vec::new(),
            participants: None,
        }
    }
}

/// Saisie ou modification refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EventEditError {
    #[error(transparent)]
    Event(#[from] EventError),
    /// Le lien de visioconférence n'est pas un lien `http` ou `https`
    /// valide.
    #[error("lien de visioconférence refusé")]
    ConferenceLink,
    /// Série ou occurrence modifiée : lecture seule.
    #[error("événement d'une série, en lecture seule")]
    SeriesReadOnly,
    /// Répétition refusée : jours hors d'une répétition hebdomadaire, fin
    /// avant le début, intervalle ou nombre de fois hors bornes.
    #[error("répétition refusée")]
    Repeat,
    /// La date désignée n'est pas une occurrence de la série.
    #[error("occurrence inconnue")]
    NotAnOccurrence,
    /// Une occurrence seule ne change pas d'agenda.
    #[error("occurrence déplacée seule dans un autre agenda")]
    OccurrenceMove,
    /// Participants changés sur une réunion organisée par quelqu'un
    /// d'autre, ou par un autre compte.
    #[error("réunion organisée par quelqu'un d'autre")]
    NotOrganizer,
    #[error("trop de participants")]
    TooManyAttendees,
}

impl From<OrganizeError> for EventEditError {
    fn from(error: OrganizeError) -> Self {
        match error {
            OrganizeError::NotOrganizer => Self::NotOrganizer,
            OrganizeError::TooManyAttendees => Self::TooManyAttendees,
        }
    }
}

/// Événement modifiable de l'objet : l'événement seul ou celui de la
/// série ; une occurrence modifiée reçue sans sa série reste en lecture
/// seule (`SeriesReadOnly`).
pub fn editable_event(object: &CalendarObject) -> Result<&Event, EventEditError> {
    object.master().ok_or(EventEditError::SeriesReadOnly)
}

/// Nouvel événement `uid` (tiré par l'appelant, unique) d'après le
/// brouillon : `SEQUENCE` 0, lien vers le mail d'origine s'il y en a un.
pub fn new_event(
    uid: &str,
    draft: EventDraft,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    let (start, _) = draft_bounds(&draft.times)?;
    let mut input = EventInput::new(uid, start);
    input.mail_link = draft.mail_link.clone();
    apply(&mut input, draft, None, zones)?;
    single(input, zones)
}

/// Événement `current` modifié d'après le brouillon, série entière
/// comprise : même `UID`, `SEQUENCE` incrémentée, adresse (`URL`), lien
/// vers le mail d'origine et propriétés inconnues gardés ; pour une
/// série, exceptions gardées si son début ne change pas
/// ([`super::series::edited_series`]).
pub fn edited_event(
    current: &CalendarObject,
    draft: EventDraft,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    super::series::edited_series(current, None, draft, zones)
}

fn single(input: EventInput, zones: &impl TimeZones) -> Result<CalendarObject, EventEditError> {
    let event = Event::new(input, zones)?;
    // Un événement validé sans RECURRENCE-ID forme toujours un objet.
    CalendarObject::single(event).map_err(|_| EventEditError::SeriesReadOnly)
}

/// Reporte le brouillon sur `input` (copie de `previous`, l'événement
/// modifié, s'il y en a un) : textes d'une ligne sans blancs autour,
/// description aux fins de ligne `\n`, lien de visioconférence `http` ou
/// `https` normalisé, début et fin, répétition, rappels, réunion
/// organisée ([`organize`]).
///
/// Répétition : `Never` retire règle et dates ajoutées ou retirées ;
/// `Keep`, ou un choix simple identique à celui de `previous`, garde la
/// règle de `input` (fin réécrite si le début change de forme) ; un autre
/// choix simple la remplace. Un début qui change de forme (journée
/// entière, heure) retire les dates ajoutées et retirées, qui n'en
/// auraient plus la forme.
pub(crate) fn apply(
    input: &mut EventInput,
    draft: EventDraft,
    previous: Option<&Event>,
    zones: &impl TimeZones,
) -> Result<(), EventEditError> {
    let (start, end) = draft_bounds(&draft.times)?;
    let old_start = std::mem::replace(&mut input.start, start);
    if old_start.kind() != input.start.kind() {
        input.rdates.clear();
        input.exdates.clear();
    }
    let unchanged = |choice: &super::repeat::SimpleRepeat| {
        previous.is_some_and(|p| repeat_view(p, zones) == RepeatView::Simple(choice.clone()))
    };
    match draft.repeat {
        Repeat::Never => {
            input.rule = None;
            input.rdates.clear();
            input.exdates.clear();
        }
        Repeat::Simple(choice) if !unchanged(&choice) => {
            input.rule = Some(choice.rule(&input.start, zones)?);
            input.rdates.clear();
        }
        Repeat::Simple(_) | Repeat::Keep => {
            if let Some(rule) = input.rule.take() {
                input.rule = Some(retimed_rule(rule, &old_start, &input.start, zones)?);
            }
        }
    }
    input.end = Some(EventEnd::At(end));
    input.title = draft.title.trim().to_owned();
    input.location = draft.location.trim().to_owned();
    input.description = draft.description.replace("\r\n", "\n").replace('\r', "\n");
    input.conference = conference_link(&draft.conference)?;
    input.transparency = draft.transparency;
    input.reminders = draft.reminders;
    if let Some(participants) = draft.participants {
        let (organizer, attendees) =
            organize(input.organizer.as_ref(), &input.attendees, participants)?;
        input.organizer = organizer;
        input.attendees = attendees;
    }
    Ok(())
}

/// Lien de visioconférence : vide, ou lien `http`/`https` accepté à
/// l'ouverture ([`ExternalLink`]).
fn conference_link(raw: &str) -> Result<String, EventEditError> {
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    let link = ExternalLink::parse(raw).map_err(|_| EventEditError::ConferenceLink)?;
    match link.scheme() {
        LinkScheme::Http | LinkScheme::Https => Ok(link.as_str().to_owned()),
        LinkScheme::Mailto => Err(EventEditError::ConferenceLink),
    }
}

/// Début et fin iCalendar des heures saisies : une journée entière finit
/// le lendemain de son dernier jour ; une heure du fuseau `UTC` s'écrit
/// en UTC.
pub(crate) fn draft_bounds(times: &DraftTimes) -> Result<(EventTime, EventTime), EventError> {
    match times {
        DraftTimes::AllDay { first, last } => {
            if last < first {
                return Err(EventError::EndBeforeStart);
            }
            let after = last.add_days(1).ok_or(EventError::OutOfRange)?;
            Ok((EventTime::Date(*first), EventTime::Date(after)))
        }
        DraftTimes::Timed {
            start,
            start_zone,
            end,
            end_zone,
        } => Ok((zoned(*start, start_zone), zoned(*end, end_zone))),
    }
}

fn zoned(local: DateTime, zone: &TimeZoneId) -> EventTime {
    if *zone == TimeZoneId::utc() {
        EventTime::Utc(local)
    } else {
        EventTime::Zoned {
            local,
            zone: zone.clone(),
        }
    }
}

/// Début et fin de l'événement tels que le dialogue les présente : jours
/// compris d'une journée entière ; sinon heures murales de chaque fuseau,
/// une heure UTC ou flottante étant ramenée au fuseau `user_zone` de
/// l'utilisateur, une durée à la fin qu'elle donne.
pub fn draft_times(
    event: &Event,
    user_zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<DraftTimes, EventError> {
    let input = event.input();
    if let EventTime::Date(first) = input.start {
        let after = match &input.end {
            Some(EventEnd::At(EventTime::Date(end))) => *end,
            Some(EventEnd::Duration(duration)) => first
                .add_days(i64::from(duration.days()))
                .ok_or(EventError::OutOfRange)?,
            _ => first.add_days(1).ok_or(EventError::OutOfRange)?,
        };
        let last = after.add_days(-1).ok_or(EventError::OutOfRange)?;
        return Ok(DraftTimes::AllDay {
            first,
            last: last.max(first),
        });
    }
    let (start, start_zone) = wall_time(&input.start, user_zone, zones)?;
    let (end, end_zone) = match &input.end {
        Some(EventEnd::At(end)) => wall_time(end, user_zone, zones)?,
        Some(EventEnd::Duration(duration)) => {
            let seconds =
                i64::from(duration.days()) * SECONDS_PER_DAY + i64::from(duration.seconds());
            let at = input
                .start
                .instant(user_zone, zones)?
                .checked_add(seconds)
                .ok_or(EventError::OutOfRange)?;
            (zones.to_local(&start_zone, at)?.local, start_zone.clone())
        }
        None => (start, start_zone.clone()),
    };
    Ok(DraftTimes::Timed {
        start,
        start_zone,
        end,
        end_zone,
    })
}

/// Heure murale et fuseau d'une heure : celle d'un fuseau telle quelle,
/// une heure UTC ou flottante dans le fuseau de l'utilisateur.
fn wall_time(
    time: &EventTime,
    user_zone: &TimeZoneId,
    zones: &impl TimeZones,
) -> Result<(DateTime, TimeZoneId), EventError> {
    match time {
        EventTime::Zoned { local, zone } => Ok((*local, zone.clone())),
        EventTime::Floating(local) => Ok((*local, user_zone.clone())),
        EventTime::Utc(_) | EventTime::Date(_) => {
            let at = time.instant(user_zone, zones)?;
            Ok((zones.to_local(user_zone, at)?.local, user_zone.clone()))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::tests::{ZoneTable, day, paris, wall};
    use crate::calendar::event::{EventDuration, EventField, OpaqueProperties};
    use crate::calendar::recurrence::{
        Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput,
    };
    use crate::compose::draft::Recipient;

    fn zone(name: &str) -> TimeZoneId {
        TimeZoneId::new(name).unwrap()
    }

    fn timed(h1: u8, h2: u8) -> DraftTimes {
        DraftTimes::Timed {
            start: wall(day(2025, 6, 2), h1, 0),
            start_zone: zone("Europe/Paris"),
            end: wall(day(2025, 6, 2), h2, 0),
            end_zone: zone("Europe/Paris"),
        }
    }

    fn draft() -> EventDraft {
        let mut draft = EventDraft::new("  Réunion budget ", timed(10, 11));
        draft.location = " Salle 2 ".to_owned();
        draft.description = "Ordre du jour :\r\n- budget".to_owned();
        draft.conference = " https://visio.example/abc ".to_owned();
        draft.transparency = Transparency::Free;
        draft
    }

    fn created() -> CalendarObject {
        new_event("abc@norelly", draft(), &ZoneTable).unwrap()
    }

    fn master(object: &CalendarObject) -> &EventInput {
        object.master().unwrap().input()
    }

    #[test]
    fn creation_d_apres_le_brouillon() {
        let object = created();
        let input = master(&object);
        assert_eq!(object.uid(), "abc@norelly");
        assert!(object.overrides().is_empty());
        assert_eq!(input.sequence, 0);
        assert_eq!(input.title, "Réunion budget");
        assert_eq!(input.location, "Salle 2");
        assert_eq!(input.description, "Ordre du jour :\n- budget");
        assert_eq!(input.conference, "https://visio.example/abc");
        assert_eq!(input.transparency, Transparency::Free);
        assert_eq!(input.start, paris(wall(day(2025, 6, 2), 10, 0)));
        assert_eq!(
            input.end,
            Some(EventEnd::At(paris(wall(day(2025, 6, 2), 11, 0))))
        );
        assert!(input.rule.is_none() && input.recurrence_id.is_none());
    }

    #[test]
    fn journee_entiere_du_premier_au_dernier_jour() {
        let draft = EventDraft::new(
            "Congés",
            DraftTimes::AllDay {
                first: day(2025, 7, 14),
                last: day(2025, 7, 18),
            },
        );
        let object = new_event("conges", draft, &ZoneTable).unwrap();
        let input = master(&object);
        assert_eq!(input.start, EventTime::Date(day(2025, 7, 14)));
        assert_eq!(
            input.end,
            Some(EventEnd::At(EventTime::Date(day(2025, 7, 19))))
        );
        let reversed = EventDraft::new(
            "x",
            DraftTimes::AllDay {
                first: day(2025, 7, 14),
                last: day(2025, 7, 13),
            },
        );
        assert_eq!(
            new_event("x", reversed, &ZoneTable),
            Err(EventEditError::Event(EventError::EndBeforeStart))
        );
    }

    #[test]
    fn heure_utc_et_fuseaux_differents() {
        let utc = DraftTimes::Timed {
            start: wall(day(2025, 6, 2), 10, 0),
            start_zone: TimeZoneId::utc(),
            end: wall(day(2025, 6, 2), 11, 0),
            end_zone: TimeZoneId::utc(),
        };
        let object = new_event("u", EventDraft::new("x", utc), &ZoneTable).unwrap();
        assert_eq!(
            master(&object).start,
            EventTime::Utc(wall(day(2025, 6, 2), 10, 0))
        );
        // Départ à 10 h à Paris (9 h UTC), arrivée à 6 h à New York (11 h
        // UTC).
        let flight = DraftTimes::Timed {
            start: wall(day(2025, 6, 2), 10, 0),
            start_zone: zone("Europe/Paris"),
            end: wall(day(2025, 6, 2), 6, 0),
            end_zone: zone("America/New_York"),
        };
        assert!(new_event("vol", EventDraft::new("Vol", flight), &ZoneTable).is_ok());
    }

    #[test]
    fn saisies_refusees() {
        assert_eq!(
            new_event("x", EventDraft::new("x", timed(11, 10)), &ZoneTable),
            Err(EventEditError::Event(EventError::EndBeforeStart))
        );
        let mars = DraftTimes::Timed {
            start: wall(day(2025, 6, 2), 10, 0),
            start_zone: zone("Mars/Olympus"),
            end: wall(day(2025, 6, 2), 11, 0),
            end_zone: zone("Mars/Olympus"),
        };
        assert_eq!(
            new_event("x", EventDraft::new("x", mars), &ZoneTable),
            Err(EventEditError::Event(EventError::UnknownTimeZone))
        );
        let mut title = draft();
        title.title = "a\nb".to_owned();
        assert_eq!(
            new_event("x", title, &ZoneTable),
            Err(EventEditError::Event(EventError::InvalidCharacter(
                EventField::Title
            )))
        );
        assert_eq!(
            new_event(" ", draft(), &ZoneTable),
            Err(EventEditError::Event(EventError::NoUid))
        );
        for bad in [
            "visio.example/abc",
            "javascript:alert(1)",
            "mailto:a@b.example",
            "https://user@visio.example/",
            "file:///etc/passwd",
        ] {
            let mut link = draft();
            link.conference = bad.to_owned();
            assert_eq!(
                new_event("x", link, &ZoneTable),
                Err(EventEditError::ConferenceLink),
                "{bad}"
            );
        }
        let mut http = draft();
        http.conference = "HTTP://visio.example/abc".to_owned();
        assert_eq!(
            master(&new_event("x", http, &ZoneTable).unwrap()).conference,
            "http://visio.example/abc"
        );
        let mut none = draft();
        none.conference = "   ".to_owned();
        assert_eq!(
            master(&new_event("x", none, &ZoneTable).unwrap()).conference,
            ""
        );
    }

    #[test]
    fn rappels_du_brouillon() {
        let ten = Reminder::before_start(10).unwrap();
        let day = Reminder::before_start(24 * 60).unwrap();
        let mut with = draft();
        with.reminders = vec![ten, day];
        let object = new_event("r", with, &ZoneTable).unwrap();
        assert_eq!(master(&object).reminders, vec![ten, day]);

        // Modification : les rappels saisis remplacent les anciens, les
        // rappels opaques restent.
        let mut stored = master(&object).clone();
        stored.extra =
            OpaqueProperties::new("BEGIN:VALARM\r\nACTION:AUDIO\r\nEND:VALARM\r\n".to_owned())
                .unwrap();
        let stored = CalendarObject::single(Event::new(stored, &ZoneTable).unwrap()).unwrap();
        let mut change = draft();
        change.reminders = vec![day];
        let edited = edited_event(&stored, change, &ZoneTable).unwrap();
        assert_eq!(master(&edited).reminders, vec![day]);
        assert!(master(&edited).extra.as_str().contains("ACTION:AUDIO"));
        let cleared = edited_event(&stored, draft(), &ZoneTable).unwrap();
        assert!(master(&cleared).reminders.is_empty());

        let mut many = draft();
        many.reminders = vec![ten; 11];
        assert_eq!(
            new_event("r", many, &ZoneTable),
            Err(EventEditError::Event(EventError::TooManyReminders))
        );
    }

    #[test]
    fn modification_garde_l_uid_et_incremente_la_sequence() {
        let mut stored = master(&created()).clone();
        stored.sequence = 4;
        stored.url = "https://agenda.example/1".to_owned();
        stored.extra = OpaqueProperties::new("X-FOO:bar\r\n".to_owned()).unwrap();
        let stored = CalendarObject::single(Event::new(stored, &ZoneTable).unwrap()).unwrap();

        let mut change = EventDraft::new("Réunion déplacée", timed(14, 15));
        change.transparency = Transparency::Busy;
        let edited = edited_event(&stored, change, &ZoneTable).unwrap();
        let input = master(&edited);
        assert_eq!(edited.uid(), "abc@norelly");
        assert_eq!(input.sequence, 5);
        assert_eq!(input.title, "Réunion déplacée");
        assert_eq!(input.location, "");
        assert_eq!(input.conference, "");
        assert_eq!(input.transparency, Transparency::Busy);
        assert_eq!(input.start, paris(wall(day(2025, 6, 2), 14, 0)));
        assert_eq!(input.url, "https://agenda.example/1");
        assert_eq!(input.extra.as_str(), "X-FOO:bar\r\n");

        let mut max = master(&stored).clone();
        max.sequence = u32::MAX;
        let max = CalendarObject::single(Event::new(max, &ZoneTable).unwrap()).unwrap();
        assert_eq!(
            master(&edited_event(&max, draft(), &ZoneTable).unwrap()).sequence,
            u32::MAX
        );
        // Saisie refusée : rien n'est rendu.
        assert_eq!(
            edited_event(&stored, EventDraft::new("x", timed(11, 10)), &ZoneTable),
            Err(EventEditError::Event(EventError::EndBeforeStart))
        );
    }

    fn weekly() -> CalendarObject {
        let mut input = master(&created()).clone();
        input.rule =
            Some(RecurrenceRule::new(RecurrenceRuleInput::new(Frequency::Weekly)).unwrap());
        CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
    }

    #[test]

    fn lien_vers_le_mail_pris_a_la_creation_garde_a_la_modification() {
        let link = MailLink::new(crate::account::AccountId::new(2).unwrap(), "m1@x").unwrap();
        let mut from_mail = draft();
        from_mail.mail_link = Some(link.clone());
        let object = new_event("m", from_mail, &ZoneTable).unwrap();
        assert_eq!(master(&object).mail_link, Some(link.clone()));
        // Le dialogue de modification ne change pas le lien.
        let edited = edited_event(&object, draft(), &ZoneTable).unwrap();
        assert_eq!(master(&edited).mail_link, Some(link));
        assert_eq!(master(&created()).mail_link, None);
    }

    #[test]
    fn seule_une_occurrence_sans_sa_serie_reste_en_lecture_seule() {
        assert!(editable_event(&created()).is_ok());
        let series = weekly();
        assert!(editable_event(&series).is_ok());
        // Brouillon sans répétition choisie : la règle est gardée.
        let edited = edited_event(&series, draft(), &ZoneTable).unwrap();
        assert_eq!(master(&edited).rule, master(&series).rule);
        assert_eq!(master(&edited).sequence, 1);
        let mut rdate = master(&created()).clone();
        rdate.rdates = vec![paris(wall(day(2025, 6, 9), 10, 0))];
        let rdate = CalendarObject::single(Event::new(rdate, &ZoneTable).unwrap()).unwrap();
        assert!(editable_event(&rdate).is_ok());
        // Occurrence modifiée seule (invitation à une occurrence).
        let mut alone = master(&created()).clone();
        alone.recurrence_id = Some(paris(wall(day(2025, 6, 2), 10, 0)));
        let alone =
            CalendarObject::new(None, vec![Event::new(alone, &ZoneTable).unwrap()]).unwrap();
        assert_eq!(editable_event(&alone), Err(EventEditError::SeriesReadOnly));
    }

    #[test]
    fn repetition_choisie_a_la_creation_et_a_la_modification() {
        use crate::calendar::repeat::{RepeatEnd, RepeatFrequency, SimpleRepeat};
        let mut weekly_choice = SimpleRepeat::new(RepeatFrequency::Weekly);
        weekly_choice.end = RepeatEnd::After(10);
        let mut repeated = draft();
        repeated.repeat = Repeat::Simple(weekly_choice.clone());
        let object = new_event("r@norelly", repeated, &ZoneTable).unwrap();
        let rule = master(&object).rule.clone().unwrap();
        assert_eq!(rule.frequency(), Frequency::Weekly);
        assert_eq!(rule.end(), &RecurrenceEnd::Count(10));
        // « Garder » sans règle : un événement simple.
        assert!(master(&created()).rule.is_none());

        // Même choix : règle gardée telle quelle (fin en UTC reçue).
        let mut input = master(&object).clone();
        let mut parts = rule.parts().clone();
        parts.end = RecurrenceEnd::Until(EventTime::Utc(wall(day(2025, 8, 4), 5, 0)));
        input.rule = Some(RecurrenceRule::new(parts).unwrap());
        let received = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
        let shown = repeat_view(received.master().unwrap(), &ZoneTable);
        let RepeatView::Simple(choice) = shown else {
            panic!("répétition simple attendue");
        };
        let mut same = draft();
        same.repeat = Repeat::Simple(choice);
        let kept = edited_event(&received, same, &ZoneTable).unwrap();
        assert_eq!(master(&kept).rule, master(&received).rule);
        // Autre choix : règle remplacée ; « jamais » : plus de règle.
        let mut daily = draft();
        daily.repeat = Repeat::Simple(SimpleRepeat::new(RepeatFrequency::Daily));
        let changed = edited_event(&received, daily, &ZoneTable).unwrap();
        assert_eq!(
            master(&changed).rule.as_ref().unwrap().frequency(),
            Frequency::Daily
        );
        let mut never = draft();
        never.repeat = Repeat::Never;
        assert!(
            master(&edited_event(&received, never, &ZoneTable).unwrap())
                .rule
                .is_none()
        );
        // Passage en journée entière : la fin de la règle prend la forme
        // d'une date, au même dernier jour.
        let mut all_day = draft();
        all_day.times = DraftTimes::AllDay {
            first: day(2025, 6, 2),
            last: day(2025, 6, 2),
        };
        let retimed = edited_event(&received, all_day, &ZoneTable).unwrap();
        assert_eq!(
            master(&retimed).rule.as_ref().unwrap().end(),
            &RecurrenceEnd::Until(EventTime::Date(day(2025, 8, 4)))
        );
    }

    #[test]
    fn heures_presentees_au_dialogue() {
        let user = zone("Europe/Paris");
        let times = |input: EventInput| {
            draft_times(&Event::new(input, &ZoneTable).unwrap(), &user, &ZoneTable).unwrap()
        };
        assert_eq!(times(master(&created()).clone()), timed(10, 11));

        let mut holiday = EventInput::new("h", EventTime::Date(day(2025, 7, 14)));
        assert_eq!(
            times(holiday.clone()),
            DraftTimes::AllDay {
                first: day(2025, 7, 14),
                last: day(2025, 7, 14)
            }
        );
        holiday.end = Some(EventEnd::At(EventTime::Date(day(2025, 7, 19))));
        assert_eq!(
            times(holiday.clone()),
            DraftTimes::AllDay {
                first: day(2025, 7, 14),
                last: day(2025, 7, 18)
            }
        );
        holiday.end = Some(EventEnd::Duration(EventDuration::new(3, 0).unwrap()));
        assert_eq!(
            times(holiday),
            DraftTimes::AllDay {
                first: day(2025, 7, 14),
                last: day(2025, 7, 16)
            }
        );

        // UTC et flottant : dans le fuseau de l'utilisateur (Paris, +1 ici).
        let mut utc = EventInput::new("u", EventTime::Utc(wall(day(2025, 6, 2), 9, 0)));
        utc.end = Some(EventEnd::Duration(EventDuration::new(0, 5400).unwrap()));
        assert_eq!(
            times(utc),
            DraftTimes::Timed {
                start: wall(day(2025, 6, 2), 10, 0),
                start_zone: user.clone(),
                end: wall(day(2025, 6, 2), 11, 30),
                end_zone: user.clone(),
            }
        );
        let floating = EventInput::new("f", EventTime::Floating(wall(day(2025, 6, 2), 8, 0)));
        assert_eq!(
            times(floating),
            DraftTimes::Timed {
                start: wall(day(2025, 6, 2), 8, 0),
                start_zone: user.clone(),
                end: wall(day(2025, 6, 2), 8, 0),
                end_zone: user.clone(),
            }
        );
        // Fin dans un autre fuseau : gardée.
        let mut flight = master(&created()).clone();
        flight.end = Some(EventEnd::At(EventTime::Zoned {
            local: wall(day(2025, 6, 2), 6, 0),
            zone: zone("America/New_York"),
        }));
        assert_eq!(
            times(flight),
            DraftTimes::Timed {
                start: wall(day(2025, 6, 2), 10, 0),
                start_zone: user.clone(),
                end: wall(day(2025, 6, 2), 6, 0),
                end_zone: zone("America/New_York"),
            }
        );
    }

    fn guests(list: &[&str]) -> DraftParticipants {
        let address = |raw: &str| crate::address::EmailAddress::parse(raw).unwrap();
        DraftParticipants {
            organizer: Recipient::new("Alice", address("alice@example.com")),
            attendees: list
                .iter()
                .map(|a| Recipient::new("", address(a)))
                .collect(),
        }
    }

    #[test]
    fn creation_d_une_reunion() {
        let mut meeting = draft();
        meeting.participants = Some(guests(&["bob@example.org"]));
        let object = new_event("reunion@norelly", meeting, &ZoneTable).unwrap();
        let input = master(&object);
        assert_eq!(
            input.organizer.as_ref().map(|o| o.address.to_string()),
            Some("alice@example.com".to_owned())
        );
        let attendees: Vec<_> = input
            .attendees
            .iter()
            .map(|a| (a.address.to_string(), a.rsvp))
            .collect();
        assert_eq!(attendees, [("bob@example.org".to_owned(), true)]);
    }

    #[test]
    fn modification_sans_participants_saisis_garde_la_reunion() {
        let mut meeting = draft();
        meeting.participants = Some(guests(&["bob@example.org"]));
        let object = new_event("reunion@norelly", meeting, &ZoneTable).unwrap();
        let edited = edited_event(&object, draft(), &ZoneTable).unwrap();
        assert_eq!(master(&edited).organizer, master(&object).organizer);
        assert_eq!(master(&edited).attendees, master(&object).attendees);
    }

    #[test]
    fn participants_d_une_invitation_recue_non_modifiables() {
        let mut meeting = draft();
        let mut bob = guests(&["alice@example.com"]);
        bob.organizer = Recipient::new(
            "Bob",
            crate::address::EmailAddress::parse("bob@example.org").unwrap(),
        );
        meeting.participants = Some(bob);
        let received = new_event("recue@norelly", meeting, &ZoneTable).unwrap();
        let mut again = draft();
        again.participants = Some(guests(&["carol@example.net"]));
        assert_eq!(
            edited_event(&received, again, &ZoneTable),
            Err(EventEditError::NotOrganizer)
        );
    }

    #[test]
    fn aller_retour_par_le_dialogue() {
        let object = created();
        let event = object.master().unwrap();
        let mut again = draft();
        again.times = draft_times(event, &zone("UTC"), &ZoneTable).unwrap();
        let edited = edited_event(&object, again, &ZoneTable).unwrap();
        assert_eq!(master(&edited).start, master(&object).start);
        assert_eq!(master(&edited).end, master(&object).end);
    }
}
