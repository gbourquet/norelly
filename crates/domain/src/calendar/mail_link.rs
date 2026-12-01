//! Événement créé depuis un mail (ADR-018) : préremplissage du dialogue
//! (titre, citation du message) et lien vers le mail d'origine.
//!
//! Le lien désigne le mail par son compte et son `Message-ID` (RFC 5322),
//! qui survivent au déplacement du mail dans un autre dossier et à la
//! resynchronisation (l'identifiant local d'un message, lui, change). Il
//! ne sert qu'à rouvrir le mail dans Norelly : ce n'est jamais une adresse
//! externe, et [`without_mail_links`] le retire d'un événement avant de le
//! partager (export, invitation).

use super::event::{Event, MAX_EVENT_TITLE_CHARS, clean_multi_line, clean_single_line};
use super::object::CalendarObject;
use crate::account::AccountId;
use crate::compose::draft::valid_message_id;
use crate::compose::{quote, strip_reply_prefixes};

/// Caractères au plus du texte du mail cité dans la description.
pub const MAX_MAIL_QUOTE_CHARS: usize = 2000;

/// Marque de coupure d'une citation tronquée.
const ELLIPSIS: char = '…';

/// Lien d'un événement vers le mail d'où il a été créé.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MailLink {
    account: AccountId,
    message_id: String,
}

/// Lien refusé : `Message-ID` vide, trop long ou mal formé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("identifiant de message invalide")]
pub struct MailLinkError;

impl MailLink {
    /// Lien vers le message `message_id` (sans chevrons, ou entre
    /// chevrons, retirés) du compte `account`.
    pub fn new(account: AccountId, message_id: &str) -> Result<Self, MailLinkError> {
        let id = message_id
            .trim()
            .strip_prefix('<')
            .and_then(|rest| rest.strip_suffix('>'))
            .unwrap_or_else(|| message_id.trim());
        if !valid_message_id(id) {
            return Err(MailLinkError);
        }
        Ok(Self {
            account,
            message_id: id.to_owned(),
        })
    }

    #[must_use]
    pub const fn account(&self) -> AccountId {
        self.account
    }

    /// `Message-ID`, sans chevrons.
    #[must_use]
    pub fn message_id(&self) -> &str {
        &self.message_id
    }
}

/// Mail d'où l'on crée un événement, tel que relu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MailOrigin<'a> {
    pub account: AccountId,
    pub subject: &'a str,
    pub message_id: Option<&'a str>,
    /// Texte du message (sa meilleure version texte) ; vide s'il n'est pas
    /// disponible localement.
    pub body: &'a str,
}

/// Préremplissage du dialogue d'un événement créé depuis un mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailEventPrefill {
    pub title: String,
    pub description: String,
    /// Absent si le mail n'a pas de `Message-ID` valide.
    pub link: Option<MailLink>,
}

/// Préremplissage d'après le mail `origin` : le titre est le sujet sans
/// ses préfixes de réponse ou de transfert (`Re:`, `Fwd:`, `TR:`…) ; la
/// description cite le début du texte (au plus
/// [`MAX_MAIL_QUOTE_CHARS`] caractères, coupé entre deux mots), précédé
/// de `attribution` (« De … le … : », construit par l'interface dans la
/// langue de l'utilisateur) ; aucune date n'est lue dans le texte.
#[must_use]
pub fn prefill_from_mail(origin: &MailOrigin<'_>, attribution: &str) -> MailEventPrefill {
    let title = clean_single_line(strip_reply_prefixes(origin.subject), MAX_EVENT_TITLE_CHARS);
    let attribution = clean_single_line(attribution, MAX_EVENT_TITLE_CHARS);
    let excerpt = excerpt(&clean_multi_line(origin.body, usize::MAX));
    let description = if excerpt.is_empty() {
        attribution
    } else {
        quote(&excerpt, &attribution).trim_end().to_owned()
    };
    MailEventPrefill {
        title,
        description,
        link: origin
            .message_id
            .and_then(|id| MailLink::new(origin.account, id).ok()),
    }
}

/// Début du texte, sans blancs autour, borné à [`MAX_MAIL_QUOTE_CHARS`]
/// caractères : coupé au dernier blanc avant la borne (sauf mot démesuré)
/// et terminé par « … ».
fn excerpt(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MAX_MAIL_QUOTE_CHARS {
        return text.to_owned();
    }
    let head: String = text.chars().take(MAX_MAIL_QUOTE_CHARS - 1).collect();
    let cut = match head.rfind(char::is_whitespace) {
        Some(at) if at >= head.len() / 2 => &head[..at],
        _ => head.as_str(),
    };
    format!("{}{ELLIPSIS}", cut.trim_end())
}

/// Objet sans lien vers un mail, pour le partager hors de Norelly (export,
/// invitation) : le `Message-ID` et le compte restent sur ce poste.
#[must_use]
pub fn without_mail_links(object: &CalendarObject) -> CalendarObject {
    let master = object.master().map(Event::without_mail_link);
    let overrides = object
        .overrides()
        .iter()
        .map(Event::without_mail_link)
        .collect();
    CalendarObject::new(master, overrides).unwrap_or_else(|_| object.clone())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::event::EventInput;
    use crate::calendar::event::tests::{ZoneTable, day, paris, wall};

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
    fn lien_valide_sans_chevrons() {
        let link = MailLink::new(account(), "<abc.123@example.org>").unwrap();
        assert_eq!(link.message_id(), "abc.123@example.org");
        assert_eq!(link.account(), account());
        assert_eq!(
            MailLink::new(account(), " abc@x ").unwrap().message_id(),
            "abc@x"
        );
        for bad in ["", "<>", "a b@x", "a<b@x", "a\nb", &"x".repeat(251)] {
            assert_eq!(MailLink::new(account(), bad), Err(MailLinkError), "{bad}");
        }
    }

    #[test]
    fn titre_du_sujet_sans_prefixes() {
        for (subject, title) in [
            ("Re: Réunion budget", "Réunion budget"),
            ("RE : Fwd: TR: Réunion budget", "Réunion budget"),
            ("  Déjeuner\tjeudi ", "Déjeuner jeudi"),
            ("", ""),
        ] {
            assert_eq!(
                prefill_from_mail(&origin(subject, ""), "De Alice :").title,
                title,
                "{subject}"
            );
        }
    }

    #[test]
    fn description_cite_le_texte() {
        let prefill = prefill_from_mail(
            &origin("Réunion", "\r\nBonjour,\r\n\r\nOn se voit jeudi ?\r\n\r\n"),
            "De Alice, le 2 juin :",
        );
        assert_eq!(
            prefill.description,
            "De Alice, le 2 juin :\n> Bonjour,\n>\n> On se voit jeudi ?"
        );
        // Texte indisponible : l'attribution seule.
        assert_eq!(
            prefill_from_mail(&origin("x", " \n "), "De Alice :").description,
            "De Alice :"
        );
        // Attribution sur une ligne, sans caractère de contrôle.
        assert_eq!(
            prefill_from_mail(&origin("x", ""), "De\nAlice\u{7}:").description,
            "De Alice :"
        );
    }

    #[test]
    fn citation_bornee_entre_deux_mots() {
        let body = "mot ".repeat(MAX_MAIL_QUOTE_CHARS);
        let description = prefill_from_mail(&origin("x", &body), "A :").description;
        let quoted = description.strip_prefix("A :\n> ").unwrap();
        assert!(quoted.ends_with("mot…"), "{quoted}");
        assert!(quoted.chars().count() <= MAX_MAIL_QUOTE_CHARS);
        // Un seul mot démesuré : coupé à la borne.
        let word = "x".repeat(MAX_MAIL_QUOTE_CHARS * 2);
        let description = prefill_from_mail(&origin("x", &word), "A :").description;
        let quoted = description.strip_prefix("A :\n> ").unwrap();
        assert_eq!(quoted.chars().count(), MAX_MAIL_QUOTE_CHARS);
        assert!(quoted.ends_with('…'));
    }

    #[test]
    fn lien_du_message_id() {
        let prefill = prefill_from_mail(&origin("x", ""), "");
        assert_eq!(
            prefill.link,
            Some(MailLink::new(account(), "abc.123@example.org").unwrap())
        );
        let mut none = origin("x", "");
        none.message_id = None;
        assert_eq!(prefill_from_mail(&none, "").link, None);
        none.message_id = Some("pas valide");
        assert_eq!(prefill_from_mail(&none, "").link, None);
    }

    #[test]
    fn mail_piege_sans_mise_en_forme() {
        let prefill = prefill_from_mail(
            &origin(
                "Re: Facture \u{202E}fdp.exe",
                "Bonjour\u{200B},\n\u{2066}payez\u{2069} ici",
            ),
            "De \u{202E}ecilA :",
        );
        assert_eq!(prefill.title, "Facture fdp.exe");
        assert_eq!(prefill.description, "De ecilA :\n> Bonjour,\n> payez ici");
        // Le préremplissage est accepté tel quel à la création.
        let mut input = EventInput::new("e1", paris(wall(day(2025, 6, 2), 10, 0)));
        input.title = prefill.title;
        input.description = prefill.description;
        assert!(Event::new(input, &ZoneTable).is_ok());
    }

    #[test]
    fn partage_sans_lien() {
        let mut input = EventInput::new("e1", paris(wall(day(2025, 6, 2), 10, 0)));
        input.title = "Réunion".to_owned();
        input.mail_link = Some(MailLink::new(account(), "abc@x").unwrap());
        let object = CalendarObject::single(Event::new(input, &ZoneTable).unwrap()).unwrap();
        let shared = without_mail_links(&object);
        let master = shared.master().unwrap().input();
        assert_eq!(master.mail_link, None);
        assert_eq!(master.title, "Réunion");
        assert_eq!(shared.uid(), "e1");
    }
}
