//! Suite de contrat du stockage de l'agenda ([`CalendarStore`] et
//! [`CalendarQuery`], ADR-018), jouée contre le faux en mémoire
//! ([`InMemoryCalendarStore`]) et contre SQLite.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use norelly_domain::account::AccountId;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::agenda::{
    Calendar, CalendarId, CalendarName, CalendarOwner, StoredCalendar,
};
use norelly_domain::calendar::event::{
    Event, EventDuration, EventEnd, EventInput, EventTime, OpaqueProperties, Transparency,
};
use norelly_domain::calendar::expansion::ExpansionRange;
use norelly_domain::calendar::itip::{
    Attendee, AttendeeRole, EventStatus, Organizer, PartStat, ParticipantParams, ReceivedInvitation,
};
use norelly_domain::calendar::mail_link::MailLink;
use norelly_domain::calendar::object::CalendarObject;
use norelly_domain::calendar::recurrence::{
    Frequency, RecurrenceEnd, RecurrenceRule, RecurrenceRuleInput, WeekdayNum,
};
use norelly_domain::calendar::reminder::{Reminder, ReminderAnchor, ReminderTrigger};
use norelly_domain::calendar::subscription::{
    FeedFailure, FeedLinkId, FeedUrl, FeedValidators, Subscription,
};
use norelly_domain::calendar::time::{Date, DateTime, Instant, Time, TimeZoneId, Weekday};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarEntry, CalendarQuery, CalendarStore, CalendarStoreError, CalendarSubscriptionStore,
    CalendarSummary, StoreError,
};

use crate::calendar_contracts::FakeTimeZones;

// ---------------------------------------------------------------------
// Faux en mémoire
// ---------------------------------------------------------------------

#[derive(Debug, Default)]
pub(crate) struct FakeState {
    last_id: i64,
    /// Identifiants d'agenda repris comme SQLite (le plus grand plus un) :
    /// un agenda créé après la suppression du dernier reprend son
    /// identifiant.
    reuse_ids: bool,
    /// Dans l'ordre de création.
    pub(crate) calendars: Vec<StoredCalendar>,
    pub(crate) objects: BTreeMap<(CalendarId, String), CalendarObject>,
    /// Abonnements, par ordre de création.
    subscriptions: Vec<Subscription>,
    /// Adresse de chaque abonnement (le stockage réel n'en garde qu'une
    /// empreinte).
    feed_urls: BTreeMap<CalendarId, FeedUrl>,
    /// Dernier identifiant de lien donné : jamais repris.
    last_link: i64,
    /// Liens des abonnements supprimés qui restent à effacer.
    forgotten_links: std::collections::BTreeSet<FeedLinkId>,
    /// Révision et date de modification de chaque objet (agenda en
    /// ligne), posées à chaque écriture comme les déclencheurs de SQLite.
    pub(crate) revisions: BTreeMap<(CalendarId, String), (i64, i64)>,
    /// Agenda en ligne des comptes.
    pub(crate) remote: crate::calendar_sync_contracts::FakeRemoteState,
}

/// Faux stockage de l'agenda, en mémoire : `CalendarStore` et
/// `CalendarQuery`.
#[derive(Debug, Default)]
pub struct InMemoryCalendarStore {
    state: Mutex<FakeState>,
}

impl InMemoryCalendarStore {
    /// Faux qui reprend les identifiants d'agenda comme SQLite (`rowid`
    /// sans `AUTOINCREMENT` : le plus grand existant plus un).
    #[must_use]
    pub fn reusing_ids() -> Self {
        let store = Self::default();
        store.state().reuse_ids = true;
        store
    }

    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Objets des agendas affichés (recherche du faux,
    /// [`crate::calendar_search_contracts`]).
    pub(crate) fn visible_entries(&self) -> Vec<CalendarEntry> {
        let state = self.state();
        state
            .objects
            .iter()
            .filter(|((calendar, _), _)| state.is_visible(*calendar))
            .map(|((calendar, _), object)| CalendarEntry {
                calendar: *calendar,
                object: object.clone(),
            })
            .collect()
    }
}

impl FakeState {
    fn calendar_mut(&mut self, id: CalendarId) -> Result<&mut Calendar, CalendarStoreError> {
        self.calendars
            .iter_mut()
            .find(|stored| stored.id == id)
            .map(|stored| &mut stored.calendar)
            .ok_or(CalendarStoreError::UnknownCalendar)
    }

    /// Un objet vient d'être écrit : révision augmentée, daté.
    pub(crate) fn touch(&mut self, calendar: CalendarId, uid: &str) {
        let entry = self
            .revisions
            .entry((calendar, uid.to_owned()))
            .or_insert((0, 0));
        entry.0 += 1;
        entry.1 = crate::calendar_sync_contracts::fake_clock();
    }

    /// Un objet vient d'être supprimé : sa ressource reliée est datée.
    pub(crate) fn forget_object(&mut self, calendar: CalendarId, uid: &str) {
        self.revisions.remove(&(calendar, uid.to_owned()));
        self.remote.object_deleted(calendar, uid);
    }

    /// Les objets de `calendar` sont supprimés ; renvoie leur nombre.
    fn drop_calendar_objects(&mut self, calendar: CalendarId) -> usize {
        let uids: Vec<String> = self
            .objects
            .keys()
            .filter(|(c, _)| *c == calendar)
            .map(|(_, uid)| uid.clone())
            .collect();
        for uid in &uids {
            self.objects.remove(&(calendar, uid.clone()));
            self.forget_object(calendar, uid);
        }
        uids.len()
    }

    fn is_visible(&self, id: CalendarId) -> bool {
        self.calendars
            .iter()
            .any(|stored| stored.id == id && stored.calendar.visible)
    }
}

/// Ordre de la liste des agendas : cet ordinateur, puis les comptes par
/// identifiant ; le principal d'abord, puis par ordre de création.
fn list_order(stored: &StoredCalendar) -> (i64, bool, CalendarId) {
    let owner = match stored.calendar.owner {
        CalendarOwner::ThisComputer => 0,
        CalendarOwner::Account(id) => id.get(),
    };
    (owner, !stored.primary, stored.id)
}

impl CalendarStore for InMemoryCalendarStore {
    async fn create_calendar(
        &self,
        calendar: &Calendar,
        primary: bool,
    ) -> Result<StoredCalendar, CalendarStoreError> {
        let mut state = self.state();
        if primary
            && state
                .calendars
                .iter()
                .any(|s| s.primary && s.calendar.owner == calendar.owner)
        {
            return Err(CalendarStoreError::DuplicatePrimary);
        }
        state.last_id = if state.reuse_ids {
            state
                .calendars
                .iter()
                .map(|c| c.id.get())
                .max()
                .unwrap_or(0)
                + 1
        } else {
            state.last_id + 1
        };
        let id = CalendarId::new(state.last_id).ok_or_else(|| fail("identifiant"))?;
        let stored = StoredCalendar {
            id,
            calendar: calendar.clone(),
            primary,
        };
        state.calendars.push(stored.clone());
        Ok(stored)
    }

    async fn rename_calendar(
        &self,
        id: CalendarId,
        name: &CalendarName,
    ) -> Result<(), CalendarStoreError> {
        self.state().calendar_mut(id)?.name = name.clone();
        Ok(())
    }

    async fn set_calendar_color(
        &self,
        id: CalendarId,
        color: LabelColor,
    ) -> Result<(), CalendarStoreError> {
        self.state().calendar_mut(id)?.color = color;
        Ok(())
    }

    async fn set_calendar_visible(
        &self,
        id: CalendarId,
        visible: bool,
    ) -> Result<(), CalendarStoreError> {
        self.state().calendar_mut(id)?.visible = visible;
        Ok(())
    }

    async fn delete_calendar(&self, id: CalendarId) -> Result<usize, CalendarStoreError> {
        let mut state = self.state();
        let stored = state
            .calendars
            .iter()
            .find(|stored| stored.id == id)
            .ok_or(CalendarStoreError::UnknownCalendar)?;
        if !stored.can_be_deleted() {
            return Err(CalendarStoreError::PrimaryCalendar);
        }
        state.calendars.retain(|stored| stored.id != id);
        state.feed_urls.remove(&id);
        let gone: Vec<FeedLinkId> = state
            .subscriptions
            .iter()
            .filter(|s| s.calendar == id)
            .map(|s| s.link)
            .collect();
        state.forgotten_links.extend(gone);
        state.subscriptions.retain(|s| s.calendar != id);
        let dropped = state.drop_calendar_objects(id);
        state.remote.calendar_deleted(id);
        Ok(dropped)
    }

    async fn create_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> Result<(), CalendarStoreError> {
        let mut state = self.state();
        state.calendar_mut(calendar)?;
        state.check_writable(calendar)?;
        let key = (calendar, object.uid().to_owned());
        if state.objects.contains_key(&key) {
            return Err(CalendarStoreError::DuplicateUid);
        }
        state.objects.insert(key, object.clone());
        state.touch(calendar, object.uid());
        Ok(())
    }

    async fn replace_object(
        &self,
        calendar: CalendarId,
        object: &CalendarObject,
    ) -> Result<(), CalendarStoreError> {
        let mut state = self.state();
        state.check_writable(calendar)?;
        let slot = state
            .objects
            .get_mut(&(calendar, object.uid().to_owned()))
            .ok_or(CalendarStoreError::UnknownObject)?;
        *slot = object.clone();
        state.touch(calendar, object.uid());
        Ok(())
    }

    async fn delete_object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<bool, CalendarStoreError> {
        let mut state = self.state();
        state.check_writable(calendar)?;
        let removed = state.objects.remove(&(calendar, uid.to_owned())).is_some();
        if removed {
            state.forget_object(calendar, uid);
        }
        Ok(removed)
    }

    async fn import_objects(
        &self,
        calendar: CalendarId,
        create: &[CalendarObject],
        replace: &[CalendarObject],
    ) -> Result<(), CalendarStoreError> {
        let mut state = self.state();
        state.calendar_mut(calendar)?;
        state.check_writable(calendar)?;
        let mut created = std::collections::BTreeSet::new();
        for object in create {
            let key = (calendar, object.uid().to_owned());
            if state.objects.contains_key(&key) || !created.insert(key) {
                return Err(CalendarStoreError::DuplicateUid);
            }
        }
        if replace.iter().any(|object| {
            !state
                .objects
                .contains_key(&(calendar, object.uid().to_owned()))
        }) {
            return Err(CalendarStoreError::UnknownObject);
        }
        for object in create.iter().chain(replace) {
            state
                .objects
                .insert((calendar, object.uid().to_owned()), object.clone());
            state.touch(calendar, object.uid());
        }
        Ok(())
    }
}

impl FakeState {
    fn subscription_mut(
        &mut self,
        calendar: CalendarId,
    ) -> Result<&mut Subscription, CalendarStoreError> {
        self.subscriptions
            .iter_mut()
            .find(|s| s.calendar == calendar)
            .ok_or(CalendarStoreError::NotSubscribed)
    }

    /// Les objets de `calendar` s'écrivent un par un : refusé pour un
    /// agenda abonné ou un agenda en ligne en lecture seule.
    fn check_writable(&self, calendar: CalendarId) -> Result<(), CalendarStoreError> {
        if self.subscriptions.iter().any(|s| s.calendar == calendar)
            || self.remote.is_read_only(calendar)
        {
            return Err(CalendarStoreError::ReadOnlyCalendar);
        }
        Ok(())
    }
}

impl CalendarSubscriptionStore for InMemoryCalendarStore {
    async fn create_subscription(
        &self,
        calendar: &Calendar,
        url: &FeedUrl,
    ) -> Result<(StoredCalendar, FeedLinkId), CalendarStoreError> {
        if self.is_subscribed_to(url).await? {
            return Err(CalendarStoreError::AlreadySubscribed);
        }
        let stored = self.create_calendar(calendar, false).await?;
        let mut state = self.state();
        state.last_link += 1;
        let link = FeedLinkId::new(state.last_link).ok_or_else(|| fail("lien"))?;
        state
            .subscriptions
            .push(Subscription::new(stored.id, link, url.origin().clone()));
        state.feed_urls.insert(stored.id, url.clone());
        Ok((stored, link))
    }

    async fn is_subscribed_to(&self, url: &FeedUrl) -> Result<bool, StoreError> {
        Ok(self.state().feed_urls.values().any(|known| known == url))
    }

    async fn subscriptions(&self) -> Result<Vec<Subscription>, StoreError> {
        let mut listed = self.state().subscriptions.clone();
        listed.sort_by_key(|s| s.calendar);
        Ok(listed)
    }

    async fn forgotten_feed_links(&self) -> Result<Vec<FeedLinkId>, StoreError> {
        Ok(self.state().forgotten_links.iter().copied().collect())
    }

    async fn feed_link_forgotten(&self, link: FeedLinkId) -> Result<(), StoreError> {
        self.state().forgotten_links.remove(&link);
        Ok(())
    }

    async fn replace_feed(
        &self,
        calendar: CalendarId,
        objects: &[CalendarObject],
        validators: &FeedValidators,
        at: Instant,
    ) -> Result<(), CalendarStoreError> {
        let mut state = self.state();
        let subscription = state.subscription_mut(calendar)?;
        subscription.validators = validators.clone();
        subscription.last_attempt = Some(at);
        subscription.last_success = Some(at);
        subscription.failure = None;
        state.drop_calendar_objects(calendar);
        for object in objects {
            state
                .objects
                .insert((calendar, object.uid().to_owned()), object.clone());
            state.touch(calendar, object.uid());
        }
        Ok(())
    }

    async fn record_feed_unchanged(
        &self,
        calendar: CalendarId,
        at: Instant,
    ) -> Result<(), CalendarStoreError> {
        let mut state = self.state();
        let subscription = state.subscription_mut(calendar)?;
        subscription.last_attempt = Some(at);
        subscription.last_success = Some(at);
        subscription.failure = None;
        Ok(())
    }

    async fn record_feed_failure(
        &self,
        calendar: CalendarId,
        failure: FeedFailure,
        at: Instant,
    ) -> Result<(), CalendarStoreError> {
        let mut state = self.state();
        let subscription = state.subscription_mut(calendar)?;
        subscription.last_attempt = Some(at);
        subscription.failure = Some(failure);
        Ok(())
    }
}

impl CalendarQuery for InMemoryCalendarStore {
    async fn calendar_objects(
        &self,
        calendar: CalendarId,
        limit: usize,
    ) -> Result<Vec<CalendarObject>, StoreError> {
        Ok(self
            .state()
            .objects
            .iter()
            .filter(|((c, _), _)| *c == calendar)
            .map(|(_, object)| object.clone())
            .take(limit)
            .collect())
    }

    async fn account_object(
        &self,
        account: AccountId,
        uid: &str,
    ) -> Result<Option<CalendarEntry>, StoreError> {
        let state = self.state();
        let mut calendars: Vec<&StoredCalendar> = state
            .calendars
            .iter()
            .filter(|stored| stored.calendar.owner == CalendarOwner::Account(account))
            .collect();
        calendars.sort_by_key(|stored| list_order(stored));
        Ok(calendars.into_iter().find_map(|stored| {
            state
                .objects
                .get(&(stored.id, uid.to_owned()))
                .map(|object| CalendarEntry {
                    calendar: stored.id,
                    object: object.clone(),
                })
        }))
    }

    async fn calendars(&self) -> Result<Vec<CalendarSummary>, StoreError> {
        let state = self.state();
        let mut listed: Vec<CalendarSummary> = state
            .calendars
            .iter()
            .map(|stored| CalendarSummary {
                stored: stored.clone(),
                objects: state
                    .objects
                    .keys()
                    .filter(|(c, _)| *c == stored.id)
                    .count(),
            })
            .collect();
        listed.sort_by_key(|summary| list_order(&summary.stored));
        Ok(listed)
    }

    async fn objects_in(&self, range: ExpansionRange) -> Result<Vec<CalendarEntry>, StoreError> {
        let state = self.state();
        Ok(state
            .objects
            .iter()
            .filter(|((calendar, _), _)| state.is_visible(*calendar))
            .filter(|(_, object)| {
                let span = object.span();
                span.start < range.end() && span.end.is_none_or(|end| end > range.start())
            })
            .map(|((calendar, _), object)| CalendarEntry {
                calendar: *calendar,
                object: object.clone(),
            })
            .collect())
    }

    async fn object(
        &self,
        calendar: CalendarId,
        uid: &str,
    ) -> Result<Option<CalendarObject>, StoreError> {
        Ok(self
            .state()
            .objects
            .get(&(calendar, uid.to_owned()))
            .cloned())
    }

    async fn entries_with_uids(&self, uids: &[String]) -> Result<Vec<CalendarEntry>, StoreError> {
        let state = self.state();
        Ok(state
            .objects
            .iter()
            .filter(|((_, uid), _)| uids.contains(uid))
            .map(|((calendar, _), object)| CalendarEntry {
                calendar: *calendar,
                object: object.clone(),
            })
            .collect())
    }
}

// ---------------------------------------------------------------------
// Données d'essai
// ---------------------------------------------------------------------

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap_or_else(|_| panic!("date {year}-{month}-{day}"))
}

fn wall(day: Date, hour: u8, minute: u8) -> DateTime {
    DateTime::new(
        day,
        Time::new(hour, minute, 0).unwrap_or_else(|_| panic!("heure {hour}:{minute}")),
    )
}

/// Heure murale de Paris.
#[must_use]
pub fn paris(day: Date, hour: u8, minute: u8) -> EventTime {
    EventTime::Zoned {
        local: wall(day, hour, minute),
        zone: TimeZoneId::new("Europe/Paris").unwrap_or_else(|_| TimeZoneId::utc()),
    }
}

fn event(input: EventInput) -> Event {
    Event::new(input, &FakeTimeZones).unwrap_or_else(|e| panic!("événement refusé : {e}"))
}

fn rule(frequency: Frequency, edit: impl FnOnce(&mut RecurrenceRuleInput)) -> RecurrenceRule {
    let mut input = RecurrenceRuleInput::new(frequency);
    edit(&mut input);
    RecurrenceRule::new(input).unwrap_or_else(|e| panic!("règle refusée : {e}"))
}

fn object(master: Option<Event>, overrides: Vec<Event>) -> CalendarObject {
    CalendarObject::new(master, overrides).unwrap_or_else(|e| panic!("objet refusé : {e}"))
}

/// Événement seul `uid`, de `start` (Paris) pendant une heure.
#[must_use]
pub fn single_event(uid: &str, start: EventTime) -> CalendarObject {
    let mut input = EventInput::new(uid, start);
    input.end = Some(EventEnd::Duration(
        EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("durée : {e}")),
    ));
    input.title = format!("Événement {uid}");
    object(Some(event(input)), vec![])
}

/// Série `uid` de fréquence `frequency` depuis `start`, d'une heure, de
/// fin `end`.
#[must_use]
pub fn series(
    uid: &str,
    start: EventTime,
    frequency: Frequency,
    end: RecurrenceEnd,
) -> CalendarObject {
    let mut input = EventInput::new(uid, start);
    input.end = Some(EventEnd::Duration(
        EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("durée : {e}")),
    ));
    input.title = format!("Série {uid}");
    input.rule = Some(rule(frequency, |r| r.end = end));
    object(Some(event(input)), vec![])
}

/// Série mensuelle à l'heure de Paris qui porte toutes les parties d'une
/// règle mensuelle, un lien de visioconférence, une adresse, « libre »,
/// des `RDATE`, `EXDATE`, une occurrence modifiée en UTC, un lien vers
/// le mail d'origine et des propriétés inconnues.
#[must_use]
pub fn rich_series() -> CalendarObject {
    let mut master = EventInput::new("riche@norelly.test", paris(date(2025, 6, 2), 10, 0));
    master.sequence = 3;
    master.end = Some(EventEnd::At(paris(date(2025, 6, 2), 11, 30)));
    master.title = "Réunion « budget »".to_owned();
    master.location = "Salle 2".to_owned();
    master.description = "Ligne 1\nLigne 2\t!".to_owned();
    master.conference = "https://visio.example/salle-2".to_owned();
    master.url = "https://agenda.example/riche".to_owned();
    master.transparency = Transparency::Free;
    let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|e| panic!("{e}"));
    master.status = Some(EventStatus::Tentative);
    let mut organizer = Organizer::new(address("alice@example.com"));
    organizer.name = "Alice « A » Martin".to_owned();
    organizer.params =
        ParticipantParams::new("ORGANIZER;SENT-BY=\"mailto:b@example.com\":\r\n".to_owned())
            .unwrap_or_else(|e| panic!("{e}"));
    master.organizer = Some(organizer);
    let mut chair = Attendee::new(address("alice@example.com"));
    chair.role = AttendeeRole::Chair;
    chair.partstat = PartStat::Accepted;
    let mut guest = Attendee::new(address("Bob@Example.org"));
    guest.name = "Bob".to_owned();
    guest.role = AttendeeRole::Optional;
    guest.rsvp = true;
    guest.params = ParticipantParams::new("ATTENDEE;X-NUM-GUESTS=0:\r\n".to_owned())
        .unwrap_or_else(|e| panic!("{e}"));
    master.attendees = vec![chair, guest];
    let mut invitation = ReceivedInvitation::new(Some(address("bob@example.org")));
    invitation.counter = Some(norelly_domain::calendar::proposal::SentCounter {
        start: paris(date(2025, 6, 5), 14, 0),
        end: paris(date(2025, 6, 5), 15, 0),
        declined: true,
    });
    master.invitation = Some(invitation);
    master.mail_link = Some(
        MailLink::new(
            AccountId::new(7).unwrap_or_else(|e| panic!("compte : {e}")),
            "origine.1@mail.example",
        )
        .unwrap_or_else(|e| panic!("lien : {e}")),
    );
    master.rule = Some(rule(Frequency::Monthly, |r| {
        r.interval = 2;
        r.by_day = vec![
            WeekdayNum::nth(-1, Weekday::Friday),
            WeekdayNum::every(Weekday::Monday),
        ];
        r.by_month_day = vec![1, -1];
        r.by_month = vec![1, 6, 12];
        r.by_set_pos = vec![1, -1];
        r.by_hour = vec![10];
        r.by_minute = vec![0, 30];
        r.by_second = vec![0];
        r.week_start = Weekday::Sunday;
        r.end = RecurrenceEnd::Until(EventTime::Utc(wall(date(2026, 6, 1), 0, 0)));
    }));
    master.rdates = vec![paris(date(2025, 6, 20), 15, 0)];
    master.exdates = vec![
        paris(date(2025, 8, 1), 10, 0),
        paris(date(2025, 10, 31), 10, 0),
    ];
    master.reminders = vec![
        Reminder::before_start(15).unwrap_or_else(|e| panic!("rappel : {e}")),
        Reminder::new(ReminderTrigger::Relative {
            anchor: ReminderAnchor::End,
            offset_seconds: 90,
        })
        .unwrap_or_else(|e| panic!("rappel : {e}")),
        Reminder::new(ReminderTrigger::Absolute(Instant::from_utc(wall(
            date(2025, 6, 1),
            7,
            30,
        ))))
        .unwrap_or_else(|e| panic!("rappel : {e}")),
    ];
    master.extra = OpaqueProperties::new(
        "X-NORELLY-TEST:valeur\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\n".to_owned(),
    )
    .unwrap_or_else(|e| panic!("propriétés : {e}"));

    let mut moved = EventInput::new(
        "riche@norelly.test",
        EventTime::Utc(wall(date(2025, 6, 3), 8, 0)),
    );
    moved.sequence = 4;
    moved.recurrence_id = Some(EventTime::Utc(wall(date(2025, 6, 2), 8, 0)));
    moved.end = Some(EventEnd::Duration(
        EventDuration::new(1, 1800).unwrap_or_else(|e| panic!("durée : {e}")),
    ));
    moved.title = "Réunion déplacée".to_owned();
    object(Some(event(master)), vec![event(moved)])
}

/// Série annuelle flottante (jours de l'année, semaines) et journée
/// entière avec dates ajoutées.
#[must_use]
pub fn other_shapes() -> Vec<CalendarObject> {
    let mut yearly = EventInput::new(
        "annuel@norelly.test",
        EventTime::Floating(wall(date(2025, 4, 10), 7, 15)),
    );
    yearly.end = Some(EventEnd::At(EventTime::Floating(wall(
        date(2025, 4, 10),
        8,
        0,
    ))));
    yearly.rule = Some(rule(Frequency::Yearly, |r| {
        r.by_year_day = vec![100, -1];
        r.by_week_no = vec![1, -53];
        r.by_day = vec![WeekdayNum::every(Weekday::Thursday)];
        r.end = RecurrenceEnd::Count(5);
    }));

    let mut all_day = EventInput::new("jour@norelly.test", EventTime::Date(date(2025, 7, 14)));
    all_day.end = Some(EventEnd::Duration(
        EventDuration::new(2, 0).unwrap_or_else(|e| panic!("durée : {e}")),
    ));
    all_day.rdates = vec![EventTime::Date(date(2026, 7, 14))];
    all_day.title = "Fête nationale".to_owned();

    let alone = {
        let mut input = EventInput::new("seule@norelly.test", paris(date(2025, 9, 9), 9, 0));
        input.recurrence_id = Some(paris(date(2025, 9, 8), 9, 0));
        object(None, vec![event(input)])
    };
    vec![
        object(Some(event(yearly)), vec![]),
        object(Some(event(all_day)), vec![]),
        alone,
    ]
}

fn name(raw: &str) -> CalendarName {
    CalendarName::new(raw).unwrap_or_else(|e| panic!("nom : {e}"))
}

fn calendar(raw: &str, owner: CalendarOwner) -> Calendar {
    Calendar {
        name: name(raw),
        color: LabelColor::new(0x33, 0x66, 0xcc),
        visible: true,
        owner,
    }
}

fn unknown() -> CalendarId {
    CalendarId::new(i64::MAX).unwrap_or_else(|| panic!("identifiant"))
}

fn fail(what: &str) -> CalendarStoreError {
    CalendarStoreError::Store(StoreError(format!("contrat de l'agenda : {what}")))
}

/// Instant UTC du `day` à `hour` h.
fn utc(day: Date, hour: u8) -> Instant {
    Instant::from_utc(wall(day, hour, 0))
}

fn range(start: Instant, end: Instant) -> ExpansionRange {
    ExpansionRange::new(start, end).unwrap_or_else(|e| panic!("période : {e}"))
}

// ---------------------------------------------------------------------
// Contrats
// ---------------------------------------------------------------------

/// Contrat des agendas et des objets (base sans agenda au départ) ;
/// `account` et `other` sont deux comptes existants, `account` créé avant
/// `other` (identifiant plus petit).
#[allow(clippy::too_many_lines)]
pub async fn calendar_store_contract<S>(
    store: &S,
    account: AccountId,
    other: AccountId,
) -> Result<(), CalendarStoreError>
where
    S: CalendarStore + CalendarQuery,
{
    assert!(account < other, "comptes dans l'ordre");
    assert_eq!(store.calendars().await?, vec![], "agendas au départ");

    // Création : un principal par propriétaire.
    let mine = CalendarOwner::Account(account);
    let theirs = CalendarOwner::Account(other);
    let local = store
        .create_calendar(
            &calendar("Sur cet ordinateur", CalendarOwner::ThisComputer),
            true,
        )
        .await?;
    assert!(local.primary);
    assert_eq!(local.calendar.name.as_str(), "Sur cet ordinateur");
    assert_eq!(local.calendar.owner, CalendarOwner::ThisComputer);
    assert_eq!(
        store
            .create_calendar(&calendar("Doublon", CalendarOwner::ThisComputer), true)
            .await,
        Err(CalendarStoreError::DuplicatePrimary)
    );
    let mut hidden = calendar("Abonnements", CalendarOwner::ThisComputer);
    hidden.visible = false;
    hidden.color = LabelColor::new(0xc0, 0x39, 0x2b);
    let subscriptions = store.create_calendar(&hidden, false).await?;
    assert_eq!(subscriptions.calendar, hidden, "agenda relu différent");
    assert!(!subscriptions.primary);
    let other_primary = store
        .create_calendar(&calendar("Agenda", theirs), true)
        .await?;
    let work = store
        .create_calendar(&calendar("Travail", mine), false)
        .await?;
    let main = store
        .create_calendar(&calendar("Agenda", mine), true)
        .await?;
    assert_eq!(
        store.create_calendar(&calendar("Autre", mine), true).await,
        Err(CalendarStoreError::DuplicatePrimary)
    );

    // Ordre : cet ordinateur, puis les comptes ; le principal d'abord.
    let listed = store.calendars().await?;
    let ids: Vec<CalendarId> = listed.iter().map(|s| s.stored.id).collect();
    assert_eq!(
        ids,
        vec![
            local.id,
            subscriptions.id,
            main.id,
            work.id,
            other_primary.id
        ],
        "ordre des agendas"
    );
    assert_eq!(listed[1].stored, subscriptions);
    assert!(listed.iter().all(|s| s.objects == 0), "agendas vides");

    // Nom, couleur, affichage.
    store.rename_calendar(work.id, &name("Bureau")).await?;
    store
        .set_calendar_color(work.id, LabelColor::new(0x13, 0x8d, 0x90))
        .await?;
    store.set_calendar_visible(work.id, false).await?;
    let renamed = store
        .calendars()
        .await?
        .into_iter()
        .find(|s| s.stored.id == work.id)
        .ok_or_else(|| fail("agenda renommé absent"))?;
    assert_eq!(renamed.stored.calendar.name.as_str(), "Bureau");
    assert_eq!(
        renamed.stored.calendar.color,
        LabelColor::new(0x13, 0x8d, 0x90)
    );
    assert!(!renamed.stored.calendar.visible);
    assert_eq!(renamed.stored.calendar.owner, mine);
    store.set_calendar_visible(work.id, true).await?;
    assert_eq!(
        store.rename_calendar(unknown(), &name("X")).await,
        Err(CalendarStoreError::UnknownCalendar)
    );
    assert_eq!(
        store
            .set_calendar_color(unknown(), LabelColor::new(0, 0, 0))
            .await,
        Err(CalendarStoreError::UnknownCalendar)
    );
    assert_eq!(
        store.set_calendar_visible(unknown(), true).await,
        Err(CalendarStoreError::UnknownCalendar)
    );

    // Objets : relus à l'identique, toutes formes comprises.
    let rich = rich_series();
    store.create_object(work.id, &rich).await?;
    assert_eq!(
        store.object(work.id, rich.uid()).await?,
        Some(rich.clone()),
        "série relue différente"
    );
    for shape in other_shapes() {
        store.create_object(work.id, &shape).await?;
        assert_eq!(
            store.object(work.id, shape.uid()).await?,
            Some(shape.clone()),
            "objet {} relu différent",
            shape.uid()
        );
    }
    assert_eq!(store.object(local.id, rich.uid()).await?, None);
    assert_eq!(store.object(work.id, "absent@norelly.test").await?, None);

    // Objet d'un UID dans les agendas d'un compte, même masqués ; le
    // principal d'abord.
    let in_work = Some(CalendarEntry {
        calendar: work.id,
        object: rich.clone(),
    });
    assert_eq!(store.account_object(account, rich.uid()).await?, in_work);
    store.set_calendar_visible(work.id, false).await?;
    assert_eq!(store.account_object(account, rich.uid()).await?, in_work);
    store.set_calendar_visible(work.id, true).await?;
    assert_eq!(store.account_object(other, rich.uid()).await?, None);
    assert_eq!(
        store.account_object(account, "absent@norelly.test").await?,
        None
    );
    store.create_object(main.id, &rich).await?;
    assert_eq!(
        store.account_object(account, rich.uid()).await?,
        Some(CalendarEntry {
            calendar: main.id,
            object: rich.clone(),
        })
    );
    assert!(store.delete_object(main.id, rich.uid()).await?);
    assert_eq!(
        store.create_object(work.id, &rich).await,
        Err(CalendarStoreError::DuplicateUid)
    );
    assert_eq!(
        store.create_object(unknown(), &rich).await,
        Err(CalendarStoreError::UnknownCalendar)
    );
    // Même UID dans un autre agenda.
    store.create_object(local.id, &rich).await?;
    let counts: Vec<(CalendarId, usize)> = store
        .calendars()
        .await?
        .into_iter()
        .map(|s| (s.stored.id, s.objects))
        .collect();
    assert_eq!(
        counts,
        vec![
            (local.id, 1),
            (subscriptions.id, 0),
            (main.id, 0),
            (work.id, 4),
            (other_primary.id, 0)
        ],
        "nombre d'objets par agenda"
    );

    // Tous les objets d'un agenda, même masqué, au plus `limit` (export).
    store.set_calendar_visible(work.id, false).await?;
    let sorted = |mut objects: Vec<CalendarObject>| {
        objects.sort_by(|a, b| a.uid().cmp(b.uid()));
        objects
    };
    assert_eq!(
        sorted(store.calendar_objects(work.id, 10).await?),
        sorted(
            std::iter::once(rich.clone())
                .chain(other_shapes())
                .collect()
        ),
        "objets de l'agenda masqué"
    );
    store.set_calendar_visible(work.id, true).await?;
    assert_eq!(store.calendar_objects(work.id, 2).await?.len(), 2, "borne");
    assert_eq!(
        store.calendar_objects(local.id, 10).await?,
        vec![rich.clone()]
    );
    assert_eq!(store.calendar_objects(subscriptions.id, 10).await?, vec![]);
    assert_eq!(store.calendar_objects(unknown(), 10).await?, vec![]);

    // Remplacement : série sans son occurrence modifiée, autre titre.
    let mut master = rich
        .master()
        .ok_or_else(|| fail("série"))?
        .clone()
        .into_input();
    master.title = "Réunion renommée".to_owned();
    master.sequence = 5;
    let replaced = object(Some(event(master)), vec![]);
    store.replace_object(work.id, &replaced).await?;
    assert_eq!(store.object(work.id, rich.uid()).await?, Some(replaced));
    assert_eq!(
        store.object(local.id, rich.uid()).await?,
        Some(rich.clone()),
        "l'autre agenda garde son objet"
    );
    assert_eq!(
        store.replace_object(subscriptions.id, &rich).await,
        Err(CalendarStoreError::UnknownObject)
    );
    assert_eq!(
        store.replace_object(unknown(), &rich).await,
        Err(CalendarStoreError::UnknownObject)
    );

    // Suppression d'un objet.
    assert!(store.delete_object(local.id, rich.uid()).await?);
    assert!(!store.delete_object(local.id, rich.uid()).await?);
    assert_eq!(store.object(local.id, rich.uid()).await?, None);

    // Suppression d'un agenda, avec ses objets ; jamais d'un principal.
    assert_eq!(store.delete_calendar(work.id).await?, 4);
    assert_eq!(store.object(work.id, rich.uid()).await?, None);
    assert_eq!(
        store.delete_calendar(work.id).await,
        Err(CalendarStoreError::UnknownCalendar)
    );
    assert_eq!(
        store.create_object(work.id, &rich).await,
        Err(CalendarStoreError::UnknownCalendar)
    );
    assert_eq!(
        store.delete_calendar(local.id).await,
        Err(CalendarStoreError::PrimaryCalendar)
    );
    assert_eq!(store.delete_calendar(subscriptions.id).await?, 0);
    let ids: Vec<CalendarId> = store
        .calendars()
        .await?
        .iter()
        .map(|s| s.stored.id)
        .collect();
    assert_eq!(ids, vec![local.id, main.id, other_primary.id]);
    Ok(())
}

/// Contrat de l'écriture par lot d'un import (base sans agenda au
/// départ) : tout ou rien, objets relus à l'identique, lecture par `UID`
/// dans tous les agendas.
#[allow(clippy::too_many_lines)]
pub async fn calendar_import_contract<S>(store: &S) -> Result<(), CalendarStoreError>
where
    S: CalendarStore + CalendarQuery,
{
    let local = store
        .create_calendar(
            &calendar("Sur cet ordinateur", CalendarOwner::ThisComputer),
            true,
        )
        .await?;
    let mut hidden = calendar("Importé", CalendarOwner::ThisComputer);
    hidden.visible = false;
    let imported = store.create_calendar(&hidden, false).await?;

    let day = date(2025, 6, 11);
    let kept = single_event("garde@norelly.test", paris(day, 9, 0));
    store.create_object(imported.id, &kept).await?;
    let rich = rich_series();
    store.create_object(imported.id, &rich).await?;
    store.create_object(local.id, &rich).await?;

    // Lot : deux nouveaux objets, une série remplacée.
    let shapes = other_shapes();
    let mut master = rich
        .master()
        .ok_or_else(|| fail("série"))?
        .clone()
        .into_input();
    master.title = "Série importée".to_owned();
    master.sequence = 2;
    let replaced = object(Some(event(master)), vec![]);
    store
        .import_objects(imported.id, &shapes[..2], std::slice::from_ref(&replaced))
        .await?;
    for shape in &shapes[..2] {
        assert_eq!(
            store.object(imported.id, shape.uid()).await?,
            Some(shape.clone()),
            "objet importé {} relu différent",
            shape.uid()
        );
    }
    assert_eq!(
        store.object(imported.id, rich.uid()).await?,
        Some(replaced.clone())
    );
    assert_eq!(
        store.object(local.id, rich.uid()).await?,
        Some(rich.clone()),
        "l'autre agenda garde son objet"
    );
    assert_eq!(
        store.object(imported.id, kept.uid()).await?,
        Some(kept.clone())
    );

    // Lecture par UID : tous les agendas, même masqués.
    let wanted = vec![
        rich.uid().to_owned(),
        shapes[0].uid().to_owned(),
        "absent@norelly.test".to_owned(),
    ];
    let mut found: Vec<(CalendarId, CalendarObject)> = store
        .entries_with_uids(&wanted)
        .await?
        .into_iter()
        .map(|entry| (entry.calendar, entry.object))
        .collect();
    found.sort_by(|a, b| (a.0, a.1.uid()).cmp(&(b.0, b.1.uid())));
    let mut expected = vec![
        (local.id, rich.clone()),
        (imported.id, replaced.clone()),
        (imported.id, shapes[0].clone()),
    ];
    expected.sort_by(|a, b| (a.0, a.1.uid()).cmp(&(b.0, b.1.uid())));
    assert_eq!(found, expected, "objets lus par UID");
    assert_eq!(store.entries_with_uids(&[]).await?, vec![]);

    // Tout ou rien : un refus n'écrit rien.
    let fresh = single_event("nouveau@norelly.test", paris(day, 14, 0));
    let refused = [
        (
            store
                .import_objects(imported.id, &[fresh.clone(), shapes[0].clone()], &[])
                .await,
            CalendarStoreError::DuplicateUid,
        ),
        (
            store
                .import_objects(imported.id, &[fresh.clone(), fresh.clone()], &[])
                .await,
            CalendarStoreError::DuplicateUid,
        ),
        (
            store
                .import_objects(
                    imported.id,
                    std::slice::from_ref(&fresh),
                    &[single_event("absent@norelly.test", paris(day, 8, 0))],
                )
                .await,
            CalendarStoreError::UnknownObject,
        ),
        (
            store
                .import_objects(unknown(), std::slice::from_ref(&fresh), &[])
                .await,
            CalendarStoreError::UnknownCalendar,
        ),
    ];
    for (outcome, error) in refused {
        assert_eq!(outcome, Err(error));
    }
    assert_eq!(
        store.object(imported.id, fresh.uid()).await?,
        None,
        "import refusé sans effet"
    );
    let counts: Vec<usize> = store
        .calendars()
        .await?
        .iter()
        .map(|summary| summary.objects)
        .collect();
    assert_eq!(counts, vec![1, 4]);

    // Lot vide : sans effet.
    store.import_objects(imported.id, &[], &[]).await?;
    Ok(())
}

/// UID des objets lus.
fn uids(entries: &[CalendarEntry]) -> Vec<String> {
    let mut uids: Vec<String> = entries.iter().map(|e| e.object.uid().to_owned()).collect();
    uids.sort();
    uids
}

/// `found` contient tous les `wanted` et aucun des `absent`.
fn check_period(found: &[CalendarEntry], wanted: &[&str], absent: &[&str], period: &str) {
    let found = uids(found);
    for uid in wanted {
        assert!(
            found.iter().any(|f| f == uid),
            "{uid} absent de la période {period} : {found:?}"
        );
    }
    for uid in absent {
        assert!(
            !found.iter().any(|f| f == uid),
            "{uid} rendu pour la période {period} : {found:?}"
        );
    }
}

/// Contrat de la lecture par période (base sans agenda au départ ;
/// `account` existe) : événements de la période, séries qui peuvent y
/// tomber, agendas masqués écartés, l'agenda de chaque objet rendu.
#[allow(clippy::too_many_lines)]
pub async fn calendar_period_contract<S>(
    store: &S,
    account: AccountId,
) -> Result<(), CalendarStoreError>
where
    S: CalendarStore + CalendarQuery,
{
    let local = store
        .create_calendar(
            &calendar("Sur cet ordinateur", CalendarOwner::ThisComputer),
            true,
        )
        .await?;
    let work = store
        .create_calendar(&calendar("Travail", CalendarOwner::Account(account)), true)
        .await?;
    let hidden = store
        .create_calendar(&calendar("Masqué", CalendarOwner::ThisComputer), false)
        .await?;
    store.set_calendar_visible(hidden.id, false).await?;

    let put = |calendar: CalendarId, object: CalendarObject| async move {
        store.create_object(calendar, &object).await
    };
    // Événement de la semaine du 9 juin 2025.
    put(
        local.id,
        single_event("juin@", paris(date(2025, 6, 11), 10, 0)),
    )
    .await?;
    // Série sans fin commencée en 2020.
    put(
        work.id,
        series(
            "hebdo@",
            paris(date(2020, 1, 6), 9, 0),
            Frequency::Weekly,
            RecurrenceEnd::Forever,
        ),
    )
    .await?;
    // Série finie le 1er mars 2025.
    put(
        local.id,
        series(
            "fini@",
            paris(date(2025, 1, 1), 8, 0),
            Frequency::Daily,
            RecurrenceEnd::Until(EventTime::Utc(wall(date(2025, 3, 1), 0, 0))),
        ),
    )
    .await?;
    // Trois semaines en mai 2025.
    put(
        local.id,
        series(
            "compte@",
            paris(date(2025, 5, 5), 9, 0),
            Frequency::Weekly,
            RecurrenceEnd::Count(3),
        ),
    )
    .await?;
    // Série de janvier dont une occurrence est déplacée en juin.
    let moved = {
        let mut master = EventInput::new("deplace@", paris(date(2025, 1, 6), 9, 0));
        master.rule = Some(rule(Frequency::Weekly, |r| {
            r.end = RecurrenceEnd::Count(2);
        }));
        let mut later = EventInput::new("deplace@", paris(date(2025, 6, 12), 14, 0));
        later.recurrence_id = Some(paris(date(2025, 1, 13), 9, 0));
        object(Some(event(master)), vec![event(later)])
    };
    put(work.id, moved).await?;
    // Journée entière et heure flottante de la semaine.
    put(
        local.id,
        object(
            Some(event(EventInput::new(
                "jour@",
                EventTime::Date(date(2025, 6, 10)),
            ))),
            vec![],
        ),
    )
    .await?;
    put(
        local.id,
        object(
            Some(event(EventInput::new(
                "flottant@",
                EventTime::Floating(wall(date(2025, 6, 13), 18, 0)),
            ))),
            vec![],
        ),
    )
    .await?;
    // Événement de 2024 répété par une date ajoutée dans la semaine.
    let repeated = {
        let mut input = EventInput::new("rdate@", paris(date(2024, 1, 1), 9, 0));
        input.rdates = vec![paris(date(2025, 6, 12), 9, 0)];
        object(Some(event(input)), vec![])
    };
    put(local.id, repeated).await?;
    // Agenda masqué.
    put(
        hidden.id,
        single_event("masque@", paris(date(2025, 6, 11), 10, 0)),
    )
    .await?;

    let week = range(utc(date(2025, 6, 9), 0), utc(date(2025, 6, 16), 0));
    let found = store.objects_in(week).await?;
    check_period(
        &found,
        &[
            "deplace@",
            "flottant@",
            "hebdo@",
            "jour@",
            "juin@",
            "rdate@",
        ],
        &["compte@", "fini@", "masque@"],
        "semaine du 9 juin 2025",
    );
    let in_calendar = |uid: &str| {
        found
            .iter()
            .find(|e| e.object.uid() == uid)
            .map(|e| e.calendar)
    };
    assert_eq!(in_calendar("hebdo@"), Some(work.id));
    assert_eq!(in_calendar("juin@"), Some(local.id));
    assert_eq!(
        found
            .iter()
            .find(|e| e.object.uid() == "deplace@")
            .map(|e| e.object.overrides().len()),
        Some(1),
        "série rendue avec ses occurrences modifiées"
    );
    assert_eq!(found.len(), uids(&found).len(), "objet rendu deux fois");

    // Février 2025 : la série finie et la série sans fin.
    let february = range(utc(date(2025, 2, 10), 0), utc(date(2025, 2, 17), 0));
    check_period(
        &store.objects_in(february).await?,
        &["fini@", "hebdo@"],
        &["compte@", "flottant@", "jour@", "juin@", "masque@"],
        "février 2025",
    );
    // Avant tout.
    let before = range(utc(date(2019, 6, 1), 0), utc(date(2019, 7, 1), 0));
    assert_eq!(store.objects_in(before).await?, vec![], "juin 2019");
    // Mois entier, puis agenda affiché de nouveau.
    let july = range(utc(date(2025, 6, 1), 0), utc(date(2025, 7, 1), 0));
    check_period(
        &store.objects_in(july).await?,
        &["hebdo@", "juin@"],
        &["masque@", "fini@"],
        "juin 2025",
    );
    store.set_calendar_visible(hidden.id, true).await?;
    check_period(
        &store.objects_in(week).await?,
        &["masque@", "juin@"],
        &[],
        "semaine du 9 juin 2025, agenda affiché",
    );
    Ok(())
}

// ---------------------------------------------------------------------
// Agenda synthétique (bancs)
// ---------------------------------------------------------------------

/// Premier jour des événements synthétiques : 1er janvier 2024.
const SYNTHETIC_FIRST_DAY: i64 = 19_723;
/// Jours couverts par les événements synthétiques (2024 à 2026).
const SYNTHETIC_DAYS: i64 = 3 * 365;
/// Premier jour des séries synthétiques : 1er janvier 2020.
const SYNTHETIC_SERIES_FIRST_DAY: i64 = 18_262;
/// Jours où commencent les séries synthétiques (2020 à 2026).
const SYNTHETIC_SERIES_DAYS: i64 = 7 * 365;

fn synthetic_day(days: i64) -> Date {
    Date::from_days_since_epoch(days).unwrap_or_else(|| panic!("jour {days}"))
}

/// Agenda synthétique, déterministe : `events` événements simples
/// répartis de 2024 à 2026 (de 7 h à 19 h à Paris, d'une demi-heure à
/// deux heures ; un sur dix en journée entière), puis `series` séries
/// commencées de 2020 à 2026 : quatre sur dix hebdomadaires sur deux jours
/// sans fin, deux quotidiennes jusqu'à une date, deux hebdomadaires d'un
/// nombre d'occurrences, une mensuelle et une annuelle sans fin ; une
/// série sur cinq a trois dates retirées et deux occurrences déplacées.
#[must_use]
pub fn synthetic_agenda(events: usize, series: usize) -> Vec<CalendarObject> {
    let mut objects = Vec::with_capacity(events + series);
    for i in 0..events {
        let n = i64::try_from(i).unwrap_or(i64::MAX);
        let day =
            synthetic_day(SYNTHETIC_FIRST_DAY + n.wrapping_mul(7_919).rem_euclid(SYNTHETIC_DAYS));
        let uid = format!("ev{i}@bench.norelly");
        let mut input = if i % 10 == 0 {
            EventInput::new(uid, EventTime::Date(day))
        } else {
            let hour = 7 + u8::try_from(n % 12).unwrap_or(0);
            let minute = 15 * u8::try_from(n % 4).unwrap_or(0);
            let mut input = EventInput::new(uid, paris(day, hour, minute));
            let seconds = 1800 * (1 + u32::try_from(n % 4).unwrap_or(0));
            input.end = Some(EventEnd::Duration(
                EventDuration::new(0, seconds).unwrap_or_else(|e| panic!("durée : {e}")),
            ));
            input
        };
        input.title = format!("Rendez-vous {i}");
        objects.push(object(Some(event(input)), vec![]));
    }
    for i in 0..series {
        let n = i64::try_from(i).unwrap_or(i64::MAX);
        let first =
            SYNTHETIC_SERIES_FIRST_DAY + n.wrapping_mul(104_729).rem_euclid(SYNTHETIC_SERIES_DAYS);
        let day = synthetic_day(first);
        let hour = 8 + u8::try_from(n % 10).unwrap_or(0);
        let uid = format!("serie{i}@bench.norelly");
        let mut input = EventInput::new(uid.clone(), paris(day, hour, 0));
        input.end = Some(EventEnd::Duration(
            EventDuration::new(0, 3600).unwrap_or_else(|e| panic!("durée : {e}")),
        ));
        input.title = format!("Série {i}");
        let weekday = day.weekday();
        let other = Weekday::ALL[(usize::from(weekday.index()) + 2) % 7];
        let (frequency, step_days) = match i % 10 {
            0..=3 => (Frequency::Weekly, 7),
            4 | 5 => (Frequency::Daily, 1),
            6 | 7 => (Frequency::Weekly, 7),
            8 => (Frequency::Monthly, 28),
            _ => (Frequency::Yearly, 365),
        };
        input.rule = Some(rule(frequency, |r| match i % 10 {
            0..=3 => {
                r.by_day = vec![WeekdayNum::every(weekday), WeekdayNum::every(other)];
            }
            4 | 5 => {
                let until = synthetic_day(first + 30 + n % 200);
                r.end = RecurrenceEnd::Until(EventTime::Utc(wall(until, 23, 0)));
            }
            6 | 7 => r.end = RecurrenceEnd::Count(10 + u32::try_from(n % 40).unwrap_or(0)),
            _ => {}
        }));
        let mut overrides = Vec::new();
        if i % 5 == 0 {
            let at = |k: i64| paris(synthetic_day(first + k * step_days), hour, 0);
            input.exdates = vec![at(1), at(2), at(3)];
            for k in [4, 5] {
                let mut moved = EventInput::new(
                    uid.clone(),
                    paris(synthetic_day(first + k * step_days), hour + 1, 0),
                );
                moved.recurrence_id = Some(at(k));
                moved.title = format!("Série {i} (déplacée)");
                overrides.push(event(moved));
            }
        }
        objects.push(object(Some(event(input)), overrides));
    }
    objects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_agenda_is_deterministic_and_valid() {
        let agenda = synthetic_agenda(200, 50);
        assert_eq!(agenda.len(), 250);
        assert_eq!(agenda, synthetic_agenda(200, 50));
        let uids: std::collections::BTreeSet<&str> =
            agenda.iter().map(CalendarObject::uid).collect();
        assert_eq!(uids.len(), 250, "UID en double");
        assert!(agenda.iter().any(|o| !o.overrides().is_empty()));
        assert!(agenda.iter().any(|o| o.span().end.is_none()));
    }

    fn accounts() -> (AccountId, AccountId) {
        let id = |n| AccountId::new(n).unwrap_or_else(|_| panic!("compte {n}"));
        (id(1), id(2))
    }

    #[tokio::test]
    async fn in_memory_calendar_store_passes_contract() -> Result<(), CalendarStoreError> {
        let (account, other) = accounts();
        calendar_store_contract(&InMemoryCalendarStore::default(), account, other).await
    }

    #[tokio::test]
    async fn in_memory_calendar_import_passes_contract() -> Result<(), CalendarStoreError> {
        calendar_import_contract(&InMemoryCalendarStore::default()).await
    }

    #[tokio::test]
    async fn in_memory_calendar_period_passes_contract() -> Result<(), CalendarStoreError> {
        calendar_period_contract(&InMemoryCalendarStore::default(), accounts().0).await
    }
}
