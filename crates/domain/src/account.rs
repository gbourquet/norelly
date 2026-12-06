//! Compte de messagerie : adresse, nom affiché, serveurs IMAP et SMTP.
//!
//! Le mot de passe n'appartient pas au compte : il vit uniquement dans le
//! trousseau du système, sous les clés données par [`Account::secret_key`]
//! (propres au compte enregistré).

use std::fmt;

use crate::address::EmailAddress;
use crate::credentials::Username;
use crate::endpoint::{Host, Protocol, Security, ServerEndpoint};
use crate::oauth::{OAuthProvider, OAuthSubject};
use crate::ports::SecretKey;
use crate::security::{PlaintextConsent, PlaintextPolicy};
use crate::sender::{imitates_address, is_address_look_alike};

/// Longueur maximale d'un nom affiché, en caractères.
const MAX_DISPLAY_NAME_CHARS: usize = 128;

/// Identifiant local d'un compte, attribué par le dépôt (strictement
/// positif).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccountId(i64);

/// Identifiant de compte invalide.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("identifiant de compte invalide")]
pub struct AccountIdError;

impl AccountId {
    pub fn new(raw: i64) -> Result<Self, AccountIdError> {
        if raw > 0 {
            Ok(Self(raw))
        } else {
            Err(AccountIdError)
        }
    }

    #[must_use]
    pub fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Erreur de validation d'un compte.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    #[error("le nom affiché est vide")]
    EmptyDisplayName,
    #[error("le nom affiché dépasse {MAX_DISPLAY_NAME_CHARS} caractères")]
    DisplayNameTooLong,
    #[error("le nom affiché contient un caractère non autorisé")]
    DisplayNameInvalidCharacter,
    #[error("le nom affiché imite une adresse (« @ », « < » ou « > »)")]
    DisplayNameLooksLikeAddress,
    #[error("le serveur {0} doit être un serveur {1}")]
    WrongProtocol(Protocol, Protocol),
    #[error("connexion en clair vers {0} sans consentement explicite")]
    PlaintextWithoutConsent(ServerEndpoint),
    #[error("identifiant stable sans fournisseur qui en délivre un")]
    OAuthSubjectNotSupported,
    /// Compte connecté par OAuth : ses serveurs sont ceux du fournisseur.
    #[error("les serveurs de ce compte sont imposés par son fournisseur")]
    ServersSetByProvider,
}

/// Nom affiché à côté de l'adresse (« Alice Martin »). Sans caractère de
/// contrôle ni de mise en forme invisible : il finira dans un en-tête
/// `From`. Saisi par l'utilisateur, il n'imite pas non plus une adresse
/// ([`imitates_address`]) : un tel nom serait écarté à l'envoi, et le
/// message partirait sans nom.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DisplayName(String);

impl DisplayName {
    /// Valide un nom saisi ; les espaces de début et de fin sont retirés.
    pub fn parse(raw: &str) -> Result<Self, AccountError> {
        let name = Self::from_stored(raw)?;
        if imitates_address(name.as_str()) {
            return Err(AccountError::DisplayNameLooksLikeAddress);
        }
        Ok(name)
    }

    /// Nom relu par un adaptateur de stockage, et seulement pour cela (toute
    /// saisie passe par [`Self::parse`]) : mêmes règles que `parse`, sauf
    /// l'imitation d'une adresse. Un compte enregistré avec un tel nom
    /// s'ouvre donc normalement ; ce nom reste écarté à l'envoi, et le
    /// message part avec l'adresse seule.
    pub fn from_stored(raw: &str) -> Result<Self, AccountError> {
        let name = raw.trim();
        if name.is_empty() {
            return Err(AccountError::EmptyDisplayName);
        }
        if name.chars().count() > MAX_DISPLAY_NAME_CHARS {
            return Err(AccountError::DisplayNameTooLong);
        }
        if name
            .chars()
            .any(|c| c.is_control() || crate::connection::is_format_char(c))
        {
            return Err(AccountError::DisplayNameInvalidCharacter);
        }
        Ok(Self(name.to_owned()))
    }

    /// Nom par défaut : la partie locale de l'adresse, sans les caractères
    /// qui imitent une adresse ; s'il n'en reste rien, le domaine, borné à
    /// la longueur d'un nom.
    #[must_use]
    pub fn from_address(address: &EmailAddress) -> Self {
        let local: String = address
            .local_part()
            .chars()
            .filter(|&c| !is_address_look_alike(c))
            .collect();
        Self::parse(&local).unwrap_or_else(|_| {
            // Nom d'hôte ASCII (lettres, chiffres, « - », « . », « _ ») :
            // jamais vide, sans caractère interdit ni sosie d'adresse.
            Self(
                address
                    .domain()
                    .as_str()
                    .chars()
                    .take(MAX_DISPLAY_NAME_CHARS)
                    .collect(),
            )
        })
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DisplayName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Réglages d'un serveur pour un compte.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerSettings {
    pub protocol: Protocol,
    pub endpoint: ServerEndpoint,
    pub username: Username,
}

/// Compte à créer (pas encore d'identifiant).
///
/// Invariant : un serveur en clair n'est accepté qu'avec le consentement
/// explicite de l'utilisateur ; le compte enregistré vaut alors
/// consentement pour ce serveur (voir [`Account::plaintext_policy`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountDraft {
    display_name: DisplayName,
    address: EmailAddress,
    imap: ServerSettings,
    smtp: ServerSettings,
    oauth: Option<OAuthProvider>,
    oauth_subject: Option<OAuthSubject>,
}

impl AccountDraft {
    /// Construit un compte. `plaintext` contient les consentements donnés
    /// par l'utilisateur ; un serveur en clair sans consentement est
    /// refusé.
    pub fn new(
        display_name: DisplayName,
        address: EmailAddress,
        imap: ServerSettings,
        smtp: ServerSettings,
        plaintext: &PlaintextPolicy,
    ) -> Result<Self, AccountError> {
        for (settings, expected) in [(&imap, Protocol::Imap), (&smtp, Protocol::Smtp)] {
            if settings.protocol != expected {
                return Err(AccountError::WrongProtocol(settings.protocol, expected));
            }
            if plaintext.authorize(&settings.endpoint).is_err() {
                return Err(AccountError::PlaintextWithoutConsent(
                    settings.endpoint.clone(),
                ));
            }
        }
        Ok(Self {
            display_name,
            address,
            imap,
            smtp,
            oauth: None,
            oauth_subject: None,
        })
    }

    /// Compte relu depuis le stockage : les serveurs en clair y ont déjà
    /// fait l'objet d'un consentement.
    pub fn restore(
        display_name: DisplayName,
        address: EmailAddress,
        imap: ServerSettings,
        smtp: ServerSettings,
    ) -> Result<Self, AccountError> {
        let consents = plaintext_policy_for([&imap, &smtp]);
        Self::new(display_name, address, imap, smtp, &consents)
    }

    /// Compte connecté par OAuth chez `provider` (jeton au lieu du mot de
    /// passe).
    #[must_use]
    pub fn with_oauth(self, provider: OAuthProvider) -> Self {
        Self {
            oauth: Some(provider),
            ..self
        }
    }

    /// Identifiant stable du compte chez son fournisseur OAuth, qui le
    /// reconnaîtra aux reconnexions. Refusé si le fournisseur du compte n'en
    /// délivre pas ([`OAuthProvider::has_stable_subject`]), ou sans
    /// fournisseur.
    pub fn with_oauth_subject(self, subject: OAuthSubject) -> Result<Self, AccountError> {
        if !self.oauth.is_some_and(OAuthProvider::has_stable_subject) {
            return Err(AccountError::OAuthSubjectNotSupported);
        }
        Ok(Self {
            oauth_subject: Some(subject),
            ..self
        })
    }

    /// Identifiant stable du compte chez son fournisseur OAuth, `None` tant
    /// qu'aucun n'est enregistré (compte à mot de passe ou Google, compte
    /// Microsoft avant sa première reconnexion qui en enregistre un).
    #[must_use]
    pub fn oauth_subject(&self) -> Option<&OAuthSubject> {
        self.oauth_subject.as_ref()
    }

    /// Fournisseur OAuth du compte, `None` pour un compte à mot de passe.
    #[must_use]
    pub fn oauth_provider(&self) -> Option<OAuthProvider> {
        self.oauth
    }

    #[must_use]
    pub fn display_name(&self) -> &DisplayName {
        &self.display_name
    }

    #[must_use]
    pub fn address(&self) -> &EmailAddress {
        &self.address
    }

    #[must_use]
    pub fn imap(&self) -> &ServerSettings {
        &self.imap
    }

    #[must_use]
    pub fn smtp(&self) -> &ServerSettings {
        &self.smtp
    }

    /// Réglages du serveur pour `protocol`.
    #[must_use]
    pub fn server(&self, protocol: Protocol) -> &ServerSettings {
        match protocol {
            Protocol::Imap => &self.imap,
            Protocol::Smtp => &self.smtp,
        }
    }

    /// Consentements au clair déduits du compte (serveurs en clair
    /// enregistrés).
    #[must_use]
    pub fn plaintext_policy(&self) -> PlaintextPolicy {
        plaintext_policy_for([&self.imap, &self.smtp])
    }

    /// Associe un identifiant au compte enregistré.
    #[must_use]
    pub fn with_id(self, id: AccountId) -> Account {
        Account { id, draft: self }
    }
}

fn plaintext_policy_for<'a>(
    servers: impl IntoIterator<Item = &'a ServerSettings>,
) -> PlaintextPolicy {
    servers
        .into_iter()
        .filter(|s| s.endpoint.security() == Security::Plain)
        .fold(PlaintextPolicy::deny_all(), |policy, s| {
            policy.with_consent(PlaintextConsent {
                host: s.endpoint.host().clone(),
                port: s.endpoint.port(),
            })
        })
}

/// Compte enregistré.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    id: AccountId,
    draft: AccountDraft,
}

impl Account {
    #[must_use]
    pub fn id(&self) -> AccountId {
        self.id
    }

    #[must_use]
    pub fn draft(&self) -> &AccountDraft {
        &self.draft
    }

    /// Vrai si `host` est déjà un serveur du compte (réception ou envoi).
    #[must_use]
    pub fn uses_host(&self, host: &Host) -> bool {
        self.imap().endpoint.host().designates_same(host)
            || self.smtp().endpoint.host().designates_same(host)
    }

    /// Hôtes de `changed` qui recevront le mot de passe du compte sans en
    /// être déjà des serveurs ni appartenir au domaine de l'adresse : leur
    /// choix doit être confirmé explicitement.
    #[must_use]
    pub fn hosts_to_confirm(&self, changed: &Account) -> Vec<Host> {
        let domain = self.address().domain().as_str();
        let mut hosts: Vec<Host> = Vec::new();
        for host in [
            changed.imap().endpoint.host(),
            changed.smtp().endpoint.host(),
        ] {
            let name = host.as_str();
            let in_domain = name == domain
                || name
                    .strip_suffix(domain)
                    .is_some_and(|prefix| prefix.ends_with('.'));
            if !in_domain && !self.uses_host(host) && !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        hosts
    }

    /// Vrai si `changed` désigne une autre boîte aux lettres : autre hôte
    /// ou autre utilisateur de réception.
    #[must_use]
    pub fn mailbox_changed(&self, changed: &Account) -> bool {
        self.imap().endpoint.host() != changed.imap().endpoint.host()
            || self.imap().username != changed.imap().username
    }

    /// Le compte avec d'autres serveurs de réception et d'envoi, aux mêmes
    /// règles qu'un nouveau compte ([`AccountDraft::new`]) : un serveur en
    /// clair exige un consentement explicite, sauf s'il l'était déjà et
    /// reste le même (hôte et port). Refusé pour un compte OAuth, dont les
    /// serveurs sont ceux du fournisseur.
    pub fn with_servers(
        &self,
        imap: ServerSettings,
        smtp: ServerSettings,
        plaintext: &PlaintextPolicy,
    ) -> Result<Self, AccountError> {
        if self.oauth_provider().is_some() {
            return Err(AccountError::ServersSetByProvider);
        }
        let consents = [self.imap(), self.smtp()]
            .into_iter()
            .filter(|s| s.endpoint.security() == Security::Plain)
            .fold(plaintext.clone(), |policy, s| {
                policy.with_consent(PlaintextConsent {
                    host: s.endpoint.host().clone(),
                    port: s.endpoint.port(),
                })
            });
        let draft = AccountDraft::new(
            self.display_name().clone(),
            self.address().clone(),
            imap,
            smtp,
            &consents,
        )?;
        Ok(draft.with_id(self.id))
    }

    /// Clé du secret de ce compte pour `protocol` dans le trousseau (propre
    /// au compte, voir [`SecretKey::for_account`]).
    #[must_use]
    pub fn secret_key(&self, protocol: Protocol) -> SecretKey {
        SecretKey::for_account(self.id, protocol)
    }
}

impl std::ops::Deref for Account {
    type Target = AccountDraft;
    fn deref(&self) -> &AccountDraft {
        &self.draft
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(protocol: Protocol, host: &str, port: u16, security: Security) -> ServerSettings {
        let (Ok(h), Ok(u)) = (Host::parse(host), Username::parse("alice@example.com")) else {
            panic!("valeurs valides refusées");
        };
        let Ok(endpoint) = ServerEndpoint::new(h, port, security) else {
            panic!("point de connexion valide refusé");
        };
        ServerSettings {
            protocol,
            endpoint,
            username: u,
        }
    }

    fn address() -> EmailAddress {
        EmailAddress::parse("alice@example.com").unwrap_or_else(|_| panic!("adresse"))
    }

    fn name() -> DisplayName {
        DisplayName::parse("Alice").unwrap_or_else(|_| panic!("nom"))
    }

    #[test]
    fn display_name_validation() {
        assert_eq!(
            DisplayName::parse("  Alice Martin ").map(|n| n.to_string()),
            Ok("Alice Martin".to_owned())
        );
        assert_eq!(DisplayName::parse(" "), Err(AccountError::EmptyDisplayName));
        assert_eq!(
            DisplayName::parse(&"é".repeat(129)),
            Err(AccountError::DisplayNameTooLong)
        );
        for raw in ["a\r\nBcc: x", "a\0", "a\u{202E}b"] {
            assert_eq!(
                DisplayName::parse(raw),
                Err(AccountError::DisplayNameInvalidCharacter)
            );
        }
        assert_eq!(DisplayName::from_address(&address()).as_str(), "alice");
    }

    #[test]
    fn display_name_imitating_an_address_is_refused() {
        for raw in [
            "ceo@banque.fr",
            "Alice <alice@example.com>",
            "Service client \u{FF20} banque",
            "a > b",
        ] {
            assert_eq!(
                DisplayName::parse(raw),
                Err(AccountError::DisplayNameLooksLikeAddress),
                "{raw}"
            );
        }
    }

    #[test]
    fn stored_display_name_imitating_an_address_still_loads() {
        assert_eq!(
            DisplayName::from_stored(" ceo@banque.fr ").map(|n| n.to_string()),
            Ok("ceo@banque.fr".to_owned())
        );
        assert_eq!(
            DisplayName::from_stored(" "),
            Err(AccountError::EmptyDisplayName)
        );
        assert_eq!(
            DisplayName::from_stored(&"é".repeat(129)),
            Err(AccountError::DisplayNameTooLong)
        );
        assert_eq!(
            DisplayName::from_stored("a\r\nBcc: x"),
            Err(AccountError::DisplayNameInvalidCharacter)
        );
    }

    #[test]
    fn default_display_name_never_imitates_an_address() {
        let parse = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"));
        assert_eq!(
            DisplayName::from_address(&parse("a\u{FF20}b@example.com")).as_str(),
            "ab"
        );
        assert_eq!(
            DisplayName::from_address(&parse("\u{FF1C}\u{FF1E}@example.com")).as_str(),
            "example.com"
        );
        // Domaine plus long qu'un nom : tronqué, toujours relisible.
        let long = format!("\u{FF1C}@{}.{}.com", "a".repeat(63), "b".repeat(63));
        let name = DisplayName::from_address(&parse(&long));
        assert_eq!(name.as_str().chars().count(), MAX_DISPLAY_NAME_CHARS);
        assert_eq!(DisplayName::parse(name.as_str()), Ok(name.clone()));
        assert_eq!(DisplayName::from_stored(name.as_str()), Ok(name));
    }

    #[test]
    fn account_id_must_be_positive() {
        assert!(AccountId::new(1).is_ok());
        assert_eq!(AccountId::new(0), Err(AccountIdError));
        assert_eq!(AccountId::new(-3), Err(AccountIdError));
    }

    #[test]
    fn draft_checks_protocols() {
        let imap = settings(Protocol::Imap, "imap.example.com", 993, Security::Tls);
        let smtp = settings(Protocol::Smtp, "smtp.example.com", 465, Security::Tls);
        let deny = PlaintextPolicy::deny_all();
        assert!(AccountDraft::new(name(), address(), imap.clone(), smtp.clone(), &deny).is_ok());
        assert_eq!(
            AccountDraft::new(name(), address(), smtp.clone(), imap.clone(), &deny),
            Err(AccountError::WrongProtocol(Protocol::Smtp, Protocol::Imap))
        );
    }

    #[test]
    fn plaintext_requires_explicit_consent() {
        let imap = settings(Protocol::Imap, "imap.example.com", 143, Security::Plain);
        let smtp = settings(Protocol::Smtp, "smtp.example.com", 587, Security::StartTls);
        assert!(matches!(
            AccountDraft::new(
                name(),
                address(),
                imap.clone(),
                smtp.clone(),
                &PlaintextPolicy::deny_all()
            ),
            Err(AccountError::PlaintextWithoutConsent(_))
        ));
        // Consentement pour un autre port : refusé.
        let wrong_port = PlaintextPolicy::deny_all().with_consent(PlaintextConsent {
            host: imap.endpoint.host().clone(),
            port: 144,
        });
        assert!(
            AccountDraft::new(name(), address(), imap.clone(), smtp.clone(), &wrong_port).is_err()
        );
        let consent = PlaintextPolicy::deny_all().with_consent(PlaintextConsent {
            host: imap.endpoint.host().clone(),
            port: 143,
        });
        let Ok(draft) = AccountDraft::new(name(), address(), imap.clone(), smtp, &consent) else {
            panic!("consentement ignoré");
        };
        // Le compte enregistré porte le consentement, et seulement celui-là.
        let policy = draft.plaintext_policy();
        assert!(policy.authorize(&imap.endpoint).is_ok());
        let other = settings(Protocol::Imap, "other.example.com", 143, Security::Plain);
        assert!(policy.authorize(&other.endpoint).is_err());
    }

    fn stored(imap: ServerSettings, smtp: ServerSettings) -> Account {
        let Ok(draft) = AccountDraft::restore(name(), address(), imap, smtp) else {
            panic!("compte valide refusé");
        };
        draft.with_id(AccountId::new(4).unwrap_or_else(|_| panic!("id")))
    }

    #[test]
    fn servers_are_replaced_keeping_the_account() {
        let account = stored(
            settings(Protocol::Imap, "imap.example.com", 993, Security::Tls),
            settings(Protocol::Smtp, "smtp.example.com", 465, Security::Tls),
        );
        let imap = settings(Protocol::Imap, "mail.example.net", 143, Security::StartTls);
        let smtp = settings(Protocol::Smtp, "mail.example.net", 587, Security::StartTls);
        let Ok(changed) =
            account.with_servers(imap.clone(), smtp.clone(), &PlaintextPolicy::deny_all())
        else {
            panic!("serveurs valides refusés");
        };
        assert_eq!((changed.imap(), changed.smtp()), (&imap, &smtp));
        assert_eq!(changed.id(), account.id());
        assert_eq!(changed.address(), account.address());
        assert_eq!(changed.display_name(), account.display_name());
        assert_eq!(changed.oauth_provider(), None);
    }

    #[test]
    fn servers_of_an_oauth_account_are_set_by_its_provider() {
        let imap = settings(Protocol::Imap, "outlook.office365.com", 993, Security::Tls);
        let smtp = settings(
            Protocol::Smtp,
            "smtp.office365.com",
            587,
            Security::StartTls,
        );
        let account = stored(imap.clone(), smtp.clone());
        let oauth = account
            .draft()
            .clone()
            .with_oauth(OAuthProvider::Microsoft)
            .with_id(account.id());
        let other = settings(Protocol::Imap, "imap.example.com", 993, Security::Tls);
        assert_eq!(
            oauth.with_servers(other, smtp, &PlaintextPolicy::deny_all()),
            Err(AccountError::ServersSetByProvider)
        );
    }

    #[test]
    fn replaced_servers_follow_the_rules_of_a_new_account() {
        let imap = settings(Protocol::Imap, "imap.example.com", 993, Security::Tls);
        let smtp = settings(Protocol::Smtp, "smtp.example.com", 465, Security::Tls);
        let account = stored(imap.clone(), smtp.clone());
        let deny = PlaintextPolicy::deny_all();
        assert_eq!(
            account.with_servers(smtp.clone(), imap.clone(), &deny),
            Err(AccountError::WrongProtocol(Protocol::Smtp, Protocol::Imap))
        );
        // Nouveau serveur en clair : consentement explicite exigé.
        let plain = settings(Protocol::Imap, "imap.example.com", 143, Security::Plain);
        assert!(matches!(
            account.with_servers(plain.clone(), smtp.clone(), &deny),
            Err(AccountError::PlaintextWithoutConsent(_))
        ));
        let consent = PlaintextPolicy::deny_all().with_consent(PlaintextConsent {
            host: plain.endpoint.host().clone(),
            port: 143,
        });
        let Ok(changed) = account.with_servers(plain.clone(), smtp, &consent) else {
            panic!("consentement ignoré");
        };
        assert!(
            changed
                .plaintext_policy()
                .authorize(&plain.endpoint)
                .is_ok()
        );
    }

    #[test]
    fn a_kept_plaintext_server_keeps_its_consent() {
        // Serveur en clair déjà consenti, gardé : pas de nouvelle question.
        let plain = settings(Protocol::Imap, "imap.example.com", 143, Security::Plain);
        let smtp = settings(Protocol::Smtp, "smtp.example.com", 465, Security::Tls);
        let account = stored(plain.clone(), smtp);
        let new_smtp = settings(Protocol::Smtp, "smtp.example.net", 587, Security::StartTls);
        let Ok(changed) = account.with_servers(
            plain.clone(),
            new_smtp.clone(),
            &PlaintextPolicy::deny_all(),
        ) else {
            panic!("serveur en clair déjà consenti refusé");
        };
        assert_eq!((changed.imap(), changed.smtp()), (&plain, &new_smtp));
        // Le même hôte sur un autre port en clair : nouvelle question.
        let other_port = settings(Protocol::Imap, "imap.example.com", 144, Security::Plain);
        assert!(matches!(
            account.with_servers(other_port, new_smtp, &PlaintextPolicy::deny_all()),
            Err(AccountError::PlaintextWithoutConsent(_))
        ));
    }

    #[test]
    fn restore_accepts_stored_plaintext() {
        let imap = settings(Protocol::Imap, "imap.example.com", 143, Security::Plain);
        let smtp = settings(Protocol::Smtp, "smtp.example.com", 25, Security::Plain);
        assert!(AccountDraft::restore(name(), address(), imap, smtp).is_ok());
    }

    #[test]
    fn secret_keys_differ_per_protocol() {
        let imap = settings(Protocol::Imap, "mail.example.com", 993, Security::Tls);
        let smtp = settings(Protocol::Smtp, "mail.example.com", 465, Security::Tls);
        let Ok(draft) =
            AccountDraft::new(name(), address(), imap, smtp, &PlaintextPolicy::deny_all())
        else {
            panic!("compte valide refusé");
        };
        let Ok(id) = AccountId::new(7) else {
            panic!("id");
        };
        let account = draft.with_id(id);
        assert_eq!(account.id().get(), 7);
        assert_eq!(
            account.secret_key(Protocol::Imap).as_str(),
            "account:7:imap"
        );
        assert_eq!(
            account.secret_key(Protocol::Smtp).as_str(),
            "account:7:smtp"
        );
    }

    #[test]
    fn oauth_subject_is_kept_by_the_draft() {
        let imap = settings(Protocol::Imap, "mail.example.com", 993, Security::Tls);
        let smtp = settings(Protocol::Smtp, "mail.example.com", 465, Security::Tls);
        let Ok(draft) = AccountDraft::restore(name(), address(), imap, smtp) else {
            panic!("compte valide refusé");
        };
        assert_eq!(draft.oauth_subject(), None);
        let Some(oid) = OAuthSubject::parse("oid-a") else {
            panic!("identifiant valide refusé");
        };
        // Compte à mot de passe ou Google : aucun identifiant stable.
        for refused in [
            draft.clone(),
            draft.clone().with_oauth(OAuthProvider::Google),
        ] {
            assert_eq!(
                refused
                    .with_oauth_subject(oid.clone())
                    .map(|d| d.oauth_subject().cloned()),
                Err(AccountError::OAuthSubjectNotSupported)
            );
        }
        let Ok(draft) = draft
            .with_oauth(OAuthProvider::Microsoft)
            .with_oauth_subject(oid.clone())
        else {
            panic!("identifiant refusé sur un compte Microsoft");
        };
        assert_eq!(draft.oauth_subject(), Some(&oid));
        assert_eq!(draft.oauth_provider(), Some(OAuthProvider::Microsoft));
    }

    fn host(name: &str) -> Host {
        Host::parse(name).unwrap_or_else(|_| panic!("hôte"))
    }

    #[test]
    fn hosts_already_used_by_the_account() {
        let account = stored(
            settings(Protocol::Imap, "imap.example.com", 993, Security::Tls),
            settings(Protocol::Smtp, "smtp.example.com", 465, Security::Tls),
        );
        assert!(account.uses_host(&host("imap.example.com")));
        assert!(account.uses_host(&host("smtp.example.com")));
        assert!(!account.uses_host(&host("mail.example.com")));
        // Adresse IP : même serveur, quelle que soit l'écriture.
        let by_ip = stored(
            settings(Protocol::Imap, "[2001:db8::1]", 993, Security::Tls),
            settings(Protocol::Smtp, "192.0.2.1", 465, Security::Tls),
        );
        assert!(by_ip.uses_host(&host("2001:0db8:0:0::1")));
        assert!(by_ip.uses_host(&host("[2001:DB8::0:1]")));
        assert!(!by_ip.uses_host(&host("2001:db8::2")));
        assert!(by_ip.uses_host(&host("192.0.2.1")));
    }

    #[test]
    fn a_new_host_outside_the_address_domain_must_be_confirmed() {
        // Adresse alice@example.com.
        let account = stored(
            settings(Protocol::Imap, "imap.provider.net", 993, Security::Tls),
            settings(Protocol::Smtp, "smtp.provider.net", 465, Security::Tls),
        );
        let change = |imap: &str, smtp: &str| {
            account
                .with_servers(
                    settings(Protocol::Imap, imap, 993, Security::Tls),
                    settings(Protocol::Smtp, smtp, 465, Security::Tls),
                    &PlaintextPolicy::deny_all(),
                )
                .unwrap_or_else(|e| panic!("{e}"))
        };
        // Hôtes déjà utilisés, échangés entre réception et envoi : rien.
        assert!(
            account
                .hosts_to_confirm(&change("smtp.provider.net", "imap.provider.net"))
                .is_empty()
        );
        // Domaine de l'adresse, ou un de ses sous-domaines : rien.
        assert!(
            account
                .hosts_to_confirm(&change("example.com", "mail.example.com"))
                .is_empty()
        );
        // Un nom qui finit seulement par le domaine n'en est pas un
        // sous-domaine.
        assert_eq!(
            account.hosts_to_confirm(&change("notexample.com", "imap.provider.net")),
            vec![host("notexample.com")]
        );
        // Ailleurs : chaque nouvel hôte, une seule fois.
        assert_eq!(
            account.hosts_to_confirm(&change("mail.migration.test", "mail.migration.test")),
            vec![host("mail.migration.test")]
        );
        assert_eq!(
            account.hosts_to_confirm(&change("in.other.test", "out.other.test")),
            vec![host("in.other.test"), host("out.other.test")]
        );
    }

    #[test]
    fn the_mailbox_changes_with_the_imap_host_or_user() {
        let imap = settings(Protocol::Imap, "imap.example.com", 993, Security::Tls);
        let smtp = settings(Protocol::Smtp, "smtp.example.com", 465, Security::Tls);
        let account = stored(imap.clone(), smtp.clone());
        let deny = PlaintextPolicy::deny_all();
        let with = |imap: ServerSettings, smtp: ServerSettings| {
            account
                .with_servers(imap, smtp, &deny)
                .unwrap_or_else(|e| panic!("{e}"))
        };
        // Port, sécurité ou envoi : même boîte.
        let port = settings(Protocol::Imap, "imap.example.com", 143, Security::StartTls);
        let other_smtp = settings(Protocol::Smtp, "smtp.example.net", 587, Security::StartTls);
        assert!(!account.mailbox_changed(&with(port, other_smtp)));
        // Autre hôte de réception : autre boîte.
        let moved = settings(Protocol::Imap, "imap.example.net", 993, Security::Tls);
        assert!(account.mailbox_changed(&with(moved, smtp.clone())));
        // Autre utilisateur sur le même serveur : autre boîte.
        let mut user = imap;
        user.username = Username::parse("bob@example.com").unwrap_or_else(|_| panic!("id"));
        assert!(account.mailbox_changed(&with(user, smtp)));
    }
}
