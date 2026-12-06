//! Suites de contrat des ports : chaque implémentation (faux en mémoire et
//! adaptateur réel) doit les passer.
//!
//! Les fonctions paniquent (assertions) en cas de violation du contrat, et
//! renvoient une erreur si l'implémentation échoue.

use std::collections::BTreeSet;
use std::sync::Mutex;

use norelly_domain::account::{Account, AccountDraft, AccountId, DisplayName, ServerSettings};
use norelly_domain::address::EmailAddress;
use norelly_domain::credentials::{Secret, Username};
use norelly_domain::endpoint::{Host, Protocol, Security, ServerEndpoint};
use norelly_domain::ports::{
    AccountDataStore, AccountRepository, AccountStoreError, CertificateExceptionStore, DraftStore,
    FolderTreeQuery, MailStore, MailboxSwitch, SecretKey, SecretStore, SecretStoreError,
    StoreError,
};
use norelly_domain::security::{CertificateException, CertificateFingerprint};

/// Contrat de [`SecretStore`]. `prefix` isole les clés du test (utile
/// contre un vrai trousseau partagé) ; toutes les clés créées sont
/// supprimées à la fin.
pub async fn secret_store_contract<S: SecretStore>(
    store: &S,
    prefix: &str,
) -> Result<(), SecretStoreError> {
    let key = |name: &str| {
        SecretKey::parse(&format!("{prefix}{name}"))
            .unwrap_or_else(|_| panic!("clé de test invalide : {prefix}{name}"))
    };
    let (a, b) = (key("a"), key("b"));

    // Absent au départ ; delete d'un absent sans effet.
    store.delete(&a).await?;
    store.delete(&b).await?;
    assert!(store.get(&a).await?.is_none(), "clé absente lue");

    // set puis get.
    store
        .set(&a, &Secret::new("première valeur".to_owned()))
        .await?;
    assert_eq!(
        store.get(&a).await?.as_ref().map(Secret::expose),
        Some("première valeur")
    );

    // Remplacement.
    store
        .set(&a, &Secret::new("deuxième «valeur» ✓".to_owned()))
        .await?;
    assert_eq!(
        store.get(&a).await?.as_ref().map(Secret::expose),
        Some("deuxième «valeur» ✓")
    );

    // Isolation entre clés.
    assert!(store.get(&b).await?.is_none(), "fuite entre clés");
    store.set(&b, &Secret::new("autre".to_owned())).await?;
    assert_eq!(
        store.get(&a).await?.as_ref().map(Secret::expose),
        Some("deuxième «valeur» ✓")
    );

    // Suppression, idempotente.
    store.delete(&a).await?;
    assert!(store.get(&a).await?.is_none(), "secret supprimé encore lu");
    store.delete(&a).await?;
    assert_eq!(
        store.get(&b).await?.as_ref().map(Secret::expose),
        Some("autre")
    );
    store.delete(&b).await?;
    Ok(())
}

/// Contrat de [`CertificateExceptionStore`].
pub async fn certificate_exception_store_contract<S: CertificateExceptionStore>(
    store: &S,
) -> Result<(), StoreError> {
    let host = |h: &str| Host::parse(h).unwrap_or_else(|_| panic!("hôte de test invalide"));
    let exc = |h: &str, b: u8| CertificateException {
        host: host(h),
        fingerprint: CertificateFingerprint::from_bytes([b; 32]),
    };
    let set = |v: Vec<CertificateException>| v.into_iter().collect::<BTreeSet<_>>();

    assert!(store.exceptions_for(&host("a.test")).await?.is_empty());

    store.add(&exc("a.test", 1)).await?;
    store.add(&exc("a.test", 1)).await?; // idempotent
    store.add(&exc("a.test", 2)).await?;
    store.add(&exc("b.test", 3)).await?;

    assert_eq!(
        set(store.exceptions_for(&host("A.test")).await?),
        set(vec![exc("a.test", 1), exc("a.test", 2)])
    );
    assert_eq!(
        store.exceptions_for(&host("b.test")).await?,
        vec![exc("b.test", 3)]
    );

    store.remove(&exc("a.test", 1)).await?;
    store.remove(&exc("a.test", 1)).await?; // idempotent
    assert_eq!(
        store.exceptions_for(&host("a.test")).await?,
        vec![exc("a.test", 2)]
    );
    store.remove(&exc("a.test", 2)).await?;
    store.remove(&exc("b.test", 3)).await?;
    assert!(store.exceptions_for(&host("a.test")).await?.is_empty());
    assert!(store.exceptions_for(&host("b.test")).await?.is_empty());
    Ok(())
}

/// Faux [`CertificateExceptionStore`] en mémoire. L'implémentation réelle
/// (SQLite) passe la même suite.
#[derive(Debug, Default)]
pub struct InMemoryCertificateExceptionStore {
    exceptions: Mutex<BTreeSet<CertificateException>>,
}

impl InMemoryCertificateExceptionStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeSet<CertificateException>> {
        self.exceptions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl CertificateExceptionStore for InMemoryCertificateExceptionStore {
    async fn exceptions_for(&self, host: &Host) -> Result<Vec<CertificateException>, StoreError> {
        Ok(self
            .lock()
            .iter()
            .filter(|e| &e.host == host)
            .cloned()
            .collect())
    }

    async fn add(&self, exception: &CertificateException) -> Result<(), StoreError> {
        self.lock().insert(exception.clone());
        Ok(())
    }

    async fn remove(&self, exception: &CertificateException) -> Result<(), StoreError> {
        self.lock().remove(exception);
        Ok(())
    }
}

/// Compte de test valide. `plain_imap` : IMAP en clair (consentement
/// donné).
#[must_use]
pub fn sample_account(address: &str, plain_imap: bool) -> AccountDraft {
    let address = EmailAddress::parse(address).unwrap_or_else(|_| panic!("adresse de test"));
    let domain = address.domain().as_str().to_owned();
    let server = |protocol, prefix: &str, port, security| {
        let host = Host::parse(&format!("{prefix}.{domain}")).unwrap_or_else(|_| panic!("hôte"));
        ServerSettings {
            protocol,
            endpoint: ServerEndpoint::new(host, port, security).unwrap_or_else(|_| panic!("port")),
            username: Username::parse(&address.to_string()).unwrap_or_else(|_| panic!("user")),
        }
    };
    let imap = if plain_imap {
        server(Protocol::Imap, "imap", 143, Security::Plain)
    } else {
        server(Protocol::Imap, "imap", 993, Security::Tls)
    };
    let smtp = server(Protocol::Smtp, "smtp", 587, Security::StartTls);
    AccountDraft::restore(
        DisplayName::parse("Compte « de test »").unwrap_or_else(|_| panic!("nom")),
        address,
        imap,
        smtp,
    )
    .unwrap_or_else(|e| panic!("compte de test : {e}"))
}

/// Contrat de [`AccountRepository`] (dépôt vide au départ).
pub async fn account_repository_contract<R: AccountRepository>(
    repo: &R,
) -> Result<(), AccountStoreError> {
    assert!(repo.list().await?.is_empty(), "dépôt non vide au départ");

    // Compte OAuth : le fournisseur et l'identifiant stable sont conservés.
    let subject = |raw: &str| {
        norelly_domain::oauth::OAuthSubject::parse(raw)
            .unwrap_or_else(|| panic!("identifiant valide refusé : {raw}"))
    };
    let oauth = sample_account("carol@outlook.com", false)
        .with_oauth(norelly_domain::oauth::OAuthProvider::Microsoft)
        .with_oauth_subject(subject("oid-carol"))
        .unwrap_or_else(|e| panic!("identifiant refusé : {e}"));
    let stored = repo.insert(&oauth).await?;
    assert_eq!(
        stored.oauth_provider(),
        Some(norelly_domain::oauth::OAuthProvider::Microsoft)
    );
    let reread = repo.get(stored.id()).await?;
    assert_eq!(
        reread.as_ref().map(|a| a.draft()),
        Some(&oauth),
        "fournisseur perdu"
    );
    assert_eq!(
        reread.as_ref().and_then(|a| a.oauth_subject()),
        Some(&subject("oid-carol")),
        "identifiant stable perdu"
    );
    // Un identifiant déjà enregistré n'est jamais remplacé.
    assert!(
        !repo
            .record_oauth_subject(stored.id(), &subject("oid-autre"))
            .await?
    );
    assert_eq!(
        repo.get(stored.id())
            .await?
            .and_then(|a| a.oauth_subject().cloned()),
        Some(subject("oid-carol")),
        "identifiant enregistré remplacé"
    );
    // Compte Google : chaque fournisseur est accepté par le stockage.
    let google = sample_account("dave@gmail.com", false)
        .with_oauth(norelly_domain::oauth::OAuthProvider::Google);
    let stored_google = repo.insert(&google).await?;
    assert_eq!(
        repo.get(stored_google.id())
            .await?
            .and_then(|a| a.oauth_provider()),
        Some(norelly_domain::oauth::OAuthProvider::Google),
        "compte Google refusé ou fournisseur perdu"
    );
    // Google ne délivre pas d'identifiant stable : aucun n'est enregistré.
    assert!(
        !repo
            .record_oauth_subject(stored_google.id(), &subject("oid-dave"))
            .await?
    );
    // Compte ajouté sans identifiant : enregistré une fois, puis gardé.
    let without = repo
        .insert(
            &sample_account("erin@outlook.com", false)
                .with_oauth(norelly_domain::oauth::OAuthProvider::Microsoft),
        )
        .await?;
    assert_eq!(without.oauth_subject(), None);
    assert!(
        repo.record_oauth_subject(without.id(), &subject("oid-erin"))
            .await?
    );
    assert!(
        !repo
            .record_oauth_subject(without.id(), &subject("oid-autre"))
            .await?
    );
    let recorded = repo.get(without.id()).await?;
    assert_eq!(
        recorded.as_ref().and_then(|a| a.oauth_subject()),
        Some(&subject("oid-erin")),
        "identifiant non enregistré, ou remplacé"
    );
    assert_eq!(
        recorded.as_ref().map(|a| a.address().to_string()),
        Some("erin@outlook.com".to_owned()),
        "compte modifié au-delà de son identifiant"
    );
    let unknown = AccountId::new(i64::MAX).unwrap_or_else(|_| panic!("id"));
    assert!(
        !repo
            .record_oauth_subject(unknown, &subject("oid-x"))
            .await?
    );
    // Serveurs d'un compte OAuth : ceux du fournisseur, jamais remplacés.
    let elsewhere = sample_account("carol@example.net", false);
    let forged = AccountDraft::restore(
        oauth.display_name().clone(),
        oauth.address().clone(),
        elsewhere.imap().clone(),
        elsewhere.smtp().clone(),
    )
    .unwrap_or_else(|e| panic!("compte de test : {e}"))
    .with_id(stored.id());
    assert!(!repo.update_servers(&forged).await?);
    assert_eq!(
        repo.get(stored.id()).await?.map(|a| a.imap().clone()),
        Some(oauth.imap().clone()),
        "serveur d'un compte OAuth remplacé"
    );
    repo.delete(without.id()).await?;
    repo.delete(stored_google.id()).await?;
    repo.delete(stored.id()).await?;

    let a = sample_account("alice@example.com", false);
    let b = sample_account("bob@example.org", true);
    let stored_a = repo.insert(&a).await?;
    assert_eq!(stored_a.draft(), &a, "compte relu différent");
    let stored_b = repo.insert(&b).await?;
    assert_ne!(stored_a.id(), stored_b.id(), "identifiants identiques");
    // Compte à mot de passe : aucun identifiant OAuth.
    assert!(
        !repo
            .record_oauth_subject(stored_a.id(), &subject("oid-alice"))
            .await?
    );

    // Relecture, y compris d'un serveur en clair consenti.
    assert_eq!(repo.get(stored_a.id()).await?, Some(stored_a.clone()));
    assert_eq!(repo.get(stored_b.id()).await?, Some(stored_b.clone()));
    assert!(
        stored_b
            .plaintext_policy()
            .authorize(&stored_b.imap().endpoint)
            .is_ok()
    );

    // Serveurs remplacés (dont un en clair consenti) : relus tels quels,
    // le reste du compte inchangé, les autres comptes intacts.
    let other = sample_account("alice@example.net", true);
    let consent = other.plaintext_policy();
    let changed = stored_a
        .with_servers(other.imap().clone(), other.smtp().clone(), &consent)
        .unwrap_or_else(|e| panic!("serveurs refusés : {e}"));
    assert!(repo.update_servers(&changed).await?);
    assert_eq!(repo.get(stored_a.id()).await?, Some(changed.clone()));
    assert_eq!(repo.get(stored_b.id()).await?, Some(stored_b.clone()));
    assert!(
        changed
            .plaintext_policy()
            .authorize(&changed.imap().endpoint)
            .is_ok()
    );
    let unknown_account = changed
        .draft()
        .clone()
        .with_id(AccountId::new(i64::MAX).unwrap_or_else(|_| panic!("id")));
    assert!(!repo.update_servers(&unknown_account).await?);
    // Serveurs d'origine remis pour la suite.
    assert!(repo.update_servers(&stored_a).await?);

    // Recherche par adresse (domaine insensible à la casse).
    let upper = EmailAddress::parse("alice@EXAMPLE.com").unwrap_or_else(|_| panic!("adresse"));
    assert_eq!(repo.find_by_address(&upper).await?, Some(stored_a.clone()));
    let absent = EmailAddress::parse("carol@example.com").unwrap_or_else(|_| panic!("adresse"));
    assert_eq!(repo.find_by_address(&absent).await?, None);

    // Doublon refusé, sans effet.
    assert_eq!(
        repo.insert(&a).await,
        Err(AccountStoreError::Duplicate(a.address().clone()))
    );
    assert_eq!(repo.list().await?, vec![stored_a.clone(), stored_b.clone()]);

    // Suppression, idempotente.
    assert!(repo.delete(stored_a.id()).await?);
    assert!(!repo.delete(stored_a.id()).await?);
    assert_eq!(repo.get(stored_a.id()).await?, None);
    assert_eq!(repo.list().await?, vec![stored_b.clone()]);
    let unknown = AccountId::new(i64::MAX).unwrap_or_else(|_| panic!("id"));
    assert!(!repo.delete(unknown).await?);

    // L'adresse supprimée peut être réutilisée, avec un nouvel identifiant.
    let again = repo.insert(&a).await?;
    assert_ne!(again.id(), stored_a.id(), "identifiant réutilisé");
    assert!(repo.delete(again.id()).await?);
    assert!(repo.delete(stored_b.id()).await?);
    assert!(repo.list().await?.is_empty());
    Ok(())
}

/// Faux [`AccountRepository`] en mémoire.
#[derive(Debug, Default)]
pub struct InMemoryAccountRepository {
    state: Mutex<(i64, Vec<Account>)>,
}

impl InMemoryAccountRepository {
    fn lock(&self) -> std::sync::MutexGuard<'_, (i64, Vec<Account>)> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl AccountRepository for InMemoryAccountRepository {
    async fn list(&self) -> Result<Vec<Account>, AccountStoreError> {
        Ok(self.lock().1.clone())
    }

    async fn get(&self, id: AccountId) -> Result<Option<Account>, AccountStoreError> {
        Ok(self.lock().1.iter().find(|a| a.id() == id).cloned())
    }

    async fn find_by_address(
        &self,
        address: &EmailAddress,
    ) -> Result<Option<Account>, AccountStoreError> {
        Ok(self
            .lock()
            .1
            .iter()
            .find(|a| a.address() == address)
            .cloned())
    }

    async fn insert(&self, draft: &AccountDraft) -> Result<Account, AccountStoreError> {
        let mut state = self.lock();
        if state.1.iter().any(|a| a.address() == draft.address()) {
            return Err(AccountStoreError::Duplicate(draft.address().clone()));
        }
        state.0 += 1;
        let id =
            AccountId::new(state.0).map_err(|e| AccountStoreError::Corrupted(e.to_string()))?;
        let account = draft.clone().with_id(id);
        state.1.push(account.clone());
        Ok(account)
    }

    async fn delete(&self, id: AccountId) -> Result<bool, AccountStoreError> {
        let mut state = self.lock();
        let before = state.1.len();
        state.1.retain(|a| a.id() != id);
        Ok(state.1.len() != before)
    }
    async fn record_oauth_subject(
        &self,
        id: AccountId,
        subject: &norelly_domain::oauth::OAuthSubject,
    ) -> Result<bool, AccountStoreError> {
        let mut state = self.lock();
        let Some(account) = state
            .1
            .iter_mut()
            .find(|a| a.id() == id && a.oauth_subject().is_none())
        else {
            return Ok(false);
        };
        let Ok(draft) = account.draft().clone().with_oauth_subject(subject.clone()) else {
            return Ok(false);
        };
        *account = draft.with_id(id);
        Ok(true)
    }

    async fn update_servers(&self, account: &Account) -> Result<bool, AccountStoreError> {
        let mut state = self.lock();
        let Some(stored) = state
            .1
            .iter_mut()
            .find(|a| a.id() == account.id() && a.oauth_provider().is_none())
        else {
            return Ok(false);
        };
        let draft = AccountDraft::restore(
            stored.display_name().clone(),
            stored.address().clone(),
            account.imap().clone(),
            account.smtp().clone(),
        )
        .map_err(|e| AccountStoreError::Corrupted(e.to_string()))?;
        *stored = draft.with_id(account.id());
        Ok(true)
    }
}

/// Faux [`AccountDataStore`] : mémorise les purges demandées.
#[derive(Debug, Default)]
pub struct RecordingAccountDataStore {
    purged: Mutex<Vec<AccountId>>,
}

impl RecordingAccountDataStore {
    /// Comptes purgés, dans l'ordre.
    #[must_use]
    pub fn purged(&self) -> Vec<AccountId> {
        self.purged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl AccountDataStore for RecordingAccountDataStore {
    async fn purge(&self, id: AccountId) -> Result<(), StoreError> {
        self.purged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(id);
        Ok(())
    }
}

/// Faux [`MailboxSwitch`] : les trois écritures des faux en mémoire, l'une
/// après l'autre.
#[derive(Debug, Clone, Copy)]
pub struct InMemoryMailboxSwitch<'a> {
    pub accounts: &'a InMemoryAccountRepository,
    pub mail: &'a crate::mail_contracts::InMemoryMailStore,
    pub drafts: &'a crate::compose_contracts::InMemoryComposeStore,
}

impl MailboxSwitch for InMemoryMailboxSwitch<'_> {
    async fn switch_mailbox(&self, account: &Account) -> Result<bool, AccountStoreError> {
        let password = self
            .accounts
            .get(account.id())
            .await?
            .is_some_and(|a| a.oauth_provider().is_none());
        if !password {
            return Ok(false);
        }
        self.drafts.forget_remote_copies(account.id()).await?;
        self.mail.forget_account_mail(account.id()).await?;
        self.accounts.update_servers(account).await
    }
}

fn copy_of(uid: u32) -> norelly_domain::compose::draft::RemoteCopy {
    norelly_domain::compose::draft::RemoteCopy {
        mailbox: norelly_domain::mailbox::MailboxName::parse("Drafts")
            .unwrap_or_else(|_| panic!("boîte")),
        validity: norelly_domain::mailbox::UidValidity::new(7)
            .unwrap_or_else(|| panic!("validité")),
        uid: norelly_domain::mailbox::Uid::new(uid).unwrap_or_else(|| panic!("uid")),
    }
}

/// Copie locale d'un compte : une boîte, un brouillon copié sur le serveur.
async fn seed_local_copy<M, R>(
    mail: &M,
    drafts: &R,
    account: AccountId,
    uid: u32,
) -> Result<norelly_domain::ports::DraftId, StoreError>
where
    M: MailStore,
    R: DraftStore,
{
    mail.replace_mailboxes(
        account,
        &[crate::mail_contracts::mailbox(
            "INBOX",
            norelly_domain::mailbox::MailboxRole::Inbox,
            true,
        )],
    )
    .await?;
    let saved = drafts
        .save_draft(None, &crate::compose_contracts::sample_draft(account)?, 100)
        .await?;
    let (synced, _) = saved.sync.remote_saved(1, Some(copy_of(uid)), 150);
    drafts.set_remote(account, saved.id, synced, None).await?;
    Ok(saved.id)
}

/// Contrat de [`MailboxSwitch`] : `switch` écrit dans la base que lisent
/// `accounts`, `mail` et `drafts`, vides au départ.
pub async fn mailbox_switch_contract<W, D, M, R>(
    switch: &W,
    accounts: &D,
    mail: &M,
    drafts: &R,
) -> Result<(), AccountStoreError>
where
    W: MailboxSwitch,
    D: AccountRepository,
    M: MailStore + FolderTreeQuery,
    R: DraftStore,
{
    let store = AccountStoreError::Store;
    let alice = accounts
        .insert(&sample_account("alice@example.com", false))
        .await?;
    let oauth = accounts
        .insert(
            &sample_account("bob@outlook.com", false)
                .with_oauth(norelly_domain::oauth::OAuthProvider::Microsoft),
        )
        .await?;
    let alice_draft = seed_local_copy(mail, drafts, alice.id(), 3)
        .await
        .map_err(store)?;
    let oauth_draft = seed_local_copy(mail, drafts, oauth.id(), 4)
        .await
        .map_err(store)?;

    // Compte OAuth (serveurs forgés) et compte inconnu : rien ne bouge.
    let forged = sample_account("carol@example.net", false).with_id(oauth.id());
    assert!(!switch.switch_mailbox(&forged).await?);
    let unknown = sample_account("dan@example.net", false).with_id(
        AccountId::new(9_999).map_err(|e| AccountStoreError::Store(StoreError(e.to_string())))?,
    );
    assert!(!switch.switch_mailbox(&unknown).await?);
    assert_eq!(mail.tree(oauth.id()).await.map_err(store)?.len(), 1);
    assert!(
        drafts
            .draft(oauth_draft)
            .await
            .map_err(store)?
            .is_some_and(|d| d.sync.remote.is_some())
    );
    assert_eq!(
        accounts.get(oauth.id()).await?.map(|a| a.imap().clone()),
        Some(oauth.imap().clone())
    );

    // Compte à mot de passe : nouveaux serveurs, ancienne copie oubliée.
    let moved = sample_account("alice@example.net", false);
    let changed = alice
        .with_servers(
            moved.imap().clone(),
            moved.smtp().clone(),
            &norelly_domain::security::PlaintextPolicy::deny_all(),
        )
        .map_err(|e| AccountStoreError::Store(StoreError(e.to_string())))?;
    assert!(switch.switch_mailbox(&changed).await?);
    assert_eq!(accounts.get(alice.id()).await?, Some(changed));
    assert!(mail.tree(alice.id()).await.map_err(store)?.is_empty());
    let kept = drafts
        .draft(alice_draft)
        .await
        .map_err(store)?
        .ok_or_else(|| AccountStoreError::Store(StoreError("brouillon perdu".into())))?;
    assert_eq!(kept.sync.remote, None, "copie distante oubliée");
    assert!(
        drafts
            .remote_trash(alice.id())
            .await
            .map_err(store)?
            .is_empty()
    );
    // L'autre compte est intact.
    assert_eq!(mail.tree(oauth.id()).await.map_err(store)?.len(), 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn in_memory_mailbox_switch_passes_contract() -> Result<(), AccountStoreError> {
        let accounts = InMemoryAccountRepository::default();
        let mail = crate::mail_contracts::InMemoryMailStore::default();
        let drafts = crate::compose_contracts::InMemoryComposeStore::default();
        let switch = InMemoryMailboxSwitch {
            accounts: &accounts,
            mail: &mail,
            drafts: &drafts,
        };
        mailbox_switch_contract(&switch, &accounts, &mail, &drafts).await
    }

    #[tokio::test]
    async fn in_memory_exception_store_passes_contract() -> Result<(), StoreError> {
        certificate_exception_store_contract(&InMemoryCertificateExceptionStore::default()).await
    }

    #[tokio::test]
    async fn in_memory_account_repository_passes_contract() -> Result<(), AccountStoreError> {
        account_repository_contract(&InMemoryAccountRepository::default()).await
    }
}

/// Faux client OAuth : jeton de rafraîchissement « r1 » accepté (rotation
/// en « r2 »), tout autre refusé ; connexion interactive réglable.
#[derive(Debug, Default)]
pub struct FakeOAuthClient {
    /// Réponse de la connexion interactive ; `None` : refus de
    /// l'utilisateur.
    pub grant: Mutex<Option<norelly_domain::ports::OAuthGrant>>,
    pub authorizations: Mutex<Vec<String>>,
    /// Retour du navigateur retenu jusqu'à ce signal (tests d'annulation) ;
    /// `None` : réponse immédiate.
    pub hold: Mutex<Option<std::sync::Arc<tokio::sync::Notify>>>,
    /// Connexions interactives abandonnées avant leur fin.
    pub abandoned: std::sync::atomic::AtomicUsize,
}

impl FakeOAuthClient {
    /// Client dont la connexion interactive réussit pour le compte
    /// Microsoft `login`.
    #[must_use]
    pub fn signing_in_as(login: &str) -> Self {
        let client = Self::default();
        if let Ok(mut grant) = client.grant.lock() {
            *grant = Some(norelly_domain::ports::OAuthGrant {
                access_token: Secret::new("acc".to_owned()),
                expires_in: 3_600,
                refresh_token: Some(Secret::new("r1".to_owned())),
                identity: Some(microsoft_identity(login)),
                granted_scopes: None,
            });
        }
        client
    }
}

/// Identité qu'un compte Microsoft personnel `login` rapporte à Norelly :
/// émise par le locataire des comptes personnels, pour l'identifiant client
/// de Norelly, d'identifiant stable `oid-<login>`.
#[must_use]
pub fn microsoft_identity(login: &str) -> norelly_domain::oauth::OAuthIdentity {
    use norelly_domain::oauth::{MICROSOFT_CONSUMERS_TENANT, OAuthIdentity, OAuthProvider};
    OAuthIdentity {
        preferred_username: Some(login.to_owned()),
        issuer: Some(format!(
            "https://login.microsoftonline.com/{MICROSOFT_CONSUMERS_TENANT}/v2.0"
        )),
        audience: vec![OAuthProvider::Microsoft.config().client_id.to_owned()],
        tenant: Some(MICROSOFT_CONSUMERS_TENANT.to_owned()),
        subject: norelly_domain::oauth::OAuthSubject::parse(&format!("oid-{login}")),
        ..OAuthIdentity::default()
    }
}

/// Compte une connexion interactive abandonnée (futur détruit avant la fin).
struct AbandonGuard<'a> {
    abandoned: &'a std::sync::atomic::AtomicUsize,
    finished: bool,
}

impl Drop for AbandonGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.abandoned
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl norelly_domain::ports::OAuthClient for FakeOAuthClient {
    async fn authorize(
        &self,
        _: &norelly_domain::oauth::OAuthConfig,
        login_hint: &EmailAddress,
    ) -> Result<norelly_domain::ports::OAuthGrant, norelly_domain::oauth::TokenError> {
        if let Ok(mut seen) = self.authorizations.lock() {
            seen.push(login_hint.to_string());
        }
        let mut guard = AbandonGuard {
            abandoned: &self.abandoned,
            finished: false,
        };
        let hold = self.hold.lock().ok().and_then(|h| h.clone());
        if let Some(hold) = hold {
            hold.notified().await;
        }
        guard.finished = true;
        self.grant
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| norelly_domain::oauth::TokenError::Cancelled("access_denied".into()))
    }

    async fn refresh(
        &self,
        _: &norelly_domain::oauth::OAuthConfig,
        refresh_token: &Secret,
    ) -> Result<norelly_domain::ports::OAuthGrant, norelly_domain::oauth::TokenError> {
        if refresh_token.expose() != "r1" {
            return Err(norelly_domain::oauth::TokenError::ReauthRequired);
        }
        Ok(norelly_domain::ports::OAuthGrant {
            access_token: Secret::new("acc2".to_owned()),
            expires_in: 3599,
            refresh_token: Some(Secret::new("r2".to_owned())),
            identity: None,
            granted_scopes: None,
        })
    }
}

/// Contrat du client OAuth. `client` est réglé pour qu'une connexion
/// interactive de `alice@outlook.com` chez Microsoft réussisse : elle
/// rapporte les jetons et l'identité du compte connecté, que le domaine
/// accepte (sans identité, aucun compte ne pourrait être ajouté).
/// Rafraîchissement : « r1 » donne un jeton d'accès et un nouveau jeton de
/// rafraîchissement, sans identité exigée ; un jeton révoqué impose une
/// reconnexion.
pub async fn oauth_client_contract<C: norelly_domain::ports::OAuthClient>(client: &C) {
    use norelly_domain::oauth::{OAuthProvider, TokenError, verify_sign_in};
    let microsoft = OAuthProvider::Microsoft;
    let Ok(alice) = EmailAddress::parse("alice@outlook.com") else {
        panic!("adresse valide refusée");
    };
    let signed_in = client.authorize(microsoft.config(), &alice).await;
    let Ok(signed_in) = signed_in else {
        panic!("connexion interactive refusée : {signed_in:?}");
    };
    assert!(!signed_in.access_token.is_empty());
    assert!(signed_in.expires_in > 0);
    assert!(
        signed_in.refresh_token.is_some(),
        "accès hors ligne attendu"
    );
    assert!(
        signed_in.identity.is_some(),
        "identité du compte connecté absente"
    );
    assert_eq!(
        verify_sign_in(
            microsoft,
            microsoft.config(),
            &alice,
            signed_in.identity.as_ref()
        ),
        Ok(()),
        "identité refusée par le domaine : {:?}",
        signed_in.identity
    );
    assert!(
        signed_in
            .identity
            .as_ref()
            .is_some_and(|i| i.subject.is_some()),
        "identifiant stable du compte absent : {:?}",
        signed_in.identity
    );
    let grant = client
        .refresh(
            OAuthProvider::Microsoft.config(),
            &Secret::new("r1".to_owned()),
        )
        .await;
    let Ok(grant) = grant else {
        panic!("rafraîchissement refusé : {grant:?}");
    };
    assert!(!grant.access_token.is_empty());
    assert!(grant.expires_in > 0);
    assert!(grant.refresh_token.is_some(), "rotation attendue");
    let revoked = client
        .refresh(
            OAuthProvider::Microsoft.config(),
            &Secret::new("revoked".to_owned()),
        )
        .await;
    assert_eq!(revoked.map(|_| ()), Err(TokenError::ReauthRequired));
}

#[tokio::test]
async fn fake_oauth_client_passes_contract() {
    oauth_client_contract(&FakeOAuthClient::signing_in_as("alice@outlook.com")).await;
}
