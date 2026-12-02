//! Modifications d'un événement validé : réponse d'un participant,
//! réponses remises en attente, annulation, marque d'une proposition,
//! partage, occurrences exclues.
//!
//! Chaque modification garde les règles de [`Event::new`] par
//! construction, sans revalidation : elle ne touche qu'à des champs
//! qu'aucune règle ne contrôle (réponse, statut, version, proposition),
//! en retire ce qui garde l'événement valide (rappels, participants, en
//! oubliant l'adresse d'invitation d'un participant retiré), ou reprend
//! une valeur déjà validée (rappels d'un autre événement, commentaire de
//! réponse, aux mêmes règles). Seule l'exclusion d'occurrences touche aux
//! horaires : elle revalide et remonte le refus. Tout autre horaire
//! modifié repasse par [`Event::new`], avec les fuseaux.

use super::{Event, EventError, EventInput, NoZones};
use crate::address::EmailAddress;
use crate::calendar::itip::{EventStatus, PartStat, same_address};
use crate::calendar::proposal::SentCounter;
use crate::calendar::reply::ReplyComment;
use crate::calendar::time::Instant;

impl Event {
    /// Le même événement modifié par `change`, qui ne touche à aucun champ
    /// contrôlé par une règle (ou n'en retire que ce qui garde l'événement
    /// valide) : réservé aux méthodes de ce module.
    fn changed(&self, change: impl FnOnce(&mut EventInput)) -> Self {
        let mut input = self.0.clone();
        change(&mut input);
        Self(input)
    }

    /// Le même événement sans aucun rappel, affiché ou opaque (`VALARM`) :
    /// les rappels restent personnels (jamais envoyés), et ceux d'un
    /// événement reçu sont ceux de l'expéditeur (jamais repris).
    #[must_use]
    pub fn without_reminders(&self) -> Self {
        self.changed(|input| {
            input.reminders.clear();
            input.extra = input.extra.without_alarms();
        })
    }

    /// Le même événement avec les rappels de `other` (déjà validés, donc
    /// pas plus que le nombre maximal).
    #[must_use]
    pub fn with_reminders_of(&self, other: &Self) -> Self {
        self.changed(|input| input.reminders.clone_from(&other.0.reminders))
    }

    /// Le même événement où le participant `who` a la réponse `partstat`
    /// (inchangé s'il n'y figure pas).
    #[must_use]
    pub fn with_partstat(&self, who: &EmailAddress, partstat: PartStat) -> Self {
        self.changed(|input| {
            for attendee in &mut input.attendees {
                if same_address(&attendee.address, who) {
                    attendee.partstat = partstat;
                }
            }
        })
    }

    /// Le même événement dont chaque participant, hors l'organisateur,
    /// doit répondre de nouveau : sans réponse (`NEEDS-ACTION`), réponse
    /// attendue (`RSVP=TRUE`).
    #[must_use]
    pub fn awaiting_responses(&self) -> Self {
        let organizer = self.0.organizer.as_ref().map(|o| o.address.clone());
        self.changed(|input| {
            for attendee in &mut input.attendees {
                if organizer
                    .as_ref()
                    .is_some_and(|o| same_address(o, &attendee.address))
                {
                    continue;
                }
                attendee.partstat = PartStat::NeedsAction;
                attendee.rsvp = true;
            }
        })
    }

    /// Le même événement au statut `status`.
    #[must_use]
    pub fn with_status(&self, status: EventStatus) -> Self {
        self.changed(|input| input.status = Some(status))
    }

    /// Le même événement à la version `sequence` (`SEQUENCE`).
    #[must_use]
    pub fn with_sequence(&self, sequence: u32) -> Self {
        self.changed(|input| input.sequence = sequence)
    }

    /// Le même événement d'horodatage `stamp` (`DTSTAMP`).
    #[must_use]
    pub fn with_stamp(&self, stamp: Option<Instant>) -> Self {
        self.changed(|input| input.stamp = stamp)
    }

    /// Le même événement reçu par invitation, qui retient la proposition
    /// d'horaire `counter` ; `None` s'il n'est pas une invitation reçue.
    #[must_use]
    pub fn with_counter(&self, counter: Option<SentCounter>) -> Option<Self> {
        self.0.invitation.as_ref()?;
        Some(self.changed(|input| {
            if let Some(invitation) = input.invitation.as_mut() {
                invitation.counter = counter;
            }
        }))
    }

    /// Le même événement avec le seul participant `who` ; `None` s'il n'y
    /// figure pas. L'adresse d'invitation, si elle n'est pas la sienne,
    /// est oubliée (elle doit être celle d'un participant).
    #[must_use]
    pub fn only_attendee(&self, who: &EmailAddress) -> Option<Self> {
        if !self
            .0
            .attendees
            .iter()
            .any(|a| same_address(&a.address, who))
        {
            return None;
        }
        Some(self.changed(|input| {
            input.attendees.retain(|a| same_address(&a.address, who));
            if let Some(invitation) = input.invitation.as_mut()
                && invitation
                    .invited_as
                    .as_ref()
                    .is_some_and(|own| !same_address(own, who))
            {
                invitation.invited_as = None;
            }
        }))
    }

    /// Le même événement de commentaire `comment` (`COMMENT`) : un
    /// commentaire de réponse suit les règles de celui d'un événement.
    #[must_use]
    pub fn with_comment(&self, comment: &ReplyComment) -> Self {
        self.changed(|input| comment.as_str().clone_into(&mut input.comment))
    }

    /// La série sans les occurrences que remplacent `occurrences`
    /// (`EXDATE` de leur `RECURRENCE-ID`) ; une occurrence d'une autre
    /// forme que le début, ou déjà exclue, est ignorée. Revalidé par les
    /// règles de [`Event::new`] (refus s'il y a trop d'exclusions) ; le
    /// fuseau d'une exclusion n'est pas consulté à nouveau : c'est celui
    /// d'un `RECURRENCE-ID` déjà validé avec son occurrence.
    pub fn excluding<'a>(
        &self,
        occurrences: impl IntoIterator<Item = &'a Self>,
    ) -> Result<Self, EventError> {
        let mut input = self.0.clone();
        for key in occurrences.into_iter().filter_map(Self::recurrence_id) {
            if key.kind() == input.start.kind() && !input.exdates.contains(key) {
                input.exdates.push(key.clone());
            }
        }
        Self::validate(input, None::<&NoZones>)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::tests::{ZoneTable, day, paris, wall};
    use super::super::{EventEnd, EventInput, EventTime, MAX_EVENT_EXCEPTIONS};
    use super::*;
    use crate::calendar::itip::{Attendee, ReceivedInvitation};
    use crate::calendar::recurrence::{Frequency, RecurrenceEnd, RecurrenceRuleInput};
    use crate::calendar::reminder::Reminder;

    fn address(raw: &str) -> EmailAddress {
        EmailAddress::parse(raw).unwrap()
    }

    fn at(d: u8, h: u8) -> EventTime {
        paris(wall(day(2025, 6, d), h, 0))
    }

    /// Réunion hebdomadaire reçue par invitation sous l'adresse de Bob,
    /// avec Bob et Carol, un rappel et un lien vers le mail.
    fn invitation() -> Event {
        let mut input = EventInput::new("uid@norelly", at(2, 10));
        input.end = Some(EventEnd::At(at(2, 11)));
        input.rule = Some(
            crate::calendar::recurrence::RecurrenceRule::new(RecurrenceRuleInput {
                end: RecurrenceEnd::Count(4),
                ..RecurrenceRuleInput::new(Frequency::Weekly)
            })
            .unwrap(),
        );
        input.attendees = vec![
            Attendee::new(address("bob@example.org")),
            Attendee::new(address("carol@example.net")),
        ];
        input.invitation = Some(ReceivedInvitation::new(Some(address("bob@example.org"))));
        input.reminders = vec![Reminder::before_start(15).unwrap()];
        Event::new(input, &ZoneTable).unwrap()
    }

    /// Occurrence modifiée de `event` au `d` juin.
    fn moved(d: u8) -> Event {
        let mut input = EventInput::new("uid@norelly", at(d, 14));
        input.recurrence_id = Some(at(d, 10));
        Event::new(input, &ZoneTable).unwrap()
    }

    /// Chaque modification reste un événement que `new` accepte.
    fn still_valid(event: &Event) {
        assert_eq!(
            Event::new(event.input().clone(), &ZoneTable).as_ref(),
            Ok(event)
        );
    }

    #[test]
    fn sans_rappels() {
        let shared = invitation().without_reminders();
        assert!(shared.input().reminders.is_empty());
        still_valid(&shared);
    }

    #[test]
    fn rappels_repris_d_un_autre_evenement() {
        let bare = invitation().without_reminders();
        let back = bare.with_reminders_of(&invitation());
        assert_eq!(back.input().reminders, invitation().input().reminders);
        still_valid(&back);
    }

    #[test]
    fn reponse_d_un_participant() {
        let bob = address("BOB@example.org");
        let answered = invitation().with_partstat(&bob, PartStat::Accepted);
        assert_eq!(answered.input().attendees[0].partstat, PartStat::Accepted);
        assert_eq!(
            answered.input().attendees[1].partstat,
            PartStat::NeedsAction
        );
        still_valid(&answered);
        let stranger = address("dave@example.org");
        assert_eq!(
            invitation().with_partstat(&stranger, PartStat::Accepted),
            invitation()
        );
    }

    #[test]
    fn statut_version_et_horodatage() {
        let stamp = Instant::from_utc(wall(day(2025, 6, 1), 8, 0));
        let cancelled = invitation()
            .with_status(EventStatus::Cancelled)
            .with_sequence(3)
            .with_stamp(Some(stamp));
        assert_eq!(cancelled.input().status, Some(EventStatus::Cancelled));
        assert_eq!(cancelled.input().sequence, 3);
        assert_eq!(cancelled.input().stamp, Some(stamp));
        still_valid(&cancelled);
    }

    #[test]
    fn proposition_retenue_seulement_par_une_invitation() {
        let counter = SentCounter {
            start: at(3, 10),
            end: at(3, 11),
            declined: false,
        };
        let marked = invitation().with_counter(Some(counter.clone())).unwrap();
        assert_eq!(
            marked.input().invitation.as_ref().unwrap().counter,
            Some(counter.clone())
        );
        still_valid(&marked);
        let own = invitation().without_local_marks();
        assert_eq!(own.with_counter(Some(counter)), None);
    }

    #[test]
    fn un_seul_participant_garde_une_invitation_valide() {
        let bob = invitation()
            .only_attendee(&address("bob@example.org"))
            .unwrap();
        assert_eq!(bob.input().attendees.len(), 1);
        still_valid(&bob);
        // Carol n'est pas l'adresse d'invitation : celle-ci est oubliée
        // plutôt que de désigner un participant absent.
        let carol = invitation()
            .only_attendee(&address("carol@example.net"))
            .unwrap();
        assert_eq!(carol.input().attendees.len(), 1);
        assert_eq!(carol.input().invitation.as_ref().unwrap().invited_as, None);
        still_valid(&carol);
        assert_eq!(
            invitation().only_attendee(&address("dave@example.org")),
            None
        );
    }

    #[test]
    fn commentaire_de_reponse() {
        let comment = ReplyComment::new("Je serai en retard").unwrap();
        let commented = invitation().with_comment(&comment);
        assert_eq!(commented.input().comment, "Je serai en retard");
        still_valid(&commented);
    }

    #[test]
    fn occurrences_exclues() {
        let rest = invitation().excluding([&moved(9), &moved(9)]).unwrap();
        assert_eq!(rest.input().exdates, vec![at(9, 10)]);
        still_valid(&rest);
        // Une occurrence d'une autre forme que le début est ignorée.
        let mut other = EventInput::new("uid@norelly", EventTime::Date(day(2025, 6, 16)));
        other.recurrence_id = Some(EventTime::Date(day(2025, 6, 16)));
        let other = Event::new(other, &ZoneTable).unwrap();
        assert_eq!(rest.excluding([&other]), Ok(rest.clone()));
    }

    #[test]
    fn trop_d_exclusions_refusees() {
        let mut input = invitation().into_input();
        input.exdates = (0..MAX_EVENT_EXCEPTIONS)
            .map(|i| {
                let i = i64::try_from(i).unwrap();
                paris(
                    wall(day(2030, 1, 1), 10, 0)
                        .add_seconds(i * 86_400)
                        .unwrap(),
                )
            })
            .collect();
        let full = Event::new(input, &ZoneTable).unwrap();
        assert_eq!(
            full.excluding([&moved(9)]),
            Err(EventError::TooManyExceptions)
        );
    }
}
