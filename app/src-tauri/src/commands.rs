//! Commandes IPC. Chaque entrée de l'interface est revalidée ici par les
//! constructeurs du domaine ; aucune décision de sécurité n'est déléguée
//! au TypeScript.

use norelly_application::accounts::{
    AddAccount, AddAccountOutcome, AddAccountRequest, RemoveAccount, trust_certificate as trust,
};
use norelly_application::accounts::{
    AddOAuthAccount, AddOAuthAccountRequest, ChangePassword, ChangePasswordError, ChangeServers,
    ChangeServersError, ChangeServersRequest, ReconnectError, Reconnected, reconnect_oauth_account,
};
use norelly_application::test_connection::TestConnectionOutcome;
use norelly_domain::account::{AccountError, AccountId, DisplayName, ServerSettings};
use norelly_domain::address::EmailAddress;
use norelly_domain::credentials::{Secret, Username};
use norelly_domain::endpoint::{Host, Protocol, ServerEndpoint};
use norelly_domain::ports::AccountRepository;
use norelly_domain::security::{PlaintextConsent, PlaintextPolicy};
use tauri::State;
use tauri::ipc::Channel;

use crate::ipc::{
    AccountDto, AddAccountInput, AddAccountResultDto, ChangeServersInput, DiscoveryDto,
    DiscoverySourceDto, EndpointDto, ErrorCodeDto, FieldDto, IpcError, SecretsBackendDto,
    ServerDto,
};
use crate::ipc::{AddOAuthAccountInput, OAuthProviderDto, OAuthSignInStepDto};
use crate::state::AppState;

/// Comptes enregistrés.
#[tauri::command]
#[specta::specta]
pub async fn list_accounts(state: State<'_, AppState>) -> Result<Vec<AccountDto>, IpcError> {
    let accounts = state.accounts.list().await.map_err(IpcError::storage)?;
    accounts.iter().map(AccountDto::try_from).collect()
}

/// Découvre les serveurs d'une adresse ; `on_progress` reçoit chaque
/// source essayée.
#[tauri::command]
#[specta::specta]
pub async fn discover_settings(
    state: State<'_, AppState>,
    address: String,
    on_progress: Channel<DiscoverySourceDto>,
) -> Result<DiscoveryDto, IpcError> {
    let address =
        EmailAddress::parse(&address).map_err(|_| IpcError::invalid(FieldDto::Address))?;
    let discovery = state
        .discover
        .execute(&address, |source| {
            // Interface fermée : la progression n'est plus affichée.
            let _ = on_progress.send(source.into());
        })
        .await;
    for found in [discovery.imap(), discovery.smtp()].into_iter().flatten() {
        if found.requires_confirmation {
            state.remember_unconfirmed(found.candidate.endpoint.host());
        }
    }
    Ok(DiscoveryDto::from(&discovery))
}

fn server_settings(protocol: Protocol, dto: &ServerDto) -> Result<ServerSettings, IpcError> {
    let host = Host::parse(dto.host.trim()).map_err(|_| IpcError::invalid(FieldDto::Host))?;
    let endpoint = ServerEndpoint::new(host, dto.port, dto.security.into())
        .map_err(|_| IpcError::invalid(FieldDto::Port))?;
    let username =
        Username::parse(dto.username.trim()).map_err(|_| IpcError::invalid(FieldDto::Username))?;
    Ok(ServerSettings {
        protocol,
        endpoint,
        username,
    })
}

/// Consentements au clair donnés par l'utilisateur, revalidés.
fn plaintext_policy(consents: &[EndpointDto]) -> Result<PlaintextPolicy, IpcError> {
    consents
        .iter()
        .try_fold(PlaintextPolicy::deny_all(), |policy, consent| {
            Ok(policy.with_consent(PlaintextConsent {
                host: Host::parse(&consent.host).map_err(|_| IpcError::invalid(FieldDto::Host))?,
                port: consent.port,
            }))
        })
}

fn add_request(input: AddAccountInput) -> Result<AddAccountRequest, IpcError> {
    let address =
        EmailAddress::parse(&input.address).map_err(|_| IpcError::invalid(FieldDto::Address))?;
    let display_name = display_name(input.display_name.as_deref())?;
    let servers = match (&input.imap, &input.smtp) {
        (Some(imap), Some(smtp)) => Some((
            server_settings(Protocol::Imap, imap)?,
            server_settings(Protocol::Smtp, smtp)?,
        )),
        (None, None) => None,
        _ => {
            return Err(IpcError::invalid(FieldDto::Servers));
        }
    };
    let plaintext = plaintext_policy(&input.plaintext_consents)?;
    Ok(AddAccountRequest {
        address,
        display_name,
        password: Secret::new(input.password),
        servers,
        plaintext,
    })
}

/// Ajoute un compte : test des connexions, trousseau, persistance.
#[tauri::command]
#[specta::specta]
pub async fn add_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: AddAccountInput,
) -> Result<AddAccountResultDto, IpcError> {
    let confirmed = input.confirmed_hosts.clone();
    let request = add_request(input)?;
    if !state.secrets.usable().await {
        return Ok(AddAccountResultDto::SecretStorageConsentRequired {
            path: state.secrets_file().display().to_string(),
        });
    }
    if let Some((imap, smtp)) = &request.servers {
        let hosts = [imap.endpoint.host(), smtp.endpoint.host()];
        if let Some(host) = state.check_confirmations(&hosts, &confirmed) {
            return Ok(AddAccountResultDto::ConfirmationRequired {
                host: host.to_string(),
            });
        }
    }
    let outcome = AddAccount {
        test: &state.test,
        discover: &state.discover,
        secrets: &state.secrets,
        accounts: &state.accounts,
    }
    .execute(request)
    .await;
    if let AddAccountOutcome::ConnectionFailed {
        outcome: TestConnectionOutcome::Certificate(rejection),
        ..
    } = &outcome
        && rejection.can_be_excepted()
    {
        state.remember_rejection(rejection.clone());
    }
    if let Some(account) = outcome.added_account()
        && let Err(e) = state
            .mail
            .start(
                &app,
                account,
                &state.secrets,
                &state.exceptions,
                &state.contacts,
            )
            .await
    {
        tracing::warn!(error = %e, "synchronisation non démarrée");
    }
    Ok(AddAccountResultDto::from_outcome(&outcome))
}

/// Vérifie le nom d'affichage saisi pour un compte, pendant la saisie :
/// mêmes règles et mêmes codes que l'ajout. Vide : nom par défaut.
#[tauri::command]
#[specta::specta]
pub fn check_display_name(name: String) -> Result<(), IpcError> {
    display_name(Some(&name)).map(|_| ())
}

/// Nom d'affichage facultatif d'un compte, revalidé par le domaine ; vide :
/// nom par défaut. Un nom qui imite une adresse a son propre code.
fn display_name(raw: Option<&str>) -> Result<Option<DisplayName>, IpcError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(name) => DisplayName::parse(name).map(Some).map_err(|e| match e {
            AccountError::DisplayNameLooksLikeAddress => IpcError {
                field: Some(FieldDto::DisplayName),
                ..IpcError::new(ErrorCodeDto::DisplayNameLooksLikeAddress)
            },
            _ => IpcError::invalid(FieldDto::DisplayName),
        }),
    }
}

/// Fournisseur OAuth d'une adresse (décidé par le domaine) : l'interface
/// propose alors « Se connecter avec … ».
#[tauri::command]
#[specta::specta]
pub fn oauth_provider_for(address: String) -> Option<OAuthProviderDto> {
    let address = EmailAddress::parse(&address).ok()?;
    norelly_domain::oauth::OAuthProvider::offered_for(&address).map(Into::into)
}

/// Ajout par « Se connecter avec … » possible pour l'adresse : le domaine
/// propose un fournisseur (celui de l'adresse, identifiants client
/// compilés). Le fournisseur ne vient pas de l'interface : le cas d'usage
/// le déduit de l'adresse.
fn oauth_sign_in_offered(address: &EmailAddress) -> Result<(), IpcError> {
    oauth_sign_in_offered_with(address, |p| p.config().is_usable())
}

/// [`oauth_sign_in_offered`], fournisseurs utilisables donnés par `usable`.
fn oauth_sign_in_offered_with(
    address: &EmailAddress,
    usable: impl Fn(norelly_domain::oauth::OAuthProvider) -> bool,
) -> Result<(), IpcError> {
    norelly_domain::oauth::offered_provider(address, usable)
        .map(|_| ())
        .ok_or_else(|| IpcError::invalid(FieldDto::Address))
}

/// Fenêtre d'ajout fermée ou annulée : arrête l'attente du navigateur d'un
/// ajout par « Se connecter avec … » en cours et oublie la connexion gardée
/// d'un essai échoué.
#[tauri::command]
#[specta::specta]
pub fn cancel_oauth_sign_in(state: State<'_, AppState>) {
    state.tokens.cancel_sign_in();
}

/// Ajoute un compte par « Se connecter avec … » : navigateur du système,
/// test des connexions avec le jeton, persistance, jeton de
/// rafraîchissement dans le trousseau. `on_progress` reçoit chaque étape :
/// l'ouverture du navigateur n'est annoncée que si elle a vraiment lieu.
#[tauri::command]
#[specta::specta]
pub async fn add_oauth_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: AddOAuthAccountInput,
    on_progress: Channel<OAuthSignInStepDto>,
) -> Result<AddAccountResultDto, IpcError> {
    let address =
        EmailAddress::parse(&input.address).map_err(|_| IpcError::invalid(FieldDto::Address))?;
    let display_name = display_name(input.display_name.as_deref())?;
    oauth_sign_in_offered(&address)?;
    if !state.secrets.usable().await {
        return Ok(AddAccountResultDto::SecretStorageConsentRequired {
            path: state.secrets_file().display().to_string(),
        });
    }
    let outcome = AddOAuthAccount {
        test: &state.test,
        broker: state.tokens.as_ref(),
        accounts: &state.accounts,
    }
    .execute(
        AddOAuthAccountRequest {
            address,
            display_name,
        },
        |step| {
            // Interface fermée : la progression n'est plus affichée.
            let _ = on_progress.send(step.into());
        },
    )
    .await;
    if let Some(account) = outcome.added_account()
        && let Err(e) = state
            .mail
            .start(
                &app,
                account,
                &state.secrets,
                &state.exceptions,
                &state.contacts,
            )
            .await
    {
        tracing::warn!(error = %e, "synchronisation non démarrée");
    }
    Ok(AddAccountResultDto::from_outcome(&outcome))
}

/// Se reconnecte chez le fournisseur OAuth d'un compte (« Reconnexion
/// nécessaire ») ; la synchronisation reprend avec le nouveau jeton.
#[tauri::command]
#[specta::specta]
pub async fn reconnect_account(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account: u32,
) -> Result<AddAccountResultDto, IpcError> {
    let id =
        AccountId::new(i64::from(account)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
    let reconnected = reconnect_oauth_account(
        state.tokens.as_ref(),
        &state.accounts,
        &state.account_locks,
        id,
    )
    .await;
    match reconnected {
        Ok(Reconnected { account, held }) => {
            // Compte tenu pendant la relance : une suppression demandée
            // entre-temps attend, puis arrête la synchronisation relancée.
            if let Err(e) = state
                .mail
                .start(
                    &app,
                    &account,
                    &state.secrets,
                    &state.exceptions,
                    &state.contacts,
                )
                .await
            {
                tracing::warn!(error = %e, "synchronisation non relancée");
            }
            drop(held);
            Ok(AddAccountResultDto::from_outcome(
                &AddAccountOutcome::Added(account),
            ))
        }
        Err(ReconnectError::OAuth(e)) => Ok(crate::ipc::oauth_failure(&e)),
        Err(ReconnectError::NotFound | ReconnectError::NotOAuth) => {
            Err(IpcError::new(ErrorCodeDto::NotFound))
        }
        Err(ReconnectError::SecretStore(e)) => Err(IpcError {
            detail: Some(e),
            ..IpcError::new(ErrorCodeDto::SecretStore)
        }),
        Err(ReconnectError::Storage(e)) => Err(IpcError::storage(e)),
    }
}

/// Compte et nouveau mot de passe d'un changement, revalidés.
fn change_password_input(account: u32, password: String) -> Result<(AccountId, Secret), IpcError> {
    let id =
        AccountId::new(i64::from(account)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
    Ok((id, Secret::new(password)))
}

/// Réponse de l'interface à un changement de mot de passe : mêmes échecs
/// qu'à l'ajout du compte (conseil compris).
fn change_password_result(
    result: Result<norelly_domain::account::Account, ChangePasswordError>,
) -> Result<AddAccountResultDto, IpcError> {
    let outcome = match result {
        Ok(account) => AddAccountOutcome::Added(account),
        Err(ChangePasswordError::ConnectionFailed {
            protocol,
            outcome,
            advice,
        }) => AddAccountOutcome::ConnectionFailed {
            protocol,
            outcome,
            advice,
        },
        Err(ChangePasswordError::Invalid(m)) => AddAccountOutcome::Invalid(m),
        Err(ChangePasswordError::NotFound | ChangePasswordError::NotPassword) => {
            return Err(IpcError::new(ErrorCodeDto::NotFound));
        }
        Err(ChangePasswordError::SecretStore(e)) => {
            return Err(IpcError::new(ErrorCodeDto::SecretStore).with_detail(e));
        }
        // Réception et envoi peuvent garder des mots de passe différents :
        // un nouvel essai les remet d'accord.
        Err(e @ ChangePasswordError::RestoreFailed(..)) => {
            return Err(IpcError::new(ErrorCodeDto::SecretStore).with_detail(e));
        }
        Err(ChangePasswordError::Storage(e)) => return Err(IpcError::storage(e)),
    };
    Ok(AddAccountResultDto::from_outcome(&outcome))
}

/// Remplace le mot de passe d'un compte (mot de passe d'application
/// révoqué…) après l'avoir essayé sur ses deux serveurs ; la
/// synchronisation et l'envoi repartent avec le nouveau.
#[tauri::command]
#[specta::specta]
pub async fn change_password(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account: u32,
    password: String,
) -> Result<AddAccountResultDto, IpcError> {
    let (id, password) = change_password_input(account, password)?;
    // Pas de suppression du compte pendant l'essai et l'écriture.
    let _held = state.account_locks.lock(id).await;
    let result = ChangePassword {
        test: &state.test,
        secrets: &state.secrets,
        accounts: &state.accounts,
    }
    .execute(id, password)
    .await;
    if let Ok(account) = &result {
        // Les connexions en cours gardent l'ancien mot de passe : arrêtées,
        // puis rouvertes avec le nouveau.
        state.mail.stop(account.id()).await;
        if let Err(e) = state
            .mail
            .start(
                &app,
                account,
                &state.secrets,
                &state.exceptions,
                &state.contacts,
            )
            .await
        {
            tracing::warn!(error = %e, "synchronisation non relancée");
        }
    }
    change_password_result(result)
}

/// Compte et nouveaux serveurs d'un changement, revalidés par le domaine.
fn change_servers_request(input: &ChangeServersInput) -> Result<ChangeServersRequest, IpcError> {
    let id = AccountId::new(i64::from(input.account))
        .map_err(|_| IpcError::invalid(FieldDto::Account))?;
    Ok(ChangeServersRequest {
        id,
        imap: server_settings(Protocol::Imap, &input.imap)?,
        smtp: server_settings(Protocol::Smtp, &input.smtp)?,
        plaintext: plaintext_policy(&input.plaintext_consents)?,
        confirmed_hosts: input
            .confirmed_hosts
            .iter()
            .map(|h| Host::parse(h).map_err(|_| IpcError::invalid(FieldDto::Host)))
            .collect::<Result<_, _>>()?,
    })
}

/// Réponse de l'interface à un changement de serveurs : mêmes issues qu'à
/// l'ajout du compte (consentement au clair, certificat, conseil compris).
fn change_servers_result(
    result: Result<norelly_domain::account::Account, ChangeServersError>,
) -> Result<AddAccountResultDto, IpcError> {
    let outcome = match result {
        Ok(account) => AddAccountOutcome::Added(account),
        Err(ChangeServersError::ConnectionFailed {
            protocol,
            outcome,
            advice,
        }) => AddAccountOutcome::ConnectionFailed {
            protocol,
            outcome,
            advice,
        },
        Err(ChangeServersError::PlaintextConsentRequired(endpoint)) => {
            AddAccountOutcome::PlaintextConsentRequired(endpoint)
        }
        Err(ChangeServersError::Invalid(m)) => AddAccountOutcome::Invalid(m),
        Err(ChangeServersError::ConfirmationRequired(host)) => {
            return Ok(AddAccountResultDto::ConfirmationRequired {
                host: host.to_string(),
            });
        }
        Err(ChangeServersError::NotFound | ChangeServersError::NotPassword) => {
            return Err(IpcError::new(ErrorCodeDto::NotFound));
        }
        Err(ChangeServersError::SecretStore(e)) => {
            return Err(IpcError::new(ErrorCodeDto::SecretStore).with_detail(e));
        }
        Err(ChangeServersError::Storage(e)) => return Err(IpcError::storage(e)),
    };
    Ok(AddAccountResultDto::from_outcome(&outcome))
}

/// Remplace les serveurs de réception et d'envoi d'un compte à mot de
/// passe après les avoir essayés avec son mot de passe ; la
/// synchronisation et l'envoi repartent sur les nouveaux.
#[tauri::command]
#[specta::specta]
pub async fn change_servers(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: ChangeServersInput,
) -> Result<AddAccountResultDto, IpcError> {
    let request = change_servers_request(&input)?;
    let id = request.id;
    // Pas de suppression ni de changement de mot de passe pendant l'essai
    // et l'écriture.
    let _held = state.account_locks.lock(id).await;
    let use_case = ChangeServers {
        test: &state.test,
        secrets: &state.secrets,
        accounts: &state.accounts,
        switch: &state.accounts,
    };
    // Demande refusée sans essai (règles, confirmation) : la
    // synchronisation n'est pas touchée.
    if let Err(e) = use_case.check(&request).await {
        return change_servers_result(Err(e));
    }
    // Synchronisation et envoi arrêtés le temps de l'essai : la copie
    // locale d'une boîte qui change est oubliée sans qu'ils y écrivent.
    // Relancés ensuite sur les serveurs en place, nouveaux ou anciens.
    state.mail.stop(id).await;
    let result = use_case.execute(request).await;
    if let Err(ChangeServersError::ConnectionFailed {
        outcome: TestConnectionOutcome::Certificate(rejection),
        ..
    }) = &result
        && rejection.can_be_excepted()
    {
        state.remember_rejection(rejection.clone());
    }
    let current = match &result {
        Ok(account) => Some(account.clone()),
        Err(_) => match state.accounts.get(id).await {
            Ok(account) => account,
            Err(e) => {
                tracing::warn!(error = %e, "compte non relu, synchronisation non relancée");
                None
            }
        },
    };
    if let Some(account) = current
        && let Err(e) = state
            .mail
            .start(
                &app,
                &account,
                &state.secrets,
                &state.exceptions,
                &state.contacts,
            )
            .await
    {
        tracing::warn!(error = %e, "synchronisation non relancée");
    }
    change_servers_result(result)
}

/// Fait confiance au certificat refusé `fingerprint` pour `host`. Seul un
/// refus effectivement présenté à l'utilisateur peut être accepté.
#[tauri::command]
#[specta::specta]
pub async fn trust_certificate(
    state: State<'_, AppState>,
    host: String,
    fingerprint: String,
) -> Result<(), IpcError> {
    let rejection = state
        .take_rejection(&host, &fingerprint)
        .ok_or_else(|| IpcError::not_found(FieldDto::Certificate))?;
    trust(&state.exceptions, &rejection)
        .await
        .map_err(IpcError::storage)
}

/// Accepte que les mots de passe soient enregistrés dans un fichier non
/// chiffré, lisible par l'utilisateur seul, faute de trousseau du système.
#[tauri::command]
#[specta::specta]
pub async fn allow_file_secrets(state: State<'_, AppState>) -> Result<(), IpcError> {
    state
        .secrets
        .consent_to_file()
        .map_err(|e| IpcError::new(ErrorCodeDto::SecretStore).with_detail(e))
}

/// Où l'écran d'ajout annonce que les mots de passe seront conservés.
/// Décidé par le domaine sans lire le trousseau (pas d'invite de
/// déverrouillage à l'ouverture de l'écran) : l'interface n'annonce le
/// trousseau du système que sur cette réponse.
#[tauri::command]
#[specta::specta]
pub fn secrets_backend(state: State<'_, AppState>) -> Result<SecretsBackendDto, IpcError> {
    Ok(state.secrets.announced_destination().into())
}

/// Supprime un compte, ses mots de passe et ses données locales.
#[tauri::command]
#[specta::specta]
pub async fn remove_account(state: State<'_, AppState>, id: u32) -> Result<(), IpcError> {
    let id = AccountId::new(i64::from(id)).map_err(|_| IpcError::invalid(FieldDto::Account))?;
    // Un changement de mot de passe en cours finit avant la suppression :
    // il ne réécrit pas les secrets effacés.
    let _held = state.account_locks.lock(id).await;
    // Synchronisation arrêtée avant l'effacement des données locales.
    state.mail.stop(id).await;
    RemoveAccount {
        secrets: &state.secrets,
        accounts: &state.accounts,
        local_data: &state.local_data,
        tokens: state.tokens.as_ref(),
    }
    .execute(id)
    .await
    .map_err(IpcError::storage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{EndpointDto, SecurityDto};

    fn input() -> AddAccountInput {
        AddAccountInput {
            address: "alice@example.com".into(),
            display_name: Some("  ".into()),
            password: "secret".into(),
            imap: None,
            smtp: None,
            plaintext_consents: vec![],
            confirmed_hosts: vec![],
        }
    }

    fn server(host: &str) -> ServerDto {
        ServerDto {
            host: host.into(),
            port: 993,
            security: SecurityDto::Tls,
            username: "alice".into(),
        }
    }

    #[test]
    fn oauth_sign_in_needs_a_provider_offered_for_the_address() {
        use norelly_domain::oauth::OAuthProvider;
        let address = |raw: &str| EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"));
        assert!(oauth_sign_in_offered(&address("alice@outlook.com")).is_ok());
        assert!(oauth_sign_in_offered(&address("alice@societe.fr")).is_err());
        // Google n'est accepté que si l'application a reçu ses identifiants
        // client à la compilation.
        let gmail = address("alice@gmail.com");
        assert!(oauth_sign_in_offered_with(&gmail, |_| true).is_ok());
        assert!(oauth_sign_in_offered_with(&gmail, |p| p != OAuthProvider::Google).is_err());
        assert_eq!(
            oauth_sign_in_offered(&gmail).is_ok(),
            OAuthProvider::Google.config().is_usable()
        );
    }

    #[test]
    fn display_name_imitating_an_address_has_its_own_code() {
        let refused = Some((
            ErrorCodeDto::DisplayNameLooksLikeAddress,
            Some(FieldDto::DisplayName),
        ));
        let named = AddAccountInput {
            display_name: Some("ceo@banque.fr".into()),
            ..input()
        };
        assert_eq!(add_request(named).err().map(|e| (e.code, e.field)), refused);
        assert_eq!(
            check_display_name("Alice <alice@example.com>".into())
                .err()
                .map(|e| (e.code, e.field)),
            refused
        );
        assert_eq!(
            check_display_name("a\u{0}b".into())
                .err()
                .map(|e| (e.code, e.field)),
            Some((ErrorCodeDto::InvalidInput, Some(FieldDto::DisplayName)))
        );
        assert!(check_display_name("Alice Martin".into()).is_ok());
        assert!(
            check_display_name("  ".into()).is_ok(),
            "vide : nom par défaut"
        );
    }

    #[test]
    fn input_is_revalidated() {
        assert!(
            add_request(input()).is_ok_and(|r| r.display_name.is_none() && r.servers.is_none())
        );
        let bad_address = AddAccountInput {
            address: "pas une adresse".into(),
            ..input()
        };
        assert!(add_request(bad_address).is_err());
        let half = AddAccountInput {
            imap: Some(server("imap.example.com")),
            ..input()
        };
        assert!(add_request(half).is_err());
        let injected = AddAccountInput {
            imap: Some(server("imap.example.com\r\nA1 LOGIN")),
            smtp: Some(server("smtp.example.com")),
            ..input()
        };
        assert!(add_request(injected).is_err());
        let bad_consent = AddAccountInput {
            plaintext_consents: vec![EndpointDto {
                host: "a b".into(),
                port: 143,
            }],
            ..input()
        };
        assert!(add_request(bad_consent).is_err());
    }

    fn change_input() -> ChangeServersInput {
        ChangeServersInput {
            account: 3,
            imap: server("imap.example.net"),
            smtp: ServerDto {
                port: 587,
                security: SecurityDto::Starttls,
                ..server("smtp.example.net")
            },
            plaintext_consents: vec![],
            confirmed_hosts: vec![],
        }
    }

    #[test]
    fn change_servers_input_is_revalidated() {
        let Ok(request) = change_servers_request(&change_input()) else {
            panic!("entrée valide refusée");
        };
        assert_eq!(request.id.get(), 3);
        assert_eq!(request.imap.protocol, Protocol::Imap);
        assert_eq!(request.imap.endpoint.host().as_str(), "imap.example.net");
        assert_eq!(request.smtp.protocol, Protocol::Smtp);
        assert_eq!(request.smtp.endpoint.port(), 587);
        assert_eq!(request.smtp.username.as_str(), "alice");
        let field = |input: ChangeServersInput| {
            change_servers_request(&input)
                .map(|_| ())
                .map_err(|e| (e.code, e.field))
        };
        assert_eq!(
            field(ChangeServersInput {
                account: 0,
                ..change_input()
            }),
            Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Account)))
        );
        assert_eq!(
            field(ChangeServersInput {
                imap: server("imap.example.net\r\nA1 LOGIN"),
                ..change_input()
            }),
            Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Host)))
        );
        assert_eq!(
            field(ChangeServersInput {
                smtp: ServerDto {
                    port: 0,
                    ..server("smtp.example.net")
                },
                ..change_input()
            }),
            Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Port)))
        );
        assert_eq!(
            field(ChangeServersInput {
                plaintext_consents: vec![EndpointDto {
                    host: "a b".into(),
                    port: 143,
                }],
                ..change_input()
            }),
            Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Host)))
        );
        let consented = change_servers_request(&ChangeServersInput {
            plaintext_consents: vec![EndpointDto {
                host: "imap.example.net".into(),
                port: 143,
            }],
            ..change_input()
        });
        let plain = ServerEndpoint::new(
            Host::parse("imap.example.net").unwrap_or_else(|_| panic!("hôte")),
            143,
            norelly_domain::endpoint::Security::Plain,
        )
        .unwrap_or_else(|_| panic!("port"));
        assert!(consented.is_ok_and(|r| r.plaintext.authorize(&plain).is_ok()));
        // Hôtes confirmés : revalidés par le domaine.
        let Ok(confirmed) = change_servers_request(&ChangeServersInput {
            confirmed_hosts: vec!["Mail.Example.NET".into()],
            ..change_input()
        }) else {
            panic!("hôte confirmé refusé");
        };
        assert_eq!(
            confirmed.confirmed_hosts,
            [Host::parse("mail.example.net").unwrap_or_else(|_| panic!("hôte"))]
        );
        assert_eq!(
            field(ChangeServersInput {
                confirmed_hosts: vec!["a b".into()],
                ..change_input()
            }),
            Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Host)))
        );
    }

    #[test]
    fn change_servers_outcomes_are_those_of_an_added_account() {
        use norelly_domain::auth::AuthError;
        let json = |r: Result<AddAccountResultDto, IpcError>| {
            serde_json::to_value(r.unwrap_or_else(|e| panic!("{e:?}"))).unwrap_or_default()
        };
        let account = norelly_test_support::contracts::sample_account("alice@example.com", false)
            .with_id(AccountId::new(2).unwrap_or_else(|_| panic!("identifiant")));
        assert_eq!(
            json(change_servers_result(Ok(account.clone())))["kind"],
            "added"
        );
        assert_eq!(
            json(change_servers_result(Err(
                ChangeServersError::ConnectionFailed {
                    protocol: Protocol::Smtp,
                    outcome: TestConnectionOutcome::Authentication(AuthError::Rejected {
                        message: "Invalid credentials".into(),
                    }),
                    advice: None,
                }
            ))),
            serde_json::json!({
                "kind": "failed",
                "protocol": "smtp",
                "failure": "authentication",
                "detail": "Invalid credentials",
            })
        );
        let plain = json(change_servers_result(Err(
            ChangeServersError::PlaintextConsentRequired(account.imap().endpoint.clone()),
        )));
        assert_eq!(plain["kind"], "plaintext_consent_required");
        assert_eq!(plain["endpoint"]["host"], "imap.example.com");
        assert_eq!(
            json(change_servers_result(Err(
                ChangeServersError::ConfirmationRequired(
                    Host::parse("mail.example.net").unwrap_or_else(|_| panic!("hôte"))
                )
            ))),
            serde_json::json!({ "kind": "confirmation_required", "host": "mail.example.net" })
        );
        assert_eq!(
            json(change_servers_result(Err(ChangeServersError::Invalid(
                "x".into()
            ))))["failure"],
            "invalid_input"
        );
        let code = |e| {
            change_servers_result(Err(e))
                .map(|_| ())
                .map_err(|e| e.code)
        };
        assert_eq!(
            code(ChangeServersError::NotFound),
            Err(ErrorCodeDto::NotFound)
        );
        assert_eq!(
            code(ChangeServersError::NotPassword),
            Err(ErrorCodeDto::NotFound)
        );
        assert_eq!(
            code(ChangeServersError::SecretStore("verrouillé".into())),
            Err(ErrorCodeDto::SecretStore)
        );
        assert_eq!(
            code(ChangeServersError::Storage("base".into())),
            Err(ErrorCodeDto::Storage)
        );
    }

    #[test]
    fn change_password_input_is_revalidated() {
        assert_eq!(
            change_password_input(0, "secret".into())
                .map(|_| ())
                .map_err(|e| (e.code, e.field)),
            Err((ErrorCodeDto::InvalidInput, Some(FieldDto::Account)))
        );
        let Ok((id, secret)) = change_password_input(3, "abcd efgh".into()) else {
            panic!("entrée valide refusée");
        };
        assert_eq!(id.get(), 3);
        assert_eq!(secret.expose(), "abcd efgh");
    }

    #[test]
    fn change_password_failures_are_those_of_an_added_account() {
        use norelly_domain::auth::AuthError;
        use norelly_domain::discovery::AuthenticationAdvice;
        let json = |r: Result<AddAccountResultDto, IpcError>| {
            serde_json::to_value(r.unwrap_or_else(|e| panic!("{e:?}"))).unwrap_or_default()
        };
        let rejected = |advice| ChangePasswordError::ConnectionFailed {
            protocol: Protocol::Imap,
            outcome: TestConnectionOutcome::Authentication(AuthError::Rejected {
                message: "Invalid credentials".into(),
            }),
            advice,
        };
        assert_eq!(
            json(change_password_result(Err(rejected(Some(
                AuthenticationAdvice::GoogleAppPassword
            ))))),
            serde_json::json!({
                "kind": "failed",
                "protocol": "imap",
                "failure": "google_app_password",
                "detail": "Invalid credentials",
            })
        );
        assert_eq!(
            json(change_password_result(Err(rejected(None))))["failure"],
            "authentication"
        );
        let account = norelly_test_support::contracts::sample_account("alice@gmail.com", false)
            .with_id(AccountId::new(2).unwrap_or_else(|_| panic!("identifiant")));
        assert_eq!(json(change_password_result(Ok(account)))["kind"], "added");
        let code = |e| {
            change_password_result(Err(e))
                .map(|_| ())
                .map_err(|e| e.code)
        };
        assert_eq!(
            code(ChangePasswordError::NotFound),
            Err(ErrorCodeDto::NotFound)
        );
        assert_eq!(
            code(ChangePasswordError::NotPassword),
            Err(ErrorCodeDto::NotFound)
        );
        assert_eq!(
            code(ChangePasswordError::SecretStore("verrouillé".into())),
            Err(ErrorCodeDto::SecretStore)
        );
        assert_eq!(
            code(ChangePasswordError::Storage("base".into())),
            Err(ErrorCodeDto::Storage)
        );
        assert_eq!(
            code(ChangePasswordError::RestoreFailed(
                "refusé".into(),
                "verrouillé".into()
            )),
            Err(ErrorCodeDto::SecretStore)
        );
    }

    #[test]
    fn debug_hides_the_password() {
        let rendered = format!("{:?}", input());
        assert!(!rendered.contains("secret"), "{rendered}");
    }
}
