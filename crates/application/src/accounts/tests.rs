//! Tests des cas d'usage de comptes, sur faux adaptateurs.

use std::collections::BTreeMap;
use std::sync::Mutex;

use norelly_domain::account::{AccountDraft, ServerSettings};
use norelly_domain::auth::AuthError;
use norelly_domain::connection::ConnectionError;
use norelly_domain::discovery::{
    AuthenticationAdvice, DiscoveredServers, ServerCandidate, UsernameTemplate,
};
use norelly_domain::ports::{SecretKey, SecretStoreError};
use norelly_domain::security::{CertificateFingerprint, CertificateIssue, PlaintextConsent};
use norelly_test_support::compose_contracts::{InMemoryComposeStore, sample_draft};
use norelly_test_support::contracts::{
    InMemoryAccountRepository, InMemoryCertificateExceptionStore, InMemoryMailboxSwitch,
    RecordingAccountDataStore, sample_account,
};
use norelly_test_support::fakes::{FakeAutoconfig, FakeMailServers, FakeProber, FakeSrvResolver};
use norelly_test_support::mail_contracts::{InMemoryMailStore, mailbox};

use super::*;

/// Trousseau en mémoire, avec panne simulable à partir de la n-ième
/// écriture, pour la seule n-ième écriture, ou à la suppression.
#[derive(Debug, Default)]
struct Keyring {
    secrets: Mutex<BTreeMap<String, String>>,
    fail_set_after: Mutex<Option<usize>>,
    fail_one_set: Mutex<Option<usize>>,
    fail_delete: Mutex<bool>,
    hang_delete: Mutex<bool>,
}

impl Keyring {
    fn get_sync(&self, key: &str) -> Option<String> {
        self.secrets.lock().ok()?.get(key).cloned()
    }
    fn len(&self) -> usize {
        self.secrets.lock().map(|s| s.len()).unwrap_or(0)
    }
}

impl SecretStore for Keyring {
    async fn get(&self, key: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Ok(self.get_sync(key.as_str()).map(Secret::new))
    }
    async fn set(&self, key: &SecretKey, secret: &Secret) -> Result<(), SecretStoreError> {
        let mut fail = self
            .fail_set_after
            .lock()
            .map_err(|_| SecretStoreError::Backend("verrou".into()))?;
        if let Some(n) = fail.as_mut() {
            if *n == 0 {
                return Err(SecretStoreError::AccessDenied("refusé".into()));
            }
            *n -= 1;
        }
        drop(fail);
        let mut once = self
            .fail_one_set
            .lock()
            .map_err(|_| SecretStoreError::Backend("verrou".into()))?;
        match once.as_mut() {
            Some(0) => {
                *once = None;
                return Err(SecretStoreError::AccessDenied("refusé".into()));
            }
            Some(n) => *n -= 1,
            None => {}
        }
        drop(once);
        self.secrets
            .lock()
            .map_err(|_| SecretStoreError::Backend("verrou".into()))?
            .insert(key.as_str().to_owned(), secret.expose().to_owned());
        Ok(())
    }
    async fn delete(&self, key: &SecretKey) -> Result<(), SecretStoreError> {
        if self.hang_delete.lock().map(|f| *f).unwrap_or(false) {
            std::future::pending::<()>().await;
        }
        if self.fail_delete.lock().map(|f| *f).unwrap_or(false) {
            return Err(SecretStoreError::Unavailable("verrouillé".into()));
        }
        self.secrets
            .lock()
            .map_err(|_| SecretStoreError::Backend("verrou".into()))?
            .remove(key.as_str());
        Ok(())
    }
}

/// Faux cache des jetons : retient les clés oubliées, puis rétablies.
#[derive(Debug, Default)]
struct Tokens(std::sync::Mutex<Vec<String>>, std::sync::Mutex<Vec<String>>);

impl Tokens {
    fn discarded(&self) -> Vec<String> {
        self.0.lock().map(|v| v.clone()).unwrap_or_default()
    }
    fn restored(&self) -> Vec<String> {
        self.1.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl crate::oauth::TokenCache for Tokens {
    async fn discard(&self, key: &SecretKey) {
        if let Ok(mut v) = self.0.lock() {
            v.push(key.as_str().to_owned());
        }
    }
    async fn restore(&self, key: &SecretKey) {
        if let Ok(mut v) = self.1.lock() {
            v.push(key.as_str().to_owned());
        }
    }
}

const PASSWORD: &str = "mot-de-passe";

struct World {
    servers: FakeMailServers,
    exceptions: InMemoryCertificateExceptionStore,
    autoconfig: FakeAutoconfig,
    keyring: Keyring,
    accounts: InMemoryAccountRepository,
    data: RecordingAccountDataStore,
    tokens: Tokens,
    mail: InMemoryMailStore,
    drafts: InMemoryComposeStore,
}

impl World {
    fn new() -> Self {
        Self {
            servers: FakeMailServers::default(),
            exceptions: InMemoryCertificateExceptionStore::default(),
            autoconfig: FakeAutoconfig::default(),
            keyring: Keyring::default(),
            accounts: InMemoryAccountRepository::default(),
            data: RecordingAccountDataStore::default(),
            tokens: Tokens::default(),
            mail: InMemoryMailStore::default(),
            drafts: InMemoryComposeStore::default(),
        }
    }

    async fn add(&self, request: AddAccountRequest) -> AddAccountOutcome {
        let test =
            TestConnection::new(self.servers.clone(), self.servers.clone(), &self.exceptions);
        let discover = DiscoverSettings::new(
            self.autoconfig.clone(),
            FakeSrvResolver::default(),
            FakeProber::default(),
        );
        AddAccount {
            test: &test,
            discover: &discover,
            secrets: &self.keyring,
            accounts: &self.accounts,
        }
        .execute(request)
        .await
    }

    async fn remove(&self, id: AccountId) -> Result<(), RemoveAccountError> {
        RemoveAccount {
            secrets: &self.keyring,
            accounts: &self.accounts,
            local_data: &self.data,
            tokens: &self.tokens,
        }
        .execute(id)
        .await
    }
}

fn address() -> EmailAddress {
    EmailAddress::parse("alice@example.com").unwrap_or_else(|_| panic!("adresse"))
}

fn servers_of(draft: &AccountDraft) -> (ServerSettings, ServerSettings) {
    (draft.imap().clone(), draft.smtp().clone())
}

fn request(servers: Option<(ServerSettings, ServerSettings)>) -> AddAccountRequest {
    AddAccountRequest {
        address: address(),
        display_name: None,
        password: Secret::new(PASSWORD.to_owned()),
        servers,
        plaintext: PlaintextPolicy::deny_all(),
    }
}

#[tokio::test]
async fn add_with_explicit_servers_stores_secret_and_account() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    let AddAccountOutcome::Added(account) = outcome else {
        panic!("échec : {outcome:?}");
    };
    assert_eq!(account.display_name().as_str(), "alice");
    assert_eq!(account.imap(), draft.imap());
    // Deux tests de connexion (IMAP puis SMTP), avec le mot de passe.
    let requests = w.servers.requests();
    assert_eq!(
        requests.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
        [Protocol::Imap, Protocol::Smtp]
    );
    assert!(
        requests
            .iter()
            .all(|(_, r)| r.credentials.secret().expose() == PASSWORD)
    );
    // Secrets dans le trousseau, sous les clés du compte.
    for protocol in [Protocol::Imap, Protocol::Smtp] {
        assert_eq!(
            w.keyring.get_sync(account.secret_key(protocol).as_str()),
            Some(PASSWORD.to_owned())
        );
    }
    assert_eq!(w.accounts.list().await, Ok(vec![account]));
}

#[tokio::test]
async fn add_uses_discovery_when_no_servers_are_given() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let mut found = DiscoveredServers::default();
    for s in [draft.imap(), draft.smtp()] {
        found.push(ServerCandidate {
            protocol: s.protocol,
            endpoint: s.endpoint.clone(),
            username: UsernameTemplate::email_address(),
        });
    }
    w.autoconfig.set(
        "https://autoconfig.example.com/mail/config-v1.1.xml?emailaddress=alice%40example.com",
        Ok(Some(found)),
    );
    let outcome = w.add(request(None)).await;
    assert!(
        matches!(outcome, AddAccountOutcome::Added(_)),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn incomplete_discovery_asks_for_review() {
    let w = World::new();
    let outcome = w.add(request(None)).await;
    let AddAccountOutcome::NeedsReview(discovery) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(discovery.imap().is_none());
    assert_eq!(w.keyring.len(), 0);
    assert!(w.servers.requests().is_empty());
}

#[tokio::test]
async fn duplicate_address_is_refused_before_any_connection() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let _ = w.accounts.insert(&draft).await;
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert_eq!(outcome, AddAccountOutcome::AlreadyExists);
    assert!(w.servers.requests().is_empty());
}

#[tokio::test]
async fn plaintext_without_consent_is_refused_before_any_connection() {
    let w = World::new();
    let draft = sample_account("alice@example.com", true);
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::PlaintextConsentRequired(draft.imap().endpoint.clone())
    );
    assert!(w.servers.requests().is_empty());

    // Avec le consentement explicite pour ce serveur : accepté.
    let mut req = request(Some(servers_of(&draft)));
    req.plaintext = PlaintextPolicy::deny_all().with_consent(PlaintextConsent {
        host: draft.imap().endpoint.host().clone(),
        port: draft.imap().endpoint.port(),
    });
    let outcome = w.add(req).await;
    assert!(
        matches!(outcome, AddAccountOutcome::Added(_)),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn certificate_problem_is_reported_then_trusted() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let rejection = CertificateRejection {
        host: draft.imap().endpoint.host().clone(),
        fingerprint: CertificateFingerprint::from_bytes([7; 32]),
        issue: CertificateIssue::UnknownIssuer,
        fingerprint_changed: false,
        name_mismatch: false,
    };
    w.servers.set(
        &draft.imap().endpoint,
        Err(ConnectionError::Certificate(rejection.clone())),
    );
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Imap,
            outcome: TestConnectionOutcome::Certificate(rejection.clone()),
            advice: None,
        }
    );
    assert_eq!(w.keyring.len(), 0, "secret écrit malgré l'échec");
    assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));

    // L'utilisateur fait confiance : l'exception est enregistrée.
    assert_eq!(trust_certificate(&w.exceptions, &rejection).await, Ok(()));
    let stored = w.exceptions.exceptions_for(&rejection.host).await;
    assert_eq!(stored.map(|v| v.len()), Ok(1));

    // Un certificat révoqué ne peut pas faire l'objet d'une exception.
    let revoked = CertificateRejection {
        issue: CertificateIssue::Revoked,
        ..rejection
    };
    assert_eq!(
        trust_certificate(&w.exceptions, &revoked).await,
        Err(TrustCertificateError::NotExceptable)
    );
}

#[tokio::test]
async fn smtp_authentication_failure_is_reported() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let auth = AuthError::Rejected {
        message: "mauvais mot de passe".into(),
    };
    w.servers.set(
        &draft.smtp().endpoint,
        Err(ConnectionError::Authentication(auth.clone())),
    );
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Smtp,
            outcome: TestConnectionOutcome::Authentication(auth),
            advice: None,
        }
    );
    assert_eq!(w.keyring.len(), 0);
}

/// Serveurs saisis ou découverts : un port ou un chiffrement faux fait
/// aussi taire le serveur d'envoi, l'ajout exige donc un envoi vérifié.
#[tokio::test(start_paused = true)]
async fn silent_send_server_blocks_a_password_account() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    w.servers
        .set(&draft.smtp().endpoint, Err(ConnectionError::Closed));
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Smtp,
            outcome: TestConnectionOutcome::Network(ConnectionError::Closed),
            advice: None,
        }
    );
    assert_eq!(w.keyring.len(), 0);
}

#[tokio::test(start_paused = true)]
async fn unreachable_send_server_blocks_the_account() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let unknown = ConnectionError::Network("nom inconnu".into());
    w.servers.set(&draft.smtp().endpoint, Err(unknown.clone()));
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Smtp,
            outcome: TestConnectionOutcome::Network(unknown),
            advice: None,
        }
    );
    assert_eq!(w.keyring.len(), 0);
}

#[tokio::test]
async fn gmail_rejection_advises_an_app_password() {
    let w = World::new();
    let draft = sample_account("alice@gmail.com", false);
    let auth = AuthError::Rejected {
        message: "[AUTHENTICATIONFAILED] Invalid credentials".into(),
    };
    w.servers.set(
        &draft.imap().endpoint,
        Err(ConnectionError::Authentication(auth.clone())),
    );
    let gmail = AddAccountRequest {
        address: EmailAddress::parse("alice@gmail.com").unwrap_or_else(|_| panic!("adresse")),
        ..request(Some(servers_of(&draft)))
    };
    let outcome = w.add(gmail).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Imap,
            outcome: TestConnectionOutcome::Authentication(auth),
            advice: Some(AuthenticationAdvice::GoogleAppPassword),
        }
    );
    assert_eq!(w.keyring.len(), 0);
}

#[tokio::test]
async fn gmail_address_on_a_manually_entered_server_gets_no_advice() {
    let w = World::new();
    let draft = sample_account("alice@example.net", false);
    let auth = AuthError::Rejected {
        message: "[AUTHENTICATIONFAILED] Invalid credentials".into(),
    };
    w.servers.set(
        &draft.imap().endpoint,
        Err(ConnectionError::Authentication(auth.clone())),
    );
    let gmail = AddAccountRequest {
        address: EmailAddress::parse("alice@gmail.com").unwrap_or_else(|_| panic!("adresse")),
        ..request(Some(servers_of(&draft)))
    };
    let outcome = w.add(gmail).await;
    assert_eq!(
        outcome,
        AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Imap,
            outcome: TestConnectionOutcome::Authentication(auth),
            advice: None,
        }
    );
    assert_eq!(w.keyring.len(), 0);
}

/// Ajout de `alice@gmail.com` avec `imap` et `smtp`, refusé par `refusing`.
async fn gmail_refused_by(
    w: &World,
    imap: ServerSettings,
    smtp: ServerSettings,
    refusing: &ServerSettings,
) -> Option<AuthenticationAdvice> {
    let auth = AuthError::Rejected {
        message: "[AUTHENTICATIONFAILED] Invalid credentials".into(),
    };
    w.servers.set(
        &refusing.endpoint,
        Err(ConnectionError::Authentication(auth)),
    );
    let gmail = AddAccountRequest {
        address: EmailAddress::parse("alice@gmail.com").unwrap_or_else(|_| panic!("adresse")),
        ..request(Some((imap, smtp)))
    };
    match w.add(gmail).await {
        AddAccountOutcome::ConnectionFailed { advice, .. } => advice,
        other => panic!("échec de connexion attendu : {other:?}"),
    }
}

#[tokio::test]
async fn one_google_server_mixed_with_another_gets_no_advice() {
    let google = sample_account("alice@gmail.com", false);
    let other = sample_account("alice@example.net", false);
    // IMAP de Google qui refuse, SMTP étranger qui recevrait ensuite le
    // mot de passe d'application.
    let w = World::new();
    let advice = gmail_refused_by(
        &w,
        google.imap().clone(),
        other.smtp().clone(),
        google.imap(),
    )
    .await;
    assert_eq!(advice, None);
    // IMAP étranger qui accepte tout, SMTP de Google qui refuse.
    let w = World::new();
    let advice = gmail_refused_by(
        &w,
        other.imap().clone(),
        google.smtp().clone(),
        google.smtp(),
    )
    .await;
    assert_eq!(advice, None);
}

#[tokio::test]
async fn google_server_trusted_by_a_certificate_exception_gets_no_advice() {
    let google = sample_account("alice@gmail.com", false);
    let w = World::new();
    let exception = CertificateException {
        host: google.imap().endpoint.host().clone(),
        fingerprint: CertificateFingerprint::from_bytes([7; 32]),
    };
    let _ = w.exceptions.add(&exception).await;
    let advice = gmail_refused_by(
        &w,
        google.imap().clone(),
        google.smtp().clone(),
        google.imap(),
    )
    .await;
    assert_eq!(advice, None);
}

#[tokio::test]
async fn keyring_failure_rolls_back_written_secrets() {
    let w = World::new();
    if let Ok(mut f) = w.keyring.fail_set_after.lock() {
        *f = Some(1);
    }
    let draft = sample_account("alice@example.com", false);
    let outcome = w.add(request(Some(servers_of(&draft)))).await;
    assert!(
        matches!(outcome, AddAccountOutcome::SecretStoreFailed(_)),
        "{outcome:?}"
    );
    assert_eq!(w.keyring.len(), 0, "secret IMAP non retiré");
    assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
}

#[tokio::test]
async fn invalid_username_is_reported() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let (imap, smtp) = servers_of(&draft);
    let mut req = request(Some((imap, smtp)));
    req.password = Secret::new(String::new());
    let outcome = w.add(req).await;
    assert!(
        matches!(outcome, AddAccountOutcome::Invalid(_)),
        "{outcome:?}"
    );
    assert!(w.servers.requests().is_empty());
}

#[tokio::test]
async fn remove_deletes_secrets_account_and_local_data() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let AddAccountOutcome::Added(account) = w.add(request(Some(servers_of(&draft)))).await else {
        panic!("ajout");
    };
    let other = w.add({
        let d = sample_account("bob@example.org", false);
        AddAccountRequest {
            address: d.address().clone(),
            ..request(Some(servers_of(&d)))
        }
    });
    let AddAccountOutcome::Added(other) = other.await else {
        panic!("ajout");
    };
    assert_eq!(w.keyring.len(), 4);
    // Mot de passe de l'agenda en ligne du compte.
    w.keyring
        .set(
            &SecretKey::for_caldav(account.id()),
            &Secret::new("x".into()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(w.remove(account.id()).await, Ok(()));
    assert_eq!(w.keyring.len(), 2, "secrets de l'autre compte touchés");
    assert!(
        w.keyring
            .get_sync(other.secret_key(Protocol::Imap).as_str())
            .is_some()
    );
    assert_eq!(w.accounts.list().await, Ok(vec![other]));
    assert_eq!(w.data.purged(), vec![account.id()]);
    assert!(
        w.tokens
            .discarded()
            .contains(&account.secret_key(Protocol::Imap).as_str().to_owned()),
        "jetons OAuth gardés en mémoire oubliés"
    );
    assert_eq!(
        w.remove(account.id()).await,
        Err(RemoveAccountError::NotFound)
    );
}

#[tokio::test(start_paused = true)]
async fn remove_does_not_wait_forever_on_the_keyring() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let AddAccountOutcome::Added(account) = w.add(request(Some(servers_of(&draft)))).await else {
        panic!("ajout");
    };
    if let Ok(mut f) = w.keyring.hang_delete.lock() {
        *f = true;
    }
    let removed =
        tokio::time::timeout(std::time::Duration::from_secs(120), w.remove(account.id())).await;
    assert!(
        matches!(removed, Ok(Err(RemoveAccountError::SecretStore(_)))),
        "{removed:?}"
    );
    assert_eq!(w.accounts.list().await.map(|l| l.len()), Ok(1));
}

#[tokio::test]
async fn remove_keeps_the_account_if_the_keyring_fails() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let AddAccountOutcome::Added(account) = w.add(request(Some(servers_of(&draft)))).await else {
        panic!("ajout");
    };
    if let Ok(mut f) = w.keyring.fail_delete.lock() {
        *f = true;
    }
    assert!(matches!(
        w.remove(account.id()).await,
        Err(RemoveAccountError::SecretStore(_))
    ));
    assert_eq!(w.accounts.list().await.map(|l| l.len()), Ok(1));
    assert!(w.data.purged().is_empty());
    assert_eq!(
        w.tokens.restored(),
        w.tokens.discarded(),
        "compte gardé : jetons de nouveau utilisables"
    );
    assert!(!w.tokens.restored().is_empty());
}

/// Dépôt dont la suppression échoue (base verrouillée, disque plein).
struct UndeletableAccounts<'a>(&'a InMemoryAccountRepository);

impl AccountRepository for UndeletableAccounts<'_> {
    async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
        self.0.list().await
    }
    async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
        self.0.get(id).await
    }
    async fn find_by_address(
        &self,
        address: &EmailAddress,
    ) -> Result<Option<Account>, AccountStoreError> {
        self.0.find_by_address(address).await
    }
    async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
        self.0.insert(draft).await
    }
    async fn delete(&self, _: AccountId) -> Result<bool, AccountStoreError> {
        Err(AccountStoreError::Store(norelly_domain::ports::StoreError(
            "base verrouillée".into(),
        )))
    }
    async fn record_oauth_subject(
        &self,
        id: AccountId,
        subject: &norelly_domain::oauth::OAuthSubject,
    ) -> Result<bool, AccountStoreError> {
        self.0.record_oauth_subject(id, subject).await
    }
    async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
        self.0.update_servers(account).await
    }
}

/// La base refuse la suppression après l'effacement des secrets : le compte
/// reste, et ses jetons redeviennent utilisables pour qu'une reconnexion
/// puisse les ranger.
#[tokio::test]
async fn remove_keeps_tokens_usable_if_the_database_fails() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let AddAccountOutcome::Added(account) = w.add(request(Some(servers_of(&draft)))).await else {
        panic!("ajout");
    };
    let removed = RemoveAccount {
        secrets: &w.keyring,
        accounts: &UndeletableAccounts(&w.accounts),
        local_data: &w.data,
        tokens: &w.tokens,
    }
    .execute(account.id())
    .await;
    assert!(
        matches!(removed, Err(RemoveAccountError::Storage(_))),
        "{removed:?}"
    );
    assert_eq!(w.accounts.list().await.map(|l| l.len()), Ok(1));
    assert!(w.data.purged().is_empty());
    assert_eq!(
        w.tokens.restored(),
        w.tokens.discarded(),
        "compte gardé : jetons de nouveau utilisables"
    );
}

/// Deux adresses (alias) avec le même identifiant sur le même serveur : un
/// secret chacune, et supprimer l'une ne touche pas l'autre.
#[tokio::test]
async fn aliases_on_the_same_login_keep_separate_secrets() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let AddAccountOutcome::Added(alice) = w.add(request(Some(servers_of(&draft)))).await else {
        panic!("ajout");
    };
    let alias = AddAccountRequest {
        address: EmailAddress::parse("contact@example.com").unwrap_or_else(|_| panic!("adresse")),
        password: Secret::new("autre".to_owned()),
        ..request(Some(servers_of(&draft)))
    };
    let AddAccountOutcome::Added(contact) = w.add(alias).await else {
        panic!("ajout de l'alias");
    };
    assert_ne!(
        alice.secret_key(Protocol::Imap),
        contact.secret_key(Protocol::Imap)
    );
    assert_eq!(
        w.keyring
            .get_sync(alice.secret_key(Protocol::Imap).as_str()),
        Some(PASSWORD.to_owned())
    );
    assert_eq!(w.remove(contact.id()).await, Ok(()));
    assert_eq!(
        w.keyring
            .get_sync(alice.secret_key(Protocol::Smtp).as_str()),
        Some(PASSWORD.to_owned()),
        "secret de l'autre compte supprimé"
    );
}

/// Un doublon détecté à l'insertion (ajouts simultanés) n'écrit ni ne
/// supprime aucun secret.
#[tokio::test]
async fn duplicate_at_insert_leaves_the_keyring_untouched() {
    let w = World::new();
    let draft = sample_account("alice@example.com", false);
    let AddAccountOutcome::Added(first) = w.add(request(Some(servers_of(&draft)))).await else {
        panic!("ajout");
    };
    // Simule la course : le dépôt refuse l'insertion alors que
    // `find_by_address` n'a rien vu.
    let racing = InMemoryAccountRepository::default();
    let _ = racing.insert(&draft).await;
    let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
    let discover = DiscoverSettings::new(
        w.autoconfig.clone(),
        FakeSrvResolver::default(),
        FakeProber::default(),
    );
    let before = w.keyring.len();
    let outcome = AddAccount {
        test: &test,
        discover: &discover,
        secrets: &w.keyring,
        accounts: &RacingRepository(racing),
    }
    .execute(request(Some(servers_of(&draft))))
    .await;
    assert_eq!(outcome, AddAccountOutcome::AlreadyExists);
    assert_eq!(w.keyring.len(), before);
    assert_eq!(
        w.keyring
            .get_sync(first.secret_key(Protocol::Imap).as_str()),
        Some(PASSWORD.to_owned())
    );
}

/// Dépôt dont `find_by_address` ne voit rien (course entre deux ajouts).
struct RacingRepository(InMemoryAccountRepository);

impl AccountRepository for RacingRepository {
    async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
        self.0.list().await
    }
    async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
        self.0.get(id).await
    }
    async fn find_by_address(
        &self,
        _: &EmailAddress,
    ) -> Result<Option<Account>, AccountStoreError> {
        Ok(None)
    }
    async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
        self.0.insert(draft).await
    }
    async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
        self.0.delete(id).await
    }
    async fn record_oauth_subject(
        &self,
        id: AccountId,
        subject: &norelly_domain::oauth::OAuthSubject,
    ) -> Result<bool, AccountStoreError> {
        self.0.record_oauth_subject(id, subject).await
    }
    async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
        self.0.update_servers(account).await
    }
}

/// Découverte avec SRV hors domaine : aucune connexion, révision demandée.
#[tokio::test]
async fn srv_outside_domain_is_never_used_without_review() {
    use norelly_domain::discovery::{SrvRecord, SrvService};
    use norelly_domain::endpoint::Host;
    let w = World::new();
    let srv = FakeSrvResolver::default();
    let rec = |host: &str, port| SrvRecord {
        priority: 0,
        weight: 0,
        port,
        target: Host::parse(host).ok(),
    };
    srv.set(
        SrvService::Imaps,
        "example.com",
        Ok(vec![rec("imap.attaquant.net", 993)]),
    );
    srv.set(
        SrvService::Submissions,
        "example.com",
        Ok(vec![rec("smtp.example.com", 465)]),
    );
    let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
    let discover = DiscoverSettings::new(w.autoconfig.clone(), srv, FakeProber::default());
    let outcome = AddAccount {
        test: &test,
        discover: &discover,
        secrets: &w.keyring,
        accounts: &w.accounts,
    }
    .execute(request(None))
    .await;
    assert!(
        matches!(outcome, AddAccountOutcome::NeedsReview(_)),
        "{outcome:?}"
    );
    assert!(
        w.servers.requests().is_empty(),
        "connexion vers un hôte non confirmé"
    );
}

#[tokio::test]
async fn trusting_a_changed_fingerprint_replaces_the_old_one() {
    use norelly_domain::endpoint::Host;
    let w = World::new();
    let host = Host::parse("imap.example.com").unwrap_or_else(|_| panic!("hôte"));
    let old = CertificateException {
        host: host.clone(),
        fingerprint: CertificateFingerprint::from_bytes([1; 32]),
    };
    let _ = w.exceptions.add(&old).await;
    let changed = CertificateRejection {
        host: host.clone(),
        fingerprint: CertificateFingerprint::from_bytes([2; 32]),
        issue: CertificateIssue::UnknownIssuer,
        fingerprint_changed: true,
        name_mismatch: false,
    };
    assert_eq!(trust_certificate(&w.exceptions, &changed).await, Ok(()));
    assert_eq!(
        w.exceptions.exceptions_for(&host).await,
        Ok(vec![CertificateException {
            host,
            fingerprint: changed.fingerprint,
        }])
    );
}

#[tokio::test]
async fn connect_request_uses_keyring_exceptions_and_plaintext_consent() {
    let account = sample_account("alice@example.com", true)
        .with_id(AccountId::new(3).unwrap_or_else(|_| panic!("id")));
    let keyring = Keyring::default();
    let exceptions = InMemoryCertificateExceptionStore::default();
    assert_eq!(
        connect_request(&account, Protocol::Imap, &keyring, &exceptions)
            .await
            .map(|_| ()),
        Err(ConnectRequestError::MissingSecret)
    );
    keyring
        .set(
            &account.secret_key(Protocol::Imap),
            &Secret::new("mdp".into()),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let exception = CertificateException {
        host: account.imap().endpoint.host().clone(),
        fingerprint: CertificateFingerprint::from_bytes([7; 32]),
    };
    exceptions
        .add(&exception)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let request = connect_request(&account, Protocol::Imap, &keyring, &exceptions)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(request.endpoint, account.imap().endpoint);
    assert_eq!(request.credentials.secret().expose(), "mdp");
    assert_eq!(request.certificate_exceptions, [exception]);
    assert_eq!(request.plaintext, account.plaintext_policy());
}

// ---------------------------------------------------------------------------
// Comptes OAuth
// ---------------------------------------------------------------------------

mod oauth {
    use std::sync::Arc;

    use norelly_domain::oauth::{OAuthConfig, OAuthIdentity, OAuthProvider, TokenError};
    use norelly_domain::ports::OAuthGrant;
    use norelly_test_support::contracts::{FakeOAuthClient, microsoft_identity};

    use super::*;
    use crate::oauth::TokenBroker;

    fn outlook() -> EmailAddress {
        EmailAddress::parse("alice@outlook.com").unwrap_or_else(|_| panic!("adresse"))
    }

    fn broker(grant: Option<OAuthGrant>) -> TokenBroker<FakeOAuthClient, Keyring> {
        let client = FakeOAuthClient::default();
        if let Ok(mut g) = client.grant.lock() {
            *g = grant;
        }
        // Fournisseurs utilisables quelle que soit la compilation (la CI
        // compile sans les identifiants Google).
        TokenBroker::new(client, Keyring::default(), Arc::new(|| 1_000)).with_configs(test_configs)
    }

    /// Configuration de test : identifiants Google factices, quelle que
    /// soit la compilation.
    fn test_configs(provider: OAuthProvider) -> OAuthConfig {
        match provider {
            OAuthProvider::Google => OAuthConfig {
                client_id: GOOGLE_TEST_CLIENT,
                client_secret: Some("norelly-test"),
                ..provider.config().clone()
            },
            OAuthProvider::Microsoft => provider.config().clone(),
        }
    }

    const GOOGLE_TEST_CLIENT: &str = "norelly-test.apps.googleusercontent.com";

    fn grant() -> Option<OAuthGrant> {
        grant_of("alice@outlook.com")
    }

    /// Jetons du compte `login` (identité de l'`id_token`).
    fn grant_of(login: &str) -> Option<OAuthGrant> {
        Some(OAuthGrant {
            access_token: Secret::new("acc".to_owned()),
            expires_in: 3_600,
            refresh_token: Some(Secret::new("r1".to_owned())),
            identity: Some(microsoft_identity(login)),
            granted_scopes: None,
        })
    }

    async fn add(w: &World, b: &TokenBroker<FakeOAuthClient, Keyring>) -> AddAccountOutcome {
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        AddOAuthAccount {
            test: &test,
            broker: b,
            accounts: &w.accounts,
        }
        .execute(
            AddOAuthAccountRequest {
                address: outlook(),
                display_name: None,
            },
            |_| {},
        )
        .await
    }

    #[tokio::test]
    async fn adds_microsoft_account_with_provider_servers_and_token() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        assert_eq!(account.oauth_provider(), Some(OAuthProvider::Microsoft));
        assert_eq!(
            account.imap().endpoint.host().as_str(),
            "outlook.office365.com"
        );
        assert_eq!(account.smtp().endpoint.security(), Security::StartTls);
        assert_eq!(account.imap().username.as_str(), "alice@outlook.com");
        let tested = w.servers.requests();
        assert_eq!(tested.len(), 2, "IMAP et SMTP testés");
        assert!(
            tested
                .iter()
                .all(|(_, r)| r.credentials.secret().expose() == "acc"
                    && r.credentials.kind() == norelly_domain::credentials::CredentialKind::OAuth2)
        );
        let key = account.secret_key(Protocol::Imap);
        assert_eq!(
            b.access_token(&OAuthSource {
                provider: OAuthProvider::Microsoft,
                refresh_key: key.clone(),
            })
            .await
            .map(|t| t.expose().to_owned()),
            Ok("acc".to_owned())
        );
    }

    #[tokio::test]
    async fn keyring_failure_on_oauth_add_leaves_no_token() {
        let w = World::new();
        let keyring = Keyring::default();
        // Écriture abandonnée d'un essai précédent, arrivée tardivement.
        let Ok(id) = AccountId::new(1) else { panic!() };
        let key = SecretKey::for_account(id, Protocol::Imap);
        if let Ok(mut m) = keyring.secrets.lock() {
            m.insert(key.as_str().to_owned(), "r1".to_owned());
        }
        if let Ok(mut f) = keyring.fail_set_after.lock() {
            *f = Some(0);
        }
        let client = FakeOAuthClient::default();
        if let Ok(mut g) = client.grant.lock() {
            *g = grant();
        }
        let b = TokenBroker::new(client, keyring, Arc::new(|| 1_000));
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::SecretStoreFailed(_)
        ));
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
        let source = OAuthSource {
            provider: OAuthProvider::Microsoft,
            refresh_key: key,
        };
        assert_eq!(
            b.access_token(&source).await.map(|_| ()),
            Err(AuthError::ReauthRequired),
            "aucun jeton laissé pour le compte non ajouté"
        );
    }

    /// Trousseau qui refuse le jeton, puis base qui refuse de retirer le
    /// compte : le compte reste, et une reconnexion peut ranger son jeton.
    #[tokio::test]
    async fn account_kept_after_a_failed_oauth_add_can_be_reconnected() {
        let w = World::new();
        let b = broker(grant());
        if let Ok(mut f) = b.secrets().fail_set_after.lock() {
            *f = Some(0);
        }
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        let outcome = AddOAuthAccount {
            test: &test,
            broker: &b,
            accounts: &UndeletableAccounts(&w.accounts),
        }
        .execute(
            AddOAuthAccountRequest {
                address: outlook(),
                display_name: None,
            },
            |_| {},
        )
        .await;
        assert!(
            matches!(outcome, AddAccountOutcome::SecretStoreFailed(_)),
            "{outcome:?}"
        );
        let Ok(Some(account)) = w.accounts.find_by_address(&outlook()).await else {
            panic!("compte retiré malgré le refus de la base");
        };
        if let Ok(mut f) = b.secrets().fail_set_after.lock() {
            *f = None;
        }
        let reconnected =
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id()).await;
        assert_eq!(reconnected.map(|r| r.account.id()), Ok(account.id()));
        assert_eq!(
            b.secrets()
                .get_sync(account.secret_key(Protocol::Imap).as_str())
                .as_deref(),
            Some("r1")
        );
    }

    #[tokio::test]
    async fn refused_sign_in_adds_nothing() {
        let w = World::new();
        assert_eq!(
            add(&w, &broker(None)).await,
            AddAccountOutcome::OAuthFailed(TokenError::Cancelled("access_denied".to_owned()))
        );
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
        let without_refresh = Some(OAuthGrant {
            refresh_token: None,
            ..grant().unwrap_or_else(|| panic!())
        });
        assert_eq!(
            add(&w, &broker(without_refresh)).await,
            AddAccountOutcome::OAuthFailed(TokenError::OfflineAccessRefused)
        );
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    /// Ajout de `alice@outlook.com` ; étapes annoncées à l'interface.
    async fn add_observed(
        w: &World,
        b: &TokenBroker<FakeOAuthClient, Keyring>,
    ) -> (AddAccountOutcome, Vec<OAuthSignInStep>) {
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        let mut steps = Vec::new();
        let outcome = AddOAuthAccount {
            test: &test,
            broker: b,
            accounts: &w.accounts,
        }
        .execute(
            AddOAuthAccountRequest {
                address: outlook(),
                display_name: None,
            },
            |step| steps.push(step),
        )
        .await;
        (outcome, steps)
    }

    /// Retour du navigateur retenu jusqu'au signal rendu.
    fn hold_browser(b: &TokenBroker<FakeOAuthClient, Keyring>) -> Arc<tokio::sync::Notify> {
        let hold = Arc::new(tokio::sync::Notify::new());
        if let Ok(mut h) = b.client().hold.lock() {
            *h = Some(Arc::clone(&hold));
        }
        hold
    }

    /// Attend que le navigateur ait été ouvert `n` fois.
    async fn browser_opened(b: &TokenBroker<FakeOAuthClient, Keyring>, n: usize) {
        while browser_sign_ins(b) < n {
            tokio::task::yield_now().await;
        }
    }

    /// `future`, s'il s'achève en moins de cinq secondes.
    async fn within_seconds<T>(
        future: impl Future<Output = T>,
    ) -> Result<T, tokio::time::error::Elapsed> {
        tokio::time::timeout(std::time::Duration::from_secs(5), future).await
    }

    fn abandoned(b: &TokenBroker<FakeOAuthClient, Keyring>) -> usize {
        b.client()
            .abandoned
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    #[tokio::test]
    async fn the_browser_is_announced_only_when_it_opens() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        let (outcome, steps) = add_observed(&w, &b).await;
        assert!(
            matches!(outcome, AddAccountOutcome::Added(_)),
            "{outcome:?}"
        );
        assert_eq!(
            steps,
            vec![OAuthSignInStep::BrowserOpened, OAuthSignInStep::SignedIn]
        );
        // Refus dans le navigateur : il a bien été ouvert, rien d'autre.
        let w = World::new();
        let (outcome, steps) = add_observed(&w, &broker(None)).await;
        assert!(matches!(outcome, AddAccountOutcome::OAuthFailed(_)));
        assert_eq!(steps, vec![OAuthSignInStep::BrowserOpened]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_kept_sign_in_is_reused_without_announcing_the_browser() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        let (outcome, steps) = add_observed(&w, &b).await;
        assert!(
            matches!(outcome, AddAccountOutcome::Added(_)),
            "{outcome:?}"
        );
        assert_eq!(steps, vec![OAuthSignInStep::SignedIn]);
        assert_eq!(browser_sign_ins(&b), 1);
    }

    #[tokio::test]
    async fn cancelling_stops_the_browser_wait_and_adds_nothing() {
        let w = World::new();
        let b = broker(grant());
        let hold = hold_browser(&b);
        let cancel = async {
            browser_opened(&b, 1).await;
            b.cancel_sign_in();
        };
        let Ok(((outcome, steps), ())) =
            within_seconds(async { tokio::join!(add_observed(&w, &b), cancel) }).await
        else {
            panic!("attente du navigateur non arrêtée");
        };
        assert!(
            matches!(
                outcome,
                AddAccountOutcome::OAuthFailed(TokenError::Cancelled(_))
            ),
            "{outcome:?}"
        );
        assert_eq!(steps, vec![OAuthSignInStep::BrowserOpened]);
        // L'attente du navigateur a été abandonnée : un retour tardif ne
        // livre plus rien.
        assert_eq!(abandoned(&b), 1);
        hold.notify_waiters();
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    #[tokio::test]
    async fn a_google_sign_in_cancelled_by_norelly_is_not_a_google_refusal() {
        let w = World::new();
        let b = broker(gmail_grant(Some("openid email https://mail.google.com/")));
        let _hold = hold_browser(&b);
        let cancel = async {
            browser_opened(&b, 1).await;
            b.cancel_sign_in();
        };
        let Ok((outcome, ())) =
            within_seconds(async { tokio::join!(add_gmail(&w, &b), cancel) }).await
        else {
            panic!("attente du navigateur non arrêtée");
        };
        assert!(
            matches!(
                outcome,
                AddAccountOutcome::OAuthFailed(TokenError::Cancelled(_))
            ),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn a_cancel_after_the_browser_returned_saves_nothing() {
        // Annulation arrivée pendant le test des serveurs (retour du
        // navigateur au moment du clic) : rien n'est enregistré.
        let w = World::new();
        let b = Arc::new(broker(grant()));
        let cancel = Arc::clone(&b);
        w.servers.on_connect(move || cancel.cancel_sign_in());
        let outcome = add(&w, &b).await;
        assert!(
            matches!(
                outcome,
                AddAccountOutcome::OAuthFailed(TokenError::Cancelled(_))
            ),
            "{outcome:?}"
        );
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancel_during_a_failing_test_keeps_no_sign_in() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        let b = Arc::new(b);
        let cancel = Arc::clone(&b);
        w.servers.on_connect(move || cancel.cancel_sign_in());
        silent_imap(&w);
        let _ = add(&w, &b).await;
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
    }

    #[tokio::test]
    async fn an_earlier_cancel_does_not_stop_the_next_sign_in() {
        let w = World::new();
        let b = broker(grant());
        b.cancel_sign_in();
        assert!(matches!(add(&w, &b).await, AddAccountOutcome::Added(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_forgets_the_kept_sign_in() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        assert!(b.has_pending(OAuthProvider::Microsoft, &outlook()));
        b.cancel_sign_in();
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
        assert!(matches!(add(&w, &b).await, AddAccountOutcome::Added(_)));
        assert_eq!(browser_sign_ins(&b), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn the_kept_sign_in_is_forgotten_when_the_account_already_exists() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        // Le compte a été ajouté entre-temps par un autre moyen.
        let (imap, smtp) =
            oauth_servers(OAuthProvider::Microsoft, &outlook()).unwrap_or_else(|e| panic!("{e}"));
        let Ok(draft) = AccountDraft::new(
            DisplayName::from_address(&outlook()),
            outlook(),
            imap,
            smtp,
            &PlaintextPolicy::deny_all(),
        ) else {
            panic!("brouillon invalide");
        };
        assert!(w.accounts.insert(&draft).await.is_ok());
        assert_eq!(add(&w, &b).await, AddAccountOutcome::AlreadyExists);
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
    }

    async fn add_gmail(w: &World, b: &TokenBroker<FakeOAuthClient, Keyring>) -> AddAccountOutcome {
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        AddOAuthAccount {
            test: &test,
            broker: b,
            accounts: &w.accounts,
        }
        .execute(
            AddOAuthAccountRequest {
                address: EmailAddress::parse("alice@gmail.com")
                    .unwrap_or_else(|_| panic!("adresse")),
                display_name: None,
            },
            |_| {},
        )
        .await
    }

    #[tokio::test]
    async fn adds_google_account_on_gmail_servers() {
        let w = World::new();
        let b = broker(gmail_grant(None));
        let AddAccountOutcome::Added(account) = add_gmail(&w, &b).await else {
            panic!("compte non ajouté");
        };
        assert_eq!(account.oauth_provider(), Some(OAuthProvider::Google));
        assert_eq!(account.imap().endpoint.host().as_str(), "imap.gmail.com");
        assert_eq!(account.smtp().endpoint.host().as_str(), "smtp.gmail.com");
        assert_eq!(account.smtp().endpoint.security(), Security::StartTls);
    }

    #[tokio::test]
    async fn address_without_provider_is_refused_before_sign_in() {
        let w = World::new();
        let client = FakeOAuthClient::default();
        if let Ok(mut g) = client.grant.lock() {
            *g = grant_of("alice@societe.fr");
        }
        let b = TokenBroker::new(client, Keyring::default(), Arc::new(|| 1_000));
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        let outcome = AddOAuthAccount {
            test: &test,
            broker: &b,
            accounts: &w.accounts,
        }
        .execute(
            AddOAuthAccountRequest {
                address: EmailAddress::parse("alice@societe.fr")
                    .unwrap_or_else(|_| panic!("adresse")),
                display_name: None,
            },
            |_| {},
        )
        .await;
        assert!(
            matches!(outcome, AddAccountOutcome::Invalid(_)),
            "{outcome:?}"
        );
        assert_eq!(browser_sign_ins(&b), 0, "navigateur jamais ouvert");
        assert!(w.servers.requests().is_empty(), "aucun serveur contacté");
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    fn gmail_grant(granted_scopes: Option<&str>) -> Option<OAuthGrant> {
        Some(OAuthGrant {
            identity: Some(OAuthIdentity {
                preferred_username: None,
                email: Some("alice@gmail.com".to_owned()),
                issuer: Some("https://accounts.google.com".to_owned()),
                audience: vec![GOOGLE_TEST_CLIENT.to_owned()],
                email_verified: Some(true),
                tenant: None,
                subject: None,
            }),
            granted_scopes: granted_scopes.map(str::to_owned),
            ..grant().unwrap_or_else(|| panic!())
        })
    }

    #[tokio::test]
    async fn google_sign_in_without_mail_access_is_refused_at_add_and_reconnect() {
        let w = World::new();
        assert_eq!(
            add_gmail(&w, &broker(gmail_grant(Some("openid email")))).await,
            AddAccountOutcome::OAuthFailed(TokenError::MailAccessRefused)
        );
        assert!(w.servers.requests().is_empty(), "aucun serveur contacté");
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
        let b = broker(gmail_grant(Some("openid https://mail.google.com/ email")));
        let AddAccountOutcome::Added(account) = add_gmail(&w, &b).await else {
            panic!("compte non ajouté");
        };
        if let Ok(mut g) = b.client().grant.lock() {
            *g = gmail_grant(Some("openid email"));
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|_| ()),
            Err(ReconnectError::OAuth(TokenError::MailAccessRefused))
        );
    }

    #[tokio::test]
    async fn google_identity_must_be_verified_and_issued_for_norelly() {
        let w = World::new();
        let unverified = gmail_grant(None).map(|g| OAuthGrant {
            identity: g.identity.map(|i| OAuthIdentity {
                email_verified: Some(false),
                ..i
            }),
            ..g
        });
        assert_eq!(
            add_gmail(&w, &broker(unverified)).await,
            AddAccountOutcome::OAuthFailed(TokenError::WrongAccount)
        );
        let other_app = gmail_grant(None).map(|g| OAuthGrant {
            identity: g.identity.map(|i| OAuthIdentity {
                audience: vec!["autre.apps.googleusercontent.com".to_owned()],
                ..i
            }),
            ..g
        });
        assert!(matches!(
            add_gmail(&w, &broker(other_app)).await,
            AddAccountOutcome::OAuthFailed(TokenError::Protocol(_))
        ));
        assert!(w.servers.requests().is_empty(), "aucun serveur contacté");
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    #[tokio::test]
    async fn unconfigured_provider_neither_adds_nor_reconnects() {
        let w = World::new();
        let b = broker(gmail_grant(None));
        let AddAccountOutcome::Added(account) = add_gmail(&w, &b).await else {
            panic!("compte non ajouté");
        };
        let b = broker(gmail_grant(None)).with_configs(|p| match p {
            OAuthProvider::Google => OAuthConfig {
                client_id: "",
                client_secret: Some(""),
                ..p.config().clone()
            },
            OAuthProvider::Microsoft => p.config().clone(),
        });
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|_| ()),
            Err(ReconnectError::OAuth(TokenError::ProviderNotConfigured))
        );
        let w2 = World::new();
        assert_eq!(
            add_gmail(&w2, &b).await,
            AddAccountOutcome::OAuthFailed(TokenError::ProviderNotConfigured)
        );
        assert!(
            b.client().authorizations.lock().is_ok_and(|a| a.is_empty()),
            "navigateur jamais ouvert"
        );
    }

    #[tokio::test]
    async fn abandoned_google_sign_in_points_to_app_password() {
        let w = World::new();
        assert_eq!(
            add_gmail(&w, &broker(None)).await,
            AddAccountOutcome::OAuthFailed(TokenError::GoogleSignInRefused)
        );
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    #[tokio::test]
    async fn smtp_disabled_on_mailbox_is_explained() {
        let w = World::new();
        let (_, smtp) =
            oauth_servers(OAuthProvider::Microsoft, &outlook()).unwrap_or_else(|e| panic!("{e}"));
        w.servers.set(
            &smtp.endpoint,
            Err(ConnectionError::Authentication(AuthError::Rejected {
                message:
                    "535 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled"
                        .to_owned(),
            })),
        );
        let outcome = add(&w, &broker(grant())).await;
        assert!(
            matches!(
                outcome,
                AddAccountOutcome::ConnectionFailed {
                    protocol: Protocol::Smtp,
                    advice: Some(AuthenticationAdvice::MicrosoftSmtpDisabled),
                    ..
                }
            ),
            "{outcome:?}"
        );
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    fn not_connected() -> ConnectionError {
        ConnectionError::Authentication(AuthError::Rejected {
            message: "User is authenticated but not connected.".to_owned(),
        })
    }

    fn imap_endpoint() -> norelly_domain::endpoint::ServerEndpoint {
        let (imap, _) =
            oauth_servers(OAuthProvider::Microsoft, &outlook()).unwrap_or_else(|e| panic!("{e}"));
        imap.endpoint
    }

    fn imap_attempts(w: &World) -> usize {
        w.servers
            .requests()
            .iter()
            .filter(|(p, _)| *p == Protocol::Imap)
            .count()
    }

    #[tokio::test(start_paused = true)]
    async fn intermittent_mailbox_binding_failure_is_retried() {
        let w = World::new();
        w.servers
            .fail_first(&imap_endpoint(), vec![not_connected(), not_connected()]);
        assert!(matches!(
            add(&w, &broker(grant())).await,
            AddAccountOutcome::Added(_)
        ));
        assert_eq!(imap_attempts(&w), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn persistent_mailbox_binding_failure_is_explained() {
        let w = World::new();
        w.servers.set(&imap_endpoint(), Err(not_connected()));
        let outcome = add(&w, &broker(grant())).await;
        assert!(
            matches!(
                outcome,
                AddAccountOutcome::ConnectionFailed {
                    protocol: Protocol::Imap,
                    advice: Some(AuthenticationAdvice::MicrosoftImapUnavailable),
                    ..
                }
            ),
            "{outcome:?}"
        );
        assert_eq!(imap_attempts(&w), OAUTH_IMAP_ATTEMPTS);
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    /// Gestionnaire de jetons dont l'horloge avance à la demande.
    fn broker_with_clock(
        grant: Option<OAuthGrant>,
    ) -> (
        TokenBroker<FakeOAuthClient, Keyring>,
        Arc<std::sync::atomic::AtomicU64>,
    ) {
        let client = FakeOAuthClient::default();
        if let Ok(mut g) = client.grant.lock() {
            *g = grant;
        }
        let now = Arc::new(std::sync::atomic::AtomicU64::new(1_000));
        let clock = Arc::clone(&now);
        let broker = TokenBroker::new(
            client,
            Keyring::default(),
            Arc::new(move || clock.load(std::sync::atomic::Ordering::SeqCst)),
        );
        (broker, now)
    }

    fn browser_sign_ins(b: &TokenBroker<FakeOAuthClient, Keyring>) -> usize {
        b.client().authorizations.lock().map_or(0, |a| a.len())
    }

    fn silent_imap(w: &World) {
        let silent = ConnectionError::Timeout(norelly_domain::connection::TimeoutStage::Response);
        w.servers.fail_first(
            &imap_endpoint(),
            vec![silent; norelly_domain::connection::CONNECTION_ATTEMPTS],
        );
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_a_failed_add_does_not_reopen_the_browser() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        assert!(b.has_pending(OAuthProvider::Microsoft, &outlook()));
        assert!(matches!(add(&w, &b).await, AddAccountOutcome::Added(_)));
        assert_eq!(browser_sign_ins(&b), 1);
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
    }

    #[tokio::test(start_paused = true)]
    async fn kept_sign_in_expires() {
        let w = World::new();
        let (b, now) = broker_with_clock(grant());
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        now.fetch_add(
            norelly_domain::oauth::PENDING_AUTHORIZATION_MAX_AGE_SECS,
            std::sync::atomic::Ordering::SeqCst,
        );
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
        assert!(matches!(add(&w, &b).await, AddAccountOutcome::Added(_)));
        assert_eq!(browser_sign_ins(&b), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn refused_sign_in_is_not_kept() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        w.servers.set(
            &imap_endpoint(),
            Err(ConnectionError::Authentication(AuthError::Rejected {
                message: "AUTHENTICATE failed.".to_owned(),
            })),
        );
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
    }

    #[tokio::test(start_paused = true)]
    async fn reused_sign_in_is_not_kept_again() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
        assert!(matches!(add(&w, &b).await, AddAccountOutcome::Added(_)));
        assert_eq!(browser_sign_ins(&b), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn kept_sign_in_age_counts_from_the_browser_sign_in() {
        let w = World::new();
        let (b, now) = broker_with_clock(grant());
        // L'horloge avance pendant les essais : 9 min après la connexion
        // dans le navigateur, puis encore 2 min avant le nouvel essai.
        let clock = Arc::clone(&now);
        w.servers.on_connect(move || {
            clock.fetch_add(180, std::sync::atomic::Ordering::SeqCst);
        });
        silent_imap(&w);
        assert!(matches!(
            add(&w, &b).await,
            AddAccountOutcome::ConnectionFailed { .. }
        ));
        now.fetch_add(120, std::sync::atomic::Ordering::SeqCst);
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
    }

    #[tokio::test(start_paused = true)]
    async fn silent_send_server_still_adds_the_oauth_account() {
        let w = World::new();
        let (b, _) = broker_with_clock(grant());
        let (_, smtp) =
            oauth_servers(OAuthProvider::Microsoft, &outlook()).unwrap_or_else(|e| panic!("{e}"));
        w.servers.set(
            &smtp.endpoint,
            Err(ConnectionError::Timeout(
                norelly_domain::connection::TimeoutStage::Response,
            )),
        );
        let outcome = add(&w, &b).await;
        assert!(
            matches!(outcome, AddAccountOutcome::AddedSendUnchecked(_)),
            "{outcome:?}"
        );
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
        assert!(w.accounts.list().await.is_ok_and(|l| l.len() == 1));
    }

    /// Serveur d'envoi coupé ou bloqué avant la fin du chiffrement : c'est
    /// ce que produirait un réseau qui intercepte la connexion ; l'ajout
    /// échoue au lieu de laisser l'envoi « à vérifier ».
    #[tokio::test(start_paused = true)]
    async fn send_server_cut_before_encryption_blocks_the_oauth_account() {
        for error in [
            ConnectionError::ClosedBeforeEncryption,
            ConnectionError::Timeout(norelly_domain::connection::TimeoutStage::TlsHandshake),
        ] {
            let w = World::new();
            let (b, _) = broker_with_clock(grant());
            let (_, smtp) = oauth_servers(OAuthProvider::Microsoft, &outlook())
                .unwrap_or_else(|e| panic!("{e}"));
            w.servers.set(&smtp.endpoint, Err(error.clone()));
            let outcome = add(&w, &b).await;
            assert_eq!(
                outcome,
                AddAccountOutcome::ConnectionFailed {
                    protocol: Protocol::Smtp,
                    outcome: TestConnectionOutcome::Network(error),
                    advice: None,
                }
            );
            assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
        }
    }

    #[tokio::test]
    async fn reconnect_replaces_refresh_token() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        if let Ok(mut g) = b.client().grant.lock() {
            *g = Some(OAuthGrant {
                access_token: Secret::new("neuf".to_owned()),
                expires_in: 3_600,
                refresh_token: Some(Secret::new("r-neuf".to_owned())),
                identity: grant().and_then(|g| g.identity),
                granted_scopes: None,
            });
        }
        let reconnected =
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id()).await;
        assert_eq!(reconnected.map(|r| r.account.id()), Ok(account.id()));
        let source = OAuthSource {
            provider: OAuthProvider::Microsoft,
            refresh_key: account.secret_key(Protocol::Imap),
        };
        assert_eq!(
            b.access_token(&source).await.map(|t| t.expose().to_owned()),
            Ok("neuf".to_owned())
        );
        if let Ok(mut g) = b.client().grant.lock() {
            *g = Some(OAuthGrant {
                refresh_token: None,
                ..grant().unwrap_or_else(|| panic!())
            });
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|_| ()),
            Err(ReconnectError::OAuth(TokenError::OfflineAccessRefused))
        );
        let Ok(missing) = AccountId::new(999) else {
            panic!()
        };
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), missing)
                .await
                .map(|_| ()),
            Err(ReconnectError::NotFound)
        );
    }

    #[tokio::test]
    async fn sign_in_with_another_account_adds_nothing() {
        let w = World::new();
        let b = broker(grant_of("mallory@outlook.com"));
        assert_eq!(
            add(&w, &b).await,
            AddAccountOutcome::OAuthFailed(TokenError::WrongAccount)
        );
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
        // Le jeton d'un autre compte n'est présenté à aucun serveur.
        assert!(w.servers.requests().is_empty());
        // Les jetons d'un autre compte ne resservent pas au prochain essai.
        assert!(!b.has_pending(OAuthProvider::Microsoft, &outlook()));
        let without_identity = Some(OAuthGrant {
            identity: None,
            ..grant().unwrap_or_else(|| panic!())
        });
        assert!(matches!(
            add(&w, &broker(without_identity)).await,
            AddAccountOutcome::OAuthFailed(TokenError::Protocol(_))
        ));
        assert!(w.accounts.list().await.is_ok_and(|l| l.is_empty()));
    }

    /// L'utilisateur clique « Se reconnecter », supprime le compte pendant
    /// que le navigateur est ouvert, puis termine la connexion : rien n'est
    /// rangé, et la reconnexion rapporte un compte introuvable (la
    /// synchronisation n'est pas relancée).
    #[tokio::test]
    async fn account_removed_during_a_reconnection_keeps_nothing() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        if let Ok(mut g) = b.client().grant.lock() {
            *g = Some(OAuthGrant {
                access_token: Secret::new("neuf".to_owned()),
                refresh_token: Some(Secret::new("r-neuf".to_owned())),
                ..grant().unwrap_or_else(|| panic!())
            });
        }
        let hold = hold_browser(&b);
        let locks = AccountLocks::default();
        let remove = async {
            // Navigateur ouvert une seconde fois : celui de la reconnexion.
            browser_opened(&b, 2).await;
            // Comme la commande : le compte est tenu pendant la suppression,
            // sans attendre le navigateur de la reconnexion.
            let _held = locks.lock(account.id()).await;
            let removed = RemoveAccount {
                secrets: b.secrets(),
                accounts: &w.accounts,
                local_data: &w.data,
                tokens: &b,
            }
            .execute(account.id())
            .await;
            hold.notify_one();
            removed
        };
        let (reconnected, removed) = within_seconds(async {
            tokio::join!(
                reconnect_oauth_account(&b, &w.accounts, &locks, account.id()),
                remove
            )
        })
        .await
        .unwrap_or_else(|_| panic!("suppression bloquée par la reconnexion"));
        assert_eq!(removed, Ok(()));
        assert_eq!(
            reconnected.map(|r| r.account.id()),
            Err(ReconnectError::NotFound),
            "reconnexion d'un compte supprimé"
        );
        let key = account.secret_key(Protocol::Imap);
        assert_eq!(b.secrets().get_sync(key.as_str()), None, "jeton rangé");
        assert_eq!(
            b.access_token(&OAuthSource {
                provider: OAuthProvider::Microsoft,
                refresh_key: key,
            })
            .await
            .map(|_| ()),
            Err(AuthError::ReauthRequired),
            "jeton gardé en mémoire"
        );
    }

    /// Dépôt qui rend `then` à partir de la seconde lecture (compte remplacé
    /// pendant la connexion dans le navigateur).
    struct Replaced<'a> {
        inner: &'a InMemoryAccountRepository,
        then: Account,
        reads: Mutex<usize>,
    }

    impl AccountRepository for Replaced<'_> {
        async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
            self.inner.list().await
        }
        async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
            let first = self.reads.lock().map(|mut n| {
                *n += 1;
                *n == 1
            });
            if first.unwrap_or(false) {
                self.inner.get(id).await
            } else {
                Ok(Some(self.then.clone()))
            }
        }
        async fn find_by_address(
            &self,
            address: &EmailAddress,
        ) -> Result<Option<Account>, AccountStoreError> {
            self.inner.find_by_address(address).await
        }
        async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
            self.inner.insert(draft).await
        }
        async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
            self.inner.delete(id).await
        }
        async fn record_oauth_subject(
            &self,
            id: AccountId,
            subject: &norelly_domain::oauth::OAuthSubject,
        ) -> Result<bool, AccountStoreError> {
            self.inner.record_oauth_subject(id, subject).await
        }
        async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
            self.inner.update_servers(account).await
        }
    }

    /// Le compte relu au retour du navigateur n'est plus celui dont
    /// l'identité a été vérifiée : rien n'est rangé.
    #[tokio::test]
    async fn reconnection_of_a_replaced_account_keeps_nothing() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        let other = w
            .accounts
            .insert(&sample_account("bob@outlook.com", false).with_oauth(OAuthProvider::Microsoft))
            .await
            .unwrap_or_else(|e| panic!("compte : {e}"));
        if let Ok(mut g) = b.client().grant.lock() {
            *g = Some(OAuthGrant {
                refresh_token: Some(Secret::new("r-neuf".to_owned())),
                ..grant().unwrap_or_else(|| panic!())
            });
        }
        // Même identifiant relu, mais autre adresse ; puis autre compte.
        let same_id_other_address = sample_account("bob@outlook.com", false)
            .with_oauth(OAuthProvider::Microsoft)
            .with_id(account.id());
        for then in [same_id_other_address, other] {
            let replaced = Replaced {
                inner: &w.accounts,
                then,
                reads: Mutex::new(0),
            };
            let reconnected =
                reconnect_oauth_account(&b, &replaced, &AccountLocks::default(), account.id())
                    .await;
            assert_eq!(
                reconnected.map(|r| r.account.id()),
                Err(ReconnectError::NotFound)
            );
            assert_eq!(
                b.secrets()
                    .get_sync(account.secret_key(Protocol::Imap).as_str())
                    .as_deref(),
                Some("r1"),
                "nouveau jeton rangé"
            );
        }
    }

    /// Une suppression demandée après la reconnexion attend que l'appelant
    /// ait relancé la synchronisation (garde lâchée).
    #[tokio::test]
    async fn reconnected_account_stays_held_until_released() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        let locks = AccountLocks::default();
        let Ok(reconnected) = reconnect_oauth_account(&b, &w.accounts, &locks, account.id()).await
        else {
            panic!("reconnexion refusée");
        };
        let short = std::time::Duration::from_millis(50);
        assert!(
            tokio::time::timeout(short, locks.lock(account.id()))
                .await
                .is_err(),
            "suppression possible avant la relance de la synchronisation"
        );
        drop(reconnected);
        assert!(
            tokio::time::timeout(short, locks.lock(account.id()))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn reconnect_with_another_account_keeps_the_old_token() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        if let Ok(mut g) = b.client().grant.lock() {
            *g = Some(OAuthGrant {
                access_token: Secret::new("autre".to_owned()),
                ..grant_of("mallory@outlook.com").unwrap_or_else(|| panic!())
            });
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|r| r.account.id()),
            Err(ReconnectError::OAuth(TokenError::WrongAccount))
        );
        let source = OAuthSource {
            provider: OAuthProvider::Microsoft,
            refresh_key: account.secret_key(Protocol::Imap),
        };
        assert_eq!(
            b.access_token(&source).await.map(|t| t.expose().to_owned()),
            Ok("acc".to_owned())
        );
    }

    fn oid(raw: &str) -> norelly_domain::oauth::OAuthSubject {
        norelly_domain::oauth::OAuthSubject::parse(raw)
            .unwrap_or_else(|| panic!("identifiant valide refusé : {raw}"))
    }

    /// Jetons du compte d'identifiant stable `subject`, connecté sous
    /// l'identifiant `login`.
    fn grant_with(login: &str, subject: Option<&str>) -> Option<OAuthGrant> {
        grant_of(login).map(|g| OAuthGrant {
            refresh_token: Some(Secret::new("r-neuf".to_owned())),
            identity: g.identity.map(|i| OAuthIdentity {
                subject: subject.map(oid),
                ..i
            }),
            ..g
        })
    }

    fn refresh_token_of(
        b: &TokenBroker<FakeOAuthClient, Keyring>,
        account: &Account,
    ) -> Option<String> {
        b.secrets()
            .get_sync(account.secret_key(Protocol::Imap).as_str())
    }

    #[tokio::test]
    async fn added_microsoft_account_keeps_its_stable_subject() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        assert_eq!(account.oauth_subject(), Some(&oid("oid-alice@outlook.com")));
        assert_eq!(
            w.accounts
                .get(account.id())
                .await
                .ok()
                .flatten()
                .and_then(|a| a.oauth_subject().cloned()),
            Some(oid("oid-alice@outlook.com")),
            "identifiant non enregistré"
        );
    }

    /// Compte reconnu à son identifiant stable : l'adresse principale a pu
    /// changer chez Microsoft ; un autre compte qui annonce l'adresse est
    /// refusé.
    #[tokio::test]
    async fn reconnection_requires_the_recorded_subject() {
        let w = World::new();
        let b = broker(grant());
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        if let Ok(mut g) = b.client().grant.lock() {
            *g = grant_with("alice@outlook.com", Some("oid-mallory"));
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|r| r.account.id()),
            Err(ReconnectError::OAuth(TokenError::WrongAccount))
        );
        assert_eq!(refresh_token_of(&b, &account).as_deref(), Some("r1"));
        if let Ok(mut g) = b.client().grant.lock() {
            *g = grant_with("alice.nouvelle@outlook.com", Some("oid-alice@outlook.com"));
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|r| r.account.id()),
            Ok(account.id())
        );
        assert_eq!(refresh_token_of(&b, &account).as_deref(), Some("r-neuf"));
    }

    /// Compte ajouté avant que Norelly n'enregistre l'identifiant stable :
    /// la reconnexion compare l'adresse, puis enregistre l'identifiant.
    #[tokio::test]
    async fn reconnection_of_an_account_without_subject_checks_the_address_and_records_it() {
        let w = World::new();
        let b = broker(grant_with("alice@outlook.com", None));
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        assert_eq!(account.oauth_subject(), None);
        let recorded = || async {
            w.accounts
                .get(account.id())
                .await
                .ok()
                .flatten()
                .and_then(|a| a.oauth_subject().cloned())
        };
        if let Ok(mut g) = b.client().grant.lock() {
            *g = grant_with("mallory@outlook.com", Some("oid-mallory"));
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|r| r.account.id()),
            Err(ReconnectError::OAuth(TokenError::WrongAccount))
        );
        assert_eq!(
            recorded().await,
            None,
            "identifiant d'un autre compte enregistré"
        );
        if let Ok(mut g) = b.client().grant.lock() {
            *g = grant_with("alice@outlook.com", Some("oid-alice"));
        }
        let reconnected =
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id()).await;
        assert_eq!(
            reconnected.map(|r| r.account.oauth_subject().cloned()),
            Ok(Some(oid("oid-alice")))
        );
        assert_eq!(recorded().await, Some(oid("oid-alice")));
        // Dès lors, seul ce compte est reconnu, même sous l'adresse.
        if let Ok(mut g) = b.client().grant.lock() {
            *g = grant_with("alice@outlook.com", Some("oid-autre"));
        }
        assert_eq!(
            reconnect_oauth_account(&b, &w.accounts, &AccountLocks::default(), account.id())
                .await
                .map(|r| r.account.id()),
            Err(ReconnectError::OAuth(TokenError::WrongAccount))
        );
    }

    /// Dépôt qui refuse d'enregistrer l'identifiant stable : en erreur
    /// (`failing`), ou parce qu'il en tient déjà un.
    struct Unrecordable<'a>(&'a InMemoryAccountRepository, bool);

    impl AccountRepository for Unrecordable<'_> {
        async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
            self.0.list().await
        }
        async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
            self.0.get(id).await
        }
        async fn find_by_address(
            &self,
            address: &EmailAddress,
        ) -> Result<Option<Account>, AccountStoreError> {
            self.0.find_by_address(address).await
        }
        async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
            self.0.insert(draft).await
        }
        async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
            self.0.delete(id).await
        }
        async fn record_oauth_subject(
            &self,
            _: AccountId,
            _: &norelly_domain::oauth::OAuthSubject,
        ) -> Result<bool, AccountStoreError> {
            if self.1 {
                Err(AccountStoreError::Store(norelly_domain::ports::StoreError(
                    "base verrouillée".into(),
                )))
            } else {
                Ok(false)
            }
        }
        async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
            self.0.update_servers(account).await
        }
    }

    /// L'identifiant stable ne peut pas être enregistré : la reconnexion
    /// échoue sans ranger les nouveaux jetons (elle pourra être refaite).
    #[tokio::test]
    async fn reconnection_whose_subject_cannot_be_recorded_keeps_the_old_token() {
        let w = World::new();
        let b = broker(grant().map(|g| OAuthGrant {
            identity: g.identity.map(|i| OAuthIdentity { subject: None, ..i }),
            ..g
        }));
        let AddAccountOutcome::Added(account) = add(&w, &b).await else {
            panic!("compte non ajouté");
        };
        assert_eq!(refresh_token_of(&b, &account).as_deref(), Some("r1"));
        if let Ok(mut g) = b.client().grant.lock() {
            *g = grant_with("alice@outlook.com", Some("oid-alice"));
        }
        assert!(matches!(
            reconnect_oauth_account(
                &b,
                &Unrecordable(&w.accounts, true),
                &AccountLocks::default(),
                account.id()
            )
            .await,
            Err(ReconnectError::Storage(_))
        ));
        assert_eq!(refresh_token_of(&b, &account).as_deref(), Some("r1"));
        // Identifiant enregistré entre-temps par ailleurs : ce n'est plus
        // le compte vérifié, rien n'est rangé.
        assert_eq!(
            reconnect_oauth_account(
                &b,
                &Unrecordable(&w.accounts, false),
                &AccountLocks::default(),
                account.id()
            )
            .await
            .map(|r| r.account.id()),
            Err(ReconnectError::NotFound)
        );
        assert_eq!(refresh_token_of(&b, &account).as_deref(), Some("r1"));
    }
}

/// Compte à mot de passe enregistré, son secret au trousseau.
async fn saved_account(w: &World, address: &str) -> Account {
    let draft = sample_account(address, false);
    let account = w
        .accounts
        .insert(&draft)
        .await
        .unwrap_or_else(|e| panic!("compte : {e}"));
    for protocol in [Protocol::Imap, Protocol::Smtp] {
        let _ = w
            .keyring
            .set(
                &account.secret_key(protocol),
                &Secret::new(PASSWORD.to_owned()),
            )
            .await;
    }
    account
}

fn rejected_login() -> ConnectionError {
    ConnectionError::Authentication(AuthError::Rejected {
        message: "[AUTHENTICATIONFAILED] Invalid credentials".into(),
    })
}

mod saved_account_failure {
    use super::*;

    #[tokio::test]
    async fn revoked_google_app_password_is_explained() {
        let w = World::new();
        let account = saved_account(&w, "alice@gmail.com").await;
        assert_eq!(
            saved_account_failure_advice(&w.exceptions, &account, &rejected_login()).await,
            Some(AuthenticationAdvice::GoogleAppPassword)
        );
    }

    #[tokio::test]
    async fn an_exception_on_either_server_withholds_the_advice() {
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            let w = World::new();
            let account = saved_account(&w, "alice@gmail.com").await;
            let _ = w
                .exceptions
                .add(&CertificateException {
                    host: account.server(protocol).endpoint.host().clone(),
                    fingerprint: CertificateFingerprint::from_bytes([3; 32]),
                })
                .await;
            assert_eq!(
                saved_account_failure_advice(&w.exceptions, &account, &rejected_login()).await,
                None,
                "{protocol:?}"
            );
        }
    }

    #[tokio::test]
    async fn other_failures_and_other_servers_get_no_advice() {
        let w = World::new();
        let google = saved_account(&w, "alice@gmail.com").await;
        assert_eq!(
            saved_account_failure_advice(&w.exceptions, &google, &ConnectionError::Closed).await,
            None
        );
        let other = saved_account(&w, "bob@example.com").await;
        assert_eq!(
            saved_account_failure_advice(&w.exceptions, &other, &rejected_login()).await,
            None
        );
    }
}

mod change_password {
    use super::*;

    const NEW: &str = "abcd efgh ijkl mnop";

    async fn change(w: &World, id: AccountId) -> Result<Account, ChangePasswordError> {
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        ChangePassword {
            test: &test,
            secrets: &w.keyring,
            accounts: &w.accounts,
        }
        .execute(id, Secret::new(NEW.to_owned()))
        .await
    }

    fn stored(w: &World, account: &Account, protocol: Protocol) -> Option<String> {
        w.keyring.get_sync(account.secret_key(protocol).as_str())
    }

    #[tokio::test]
    async fn new_password_is_tested_on_both_servers_then_stored() {
        let w = World::new();
        let account = saved_account(&w, "alice@gmail.com").await;
        assert_eq!(change(&w, account.id()).await, Ok(account.clone()));
        let requests = w.servers.requests();
        assert_eq!(
            requests.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
            [Protocol::Imap, Protocol::Smtp]
        );
        assert!(
            requests
                .iter()
                .all(|(_, r)| r.credentials.secret().expose() == NEW)
        );
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            assert_eq!(stored(&w, &account, protocol), Some(NEW.to_owned()));
        }
    }

    #[tokio::test]
    async fn rejected_password_changes_nothing_and_explains_google() {
        let w = World::new();
        let account = saved_account(&w, "alice@gmail.com").await;
        w.servers
            .set(&account.smtp().endpoint, Err(rejected_login()));
        let Err(ChangePasswordError::ConnectionFailed {
            protocol, advice, ..
        }) = change(&w, account.id()).await
        else {
            panic!("refus attendu");
        };
        assert_eq!(protocol, Protocol::Smtp);
        assert_eq!(advice, Some(AuthenticationAdvice::GoogleAppPassword));
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            assert_eq!(stored(&w, &account, protocol), Some(PASSWORD.to_owned()));
        }
    }

    #[tokio::test]
    async fn keyring_failure_restores_the_previous_password() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        if let Ok(mut fail) = w.keyring.fail_one_set.lock() {
            // Première écriture (IMAP) acceptée, la seconde refusée une fois.
            *fail = Some(1);
        }
        assert!(matches!(
            change(&w, account.id()).await,
            Err(ChangePasswordError::SecretStore(_))
        ));
        // Les deux clés gardent un même mot de passe : l'ancien.
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            assert_eq!(stored(&w, &account, protocol), Some(PASSWORD.to_owned()));
        }
    }

    #[tokio::test]
    async fn plaintext_consent_of_the_account_is_kept() {
        let w = World::new();
        let draft = sample_account("alice@example.com", true);
        let account = w
            .accounts
            .insert(&draft)
            .await
            .unwrap_or_else(|e| panic!("compte : {e}"));
        assert_eq!(
            change(&w, account.id()).await.map(|a| a.id()),
            Ok(account.id())
        );
    }

    #[tokio::test]
    async fn oauth_and_unknown_accounts_are_refused_without_connecting() {
        let w = World::new();
        let draft = sample_account("alice@outlook.com", false).with_oauth(OAuthProvider::Microsoft);
        let oauth = w
            .accounts
            .insert(&draft)
            .await
            .unwrap_or_else(|e| panic!("compte : {e}"));
        assert_eq!(
            change(&w, oauth.id()).await,
            Err(ChangePasswordError::NotPassword)
        );
        let missing = AccountId::new(99).unwrap_or_else(|_| panic!("identifiant"));
        assert_eq!(
            change(&w, missing).await,
            Err(ChangePasswordError::NotFound)
        );
        assert!(w.servers.requests().is_empty());
    }
}

mod change_password_safety {
    use super::*;

    const NEW: &str = "abcd efgh ijkl mnop";

    /// Dépôt dont le compte disparaît après la première lecture (supprimé
    /// pendant l'essai du nouveau mot de passe).
    struct Vanishing<'a> {
        inner: &'a InMemoryAccountRepository,
        reads: Mutex<usize>,
    }

    impl AccountRepository for Vanishing<'_> {
        async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
            self.inner.list().await
        }
        async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
            let first = self.reads.lock().map(|mut n| {
                *n += 1;
                *n == 1
            });
            if first.unwrap_or(false) {
                self.inner.get(id).await
            } else {
                Ok(None)
            }
        }
        async fn find_by_address(
            &self,
            address: &EmailAddress,
        ) -> Result<Option<Account>, AccountStoreError> {
            self.inner.find_by_address(address).await
        }
        async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
            self.inner.insert(draft).await
        }
        async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
            self.inner.delete(id).await
        }
        async fn record_oauth_subject(
            &self,
            id: AccountId,
            subject: &norelly_domain::oauth::OAuthSubject,
        ) -> Result<bool, AccountStoreError> {
            self.inner.record_oauth_subject(id, subject).await
        }
        async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
            self.inner.update_servers(account).await
        }
    }

    async fn change_with<D: AccountRepository>(
        w: &World,
        accounts: &D,
        id: AccountId,
    ) -> Result<Account, ChangePasswordError> {
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        ChangePassword {
            test: &test,
            secrets: &w.keyring,
            accounts,
        }
        .execute(id, Secret::new(NEW.to_owned()))
        .await
    }

    #[tokio::test]
    async fn account_removed_meanwhile_keeps_no_secret() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let vanishing = Vanishing {
            inner: &w.accounts,
            reads: Mutex::new(0),
        };
        assert_eq!(
            change_with(&w, &vanishing, account.id()).await,
            Err(ChangePasswordError::NotFound)
        );
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            assert_eq!(
                w.keyring.get_sync(account.secret_key(protocol).as_str()),
                None
            );
        }
    }

    #[tokio::test]
    async fn failed_restore_is_reported() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        if let Ok(mut fail) = w.keyring.fail_set_after.lock() {
            // IMAP écrit, puis SMTP et la remise de l'ancien refusés.
            *fail = Some(1);
        }
        assert!(matches!(
            change_with(&w, &w.accounts, account.id()).await,
            Err(ChangePasswordError::RestoreFailed(_, _))
        ));
    }

    #[tokio::test]
    async fn an_exception_on_either_server_withholds_the_google_advice() {
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            let w = World::new();
            let account = saved_account(&w, "alice@gmail.com").await;
            w.servers
                .set(&account.imap().endpoint, Err(rejected_login()));
            let _ = w
                .exceptions
                .add(&CertificateException {
                    host: account.server(protocol).endpoint.host().clone(),
                    fingerprint: CertificateFingerprint::from_bytes([5; 32]),
                })
                .await;
            let Err(ChangePasswordError::ConnectionFailed { advice, .. }) =
                change_with(&w, &w.accounts, account.id()).await
            else {
                panic!("refus attendu");
            };
            assert_eq!(advice, None, "{protocol:?}");
        }
    }

    #[tokio::test]
    async fn operations_on_one_account_wait_for_each_other() {
        let locks = AccountLocks::default();
        let one = AccountId::new(1).unwrap_or_else(|_| panic!("identifiant"));
        let two = AccountId::new(2).unwrap_or_else(|_| panic!("identifiant"));
        let held = locks.lock(one).await;
        // Un autre compte n'attend pas.
        let other =
            tokio::time::timeout(std::time::Duration::from_millis(50), locks.lock(two)).await;
        assert!(other.is_ok());
        // Le même compte attend la fin de la première opération.
        let same =
            tokio::time::timeout(std::time::Duration::from_millis(50), locks.lock(one)).await;
        assert!(
            same.is_err(),
            "deux opérations simultanées sur le même compte"
        );
        drop(held);
        let after =
            tokio::time::timeout(std::time::Duration::from_millis(50), locks.lock(one)).await;
        assert!(after.is_ok());
    }
}

mod change_servers {
    use super::*;
    use norelly_domain::compose::draft::RemoteCopy;
    use norelly_domain::endpoint::Host;
    use norelly_domain::mailbox::{MailboxName, MailboxRole, Uid, UidValidity};
    use norelly_domain::ports::{DraftId, DraftStore, FolderTreeQuery, MailStore};

    fn server(protocol: Protocol, host: &str, port: u16, security: Security) -> ServerSettings {
        ServerSettings {
            protocol,
            endpoint: ServerEndpoint::new(
                Host::parse(host).unwrap_or_else(|_| panic!("hôte")),
                port,
                security,
            )
            .unwrap_or_else(|_| panic!("port")),
            username: Username::parse("alice").unwrap_or_else(|_| panic!("identifiant")),
        }
    }

    fn new_imap() -> ServerSettings {
        server(Protocol::Imap, "mail.example.net", 993, Security::Tls)
    }

    fn new_smtp() -> ServerSettings {
        server(Protocol::Smtp, "mail.example.net", 587, Security::StartTls)
    }

    fn change_request(id: AccountId) -> ChangeServersRequest {
        ChangeServersRequest {
            id,
            imap: new_imap(),
            smtp: new_smtp(),
            plaintext: PlaintextPolicy::deny_all(),
            // Hors du domaine de l'adresse : choix confirmé.
            confirmed_hosts: vec![new_imap().endpoint.host().clone()],
        }
    }

    /// Copie locale du compte : un dossier, un brouillon copié sur le
    /// serveur.
    async fn local_copy(w: &World, account: AccountId) -> DraftId {
        w.mail
            .replace_mailboxes(account, &[mailbox("INBOX", MailboxRole::Inbox, true)])
            .await
            .unwrap_or_else(|e| panic!("boîtes : {e}"));
        let draft = sample_draft(account).unwrap_or_else(|e| panic!("{e}"));
        let saved = w
            .drafts
            .save_draft(None, &draft, 100)
            .await
            .unwrap_or_else(|e| panic!("brouillon : {e}"));
        let copy = RemoteCopy {
            mailbox: MailboxName::parse("Drafts").unwrap_or_else(|_| panic!("boîte")),
            validity: UidValidity::new(7).unwrap_or_else(|| panic!("validité")),
            uid: Uid::new(3).unwrap_or_else(|| panic!("uid")),
        };
        let (synced, _) = saved.sync.remote_saved(1, Some(copy), 150);
        let _ = w.drafts.set_remote(account, saved.id, synced, None).await;
        saved.id
    }

    async fn change_with<D: AccountRepository>(
        w: &World,
        accounts: &D,
        request: ChangeServersRequest,
    ) -> Result<Account, ChangeServersError> {
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        ChangeServers {
            test: &test,
            secrets: &w.keyring,
            accounts,
            switch: &InMemoryMailboxSwitch {
                accounts: &w.accounts,
                mail: &w.mail,
                drafts: &w.drafts,
            },
        }
        .execute(request)
        .await
    }

    async fn change(
        w: &World,
        request: ChangeServersRequest,
    ) -> Result<Account, ChangeServersError> {
        change_with(w, &w.accounts, request).await
    }

    async fn reread(w: &World, id: AccountId) -> Option<Account> {
        w.accounts
            .get(id)
            .await
            .unwrap_or_else(|e| panic!("relecture : {e}"))
    }

    #[tokio::test]
    async fn new_servers_are_tested_with_the_stored_password_then_saved() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let Ok(changed) = change(&w, change_request(account.id())).await else {
            panic!("changement refusé");
        };
        assert_eq!((changed.imap(), changed.smtp()), (&new_imap(), &new_smtp()));
        assert_eq!(changed.id(), account.id());
        let requests = w.servers.requests();
        assert_eq!(
            requests
                .iter()
                .map(|(p, r)| (*p, r.endpoint.clone()))
                .collect::<Vec<_>>(),
            [
                (Protocol::Imap, new_imap().endpoint),
                (Protocol::Smtp, new_smtp().endpoint)
            ]
        );
        assert!(requests.iter().all(|(_, r)| {
            r.credentials.secret().expose() == PASSWORD
                && r.credentials.username().as_str() == "alice"
        }));
        assert_eq!(reread(&w, account.id()).await, Some(changed));
        // Mot de passe inchangé, sous les mêmes clés.
        for protocol in [Protocol::Imap, Protocol::Smtp] {
            assert_eq!(
                w.keyring.get_sync(account.secret_key(protocol).as_str()),
                Some(PASSWORD.to_owned())
            );
        }
    }

    #[tokio::test]
    async fn a_refused_connection_changes_nothing() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        w.servers.set(&new_smtp().endpoint, Err(rejected_login()));
        let Err(ChangeServersError::ConnectionFailed {
            protocol, outcome, ..
        }) = change(&w, change_request(account.id())).await
        else {
            panic!("refus attendu");
        };
        assert_eq!(protocol, Protocol::Smtp);
        assert!(matches!(outcome, TestConnectionOutcome::Authentication(_)));
        assert_eq!(reread(&w, account.id()).await, Some(account));
    }

    #[tokio::test]
    async fn a_new_plaintext_server_needs_consent_before_any_connection() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let plain = server(Protocol::Imap, "mail.example.net", 143, Security::Plain);
        let request = ChangeServersRequest {
            imap: plain.clone(),
            ..change_request(account.id())
        };
        assert_eq!(
            change(&w, request.clone()).await,
            Err(ChangeServersError::PlaintextConsentRequired(
                plain.endpoint.clone()
            ))
        );
        assert!(w.servers.requests().is_empty());
        let consented = ChangeServersRequest {
            plaintext: PlaintextPolicy::deny_all().with_consent(PlaintextConsent {
                host: plain.endpoint.host().clone(),
                port: 143,
            }),
            ..request
        };
        let Ok(changed) = change(&w, consented).await else {
            panic!("consentement ignoré");
        };
        assert_eq!(changed.imap(), &plain);
        // Connexion d'essai en clair autorisée par ce seul consentement.
        assert!(
            w.servers
                .requests()
                .first()
                .is_some_and(|(_, r)| r.plaintext.authorize(&plain.endpoint).is_ok())
        );
    }

    #[tokio::test]
    async fn oauth_and_unknown_accounts_are_refused_without_connecting() {
        let w = World::new();
        let draft = sample_account("alice@outlook.com", false).with_oauth(OAuthProvider::Microsoft);
        let oauth = w
            .accounts
            .insert(&draft)
            .await
            .unwrap_or_else(|e| panic!("compte : {e}"));
        assert_eq!(
            change(&w, change_request(oauth.id())).await,
            Err(ChangeServersError::NotPassword)
        );
        let missing = AccountId::new(99).unwrap_or_else(|_| panic!("identifiant"));
        assert_eq!(
            change(&w, change_request(missing)).await,
            Err(ChangeServersError::NotFound)
        );
        assert!(w.servers.requests().is_empty());
        assert_eq!(
            reread(&w, oauth.id()).await.map(|a| a.imap().clone()),
            Some(draft.imap().clone())
        );
    }

    #[tokio::test]
    async fn a_password_missing_from_the_keyring_is_reported_without_connecting() {
        let w = World::new();
        let draft = sample_account("alice@example.com", false);
        let account = w
            .accounts
            .insert(&draft)
            .await
            .unwrap_or_else(|e| panic!("compte : {e}"));
        assert!(matches!(
            change(&w, change_request(account.id())).await,
            Err(ChangeServersError::SecretStore(_))
        ));
        assert!(w.servers.requests().is_empty());
        assert_eq!(reread(&w, account.id()).await, Some(account));
    }

    /// Dépôt dont le compte disparaît avant l'enregistrement (supprimé
    /// pendant l'essai).
    struct Vanishing<'a>(&'a InMemoryAccountRepository);

    impl AccountRepository for Vanishing<'_> {
        async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
            self.0.list().await
        }
        async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
            self.0.get(id).await
        }
        async fn find_by_address(
            &self,
            address: &EmailAddress,
        ) -> Result<Option<Account>, AccountStoreError> {
            self.0.find_by_address(address).await
        }
        async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
            self.0.insert(draft).await
        }
        async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
            self.0.delete(id).await
        }
        async fn record_oauth_subject(
            &self,
            id: AccountId,
            subject: &norelly_domain::oauth::OAuthSubject,
        ) -> Result<bool, AccountStoreError> {
            self.0.record_oauth_subject(id, subject).await
        }
        async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
            self.0.delete(account.id()).await?;
            self.0.update_servers(account).await
        }
    }

    #[tokio::test]
    async fn an_account_removed_during_the_test_is_not_found() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        // Même boîte (port changé) : enregistrement par `update_servers`.
        let mut imap = account.imap().clone();
        imap.endpoint = ServerEndpoint::new(imap.endpoint.host().clone(), 143, Security::StartTls)
            .unwrap_or_else(|_| panic!("port"));
        let request = ChangeServersRequest {
            imap,
            smtp: account.smtp().clone(),
            confirmed_hosts: vec![],
            ..change_request(account.id())
        };
        assert_eq!(
            change_with(&w, &Vanishing(&w.accounts), request).await,
            Err(ChangeServersError::NotFound)
        );
    }

    #[tokio::test]
    async fn a_new_host_outside_the_address_domain_is_confirmed_before_any_connection() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let unconfirmed = ChangeServersRequest {
            confirmed_hosts: vec![],
            ..change_request(account.id())
        };
        assert_eq!(
            change(&w, unconfirmed).await,
            Err(ChangeServersError::ConfirmationRequired(
                new_imap().endpoint.host().clone()
            ))
        );
        assert!(w.servers.requests().is_empty(), "mot de passe pas envoyé");
        assert_eq!(reread(&w, account.id()).await, Some(account.clone()));
        // Dans le domaine de l'adresse : pas de question.
        let in_domain = ChangeServersRequest {
            imap: server(Protocol::Imap, "mail.example.com", 993, Security::Tls),
            smtp: server(Protocol::Smtp, "mail.example.com", 587, Security::StartTls),
            confirmed_hosts: vec![],
            ..change_request(account.id())
        };
        assert!(change(&w, in_domain).await.is_ok());
    }

    #[tokio::test]
    async fn a_request_is_checked_without_the_keyring_nor_any_connection() {
        // Vérification préalable (avant d'arrêter la synchronisation) :
        // compte, règles des serveurs et confirmation, sans trousseau ni
        // réseau.
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let test = TestConnection::new(w.servers.clone(), w.servers.clone(), &w.exceptions);
        let switch = InMemoryMailboxSwitch {
            accounts: &w.accounts,
            mail: &w.mail,
            drafts: &w.drafts,
        };
        let use_case = ChangeServers {
            test: &test,
            secrets: &w.keyring,
            accounts: &w.accounts,
            switch: &switch,
        };
        assert_eq!(use_case.check(&change_request(account.id())).await, Ok(()));
        let unconfirmed = ChangeServersRequest {
            confirmed_hosts: vec![],
            ..change_request(account.id())
        };
        assert_eq!(
            use_case.check(&unconfirmed).await,
            Err(ChangeServersError::ConfirmationRequired(
                new_imap().endpoint.host().clone()
            ))
        );
        let missing = AccountId::new(99).unwrap_or_else(|_| panic!("identifiant"));
        assert_eq!(
            use_case.check(&change_request(missing)).await,
            Err(ChangeServersError::NotFound)
        );
        assert!(w.servers.requests().is_empty());
        assert_eq!(reread(&w, account.id()).await, Some(account));
    }

    #[tokio::test]
    async fn a_certificate_refused_on_a_host_already_used_is_a_security_refusal() {
        // Serveur habituel qui présente soudain un certificat inconnu :
        // refus de sécurité, aucune confiance proposée (comme au changement
        // de mot de passe) ; un nouvel hôte, lui, peut être accepté.
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let rejection = |host: &norelly_domain::endpoint::Host| CertificateRejection {
            host: host.clone(),
            fingerprint: CertificateFingerprint::from_bytes([7; 32]),
            issue: CertificateIssue::UnknownIssuer,
            fingerprint_changed: false,
            name_mismatch: false,
        };
        let same = account.imap().clone();
        w.servers.set(
            &same.endpoint,
            Err(ConnectionError::Certificate(rejection(
                same.endpoint.host(),
            ))),
        );
        let request = ChangeServersRequest {
            imap: same.clone(),
            ..change_request(account.id())
        };
        let Err(ChangeServersError::ConnectionFailed { outcome, .. }) = change(&w, request).await
        else {
            panic!("refus attendu");
        };
        assert_eq!(
            outcome,
            TestConnectionOutcome::Security(ConnectionError::Certificate(rejection(
                same.endpoint.host()
            )))
        );
        w.servers.set(
            &new_imap().endpoint,
            Err(ConnectionError::Certificate(rejection(
                new_imap().endpoint.host(),
            ))),
        );
        let Err(ChangeServersError::ConnectionFailed { outcome, .. }) =
            change(&w, change_request(account.id())).await
        else {
            panic!("refus attendu");
        };
        assert!(matches!(outcome, TestConnectionOutcome::Certificate(_)));
    }

    #[tokio::test]
    async fn another_mailbox_forgets_the_local_copy_before_saving() {
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let draft = local_copy(&w, account.id()).await;
        assert!(change(&w, change_request(account.id())).await.is_ok());
        assert!(
            w.mail
                .tree(account.id())
                .await
                .unwrap_or_else(|e| panic!("{e}"))
                .is_empty()
        );
        let kept = w
            .drafts
            .draft(draft)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("brouillon gardé"));
        assert_eq!(kept.sync.remote, None);
        // Les fichiers du compte restent : les pièces jointes des
        // brouillons gardés y sont.
        assert!(w.data.purged().is_empty());
    }

    #[tokio::test]
    async fn the_same_mailbox_keeps_the_local_copy() {
        // Port et sécurité changés, même hôte et même utilisateur.
        let w = World::new();
        let account = saved_account(&w, "alice@example.com").await;
        let draft = local_copy(&w, account.id()).await;
        let mut imap = account.imap().clone();
        imap.endpoint = ServerEndpoint::new(imap.endpoint.host().clone(), 143, Security::StartTls)
            .unwrap_or_else(|_| panic!("port"));
        let request = ChangeServersRequest {
            imap,
            smtp: account.smtp().clone(),
            confirmed_hosts: vec![],
            ..change_request(account.id())
        };
        assert!(change(&w, request).await.is_ok());
        assert_eq!(
            w.mail
                .tree(account.id())
                .await
                .unwrap_or_else(|e| panic!("{e}"))
                .len(),
            1
        );
        let kept = w
            .drafts
            .draft(draft)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("brouillon"));
        assert!(kept.sync.remote.is_some());
        assert!(w.data.purged().is_empty());
    }
}
