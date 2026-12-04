//! Abonnements aux agendas publiés par lien : suite de contrat du
//! stockage ([`CalendarSubscriptionStore`], jouée contre le faux en
//! mémoire et contre SQLite), faux client de flux ([`FakeFeedFetcher`],
//! sur le modèle du faux serveur [`crate::feed_server`]) et suite de
//! contrat de la récupération ([`CalendarFeedFetcher`], jouée contre le
//! faux et contre le client HTTPS réel).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use norelly_domain::calendar::agenda::{Calendar, CalendarId, CalendarName, CalendarOwner};
use norelly_domain::calendar::subscription::{
    FeedFailure, FeedUrl, FeedValidators, MAX_FEED_REDIRECTS, Subscription,
};
use norelly_domain::calendar::time::{Date, Instant};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::{
    CalendarFeedFetcher, CalendarQuery, CalendarStore, CalendarStoreError,
    CalendarSubscriptionStore, FeedError, FeedFetch,
};

use crate::calendar_store_contracts::{paris, single_event};
use crate::feed_server::{FeedAnswer, FeedModel};

// ---------------------------------------------------------------------
// Faux client de flux
// ---------------------------------------------------------------------

/// Faux client de flux : lit les flux de [`FeedModel`] comme le ferait le
/// client HTTPS (validateurs, redirections bornées), ou rend un échec
/// imposé ([`Self::fail_next`]). Toute origine est acceptée : seuls le
/// chemin et la requête désignent le flux.
#[derive(Debug, Clone, Default)]
pub struct FakeFeedFetcher {
    model: Arc<Mutex<FeedModel>>,
    failures: Arc<Mutex<VecDeque<FeedError>>>,
    fetched: Arc<Mutex<Vec<(String, FeedValidators)>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Chemin et requête d'une adresse complète.
fn target_of(url: &FeedUrl) -> String {
    let full = url.expose();
    let origin = url.origin().to_string();
    let full = full.expose();
    full.strip_prefix(&origin).unwrap_or(full).to_owned()
}

impl FakeFeedFetcher {
    #[must_use]
    pub fn new(model: Arc<Mutex<FeedModel>>) -> Self {
        Self {
            model,
            ..Self::default()
        }
    }

    /// Flux publiés.
    #[must_use]
    pub fn model(&self) -> Arc<Mutex<FeedModel>> {
        Arc::clone(&self.model)
    }

    /// La prochaine récupération échoue avec `error`.
    pub fn fail_next(&self, error: FeedError) {
        lock(&self.failures).push_back(error);
    }

    /// Récupérations demandées : chemin et requête, validateurs envoyés.
    #[must_use]
    pub fn fetched(&self) -> Vec<(String, FeedValidators)> {
        lock(&self.fetched).clone()
    }
}

impl CalendarFeedFetcher for FakeFeedFetcher {
    async fn fetch(
        &self,
        url: &FeedUrl,
        validators: &FeedValidators,
    ) -> Result<FeedFetch, FeedError> {
        lock(&self.fetched).push((target_of(url), validators.clone()));
        if let Some(error) = lock(&self.failures).pop_front() {
            return Err(error);
        }
        let first = url;
        let mut url = url.clone();
        let mut followed = 0;
        loop {
            let sent = validators.toward(first, &url);
            let answer =
                lock(&self.model).answer(&target_of(&url), sent.etag(), sent.last_modified());
            match answer {
                FeedAnswer::NotFound => return Err(FeedError::NotFound),
                FeedAnswer::NotModified => return Ok(FeedFetch::NotModified),
                FeedAnswer::Feed(feed) => {
                    return Ok(FeedFetch::Fetched {
                        body: feed.body,
                        validators: FeedValidators::new(
                            feed.etag.as_deref(),
                            feed.last_modified.as_deref(),
                        ),
                    });
                }
                FeedAnswer::Redirect(location) => {
                    url = url
                        .redirect(&location, followed)
                        .ok_or(FeedError::Redirect)?;
                    followed += 1;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Données d'essai
// ---------------------------------------------------------------------

/// Adresse de flux valide.
#[must_use]
pub fn feed_url(raw: &str) -> FeedUrl {
    FeedUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

/// Flux iCalendar d'un événement par `UID` (journée entière, le 2 juin
/// 2025), titré `Événement <uid>`.
#[must_use]
pub fn sample_feed(uids: &[&str]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//Flux//FR\r\n");
    for uid in uids {
        out.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20250101T000000Z\r\nDTSTART;VALUE=DATE:20250602\r\nSUMMARY:Événement {uid}\r\nEND:VEVENT\r\n"
        ));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

fn calendar(raw: &str) -> Calendar {
    Calendar {
        name: CalendarName::new(raw).unwrap_or_else(|e| panic!("nom : {e}")),
        color: LabelColor::new(0x13, 0x8d, 0x90),
        visible: true,
        owner: CalendarOwner::ThisComputer,
    }
}

fn at(seconds: i64) -> Instant {
    Instant::saturating_from_unix_seconds(1_748_851_200 + seconds)
}

fn june(day: u8) -> Date {
    Date::new(2025, 6, day).unwrap_or_else(|e| panic!("{e}"))
}

fn subscription_of(subscriptions: &[Subscription], id: CalendarId) -> Subscription {
    subscriptions
        .iter()
        .find(|s| s.calendar == id)
        .cloned()
        .unwrap_or_else(|| panic!("abonnement {id:?} absent"))
}

// ---------------------------------------------------------------------
// Contrats
// ---------------------------------------------------------------------

/// Contrat du stockage des abonnements (base sans agenda au départ).
#[allow(clippy::too_many_lines)]
pub async fn calendar_subscription_contract<S>(store: &S) -> Result<(), CalendarStoreError>
where
    S: CalendarStore + CalendarQuery + CalendarSubscriptionStore,
{
    assert_eq!(
        store.subscriptions().await?,
        vec![],
        "abonnements au départ"
    );
    let local = store.create_calendar(&calendar("Perso"), false).await?;
    let url = feed_url("https://example.org/feries.ics?token=s3cr3t");
    assert!(!store.is_subscribed_to(&url).await?);
    let (holidays, holidays_link) = store.create_subscription(&calendar("Fériés"), &url).await?;
    assert!(!holidays.primary);
    assert_eq!(holidays.calendar, calendar("Fériés"));
    assert_eq!(
        store.subscriptions().await?,
        vec![Subscription::new(
            holidays.id,
            holidays_link,
            url.origin().clone()
        )],
        "abonnement jamais rafraîchi"
    );

    // Une adresse ne s'abonne qu'une fois, quelle que soit son écriture ;
    // le refus ne crée rien.
    let same = feed_url("webcal://EXAMPLE.org/feries.ics?token=s3cr3t#x");
    assert!(store.is_subscribed_to(&same).await?);
    assert!(
        !store
            .is_subscribed_to(&feed_url("https://example.org/feries.ics?token=autre"))
            .await?
    );
    let before = store.calendars().await?.len();
    assert_eq!(
        store.create_subscription(&calendar("Doublon"), &same).await,
        Err(CalendarStoreError::AlreadySubscribed)
    );
    assert_eq!(store.calendars().await?.len(), before, "doublon créé");
    assert_eq!(store.forgotten_feed_links().await?, vec![]);
    let listed = store.calendars().await?;
    assert!(
        listed.iter().any(|c| c.stored == holidays),
        "agenda abonné listé"
    );

    // Lecture seule : aucune écriture d'objet hors du rafraîchissement.
    let a = single_event("a@feed", paris(june(2), 10, 0));
    assert_eq!(
        store.create_object(holidays.id, &a).await,
        Err(CalendarStoreError::ReadOnlyCalendar)
    );
    assert_eq!(
        store
            .import_objects(holidays.id, std::slice::from_ref(&a), &[])
            .await,
        Err(CalendarStoreError::ReadOnlyCalendar),
        "import dans un agenda abonné"
    );

    // Premier flux.
    let b = single_event("b@feed", paris(june(3), 10, 0));
    let v1 = FeedValidators::new(Some("\"1\""), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    store
        .replace_feed(holidays.id, &[a.clone(), b.clone()], &v1, at(10))
        .await?;
    assert_eq!(store.object(holidays.id, "a@feed").await?, Some(a.clone()));
    assert_eq!(store.object(holidays.id, "b@feed").await?, Some(b.clone()));
    let mut expected = Subscription::new(holidays.id, holidays_link, url.origin().clone());
    expected.validators = v1.clone();
    expected.last_attempt = Some(at(10));
    expected.last_success = Some(at(10));
    assert_eq!(
        subscription_of(&store.subscriptions().await?, holidays.id),
        expected
    );

    assert_eq!(
        store.replace_object(holidays.id, &a).await,
        Err(CalendarStoreError::ReadOnlyCalendar)
    );
    assert_eq!(
        store.delete_object(holidays.id, "a@feed").await,
        Err(CalendarStoreError::ReadOnlyCalendar)
    );
    assert_eq!(store.object(holidays.id, "a@feed").await?, Some(a.clone()));

    // Rafraîchi : modifié, disparu, nouveau.
    let moved = single_event("a@feed", paris(june(4), 9, 0));
    let c = single_event("c@feed", paris(june(5), 9, 0));
    let v2 = FeedValidators::new(Some("\"2\""), None);
    store
        .replace_feed(holidays.id, &[moved.clone(), c.clone()], &v2, at(20))
        .await?;
    assert_eq!(
        store.object(holidays.id, "a@feed").await?,
        Some(moved.clone())
    );
    assert_eq!(store.object(holidays.id, "b@feed").await?, None, "disparu");
    assert_eq!(store.object(holidays.id, "c@feed").await?, Some(c.clone()));
    let count = |listed: Vec<norelly_domain::ports::CalendarSummary>| {
        listed
            .into_iter()
            .find(|s| s.stored.id == holidays.id)
            .map(|s| s.objects)
    };
    assert_eq!(count(store.calendars().await?), Some(2));

    // Un échec garde la dernière version et ses validateurs.
    store
        .record_feed_failure(holidays.id, FeedFailure::Unreachable, at(30))
        .await?;
    expected.validators = v2.clone();
    expected.last_attempt = Some(at(30));
    expected.last_success = Some(at(20));
    expected.failure = Some(FeedFailure::Unreachable);
    assert_eq!(
        subscription_of(&store.subscriptions().await?, holidays.id),
        expected
    );
    assert_eq!(count(store.calendars().await?), Some(2));

    // Inchangé : succès, échec effacé.
    store.record_feed_unchanged(holidays.id, at(40)).await?;
    expected.last_attempt = Some(at(40));
    expected.last_success = Some(at(40));
    expected.failure = None;
    assert_eq!(
        subscription_of(&store.subscriptions().await?, holidays.id),
        expected
    );

    // Un flux vide vide l'agenda.
    store
        .replace_feed(holidays.id, &[], &FeedValidators::default(), at(50))
        .await?;
    assert_eq!(count(store.calendars().await?), Some(0));
    store
        .replace_feed(holidays.id, &[moved, c], &v2, at(60))
        .await?;

    // Un agenda ordinaire n'est pas un abonnement, et reste modifiable.
    assert_eq!(
        store.replace_feed(local.id, &[], &v1, at(70)).await,
        Err(CalendarStoreError::NotSubscribed)
    );
    assert_eq!(
        store.record_feed_unchanged(local.id, at(70)).await,
        Err(CalendarStoreError::NotSubscribed)
    );
    assert_eq!(
        store
            .record_feed_failure(local.id, FeedFailure::Timeout, at(70))
            .await,
        Err(CalendarStoreError::NotSubscribed)
    );
    let unknown = CalendarId::new(i64::MAX).unwrap_or_else(|| panic!("identifiant"));
    assert_eq!(
        store.replace_feed(unknown, &[], &v1, at(70)).await,
        Err(CalendarStoreError::NotSubscribed)
    );
    store.create_object(local.id, &b).await?;
    assert!(store.delete_object(local.id, "b@feed").await?);

    // Se désabonner : l'agenda, ses événements et l'abonnement partent ;
    // son lien reste à effacer du trousseau jusqu'à ce que ce soit fait.
    let (second, second_link) = store
        .create_subscription(
            &calendar("Matchs"),
            &feed_url("webcal://example.org/matchs.ics"),
        )
        .await?;
    assert_ne!(second_link, holidays_link);
    assert_eq!(store.delete_calendar(holidays.id).await?, 2);
    assert_eq!(
        store.subscriptions().await?,
        vec![Subscription::new(
            second.id,
            second_link,
            feed_url("https://example.org/matchs.ics").origin().clone()
        )]
    );
    assert_eq!(store.object(holidays.id, "a@feed").await?, None);
    assert!(!store.is_subscribed_to(&url).await?, "adresse libérée");
    assert_eq!(store.forgotten_feed_links().await?, vec![holidays_link]);
    // Un agenda ordinaire supprimé n'a pas de lien.
    store.delete_calendar(local.id).await?;
    assert_eq!(store.forgotten_feed_links().await?, vec![holidays_link]);
    store.feed_link_forgotten(holidays_link).await?;
    assert_eq!(store.forgotten_feed_links().await?, vec![]);
    store.feed_link_forgotten(holidays_link).await?;

    // Un nouvel abonnement a un lien que n'a jamais porté aucun autre, même
    // si son agenda reprend l'identifiant d'un agenda supprimé ; il ne
    // retire pas de la liste le lien d'un abonnement supprimé.
    assert_eq!(store.delete_calendar(second.id).await?, 0);
    let (again, again_link) = store.create_subscription(&calendar("Fériés"), &url).await?;
    assert!(
        again_link != holidays_link && again_link != second_link,
        "lien repris"
    );
    assert_eq!(store.forgotten_feed_links().await?, vec![second_link]);
    assert_eq!(
        subscription_of(&store.subscriptions().await?, again.id).link,
        again_link
    );
    Ok(())
}

/// Contrat de la récupération des flux : `model` est servi à l'origine
/// `origin` (`https://hôte:port`) ; aucun flux publié au départ.
pub async fn calendar_feed_fetcher_contract<F: CalendarFeedFetcher>(
    fetcher: &F,
    model: &Arc<Mutex<FeedModel>>,
    origin: &str,
) -> Result<(), FeedError> {
    let url = |target: &str| feed_url(&format!("{origin}{target}"));
    let none = FeedValidators::default();
    let date = "Wed, 21 Oct 2015 07:28:00 GMT";
    let first = sample_feed(&["a"]);
    lock(model).publish("/f.ics?token=s3cr3t", &first, Some("\"v1\""), Some(date));

    // Premier essai : le flux, ses validateurs ; la requête désigne le flux.
    let fetched = fetcher.fetch(&url("/f.ics?token=s3cr3t"), &none).await?;
    let v1 = FeedValidators::new(Some("\"v1\""), Some(date));
    assert_eq!(
        fetched,
        FeedFetch::Fetched {
            body: first.clone().into_bytes(),
            validators: v1.clone()
        }
    );
    assert_eq!(
        fetcher.fetch(&url("/f.ics?token=faux"), &none).await,
        Err(FeedError::NotFound),
        "jeton différent : autre flux"
    );

    // Inchangé : 304 sur l'ETag, puis sur la date seule.
    assert_eq!(
        fetcher.fetch(&url("/f.ics?token=s3cr3t"), &v1).await?,
        FeedFetch::NotModified
    );
    lock(model).publish("/dated.ics", &first, None, Some(date));
    assert_eq!(
        fetcher
            .fetch(&url("/dated.ics"), &FeedValidators::new(None, Some(date)))
            .await?,
        FeedFetch::NotModified
    );

    // Changé : la nouvelle version.
    let second = sample_feed(&["a", "b"]);
    lock(model).publish("/f.ics?token=s3cr3t", &second, Some("\"v2\""), None);
    assert_eq!(
        fetcher.fetch(&url("/f.ics?token=s3cr3t"), &v1).await?,
        FeedFetch::Fetched {
            body: second.clone().into_bytes(),
            validators: FeedValidators::new(Some("\"v2\""), None)
        }
    );

    // Redirections suivies, bornées.
    lock(model).redirect("/ancien.ics", "/f.ics?token=s3cr3t");
    assert!(matches!(
        fetcher.fetch(&url("/ancien.ics"), &none).await?,
        FeedFetch::Fetched { .. }
    ));
    for hop in 0..=MAX_FEED_REDIRECTS {
        lock(model).redirect(
            &format!("/boucle{hop}.ics"),
            &format!("/boucle{}.ics", hop + 1),
        );
    }
    assert_eq!(
        fetcher.fetch(&url("/boucle0.ics"), &none).await,
        Err(FeedError::Redirect)
    );
    lock(model).redirect("/clair.ics", "http://example.org/f.ics");
    assert_eq!(
        fetcher.fetch(&url("/clair.ics"), &none).await,
        Err(FeedError::Redirect)
    );

    // Retiré : introuvable.
    lock(model).unpublish("/f.ics?token=s3cr3t");
    assert_eq!(
        fetcher.fetch(&url("/f.ics?token=s3cr3t"), &v1).await,
        Err(FeedError::NotFound)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar_store_contracts::InMemoryCalendarStore;

    #[tokio::test]
    async fn in_memory_store_passes_contract() -> Result<(), CalendarStoreError> {
        calendar_subscription_contract(&InMemoryCalendarStore::default()).await
    }

    #[tokio::test]
    async fn fake_fetcher_passes_contract() -> Result<(), FeedError> {
        let fetcher = FakeFeedFetcher::default();
        calendar_feed_fetcher_contract(&fetcher, &fetcher.model(), "https://example.org").await
    }

    #[tokio::test]
    async fn the_fake_fetcher_records_requests_and_fails_on_demand() {
        let fetcher = FakeFeedFetcher::default();
        fetcher.fail_next(FeedError::Timeout);
        let url = feed_url("https://example.org/x.ics?t=1");
        let v = FeedValidators::new(Some("\"e\""), None);
        assert_eq!(fetcher.fetch(&url, &v).await, Err(FeedError::Timeout));
        assert_eq!(fetcher.fetch(&url, &v).await, Err(FeedError::NotFound));
        assert_eq!(
            fetcher.fetched(),
            vec![
                ("/x.ics?t=1".to_owned(), v.clone()),
                ("/x.ics?t=1".to_owned(), v)
            ]
        );
    }
}
