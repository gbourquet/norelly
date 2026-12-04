//! Mises à jour et annulations reçues d'une invitation (RFC 5546
//! § 2.1.5, § 3.2.2, § 3.2.5).
//!
//! - les versions d'un événement s'ordonnent par `SEQUENCE`, puis par
//!   `DTSTAMP` ([`Revision`]) : une invitation plus ancienne que celle
//!   que montre l'agenda ne revient pas en arrière ([`freshness`]) ;
//! - seul l'organisateur connu de l'événement de l'agenda le modifie ou
//!   l'annule ([`from_known_organizer`]), et jamais une réunion de
//!   l'utilisateur ([`organized_by_own`]) ;
//! - une mise à jour remplace l'événement (ou seulement l'occurrence
//!   qu'elle désigne par `RECURRENCE-ID`) en gardant les rappels de
//!   l'utilisateur (jamais ceux de l'expéditeur) et, si
//!   la mise à jour est mineure (même `SEQUENCE`), la réponse de
//!   l'utilisateur ([`updated`]) ;
//! - une annulation marque l'événement (ou l'occurrence) annulé
//!   ([`cancelled`]) ; le retirer de l'agenda est proposé à l'utilisateur
//!   ([`removal`]) ;
//! - la carte d'une invitation montre ce qui a changé depuis la version
//!   précédente ([`changes`]) et ce qui est proposé ([`review`]).

use super::{
    ItipMessage, MAX_INVITATION_BYTES, Method, OrganizerCheck, RawInvitation, ReceivedInvitation,
    main_event, own_attendee, same_address,
};
use crate::address::EmailAddress;
use crate::calendar::event::{Event, EventEnd, EventTime};
use crate::calendar::itip::EventStatus;
use crate::calendar::mail_link::MailLink;
use crate::calendar::object::CalendarObject;
use crate::calendar::time::Instant;
use crate::mailbox::MailboxRole;

/// Version d'un événement : `SEQUENCE`, puis `DTSTAMP` (un horodatage
/// inconnu passe avant tout horodatage connu).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision {
    pub sequence: u32,
    pub stamp: Option<Instant>,
}

impl Revision {
    #[must_use]
    pub fn of(event: &Event) -> Self {
        Self {
            sequence: event.input().sequence,
            stamp: event.input().stamp,
        }
    }
}

/// Une version comparée à une autre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Newer,
    Same,
    Older,
}

/// L'événement de `object` qui correspond à `event` : l'occurrence
/// modifiée de même `RECURRENCE-ID`, sinon l'événement principal.
#[must_use]
pub fn counterpart<'a>(object: &'a CalendarObject, event: &Event) -> Option<&'a Event> {
    match event.recurrence_id() {
        Some(key) => object
            .overrides()
            .iter()
            .find(|o| o.recurrence_id() == Some(key))
            .or_else(|| object.master()),
        None => object.master(),
    }
}

/// L'objet `incoming` comparé à l'objet connu `known` : la version de
/// son événement principal contre celle de son pendant dans `known` (plus
/// récent s'il n'en a pas).
#[must_use]
pub fn freshness(incoming: &CalendarObject, known: &CalendarObject) -> Freshness {
    let Some(event) = main_event(incoming) else {
        return Freshness::Older;
    };
    let Some(other) = counterpart(known, event) else {
        return Freshness::Newer;
    };
    match Revision::of(event).cmp(&Revision::of(other)) {
        std::cmp::Ordering::Greater => Freshness::Newer,
        std::cmp::Ordering::Equal => Freshness::Same,
        std::cmp::Ordering::Less => Freshness::Older,
    }
}

/// `message` vient de l'organisateur connu de l'objet `existing` : son
/// organisateur est celui de l'objet, et l'expéditeur du message est cet
/// organisateur (vérification `check` sans doute).
#[must_use]
pub fn from_known_organizer(
    message: &ItipMessage,
    existing: &CalendarObject,
    check: OrganizerCheck,
) -> bool {
    if check.warns() {
        return false;
    }
    let organizer = |event: Option<&Event>| event.and_then(|e| e.input().organizer.clone());
    match (
        organizer(message.main_event()),
        organizer(main_event(existing)),
    ) {
        (Some(sent), Some(known)) => same_address(&sent.address, &known.address),
        _ => false,
    }
}

/// Réception d'une invitation : adresses du compte, mail qui la porte et
/// rôle de sa boîte, vérification de l'organisateur, et autres
/// invitations reçues pour le même `UID` (versions précédentes, copies
/// d'un même mail).
#[derive(Debug, Clone, Copy)]
pub struct Reception<'a> {
    pub own: &'a [EmailAddress],
    pub link: Option<&'a MailLink>,
    pub mailbox: MailboxRole,
    pub organizer: OrganizerCheck,
    pub history: &'a [ItipMessage],
}

/// Une version plus ancienne de l'invitation (`REQUEST`) a déjà été
/// reçue.
#[must_use]
pub fn older_version_known(message: &ItipMessage, history: &[ItipMessage]) -> bool {
    requests(history).any(|h| freshness(message.object(), h.object()) == Freshness::Newer)
}

/// Une version plus récente de l'invitation (`REQUEST`) a déjà été reçue.
#[must_use]
pub fn newer_version_known(message: &ItipMessage, history: &[ItipMessage]) -> bool {
    requests(history).any(|h| freshness(message.object(), h.object()) == Freshness::Older)
}

fn requests(history: &[ItipMessage]) -> impl Iterator<Item = &ItipMessage> {
    history.iter().filter(|h| h.method() == Method::Request)
}

/// Taille cumulée au plus, en octets, des autres invitations d'un même
/// événement relues pour décider d'une invitation (son historique) :
/// autant que l'invitation elle-même au plus.
pub const MAX_HISTORY_BYTES: usize = MAX_INVITATION_BYTES;

/// Une invitation de méthode `method` se décide au regard des autres
/// reçues pour le même `UID` : seulement une requête (`REQUEST`).
#[must_use]
pub fn needs_history(method: Method) -> bool {
    method == Method::Request
}

/// Les invitations à relire parmi `others` (les autres reçues pour le
/// même `UID`, de la plus récente à la plus ancienne) pour décider d'une
/// invitation de méthode `method` :
/// - seule une requête (`REQUEST`) a besoin d'un historique, et seules
///   les requêtes y comptent (versions précédentes ou plus récentes) ;
/// - dans l'ordre, celles qui tiennent dans [`MAX_HISTORY_BYTES`] octets
///   cumulés : une invitation trop grande pour ce qui reste est sautée.
#[must_use]
pub fn history_to_read(method: Method, others: &[RawInvitation]) -> Vec<&RawInvitation> {
    if !needs_history(method) {
        return Vec::new();
    }
    let mut left = MAX_HISTORY_BYTES;
    others
        .iter()
        .filter(|other| other.method() == Method::Request)
        .filter(|other| match left.checked_sub(other.icalendar().len()) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        })
        .collect()
}

/// `event` marqué reçu par le compte d'adresses `own` et lié au mail
/// `link`, sans les rappels de l'expéditeur : l'utilisateur choisit les
/// siens.
pub(super) fn mark(event: &Event, own: &[EmailAddress], link: Option<&MailLink>) -> Event {
    let invited_as = own_attendee(&event.input().attendees, own).map(|a| a.address.clone());
    event
        .received(ReceivedInvitation::new(invited_as), link.cloned())
        .without_reminders()
}

/// L'organisateur de l'objet de l'agenda `existing` ou du message
/// `message` est l'une des adresses du compte `own` : c'est une réunion
/// de l'utilisateur, qu'aucun message reçu ne modifie (une copie de sa
/// propre invitation, ou un message qui se fait passer pour lui).
#[must_use]
pub fn organized_by_own(
    message: &ItipMessage,
    existing: Option<&CalendarObject>,
    own: &[EmailAddress],
) -> bool {
    organizer_is_own(message.object(), own)
        || existing.is_some_and(|existing| organizer_is_own(existing, own))
}

/// L'organisateur de l'objet `object` (celui de son événement principal)
/// est l'une des adresses `own` de l'utilisateur.
#[must_use]
pub fn organizer_is_own(object: &CalendarObject, own: &[EmailAddress]) -> bool {
    main_event(object)
        .and_then(|e| e.input().organizer.as_ref())
        .is_some_and(|o| own.iter().any(|a| same_address(&o.address, a)))
}

/// L'événement reçu `incoming`, qui remplace `previous` : ses rappels
/// sont ceux que l'utilisateur a mis à `previous` (jamais ceux de
/// l'expéditeur) ; à même `SEQUENCE` (mise à jour mineure), la
/// réponse de l'utilisateur est celle de `previous`, sinon celle que
/// l'organisateur envoie (le plus souvent « en attente » : l'utilisateur
/// répond de nouveau). À même `SEQUENCE` aussi, l'autre horaire proposé
/// par l'utilisateur ([`super::super::proposal`]) attend toujours sa
/// réponse et reste ; une nouvelle version le laisse derrière elle.
fn replacing(
    incoming: &Event,
    previous: Option<&Event>,
    own: &[EmailAddress],
    link: Option<&MailLink>,
) -> Event {
    let marked = mark(incoming, own, link);
    let Some(previous) = previous else {
        return marked;
    };
    let mut event = marked.with_reminders_of(previous);
    if event.input().sequence != previous.input().sequence {
        return event;
    }
    if let Some(before) = previous.input().invitation.as_ref()
        && let Some(marked) = event.with_counter(before.counter.clone())
    {
        event = marked;
    }
    if let Some(answer) = previous.invitation_state()
        && let Some(invited_as) = event
            .input()
            .invitation
            .as_ref()
            .and_then(|i| i.invited_as.clone())
    {
        event = event.with_partstat(&invited_as, answer);
    }
    event
}

/// L'objet `existing` mis à jour par la requête `message` : remplacé en
/// entier si elle porte la série (ou l'événement), sinon seulement les
/// occurrences qu'elle désigne. `None` si le résultat n'est pas un objet
/// valide.
#[must_use]
pub fn updated(
    existing: &CalendarObject,
    message: &ItipMessage,
    own: &[EmailAddress],
    link: Option<&MailLink>,
) -> Option<CalendarObject> {
    let incoming = message.object();
    let replace = |event: &Event| replacing(event, counterpart(existing, event), own, link);
    if let Some(master) = incoming.master() {
        return CalendarObject::new(
            Some(replace(master)),
            incoming.overrides().iter().map(replace).collect(),
        )
        .ok();
    }
    let mut overrides = existing.overrides().to_vec();
    for event in incoming.overrides() {
        let previous = existing
            .overrides()
            .iter()
            .find(|o| o.recurrence_id() == event.recurrence_id())
            .or_else(|| existing.master());
        let new = replacing(event, previous, own, link);
        match overrides
            .iter_mut()
            .find(|o| o.recurrence_id() == event.recurrence_id())
        {
            Some(slot) => *slot = new,
            None => overrides.push(new),
        }
    }
    CalendarObject::new(existing.master().cloned(), overrides).ok()
}

/// `event` annulé, à la version `revision` s'il est plus ancien.
fn cancelled_event(event: &Event, revision: Revision) -> Event {
    let cancelled = event.with_status(EventStatus::Cancelled);
    if Revision::of(event) < revision {
        cancelled
            .with_sequence(revision.sequence)
            .with_stamp(revision.stamp)
    } else {
        cancelled
    }
}

/// L'objet `existing` après l'annulation `message` : tout l'objet annulé
/// si elle porte la série (ou l'événement), sinon seulement les
/// occurrences qu'elle désigne (une occurrence encore absente de l'objet
/// y entre, annulée, telle que l'annulation la décrit).
#[must_use]
pub fn cancelled(
    existing: &CalendarObject,
    message: &ItipMessage,
    own: &[EmailAddress],
    link: Option<&MailLink>,
) -> Option<CalendarObject> {
    let incoming = message.object();
    let revision = Revision::of(main_event(incoming)?);
    if incoming.master().is_some() {
        let master = existing.master().map(|m| cancelled_event(m, revision));
        let overrides = existing
            .overrides()
            .iter()
            .map(|o| cancelled_event(o, revision))
            .collect();
        return CalendarObject::new(master, overrides).ok();
    }
    let mut overrides = existing.overrides().to_vec();
    for event in incoming.overrides() {
        let revision = Revision::of(event);
        match overrides
            .iter_mut()
            .find(|o| o.recurrence_id() == event.recurrence_id())
        {
            Some(slot) => *slot = cancelled_event(slot, revision),
            None => overrides.push(cancelled_event(&mark(event, own, link), revision)),
        }
    }
    CalendarObject::new(existing.master().cloned(), overrides).ok()
}

/// Retrait d'un événement annulé, proposé à l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// Retirer l'objet entier de l'agenda.
    Delete,
    /// Remplacer l'objet par celui-ci, sans les occurrences annulées.
    Replace(Box<CalendarObject>),
    /// Rien à retirer (déjà fait, ou objet qui ne s'y prête pas).
    Nothing,
}

/// Ce que retire de l'objet `existing` l'annulation `message` : l'objet
/// entier si elle porte la série (ou l'événement) ; sinon les occurrences
/// qu'elle désigne (leur occurrence modifiée retirée, leur date exclue de
/// la série), l'objet entier s'il ne reste rien.
#[must_use]
pub fn removal(existing: &CalendarObject, message: &ItipMessage) -> Removal {
    let incoming = message.object();
    if incoming.master().is_some() {
        return Removal::Delete;
    }
    let keys: Vec<&EventTime> = incoming
        .overrides()
        .iter()
        .filter_map(Event::recurrence_id)
        .collect();
    let overrides: Vec<Event> = existing
        .overrides()
        .iter()
        .filter(|o| !o.recurrence_id().is_some_and(|k| keys.contains(&k)))
        .cloned()
        .collect();
    let master = match existing.master() {
        Some(master) if master.is_recurring() => match master.excluding(incoming.overrides()) {
            Ok(master) => Some(master),
            Err(_) => return Removal::Nothing,
        },
        other => other.cloned(),
    };
    if master.is_none() && overrides.is_empty() {
        return Removal::Delete;
    }
    match CalendarObject::new(master, overrides) {
        Ok(object) if object != *existing => Removal::Replace(Box::new(object)),
        _ => Removal::Nothing,
    }
}

/// Ce qui a changé dans un événement d'une version à la suivante, avec
/// la valeur précédente quand elle se montre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventChange {
    Title {
        previous: String,
    },
    /// Début ou fin ; une occurrence comparée à sa série n'a que son
    /// début d'origine.
    Time {
        previous_start: EventTime,
        previous_end: Option<EventEnd>,
    },
    /// Répétition (règle, dates ajoutées ou exclues).
    Repeat,
    Location {
        previous: String,
    },
    Description,
    Conference {
        previous: String,
    },
}

/// Ce qui a changé de `previous` à `updated` : l'événement principal de
/// `updated` comparé à son pendant dans `previous` (son occurrence
/// modifiée, sinon la série).
#[must_use]
pub fn changes(previous: &CalendarObject, updated: &CalendarObject) -> Vec<EventChange> {
    let Some(new) = main_event(updated) else {
        return Vec::new();
    };
    let Some(old) = counterpart(previous, new) else {
        return Vec::new();
    };
    let (n, o) = (new.input(), old.input());
    let mut found = Vec::new();
    if n.title != o.title {
        found.push(EventChange::Title {
            previous: o.title.clone(),
        });
    }
    if n.recurrence_id == o.recurrence_id {
        if n.start != o.start || n.end != o.end {
            found.push(EventChange::Time {
                previous_start: o.start.clone(),
                previous_end: o.end.clone(),
            });
        }
        if n.rule != o.rule || n.rdates != o.rdates || n.exdates != o.exdates {
            found.push(EventChange::Repeat);
        }
    } else if let Some(key) = &n.recurrence_id
        && n.start != *key
    {
        found.push(EventChange::Time {
            previous_start: key.clone(),
            previous_end: None,
        });
    }
    if n.location != o.location {
        found.push(EventChange::Location {
            previous: o.location.clone(),
        });
    }
    if n.description != o.description {
        found.push(EventChange::Description);
    }
    if n.conference != o.conference {
        found.push(EventChange::Conference {
            previous: o.conference.clone(),
        });
    }
    found
}

/// La version précédente de l'invitation `message` : l'objet de l'agenda
/// s'il est plus ancien, sinon la plus récente des invitations reçues
/// plus anciennes.
#[must_use]
pub fn previous_version<'a>(
    message: &ItipMessage,
    existing: Option<&'a CalendarObject>,
    history: &'a [ItipMessage],
) -> Option<&'a CalendarObject> {
    if let Some(existing) = existing
        && freshness(message.object(), existing) == Freshness::Newer
    {
        return Some(existing);
    }
    requests(history)
        .map(ItipMessage::object)
        .filter(|h| freshness(message.object(), h) == Freshness::Newer)
        .max_by_key(|h| main_event(h).map(Revision::of))
}

/// L'invitation comparée à l'agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// L'événement n'est pas dans l'agenda.
    Absent,
    /// L'agenda montre cette version.
    Current,
    /// Plus récente que l'agenda, mais pas appliquée (organisateur qui
    /// n'est pas celui de l'événement de l'agenda, ou douteux).
    NotApplied,
    /// L'agenda montre une version plus récente.
    Outdated,
}

/// L'invitation `message` comparée à l'objet de même `UID` de l'agenda,
/// `existing`.
#[must_use]
pub fn standing(message: &ItipMessage, existing: Option<&CalendarObject>) -> Standing {
    match existing.map(|e| freshness(message.object(), e)) {
        None => Standing::Absent,
        Some(Freshness::Newer) => Standing::NotApplied,
        Some(Freshness::Same) => Standing::Current,
        Some(Freshness::Older) => Standing::Outdated,
    }
}

/// Action proposée sur la carte d'une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proposal {
    Nothing,
    /// Ajouter à l'agenda l'événement qui n'y est pas (ou plus).
    AddToCalendar,
    /// Retirer de l'agenda l'événement (ou l'occurrence) annulé.
    RemoveFromCalendar,
}

/// Lecture d'une invitation reçue au regard de l'agenda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationReview {
    pub standing: Standing,
    pub proposal: Proposal,
    /// Mise à jour d'une invitation dont une version précédente est
    /// connue.
    pub is_update: bool,
    /// Ce qui a changé depuis la version précédente (mise à jour).
    pub changes: Vec<EventChange>,
}

/// Lecture de l'invitation `message`, d'organisateur vérifié `check`,
/// sur un agenda où l'objet de même `UID` est `existing`, `history`
/// étant les autres invitations reçues pour ce `UID` et `own` les
/// adresses du compte :
/// - aucune action n'est proposée sur une réunion que l'utilisateur
///   organise ([`organized_by_own`]) ;
/// - une requête absente de l'agenda est proposée à l'ajout, sauf si une
///   version plus récente a déjà été reçue ;
/// - une annulation de l'organisateur connu, pas plus ancienne que
///   l'agenda, propose de retirer l'événement (ou l'occurrence) s'il y
///   est encore.
#[must_use]
pub fn review(
    message: &ItipMessage,
    existing: Option<&CalendarObject>,
    check: OrganizerCheck,
    history: &[ItipMessage],
    own: &[EmailAddress],
) -> InvitationReview {
    let standing = standing(message, existing);
    let request = message.method() == Method::Request;
    let previous = previous_version(message, existing, history).filter(|_| request);
    let proposal = match (message.method(), existing) {
        _ if organized_by_own(message, existing, own) => Proposal::Nothing,
        (Method::Request, None) if !newer_version_known(message, history) => {
            Proposal::AddToCalendar
        }
        (Method::Cancel, Some(existing))
            if standing != Standing::Outdated
                && from_known_organizer(message, existing, check)
                && removal(existing, message) != Removal::Nothing =>
        {
            Proposal::RemoveFromCalendar
        }
        _ => Proposal::Nothing,
    };
    InvitationReview {
        standing,
        proposal,
        is_update: previous.is_some(),
        changes: previous
            .map(|p| changes(p, message.object()))
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
