//! Import d'un fichier d'agenda : lecture puis plan d'import sans panique ;
//! le plan respecte les bornes (au plus un objet écrit par objet lu, aucun
//! `UID` écrit deux fois, aucune marque propre au poste), et le même
//! fichier réimporté dans l'agenda obtenu n'ajoute ni ne met à jour rien.
#![no_main]

use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use norelly_calendar::ICalendarCodec;
use norelly_domain::calendar::import::{ImportSource, count_calendar_import, plan_calendar_import};
use norelly_domain::ports::CalendarCodec;

fuzz_target!(|bytes: &[u8]| {
    let Ok(decoded) = ICalendarCodec.decode(bytes) else {
        return;
    };
    let Ok(plan) = plan_calendar_import(&decoded, &[], ImportSource::File) else {
        return;
    };
    assert!(plan.replace.is_empty(), "mise à jour dans un agenda vide");
    let counts = plan.counts();
    assert_eq!(counts.added + counts.ignored, decoded.objects.len());
    let mut uids = HashSet::new();
    for object in &plan.create {
        assert!(uids.insert(object.uid()), "UID écrit deux fois");
        for event in object.master().into_iter().chain(object.overrides()) {
            assert!(event.input().mail_link.is_none(), "lien vers un mail");
            assert!(event.input().invitation.is_none(), "invitation reçue");
        }
    }
    let again = plan_calendar_import(&decoded, &plan.create, ImportSource::File).expect("réimport");
    assert!(
        again.is_noop(),
        "réimport du même fichier : {:?}",
        again.counts()
    );
    // Le bilan de l'aperçu, calculé sans construire les objets, est
    // celui du plan.
    let known: Vec<_> = plan.create.iter().collect();
    let summary = count_calendar_import(&decoded, &known, ImportSource::File).expect("bilan");
    assert_eq!(summary.counts, again.counts(), "bilan différent du plan");
});
