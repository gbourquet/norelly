#![allow(clippy::unwrap_used)]

use super::*;
use crate::calendar::event::tests::{ZoneTable, day};
use crate::calendar::event::{Event, EventInput, EventTime};

fn url(raw: &str) -> FeedUrl {
    FeedUrl::parse(raw).unwrap_or_else(|e| panic!("{raw} : {e}"))
}

fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(1_748_851_200 + seconds).unwrap()
}

fn calendar() -> CalendarId {
    CalendarId::new(4).unwrap()
}

#[test]
fn webcal_devient_https() {
    assert_eq!(
        url("webcal://example.org/feed.ics").expose(),
        "https://example.org/feed.ics"
    );
    assert_eq!(
        url("WEBCALS://example.org/feed.ics").expose(),
        "https://example.org/feed.ics"
    );
    assert_eq!(
        url("https://example.org:8443/a/b.ics").expose(),
        "https://example.org:8443/a/b.ics"
    );
    // Sans schéma : HTTPS ; sans chemin : la racine.
    assert_eq!(url("  example.org ").expose(), "https://example.org/");
    // Port 443 implicite.
    assert_eq!(
        url("https://example.org:443/x").expose(),
        "https://example.org/x"
    );
}

#[test]
fn la_requete_est_gardee_le_fragment_retire() {
    let feed = url(
        "webcal://calendar.example.com/ical/abc%40group/private-123/basic.ics?token=s3cr3t&lang=fr#top",
    );
    assert_eq!(
        feed.expose(),
        "https://calendar.example.com/ical/abc%40group/private-123/basic.ics?token=s3cr3t&lang=fr"
    );
    // Espace et caractères hors ASCII encodés ; requête vide : absente.
    assert_eq!(
        url("https://example.org/f.ics?q=été 1").expose(),
        "https://example.org/f.ics?q=%C3%A9t%C3%A9%201"
    );
    assert_eq!(
        url("https://example.org/f.ics?").expose(),
        "https://example.org/f.ics"
    );
}

#[test]
fn adresses_refusees() {
    assert_eq!(FeedUrl::parse("   "), Err(FeedUrlError::Empty));
    assert_eq!(
        FeedUrl::parse("http://example.org/f.ics"),
        Err(FeedUrlError::NotHttps)
    );
    assert_eq!(
        FeedUrl::parse("ftp://example.org/f.ics"),
        Err(FeedUrlError::NotHttps)
    );
    assert_eq!(
        FeedUrl::parse("https://moi:secret@example.org/f.ics"),
        Err(FeedUrlError::UserInfo)
    );
    assert_eq!(
        FeedUrl::parse("https:///f.ics"),
        Err(FeedUrlError::InvalidHost)
    );
    assert_eq!(
        FeedUrl::parse("https://exa mple.org/f.ics"),
        Err(FeedUrlError::InvalidHost)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org:0/f.ics"),
        Err(FeedUrlError::InvalidPort)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org/../etc"),
        Err(FeedUrlError::InvalidPath)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org/f.ics?a=\u{7}"),
        Err(FeedUrlError::InvalidQuery)
    );
    assert_eq!(
        FeedUrl::parse("https://example.org/f.ics?a=%zz"),
        Err(FeedUrlError::InvalidQuery)
    );
    assert_eq!(
        FeedUrl::parse(&format!(
            "https://example.org/{}",
            "a".repeat(MAX_FEED_URL_CHARS)
        )),
        Err(FeedUrlError::TooLong)
    );
}

#[test]
fn le_jeton_ne_sort_jamais_du_debug() {
    let feed = url("https://example.org:8443/private-s3cr3t/basic.ics?token=s3cr3t");
    let shown = format!("{feed:?}");
    assert!(!shown.contains("s3cr3t"), "{shown}");
    assert!(shown.contains("example.org:8443"), "{shown}");
    assert_eq!(feed.origin(), "https://example.org:8443");
    assert_eq!(feed.host().as_str(), "example.org");
    assert_eq!(feed.port(), 8443);
}

#[test]
fn redirections_en_https_seulement_et_limitees() {
    let feed = url("https://example.org/cal/feed.ics?t=1");
    assert_eq!(
        feed.redirect("https://cdn.example.net/x.ics?t=2", 0)
            .map(|u| u.expose()),
        Some("https://cdn.example.net/x.ics?t=2".to_owned())
    );
    assert_eq!(
        feed.redirect("/autre.ics", 0).map(|u| u.expose()),
        Some("https://example.org/autre.ics".to_owned())
    );
    assert_eq!(
        feed.redirect("voisin.ics?x=1", 0).map(|u| u.expose()),
        Some("https://example.org/cal/voisin.ics?x=1".to_owned())
    );
    assert_eq!(
        feed.redirect("//cdn.example.net/y.ics", 0)
            .map(|u| u.expose()),
        Some("https://cdn.example.net/y.ics".to_owned())
    );
    // Jamais en clair, ni vers un autre schéma, ni au-delà de la limite.
    assert_eq!(feed.redirect("http://example.org/x.ics", 0), None);
    assert_eq!(feed.redirect("webcal://example.org/x.ics", 0), None);
    assert_eq!(feed.redirect("", 0), None);
    assert_eq!(feed.redirect("/x.ics", MAX_FEED_REDIRECTS), None);
    assert!(feed.redirect("/x.ics", MAX_FEED_REDIRECTS - 1).is_some());
}

#[test]
fn validateurs_bornes_et_visibles() {
    let v = FeedValidators::new(Some(" \"abc\" "), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    assert_eq!(v.etag(), Some("\"abc\""));
    assert_eq!(v.last_modified(), Some("Wed, 21 Oct 2015 07:28:00 GMT"));
    // Vide, trop long, ou avec un caractère de contrôle : écarté.
    let v = FeedValidators::new(Some("a\r\nX-Injecte: 1"), Some(""));
    assert_eq!(v, FeedValidators::default());
    let long = "a".repeat(MAX_FEED_VALIDATOR_CHARS + 1);
    assert_eq!(FeedValidators::new(Some(&long), None).etag(), None);
    // Une ETag ne contient pas d'espace.
    assert_eq!(FeedValidators::new(Some("a b"), None).etag(), None);
}

#[test]
fn codes_des_echecs_stables() {
    for failure in FeedFailure::ALL {
        assert_eq!(FeedFailure::from_code(failure.code()), Some(failure));
    }
    assert_eq!(FeedFailure::from_code("inconnu"), None);
    assert_eq!(FeedFailure::NotICalendar.code(), "not_icalendar");
}

#[test]
fn echeance_du_rafraichissement() {
    let mut s = Subscription::new(calendar(), url("https://example.org/f.ics"));
    // Jamais essayé : tout de suite.
    assert_eq!(s.next_refresh(), None);
    assert!(s.refresh_due(at(0)));
    // Réussi : quatre heures après.
    s.last_attempt = Some(at(0));
    s.last_success = Some(at(0));
    assert_eq!(s.next_refresh(), Some(at(REFRESH_INTERVAL_SECONDS)));
    assert!(!s.refresh_due(at(REFRESH_INTERVAL_SECONDS - 1)));
    assert!(s.refresh_due(at(REFRESH_INTERVAL_SECONDS)));
    // Échoué : réessayé plus tôt.
    s.failure = Some(FeedFailure::Unreachable);
    assert_eq!(s.next_refresh(), Some(at(RETRY_INTERVAL_SECONDS)));
    assert!(!s.refresh_due(at(RETRY_INTERVAL_SECONDS - 1)));
    assert!(s.refresh_due(at(RETRY_INTERVAL_SECONDS)));
    // Horloge reculée avant le dernier essai : dû.
    assert!(s.refresh_due(at(-60)));
}

#[test]
fn prochain_reveil_du_rafraichissement() {
    assert_eq!(next_refresh_at(&[], at(0)), None);
    let mut done = Subscription::new(calendar(), url("https://example.org/a.ics"));
    done.last_attempt = Some(at(0));
    assert_eq!(
        next_refresh_at(std::slice::from_ref(&done), at(10)),
        Some(at(REFRESH_INTERVAL_SECONDS))
    );
    let mut failed = done.clone();
    failed.failure = Some(FeedFailure::Timeout);
    assert_eq!(
        next_refresh_at(&[done.clone(), failed], at(10)),
        Some(at(RETRY_INTERVAL_SECONDS))
    );
    // Un abonnement dû : maintenant.
    let fresh = Subscription::new(calendar(), url("https://example.org/b.ics"));
    assert_eq!(next_refresh_at(&[done, fresh], at(10)), Some(at(10)));
}

#[test]
fn une_adresse_ne_s_abonne_qu_une_fois() {
    let existing = [Subscription::new(
        calendar(),
        url("https://example.org/f.ics?t=1"),
    )];
    assert_eq!(
        check_not_subscribed(&url("webcal://example.org/f.ics?t=1"), &existing),
        Err(SubscriptionError::AlreadySubscribed)
    );
    assert_eq!(
        check_not_subscribed(&url("https://example.org/f.ics?t=2"), &existing),
        Ok(())
    );
}

#[test]
fn nom_saisi_ou_nom_d_hote() {
    let feed = url("webcal://calendrier.example.org/f.ics");
    assert_eq!(
        subscription_name("  Fériés ", &feed).unwrap().as_str(),
        "Fériés"
    );
    assert_eq!(
        subscription_name("", &feed).unwrap().as_str(),
        "calendrier.example.org"
    );
    assert_eq!(
        subscription_name("a\nb", &feed),
        Err(CalendarError::InvalidCharacter)
    );
}

fn object(uid: &str, title: &str) -> CalendarObject {
    let mut input = EventInput::new(uid, EventTime::Date(day(2025, 6, 2)));
    input.title = title.to_owned();
    CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap()
}

#[test]
fn un_objet_par_uid_dans_un_flux() {
    let decoded = DecodedCalendar {
        method: None,
        objects: vec![
            object("a", "premier"),
            object("b", "b"),
            object("a", "doublon"),
        ],
        skipped: 0,
    };
    let kept = feed_objects(decoded);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].uid(), "a");
    assert_eq!(
        kept[0].master().map(|e| e.input().title.as_str()),
        Some("premier")
    );
}

#[test]
fn un_flux_illisible_garde_sa_cause() {
    assert_eq!(
        FeedFailure::from(CalendarCodecError::NotICalendar),
        FeedFailure::NotICalendar
    );
    assert_eq!(
        FeedFailure::from(CalendarCodecError::TooManyEvents),
        FeedFailure::TooManyEvents
    );
    assert_eq!(
        FeedFailure::from(CalendarCodecError::TooLarge),
        FeedFailure::TooLarge
    );
}

#[test]
fn un_agenda_abonne_est_en_lecture_seule() {
    let other = CalendarId::new(9).unwrap();
    let subscriptions = [Subscription::new(
        calendar(),
        url("https://example.org/f.ics"),
    )];
    assert!(is_read_only(calendar(), &subscriptions));
    assert!(!is_read_only(other, &subscriptions));
    assert!(!is_read_only(calendar(), &[]));
}

#[test]
fn un_lien_dans_la_requete_n_est_pas_un_schema() {
    assert_eq!(
        url("example.org/f.ics?retour=https://autre.example/").expose(),
        "https://example.org/f.ics?retour=https://autre.example/"
    );
    let feed = url("https://example.org/cal/f.ics");
    assert_eq!(
        feed.redirect("/g.ics?retour=http://autre.example/", 0)
            .map(|u| u.expose()),
        Some("https://example.org/g.ics?retour=http://autre.example/".to_owned())
    );
}
