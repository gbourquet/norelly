//! Lien d'un agenda publié (saisi par l'utilisateur) et cible d'une
//! redirection (`Location` reçu d'un serveur hostile) : analyse sans
//! panique ; une adresse acceptée est toujours en HTTPS, sans
//! identifiants ni fragment, se relit à l'identique et ne montre jamais
//! son chemin ni sa requête dans son `Debug` ; son origine (seule gardée
//! en base) se relit à l'identique.
#![no_main]

use libfuzzer_sys::fuzz_target;
use norelly_domain::calendar::subscription::{FeedOrigin, FeedUrl, MAX_FEED_REDIRECTS};

fn check(url: &FeedUrl) {
    let secret = url.expose();
    let full = secret.expose();
    assert!(full.starts_with("https://"), "{url:?}");
    assert!(!full.contains('#'), "{url:?}");
    let reread = FeedUrl::parse(full).unwrap_or_else(|e| panic!("{url:?} relu : {e}"));
    assert_eq!(&reread, url);
    let shown = format!("{url:?}");
    assert!(
        shown.starts_with(&format!("FeedUrl({}", url.origin())),
        "{shown}"
    );
    assert_eq!(
        FeedOrigin::parse(&url.origin().to_string()).as_ref(),
        Some(url.origin())
    );
}

fuzz_target!(|input: &str| {
    let (link, location) = input.split_once('\n').unwrap_or((input, ""));
    if let Ok(url) = FeedUrl::parse(link) {
        check(&url);
        for followed in 0..=MAX_FEED_REDIRECTS {
            if let Some(target) = url.redirect(location, followed) {
                assert!(followed < MAX_FEED_REDIRECTS);
                check(&target);
            }
        }
    }
});
