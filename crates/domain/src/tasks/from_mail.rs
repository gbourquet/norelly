//! Tâche créée depuis un mail : préremplissage de la fiche (titre, notes
//! citant l'expéditeur et la date) et lien vers le mail d'origine.
//!
//! Mêmes règles que pour un événement créé depuis un mail
//! ([`crate::calendar::mail_link`]) : le titre est le sujet sans ses
//! préfixes, les notes citent le début du texte après l'attribution
//! (« De … le … : », construite par l'interface dans la langue de
//! l'utilisateur), le lien désigne le mail par son compte et son
//! `Message-ID`. Aucune date ni action n'est lue dans le texte.

use crate::calendar::mail_link::{MailLink, MailOrigin, prefill_from_mail};

/// Préremplissage de la fiche d'une tâche créée depuis un mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailTaskPrefill {
    pub title: String,
    pub notes: String,
    /// Absent si le mail n'a pas de `Message-ID` valide.
    pub link: Option<MailLink>,
}

/// Préremplissage d'après le mail `origin`, précédé de `attribution`.
#[must_use]
pub fn prefill_task_from_mail(origin: &MailOrigin<'_>, attribution: &str) -> MailTaskPrefill {
    let prefill = prefill_from_mail(origin, attribution);
    MailTaskPrefill {
        title: prefill.title,
        notes: prefill.description,
        link: prefill.link,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::account::AccountId;
    use crate::calendar::event::tests::ZoneTable;
    use crate::tasks::edit::{TaskDraft, new_task};

    fn account() -> AccountId {
        AccountId::new(3).unwrap()
    }

    fn origin<'a>(subject: &'a str, body: &'a str) -> MailOrigin<'a> {
        MailOrigin {
            account: account(),
            subject,
            message_id: Some("<abc.123@example.org>"),
            body,
        }
    }

    #[test]
    fn titre_du_sujet_et_notes_citant_l_expediteur_et_la_date() {
        let prefill = prefill_task_from_mail(
            &origin(
                "Re: TR: Rapport annuel",
                "Bonjour,\r\n\r\nPeux-tu relire ?\r\n",
            ),
            "De Alice, le 2 juin 2025 :",
        );
        assert_eq!(prefill.title, "Rapport annuel");
        assert_eq!(
            prefill.notes,
            "De Alice, le 2 juin 2025 :\n> Bonjour,\n>\n> Peux-tu relire ?"
        );
        assert_eq!(
            prefill.link,
            Some(MailLink::new(account(), "abc.123@example.org").unwrap())
        );
        // Texte indisponible : l'attribution seule.
        assert_eq!(
            prefill_task_from_mail(&origin("x", ""), "De Alice :").notes,
            "De Alice :"
        );
    }

    #[test]
    fn sans_message_id_valide_pas_de_lien() {
        let mut none = origin("x", "");
        none.message_id = None;
        assert_eq!(prefill_task_from_mail(&none, "").link, None);
        none.message_id = Some("pas valide");
        assert_eq!(prefill_task_from_mail(&none, "").link, None);
    }

    #[test]
    fn mail_piege_prerempli_accepte_a_la_creation() {
        let prefill = prefill_task_from_mail(
            &origin("Fwd: Facture \u{202E}fdp.exe", "payez\u{200B} ici"),
            "De \u{202E}ecilA :",
        );
        assert_eq!(prefill.title, "Facture fdp.exe");
        assert_eq!(prefill.notes, "De ecilA :\n> payez ici");
        let mut draft = TaskDraft::new(prefill.title);
        draft.notes = prefill.notes;
        draft.mail = prefill.link;
        assert!(new_task("u1", draft, &ZoneTable).is_ok());
    }
}
