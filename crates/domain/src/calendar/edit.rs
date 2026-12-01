//! Saisie d'un événement par l'utilisateur (ADR-018) : création,
//! modification et suppression d'un événement simple.
//!
//! L'interface envoie un brouillon ([`EventDraft`]) : textes, heures de
//! début et de fin dans leurs fuseaux (ou jours d'une journée entière),
//! lien de visioconférence, disponibilité. Le domaine en fait un
//! événement validé, avec l'`UID` reçu en paramètre (le domaine ne tire
//! pas d'aléa) ou celui de l'événement modifié, dont il incrémente la
//! `SEQUENCE` et garde les propriétés inconnues.
//!
//! Seul un événement simple se modifie ou se supprime : une série (règle,
//! dates ajoutées) ou un objet avec des occurrences modifiées reste en
//! lecture seule ([`EventEditError::SeriesReadOnly`]), sans rien changer.

use super::event::{Event, EventEnd, EventError, EventInput, EventTime, Transparency};
use super::mail_link::MailLink;
use super::object::CalendarObject;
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
}

impl EventDraft {
    /// Brouillon d'une création rapide : un titre et des heures, occupé,
    /// sans autre texte.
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
}

/// Événement modifiable de l'objet : un événement seul, sans règle, sans
/// date ajoutée ni occurrence modifiée (`SeriesReadOnly` sinon).
pub fn editable_event(object: &CalendarObject) -> Result<&Event, EventEditError> {
    match object.master() {
        Some(event) if object.overrides().is_empty() && !event.is_recurring() => Ok(event),
        _ => Err(EventEditError::SeriesReadOnly),
    }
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
    apply(&mut input, draft)?;
    single(input, zones)
}

/// Événement simple `current` modifié d'après le brouillon : même `UID`,
/// `SEQUENCE` incrémentée, adresse (`URL`), lien vers le mail d'origine
/// et propriétés inconnues gardés. Série : `SeriesReadOnly`.
pub fn edited_event(
    current: &CalendarObject,
    draft: EventDraft,
    zones: &impl TimeZones,
) -> Result<CalendarObject, EventEditError> {
    let mut input = editable_event(current)?.input().clone();
    input.sequence = input.sequence.saturating_add(1);
    apply(&mut input, draft)?;
    single(input, zones)
}

fn single(input: EventInput, zones: &impl TimeZones) -> Result<CalendarObject, EventEditError> {
    let event = Event::new(input, zones)?;
    // Un événement validé sans RECURRENCE-ID forme toujours un objet.
    CalendarObject::single(event).map_err(|_| EventEditError::SeriesReadOnly)
}

/// Reporte le brouillon sur `input` : textes d'une ligne sans blancs
/// autour, description aux fins de ligne `\n`, lien de visioconférence
/// `http` ou `https` normalisé, début et fin.
fn apply(input: &mut EventInput, draft: EventDraft) -> Result<(), EventEditError> {
    let (start, end) = draft_bounds(&draft.times)?;
    input.start = start;
    input.end = Some(EventEnd::At(end));
    input.title = draft.title.trim().to_owned();
    input.location = draft.location.trim().to_owned();
    input.description = draft.description.replace("\r\n", "\n").replace('\r', "\n");
    input.conference = conference_link(&draft.conference)?;
    input.transparency = draft.transparency;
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
fn draft_bounds(times: &DraftTimes) -> Result<(EventTime, EventTime), EventError> {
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
    use crate::calendar::recurrence::{Frequency, RecurrenceRule, RecurrenceRuleInput};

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
    fn serie_en_lecture_seule() {
        assert!(editable_event(&created()).is_ok());
        let series = weekly();
        assert_eq!(editable_event(&series), Err(EventEditError::SeriesReadOnly));
        assert_eq!(
            edited_event(&series, draft(), &ZoneTable),
            Err(EventEditError::SeriesReadOnly)
        );
        let mut rdate = master(&created()).clone();
        rdate.rdates = vec![paris(wall(day(2025, 6, 9), 10, 0))];
        let rdate = CalendarObject::single(Event::new(rdate, &ZoneTable).unwrap()).unwrap();
        assert_eq!(editable_event(&rdate), Err(EventEditError::SeriesReadOnly));
        // Occurrence modifiée seule (invitation à une occurrence).
        let mut alone = master(&created()).clone();
        alone.recurrence_id = Some(paris(wall(day(2025, 6, 2), 10, 0)));
        let alone =
            CalendarObject::new(None, vec![Event::new(alone, &ZoneTable).unwrap()]).unwrap();
        assert_eq!(editable_event(&alone), Err(EventEditError::SeriesReadOnly));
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
