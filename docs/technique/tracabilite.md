# Traçabilité : des fonctionnalités au code

[← Documentation technique](README.md)

La [documentation fonctionnelle](../fonctionnel/README.md) décrit ce que
fait Norelly, sans rien dire de sa construction. Cette page fait le lien
inverse : pour chaque fiche, les modules qui portent ses règles, les cas
d'usage, les clés des catalogues de messages (`app/messages/{fr,en}.json`,
ADR-011) et les identifiants des commandes du registre
(`registerAppCommands`, `app/src/lib/app.svelte.ts`).

En cas de désaccord entre une fiche et le code, **le domaine fait foi**
(`crates/domain`) : la fiche est à corriger, ou l'écart est un défaut à
signaler. Une règle modifiée met à jour sa fiche **et** cette page.

## Comptes : ajout, configuration, retrait

Fiche : [comptes.md](../fonctionnel/comptes.md).

### Règles et code

| Règle | Où |
|---|---|
| Adresse validée strictement : `dot-atom` RFC 5322, UTF-8 admis dans la partie locale (RFC 6531), domaine validé comme nom d'hôte ; guillemets et IP littérales refusés | `crates/domain/src/address.rs` |
| Ordre d'autodécouverte : autoconfig du fournisseur (HTTPS) → ISPDB de Mozilla (HTTPS, seul le domaine transmis) → SRV RFC 6186 → sondage des ports usuels (`imap.`, `smtp.`, `mail.`, domaine) en TLS implicite ou STARTTLS → saisie manuelle ; arrêt dès que IMAP et SMTP sont trouvés | `crates/domain/src/discovery.rs` |
| Préférence de sécurité : TLS implicite > STARTTLS > clair | `discovery.rs` |
| Jamais de HTTP en clair pour l'autoconfiguration ; serveur SRV hors du domaine de l'adresse : confirmation obligatoire | `discovery.rs` |
| Certificat : valide pour la plateforme, ou exception mémorisée (hôte + empreinte SHA-256) ; sinon rejet avec un `CertificateIssue` détaillé ; une empreinte différente de l'exception est signalée comme changement | `crates/domain/src/security.rs` (`TlsTrustPolicy`) |
| Un certificat autosigné reste une « autorité inconnue » même marqué autorité (`CA:TRUE`, `openssl req -x509` par défaut), que webpki refuse comme `CaUsedAsEndEntity` | `crates/adapters/tls/src/lib.rs` (`certificate_issue`) |
| Certificat refusé : aussi comparé au nom demandé, d'après ses noms alternatifs (SAN) seulement comme webpki (la vérification standard s'arrête avant), constat `name_mismatch` ajouté à la raison (`CertificateRejection::with_name_mismatch`, faux si la raison est déjà le nom), sans effet sur le refus ni sur l'exception possible ; affiché dans l'avertissement (`CertificateProblemDto::name_mismatch`) | `crates/domain/src/security.rs`, `crates/adapters/tls/src/lib.rs` (`name_mismatch`), `app/src-tauri/src/ipc.rs`, `AddAccountDialog.svelte` |
| Nom affiché d'un compte : sans caractère de contrôle ni de mise en forme, 128 caractères au plus, et, saisi, sans « @ », « < », « > » ni caractère qui leur ressemble (`imitates_address`, code `display_name_looks_like_address`) ; vérifié à la saisie (`check_display_name`, réponse périmée ignorée), avant la découverte, avant « Tester et ajouter » et avant « Se connecter avec … » (nom revérifié s'il a changé pendant l'appel, `#nameAccepted` ; seul un refus du nom bloque, une autre erreur laisse Rust revalider), revalidé par `add_account` et `add_oauth_account` ; refus en saisie manuelle : champ du nom affiché dans cet écran, serveurs gardés (`nameInManual`) ; second clic ignoré pendant une validation ; nom enregistré relu sans cette règle, par le seul adaptateur SQLite (`DisplayName::from_stored`) ; nom par défaut : partie locale sans ces caractères, sinon le domaine tronqué à 128 caractères | `crates/domain/src/account.rs` (`DisplayName`), `app/src-tauri/src/commands.rs` (`display_name`), `crates/adapters/sqlite/src/lib.rs`, `app/src/lib/add-account.svelte.ts` (`checkDisplayName`), `crates/domain/src/sender.rs` (`ADDRESS_LOOK_ALIKES` : aussi `˂ ˃ ❬ ❭ ❮ ❯`, mais ni `« »` ni les lettres d'une écriture) |
| Clair refusé sans consentement explicite par serveur ; STARTTLS obligatoire s'il est annoncé ou demandé (aucun repli silencieux) ; capacités relues après TLS | `security.rs` (`PlaintextPolicy`), `capabilities.rs` |
| Authentification : `AUTHENTICATE PLAIN` ou `LOGIN` selon les capacités, `LOGINDISABLED` respecté ; avec un jeton OAuth, `XOAUTH2` seulement (jamais de repli PLAIN ou LOGIN), et un mot de passe n'est jamais envoyé comme jeton | `crates/domain/src/auth.rs` |
| XOAUTH2 sur le fil : IMAP `AUTHENTICATE XOAUTH2` avec réponse initiale (SASL-IR) ou au premier défi ; SMTP `AUTH XOAUTH2` mené par l'adaptateur (pas par `lettre`) ; au défi d'erreur (IMAP `+`, SMTP `334`), réponse vide puis refus final traité comme refus d'authentification (`AuthError::Rejected` : jeton oublié, rafraîchi, un second essai, puis « reconnexion nécessaire ») ; défi de trop annulé (`*`) ; sans XOAUTH2 annoncé, ni commande ni jeton envoyés | `crates/domain/src/auth.rs` (`XOAuth2Authenticator`), `crates/adapters/imap/src/connection.rs`, `crates/adapters/smtp/src/lib.rs` (`xoauth2`), tests `crates/adapters/{imap,smtp}/src/tests.rs` |
| Comptes Microsoft personnels et Gmail (`gmail.com`) reconnus au domaine de l'adresse (égalité exacte ; un domaine Google Workspace garde le mot de passe) ; configuration Google : points d'accès `accounts.google.com` et `oauth2.googleapis.com`, scope `https://mail.google.com/`, `openid email`, identifiant et `client_secret` du client de bureau fournis à la compilation (`option_env!`), le secret dans l'échange et le rafraîchissement ; fournisseur proposé seulement s'il est utilisable (`OAuthConfig::is_usable`, `offered_provider`, `OAuthProvider::offered_for`), recoupé par la commande `add_oauth_account` (`oauth_sign_in_offered`) ; valeurs factices aux e2e (`app/e2e/run.sh`), secrets exigés au build de version (`.github/workflows/release.yml`) ; paramètres d'autorisation propres au fournisseur (`authorize_params` : `access_type=offline`, `prompt=select_account consent`), rafraîchissement sans scope (`refresh_with_scopes`), serveurs `imap.gmail.com` et `smtp.gmail.com` ; configuration du fournisseur (`consumers`, scopes `outlook.office.com`, scopes d'identité `openid email profile` à la seule connexion interactive, identifiant client public) ; identité de l'`id_token` comparée à l'adresse du compte (`verify_identity` : `preferred_username` ou `email`, casse ignorée ; absente : refus) ; URL d'autorisation PKCE S256 + `state` ; retour du navigateur : `state` vérifié d'abord, doublons refusés ; textes d'erreur du fournisseur (refus du navigateur, code d'erreur des jetons) bornés et filtrés comme un texte de serveur (`server_text`) ; réponse `user=…\x01auth=Bearer …\x01\x01` ; jeton au format `b64token` (RFC 6750), 16 Kio au plus | `crates/domain/src/oauth.rs`, `credentials.rs` |
| Un jeton OAuth ne part que vers les serveurs IMAP et SMTP de son fournisseur, en TLS ou STARTTLS, vérifié par les adaptateurs avant toute authentification | `oauth.rs` (`token_destination_allowed`), `ports.rs` (`ConnectRequest::authorize_credentials`), `crates/adapters/imap/src/lib.rs`, `crates/adapters/smtp/src/lib.rs` |
| Jeton d'accès en mémoire jusqu'à son expiration (horloge murale, marge de 120 s), un verrou par compte, rafraîchissement et enregistrement de la rotation bornés ensemble à 30 s (`REFRESH_TIMEOUT`, une seule échéance) ; jeton de rafraîchissement dans le trousseau, remplacé à chaque rotation ; rotation refusée par le trousseau : nouveau jeton gardé en mémoire (`Slot::unsaved_refresh`), présenté aux rafraîchissements suivants et réenregistré à chacun, conservé par `forget` ; `invalid_grant` ou jeton absent : « reconnexion nécessaire » ; trousseau illisible : `AuthError::SecretStoreUnavailable`, sans appel au fournisseur ni nouvel essai, code `secret_store` (`connection_failure_of`), `SendFailure::Temporary` dans la file d'envoi ; fournisseur injoignable ou trop lent (`TokenError::Network`) : `AuthError::ProviderUnavailable` (`auth_error_of`, domaine), sans nouvel essai ni oubli du jeton, code `oauth`, `SendFailure::Temporary` ; autre refus du fournisseur (`invalid_client`, réponse invalide) : refus définitif ; reconnexion (`store_grant`) : verrou du compte pris avant l'écriture du trousseau, elle-même bornée à 30 s | `crates/application/src/oauth.rs` (`TokenBroker`), `crates/domain/src/oauth.rs` (`auth_error_of`), `crates/domain/src/auth.rs`, `crates/domain/src/compose/outbox.rs`, `app/src-tauri/src/ipc.rs` |
| Suppression d'un compte : jetons OAuth gardés en mémoire oubliés d'abord (`TokenCache::discard`, qui attend un rafraîchissement en cours et laisse un emplacement marqué), puis secrets du trousseau effacés, chaque effacement borné à `SECRET_STORE_TIMEOUT` (échec, du trousseau comme de la base : compte gardé, suppression relançable, jetons en mémoire perdus, oubli levé par `TokenCache::restore` pour permettre la reconnexion) ; un compte oublié n'obtient plus de jeton et n'écrit plus dans le trousseau, même au terme d'une reconnexion commencée avant (`store_grant` le refuse explicitement) ; ajout OAuth dont l'enregistrement du jeton échoue (y compris délai dépassé) : jetons abandonnés (`TokenBroker::abandon` : oubli puis effacement borné, qui l'emporte sur l'écriture abandonnée) avant le retrait du compte | `crates/application/src/accounts.rs` (`RemoveAccount`), `crates/application/src/oauth.rs`, `app/src-tauri/src/commands.rs` |
| Écritures du trousseau (système ou fichier) numérotées à l'appel : une écriture abandonnée par l'appelant, qui aboutit plus tard dans sa tâche bloquante, n'écrase pas une écriture ou un effacement plus récent de la même clé ; un verrou par clé, une écriture bloquée n'arrête que sa clé | `crates/adapters/keyring/src/order.rs` (`WriteOrder`), `lib.rs`, `file.rs` |
| Avant chaque connexion d'un compte OAuth (synchronisation, envoi), jeton renouvelé ; après un refus du serveur, jeton oublié et une seule nouvelle tentative | `crates/application/src/oauth.rs` (`FreshTokens`), `app/src-tauri/src/state.rs` |
| « Se connecter avec Microsoft » : serveurs du fournisseur (IMAP 993 TLS, SMTP 587 STARTTLS), tests IMAP et SMTP avec le jeton, compte enregistré avec son fournisseur, puis jeton de rafraîchissement ; sans jeton de rafraîchissement (accès hors ligne refusé, `require_offline_access`), refus à l'ajout comme à la reconnexion : `TokenError::OfflineAccessRefused`, code `oauth_offline_access`, messages `add_fail_oauth_offline_access` et `failure_oauth_offline_access` ; `535 5.7.139` : conseil `MicrosoftSmtpDisabled` ; « User is authenticated but not connected » (défaillance intermittente de Microsoft) : test IMAP réessayé (`OAUTH_IMAP_ATTEMPTS`, 1 s d'écart), puis conseil `MicrosoftImapUnavailable` | `crates/application/src/accounts.rs` (`AddOAuthAccount`, `reconnect_oauth_account`), `crates/domain/src/oauth.rs` (`is_smtp_oauth_disabled`, `require_offline_access`), `app/src-tauri/src/ipc.rs` (`oauth_failure`), `app/src/lib/add-account.svelte.ts`, `app/src/lib/errors.ts` |
| Ajout (`AddOAuthAccount`, y compris connexion réutilisée) et reconnexion (`reconnect_oauth_account`) : identité vérifiée avant tout test, stockage ou remplacement du jeton ; autre compte : `TokenError::WrongAccount`, code `oauth_wrong_account`, messages `add_fail_oauth_wrong_account` et `failure_oauth_wrong_account` | `crates/application/src/accounts.rs`, `app/src-tauri/src/ipc.rs` (`oauth_failure`), `app/src/lib/add-account.svelte.ts`, `app/src/lib/errors.ts` |
| Navigateur du système, redirection `http://localhost:<port>/` écoutée sur `127.0.0.1` et `::1` au même port (`bind_redirect_with` : port pris ou refusé sur `::1` → nouveau port, `BIND_ATTEMPTS` ; IPv6 absent, `AddrNotAvailable` ou `EAFNOSUPPORT` → `127.0.0.1` seul ; autre erreur → échec) ; une tâche par connexion (`JoinSet`, interrompues avec l'attente, `MAX_CONNECTIONS`, erreur d'`accept` passagère), requête entière lue en `CALLBACK_IO_TIMEOUT` (5 s), `MAX_CALLBACK_BYTES` ; retour au mauvais `state` ou illisible ignoré (l'attente continue, 5 min au plus) ; futur abandonné : écoute refermée ; corps de la réponse des jetons borné (`MAX_TOKEN_RESPONSE_BYTES`) et effacé (`SecretBytes`) ; client HTTP en clair réservé aux tests ; code échangé avec le vérificateur PKCE (vérifié par le faux point d'accès des tests) ; `id_token` décodé (base64url, JSON) en `OAuthIdentity`, illisible : pas d'identité ; erreurs du fournisseur classées sans reprendre le corps | `crates/adapters/oauth/src/lib.rs` |
| Test de connexion (ajout de compte, réglages des serveurs) : échec passager (`ConnectionError::is_transient` : réseau, délai, connexion coupée) réessayé sur une nouvelle connexion, `CONNECTION_ATTEMPTS` essais à `CONNECTION_RETRY_DELAY` d'écart, le test d'un serveur plafonné à `CONNECTION_TEST_BUDGET` (`next_test_attempt` : essai en cours abandonné au plafond, l'erreur de l'essai précédent gardée ; nouvel essai seulement s'il reste `MIN_ATTEMPT_DURATION` ; `LOGOUT` après un succès borné par ce qui reste, sans effet sur le succès) ; refus, certificat ou protection jamais réessayés | `crates/domain/src/connection.rs`, `crates/application/src/test_connection.rs` |
| Délais propres à chaque usage : le test de connexion, qui réessaie, a sa fabrique TLS (`SHORT_HANDSHAKE_TIMEOUT`, 10 s) et ses délais d'ouverture courts (`Timeouts::CONNECTION_TEST`, 15 s) ; synchronisation et envoi gardent `DEFAULT_HANDSHAKE_TIMEOUT` (30 s) et `Timeouts::default()` ; chaque lecture de l'ouverture (salutation, `STARTTLS`, authentification, capacités relues ensuite ; côté SMTP bannière, `EHLO`, `AUTH`) est bornée par `Timeouts::open`, l'ouverture entière par `Timeouts::open_total`, la session ouverte par `Timeouts::response` (grosses boîtes, transmission d'un message) ; l'authentification par mot de passe attend au moins `PASSWORD_AUTH_TIMEOUT` (`authentication_timeout`), pour lire un refus retardé plutôt que renvoyer le mot de passe ; `QUIT` attend au plus `QUIT_TIMEOUT` ; les clients HTTPS (autodécouverte, OAuth, images distantes) ont leurs propres délais | `app/src-tauri/src/state.rs` (`connection_test`), `crates/adapters/tls/src/lib.rs`, `crates/adapters/imap/src/lib.rs`, `crates/adapters/smtp/src/lib.rs`, `crates/domain/src/connection.rs` (`authentication_timeout`), `crates/application/tests/integration_toxiproxy.rs` (`slow_opening_is_abandoned_early_but_an_open_session_waits`) |
| Ajout d'un compte OAuth (serveurs imposés par le fournisseur) : réception vérifiée et test d'envoi en échec `send_check_can_wait` (serveur joint puis muet ou connexion coupée, y compris réinitialisée en SMTP) : compte ajouté (`AddAccountOutcome::AddedSendUnchecked`, `send_unchecked` dans le DTO), synchronisation démarrée, message `notice_send_unchecked` ; serveur introuvable, refus ou protection : ajout refusé ; compte par mot de passe : envoi toujours vérifié (port ou chiffrement faux) | `crates/domain/src/connection.rs`, `crates/application/src/accounts.rs`, `crates/adapters/smtp/src/lib.rs` (`connection_cut`), `app/src-tauri/src/ipc.rs`, `app/src-tauri/src/commands.rs`, `app/src/lib/add-account.svelte.ts`, `App.svelte` |
| Classement des coupures par phase, décidé dans le domaine (`ConnectionPhase::classify`, `plaintext_opening`, `OpeningPhase` pour la durée totale d'ouverture) : avant le chiffrement (échange en clair précédant STARTTLS, borné en entier par `Timeouts::open` ; poignée de main TLS), fermeture ou réinitialisation (`Closed`) → `ConnectionError::ClosedBeforeEncryption`, silence → `Timeout(BeforeEncryption)`, réseau perdu (`Network`) gardé ; pendant l'authentification (`LOGIN`, `AUTHENTICATE`, `AUTH`, XOAUTH2, `* BYE`, durée totale atteinte), tout échec passager → `AuthError::Interrupted`, jamais réessayé par le test de connexion (`is_transient` faux) ; serveur en clair consenti et TLS implicite : pas d'échange en clair « avant chiffrement » ; fermeture propre et réinitialisation donnent le même classement (SMTP : fin de flux remise à `lettre` comme une coupure, `LettreStream`) ; `send_check_can_wait` faux avant le chiffrement (`ClosedBeforeEncryption`, `Timeout(BeforeEncryption | TlsHandshake)`), vrai pour un jeton interrompu ; codes `closed_before_encryption`, `authentication_interrupted` (message propre au compte OAuth) ; file d'envoi : `SendFailure::EncryptionInterrupted` (essais comptés, puis échec nommé), `SendFailure::AuthenticationInterrupted` (échec définitif, tournée arrêtée), puis plus aucun envoi du compte pendant `CREDENTIALS_HOLD_SECS` (`credentials_hold`, `ComposeWorker::run_once_after`) sauf action de l'utilisateur (envoi, « Réessayer » : `ComposeHandle::retry_now`, un brouillon enregistré ne lève pas l'attente) ; de même, mot de passe IMAP du travailleur refusé ou interrompu : plus de travail distant (copies dans « Envoyés », brouillons) pendant la même durée (`connection_hold`, `Holds::imap`) ; attentes posées par `run_once_after` avant le travail distant, que son échec ne perd pas ; acteur : reconnexion après mot de passe refusé ou interrompu au plus tôt après `CREDENTIALS_RETRY_MS` (`Backoff::next_delay_after`, `ConnectionError::replay_risks_lockout`, jeton OAuth exclu) ; poignée de main : toute coupure signalée (`ConnectionAborted`, `NotConnected` compris) est une coupure ; test de connexion : connexion, échange en clair et poignée de main tiennent dans le plafond avec 5 s de marge (`Timeouts::CONNECTION_TEST.connect` 15 s) | `crates/domain/src/connection.rs`, `crates/domain/src/auth.rs`, `crates/domain/src/compose/outbox.rs`, `crates/domain/src/sync.rs`, `crates/application/src/account_actor.rs`, `crates/application/src/compose.rs`, `crates/application/src/compose_worker.rs`, `app/src-tauri/src/state.rs`, `crates/adapters/tls/src/lib.rs`, `crates/adapters/imap/src/lib.rs`, `crates/adapters/smtp/src/lib.rs`, `crates/adapters/smtp/src/stream.rs`, `crates/adapters/sqlite/migrations/0015_outbox_interruptions.sql`, `app/src-tauri/src/ipc.rs`, `app/src/lib/errors.ts`, `app/src/lib/add-account.svelte.ts`, `app/src/lib/outbox.ts` |
| Serveur joint puis muet ou qui coupe la connexion (`ConnectionError::is_unresponsive`) : `FailureKindDto::Unresponsive`, « le serveur ne répond pas », distinct de « serveur injoignable » (nom ou port en cause) | `crates/domain/src/connection.rs`, `app/src-tauri/src/ipc.rs` (`network_kind`), `app/src/lib/add-account.svelte.ts`, `app/src/lib/errors.ts` |
| Ajout OAuth échoué après la connexion chez le fournisseur (`ConnectionFailed`) : jetons gardés en mémoire par `TokenBroker` (`keep_pending`, un seul à la fois), réutilisés une fois pour le même fournisseur et la même adresse, moins de `PENDING_AUTHORIZATION_MAX_AGE_SECS` après leur obtention et jeton d'accès encore valable (`PendingAuthorization::usable_for`), prise avant toute autre vérification (oubliée quelle que soit l'issue) ; étapes envoyées à l'interface (`OAuthSignInStep`, canal `on_progress` de `add_oauth_account`) : `BrowserOpened` seulement quand `authorize` est vraiment appelé, puis `SignedIn` ; fenêtre fermée ou « Annuler » pendant l'attente : `cancel_oauth_sign_in` (`TokenBroker::cancel_sign_in`, signal `watch` observé par les ajouts commencés avant) arrête l'attente du navigateur (`TokenError::Cancelled`, jamais converti en refus Google), empêche l'enregistrement si elle arrive pendant le test des serveurs (`keep_pending` et `insert` contrôlés) et oublie la connexion gardée ; nouvel essai envoyé après le traitement de l'annulation (`#cancelling`) ; fenêtre fermable pendant l'attente du navigateur seulement, réponse d'un essai abandonné ignorée (`AddAccountFlow`, `forget`, `cancelSignIn`) | `crates/domain/src/oauth.rs`, `crates/application/src/oauth.rs`, `crates/application/src/accounts.rs` (`AddOAuthAccount`), `app/src-tauri/src/commands.rs`, `app/src/lib/add-account.svelte.ts`, `AddAccountDialog.svelte` |
| Connexion Google annulée à l'ajout d'un compte (refus dans la page, délai dépassé ; plafond d'utilisateurs de l'application non validée possible) : `add_account_sign_in_error` en fait `TokenError::GoogleSignInRefused` (pas à la reconnexion), code `oauth_google_refused`, messages `add_fail_oauth_google_refused` et `failure_oauth_google_refused` ; l'interface bascule sur le mot de passe d'application (`passwordInstead`) et en montre les étapes | `crates/domain/src/oauth.rs`, `crates/application/src/accounts.rs` (`AddOAuthAccount`), `app/src-tauri/src/ipc.rs` (`oauth_failure`), `app/src/lib/add-account.svelte.ts`, `AddAccountDialog.svelte` |
| Ajout d'un compte OAuth : fournisseur déduit de l'adresse par le cas d'usage (`OAuthProvider::for_address`, domaine), jamais reçu de l'interface (`AddOAuthAccountInput` sans fournisseur) ; adresse sans fournisseur : `AddAccountOutcome::Invalid`, rien n'est contacté | `crates/domain/src/oauth.rs`, `crates/application/src/accounts.rs` (`AddOAuthAccount`), `app/src-tauri/src/ipc.rs`, `app/src-tauri/src/commands.rs` |
| Identité Microsoft (`check_identity_claims`) : `aud` = identifiant client, `tid` = locataire des comptes personnels (`OAuthConfig::tenant`, `MICROSOFT_CONSUMERS_TENANT`), `iss` = `https://login.microsoftonline.com/<tid>/v2.0` ; sinon `TokenError::Protocol`, à l'ajout comme à la reconnexion ; `tid` lu dans l'`id_token` ; suite de contrat du client OAuth (`oauth_client_contract`) : connexion interactive qui rapporte une identité acceptée par `verify_sign_in`, jouée contre le faux (`FakeOAuthClient::signing_in_as`) et l'adaptateur réel (faux navigateur qui renvoie un code) | `crates/domain/src/oauth.rs`, `crates/adapters/oauth/src/lib.rs`, `crates/test-support/src/contracts.rs`, `crates/adapters/oauth/src/tests.rs` |
| Compte supprimé pendant une reconnexion OAuth : `reconnect_oauth_account` ne tient le compte (`AccountLocks`, partagé avec `remove_account`) qu'au retour du navigateur, le relit puis range le jeton ; supprimé entre-temps : `ReconnectError::NotFound`, rien au trousseau, synchronisation non relancée ; garde `Reconnected::held` gardée par `reconnect_account` jusqu'à la relance de la synchronisation | `crates/application/src/accounts.rs`, `app/src-tauri/src/commands.rs` |
| Compte Microsoft reconnu à son identifiant stable (`oid` de l'`id_token`, `OAuthIdentity::subject`, valeur validée `OAuthSubject` : ASCII visible, 128 caractères au plus, illisible = absent ; Microsoft seulement, `OAuthProvider::has_stable_subject`, `AccountDraft::with_oauth_subject` refuse sinon) : enregistré à l'ajout si `preferred_username` est l'adresse (`subject_to_record`, colonne `accounts.oauth_subject`, même contrainte en base) ; reconnexion (`verify_reconnection`, domaine) : revendications du fournisseur vérifiées, identifiant enregistré exigé à l'identique (adresse non comparée ; `oid` absent : `TokenError::Protocol`), sinon vérification d'une connexion (`verify_sign_in`) puis identifiant enregistré (`AccountRepository::record_oauth_subject`, seulement s'il n'y en a pas, avant le rangement du jeton ; refus ou échec : rien n'est rangé) ; suites de contrat du dépôt et du client OAuth jouées contre les faux et les adaptateurs réels | `crates/domain/src/oauth.rs`, `crates/domain/src/account.rs`, `crates/domain/src/ports.rs`, `crates/adapters/oauth/src/lib.rs`, `crates/adapters/sqlite/src/lib.rs`, `crates/adapters/sqlite/migrations/0017_oauth_subject.sql`, `crates/application/src/accounts.rs`, `crates/test-support/src/contracts.rs` |
| Identité Google (`check_identity_claims`, appelée par `verify_sign_in` à l'ajout et à la reconnexion avec la configuration du gestionnaire de jetons) : `iss` de Google, `aud` = identifiant client (jamais vide), `email_verified` vrai (sinon `WrongAccount`) ; revendications lues dans l'`id_token` (`aud` chaîne ou liste, `email_verified` booléen ou chaîne) ; scopes accordés lus (`OAuthGrant::granted_scopes`) et scope de messagerie exigé chez Google (`require_mail_access`, `TokenError::MailAccessRefused`, code `oauth_mail_access`) | `crates/domain/src/oauth.rs`, `crates/domain/src/ports.rs`, `crates/adapters/oauth/src/lib.rs`, `crates/application/src/accounts.rs`, `app/src-tauri/src/ipc.rs`, `app/src/lib/add-account.svelte.ts`, `app/src/lib/errors.ts` |
| Fournisseur absent de la version compilée : `TokenBroker` (configuration injectable `with_configs`, par défaut celle compilée ; `is_usable`) refuse avant le trousseau et le fournisseur (`AuthError::ProviderNotConfigured`, refus définitif : `SendFailure::Authentication`, code `oauth_not_configured` ; synchronisation arrêtée après l'événement `Offline`, sans nouvel essai : `ConnectionError::retry_is_useless`, `SyncFailure::retry_is_useless`, `account_actor.rs`) ; configuration passée au port `OAuthClient` (`authorize(config, …)`, `refresh(config, …)`), seule source des contrôles et des requêtes ; ajout et reconnexion refusés sans navigateur (`TokenError::ProviderNotConfigured`) ; l'interface redemande le fournisseur avant d'ouvrir le navigateur | `crates/application/src/oauth.rs`, `crates/application/src/accounts.rs`, `crates/application/src/account_actor.rs`, `crates/domain/src/auth.rs`, `crates/domain/src/connection.rs`, `crates/domain/src/ports.rs`, `crates/domain/src/compose/outbox.rs`, `crates/adapters/oauth/src/lib.rs`, `app/src-tauri/src/ipc.rs`, `app/src/lib/add-account.svelte.ts` |
| Fournisseur `google` accepté par la base (migration 14, contrainte `CHECK` remplacée sans reconstruire `accounts`) ; suite de contrat du dépôt de comptes jouée avec un compte Google | `crates/adapters/sqlite/migrations/0014_oauth_google.sql`, `crates/test-support/src/contracts.rs` |
| L'interface propose « Se connecter avec Microsoft » ou « Se connecter avec Google » quand Rust reconnaît l'adresse (`oauth_provider_for`) ; libellés par fournisseur ; Google : explication de l'avertissement « application non validée » avant le navigateur et pendant l'attente, bouton « Utiliser un mot de passe d'application » (`usePassword`) et retour « Se connecter avec Google plutôt » (`useProviderSignIn`, mot de passe effacé) ; Microsoft : jamais de mot de passe (`canUsePassword`) ; « Se reconnecter » visible sur la ligne du compte quand la synchronisation signale `reauth_required`, et dans le menu « ⋯ » des seuls comptes OAuth | `app/src/lib/add-account.svelte.ts`, `AddAccountDialog.svelte`, `app/src/lib/mail.svelte.ts`, `Sidebar.svelte` |
| Refus des identifiants (`AuthError::Rejected` seulement) d'un compte entièrement chez Google : IMAP `imap.gmail.com` **et** SMTP `smtp.gmail.com` (égalité exacte), aucun des deux en clair, aucune exception de certificat pour l'un d'eux (stockage des exceptions illisible : traité comme une exception, `TestConnection::has_certificate_exception`) ; le domaine de l'adresse n'entre pas en jeu, un réglage mixte ou saisi à la main reçoit le message générique : conseil `GoogleAppPassword`, joint par `AddAccount` à l'échec, projeté en `FailureKindDto::GoogleAppPassword` ; l'interface revient à l'écran de l'essai, mot de passe vidé, et montre les trois étapes (masquées dès qu'un hôte change) avec un bouton vers `myaccount.google.com/apppasswords` (`open_external`, revalidé en Rust) | `crates/domain/src/discovery.rs` (`authentication_advice`), `crates/application/src/accounts.rs`, `crates/application/src/test_connection.rs`, `app/src-tauri/src/ipc.rs`, `app/src/lib/add-account.svelte.ts`, `AddAccountDialog.svelte` |
| Compte Google déjà ajouté dont la synchronisation est refusée (mot de passe d'application révoqué) : `saved_account_advice` applique la règle de l'ajout aux serveurs enregistrés, jamais à un compte OAuth ; `saved_account_failure_advice` ne consulte les exceptions de certificat des deux hôtes (`certificate_excepted`, stockage illisible = exception) que pour un refus d'authentification ; le relais des événements (`MailServices::start`) en fait `FailureKindDto::GoogleAppPassword` dans `SyncEventDto::Offline` (`from_advised_event`) ; l'interface montre l'encadré et le bouton « Changer le mot de passe » sous le compte, levés au retour en ligne | `crates/domain/src/discovery.rs`, `crates/application/src/accounts.rs`, `crates/application/src/test_connection.rs`, `app/src-tauri/src/mail.rs`, `app/src/lib/mail.svelte.ts`, `Sidebar.svelte` |
| Changement du mot de passe d'un compte à mot de passe (`change_password`, compte revalidé par `AccountId::new`) : `ChangePassword` refuse un compte OAuth (`NotPassword`), essaie le nouveau mot de passe sur IMAP puis SMTP avec les consentements au clair du compte, ne touche au trousseau qu'après les deux succès ; écriture refusée : les clés déjà écrites reprennent l'ancien secret ; échecs projetés comme à l'ajout (conseil compris, certificat non acceptable ici) ; remise de l'ancien secret elle-même refusée : `RestoreFailed` (code `secret_store`) ; compte relu après l'écriture, disparu : clés effacées, `NotFound` ; `change_password` et `remove_account` sérialisés par compte (`AccountLocks`) ; mot de passe borné (`MAX_PASSWORD_LEN`, `CredentialsError::SecretTooLong`) ; `AppSecretStore::set` retire la copie du fichier de repli après une écriture au trousseau du système ; succès : acteur et travailleur d'envoi arrêtés puis relancés avec le nouveau secret ; menu « ⋯ » des comptes à mot de passe, commande `account.change-password`, fenêtre `ChangePasswordDialog` | `crates/application/src/accounts.rs`, `app/src-tauri/src/commands.rs`, `crates/domain/src/credentials.rs`, `app/src-tauri/src/state.rs`, `app/src/lib/change-password.svelte.ts`, `ChangePasswordDialog.svelte`, `AppPasswordHelp.svelte`, `app/e2e/specs/add-account.e2e.mjs` |
| Changement des serveurs d'un compte à mot de passe (`change_servers`, entrée revalidée par `ServerSettings`, `PlaintextPolicy` et `AccountId::new`) : `Account::with_servers` refuse un compte OAuth (`ServersSetByProvider`) et applique les règles d'un nouveau compte, consentement au clair gardé pour un serveur en clair inchangé ; `ChangeServers` lit le mot de passe du trousseau, essaie IMAP puis SMTP, n'enregistre qu'après les deux succès ; `AccountRepository::update_servers` (`WHERE oauth_provider IS NULL`, suite de contrat) ; nouvel hôte hors du domaine de l'adresse et hors des serveurs du compte (`Account::hosts_to_confirm`) : `ConfirmationRequired` avant toute lecture du trousseau ni connexion, hôtes confirmés revalidés par `Host::parse` ; certificat refusé sur un hôte déjà utilisé (`Account::uses_host`) : refus de sécurité, jamais mémorisé pour une confiance ; autre boîte (`Account::mailbox_changed`) : `MailboxSwitch::switch_mailbox`, serveurs et oubli de la copie locale (`MailStore::forget_account_mail`, `DraftStore::forget_remote_copies`) en une transaction, fichiers du compte gardés (pièces jointes des brouillons) ; opération en attente enregistrée seulement si son message existe encore (`record_all`) ; démarrage de l'application sous le verrou du compte, compte relu (`start_each_account`) ; hôte comparé par adresse IP (`Host::designates_same`) ; échecs projetés comme à l'ajout (certificat d'un nouvel hôte acceptable après confiance explicite, consentement au clair) ; sérialisé par compte (`AccountLocks`) ; acteur et travailleur d'envoi arrêtés pendant l'essai puis relancés sur les serveurs en place ; menu « ⋯ » des comptes à mot de passe, commande `account.change-servers`, fenêtre `ChangeServersDialog` | `crates/domain/src/account.rs`, `crates/application/src/accounts.rs`, `crates/adapters/sqlite/src/lib.rs`, `app/src-tauri/src/commands.rs`, `app/src/lib/change-servers.svelte.ts`, `ChangeServersDialog.svelte`, `CertificateWarning.svelte`, `PlaintextWarning.svelte`, `crates/adapters/sqlite/src/mail.rs`, `crates/adapters/sqlite/src/compose.rs`, `crates/adapters/sqlite/src/actions.rs`, `crates/test-support/src/actions_contracts.rs`, `crates/test-support/src/contracts.rs`, `app/src-tauri/src/state.rs` |
| Le secret n'est jamais dans `Debug`, n'a pas de `Display`, n'est pas sérialisable | `crates/domain/src/credentials.rs` |
| Le mot de passe n'appartient pas au compte : il vit dans le trousseau, sous des clés propres au compte | `crates/domain/src/account.rs` |
| Fichier de secrets non chiffré (droits 0600) seulement si aucun trousseau ne répond, après consentement (dérogation ADR-002) | `crates/adapters/keyring/src/file.rs` |
| L'écran d'ajout ne lit pas le trousseau (pas d'invite de déverrouillage) : `secrets_backend` annonce le rangement d'après le trousseau ouvert au démarrage et le fichier accepté (`SecretDestination::announced`) ; trousseau ouvert sans fichier : trousseau ; fichier accepté sans trousseau : mention du fichier non chiffré (mot de passe et autorisation OAuth) ; sinon rien n'est annoncé ; la sonde (lecture) n'a lieu qu'à l'enregistrement, où le consentement au fichier est demandé ; l'annonce est redemandée à Rust après l'accord | `crates/domain/src/credentials.rs` (`SecretDestination`), `app/src-tauri/src/state.rs` (`AppSecretStore::announced_destination`), `app/src-tauri/src/commands.rs` (`secrets_backend`), `app/src/lib/add-account.svelte.ts`, `AddAccountDialog.svelte` |

Cas d'usage : `DiscoverSettings`, `TestConnection`, `AddAccount`,
`AddOAuthAccount`, `reconnect_oauth_account`, `ChangePassword`, `ChangeServers`,
`saved_account_failure_advice`, `TokenBroker`,
`RemoveAccount` (`crates/application/src/accounts.rs`, `oauth.rs`,
`discover_settings.rs`, `test_connection.rs`).

### Clés des messages

`add_discovering`, `add_testing`, `add_msg_incomplete`, `add_msg_dns_outside`, `add_cert_title`, `add_issue_*`, `add_cert_changed`, `add_plain_warning`, `add_secrets_warning_*`, `add_fail_authentication`, `add_fail_google_app_password`, `add_app_password_*`, `password_*`, `notice_password_changed`, `sidebar_change_password`, `servers_*` (dont `servers_confirm_*`), `notice_servers_changed`, `sidebar_server_settings`, `sidebar_app_password_*`, `add_fail_network`, `add_fail_unresponsive`, `failure_unresponsive`, `notice_send_unchecked`, `add_fail_security`, `add_msg_already_exists`, `add_oauth_*` (dont `add_oauth_testing_microsoft`, `add_oauth_hint_google`), `add_use_app_password`, `add_use_google_sign_in`, `add_fail_oauth_google_refused`, `failure_oauth_google_refused`, `add_fail_microsoft_smtp_disabled`, `add_fail_reauth_required`, `add_fail_oauth_cancelled`, `add_fail_oauth_wrong_account`, `failure_oauth_wrong_account`, `add_fail_oauth`, `sidebar_reconnect`, `sidebar_reauth_required`, `notice_reconnected`, `remove_explanation_*`.

### Commandes

`account.add`, `account.reconnect`, `account.change-password`, `account.remove`.

## Synchronisation

Fiche : [synchronisation.md](../fonctionnel/synchronisation.md).

### Règles et code

| Règle | Où |
|---|---|
| Rôle d'un dossier : attribut SPECIAL-USE (`\Sent`, `\Drafts`, `\Trash`, `\Junk`, `\Archive`, `\All`), sinon heuristique de nom | `crates/domain/src/mailbox.rs` |
| Stratégie par dossier : complète (première fois ou UIDVALIDITY changée) ; QRESYNC (`VANISHED`) ; CONDSTORE (drapeaux depuis `HIGHESTMODSEQ`) ; sans extension (comparaison des UID et drapeaux) ; rien si `HIGHESTMODSEQ` et `UIDNEXT` n'ont pas bougé | `crates/domain/src/sync.rs` (`plan`) |
| Propriétés : convergence (local = serveur), idempotence, application double sans effet (tests `proptest`) | `sync.rs`, `sync/tests.rs` |
| Gmail (ADR-016) : `X-GM-MSGID` demandé avec les métadonnées seulement si `X-GM-EXT-1` est annoncé, ignoré sinon (même non sollicité), zéro écarté ; enregistré par message (`messages.gmail_msgid`) ; avant de télécharger un corps, recopie (corps et texte cherchable) depuis un message du même compte, même identifiant, même taille, déjà pourvu, hors copie provisoire ; drapeaux propres à chaque dossier | `crates/domain/src/gmail.rs` (`gmail_ids_enabled`, `BodyReuse`), `crates/adapters/imap/src/session.rs` (`fetch_meta_tier`, `meta_of`), `crates/adapters/sqlite/src/mail.rs` (`reuse_body`), `crates/application/src/sync.rs` (`fetch_bodies`), contrat `gmail_body_reuse_contract`, `crates/application/tests/gmail_end_to_end.rs` |
| Rapatriement : en-têtes et texte pour tous ; pièces jointes sous le seuil ; structure MIME bornée (profondeur 16, 256 parties) | `crates/domain/src/fetch_policy.rs` |
| Seuil de rapatriement borné entre 64 Kio et 64 Mio | `crates/domain/src/settings.rs` |
| Suppression par un autre client (`\Deleted` puis `EXPUNGE`) signalée par IDLE et retirée du cache en quelques secondes ; à l'interface, la conversation ouverte qui a quitté la portée affichée est refermée (`back`), une conversation ouverte depuis la recherche seulement si elle n'a plus de message | `crates/application/tests/common/scenarios.rs` (`idle_removes_expunged_message_within_five_seconds`), `app/src/lib/mail.svelte.ts` (`reload`), `mail.test.ts`, `app/e2e/specs/server-deletion.e2e.mjs` |
| IDLE renouvelé toutes les 25 minutes (avant la limite des 29 minutes de la RFC 2177) | `sync.rs` (`IDLE_RENEWAL_SECS`) |
| Reconnexion : attente exponentielle de 1 s à 5 min, avec gigue, remise à zéro après un succès | `sync.rs` (`Backoff`) |
| Tout texte venu du serveur est assaini (contrôles retirés, longueur bornée) ; noms de boîte ≤ 1024 caractères, 10 000 boîtes au plus | `mailbox.rs` |
| Ordre de synchronisation : boîte de réception d'abord, dossiers virtuels (`\All`, `\Flagged`) en dernier, les autres dans l'ordre du serveur (tri stable) | `crates/domain/src/sync.rs` (`sync_order`), `crates/application/src/sync.rs` (`sync_all_observed`) |
| Journaux : collecteur `tracing-subscriber` (niveau INFO au plus) vers `norelly.log` du dossier des données (créé privé, `create_private_dir`), fichiers en 0600 sous Unix (`open_private`, archive comprise), 2 Mio par fichier, rotation vers `norelly.log.1` (une seule archive), rotation impossible : fichier courant rouvert vidé (`open_private_truncated`, portable sous Windows), journaux récents gardés ; nouveau fichier impossible après l'archivage : archive remise en place ; entrée trop longue tronquée ; verrou empoisonné toléré (`SharedLog`) ; sans fichier utilisable, l'application continue sans journaux ; test de bout en bout : un refus d'authentification est journalisé sans mot de passe ni identifiant, et contre les vrais serveurs de test (Dovecot, Mailpit : `app/src-tauri/tests/integration_logs.rs`) sans mot de passe | `app/src-tauri/src/logs.rs` (`BoundedLog`, `SharedLog`, `subscriber`, `init`), `app/src-tauri/src/lib.rs` |
| Au fil de l'eau : `sync_all_observed` signale `SyncStep::Folders` (liste lue), `Progress { done, total }` (0 au départ, puis après chaque boîte sélectionnable), `Headers` (lot d'en-têtes, de suppressions ou de drapeaux enregistré, avant les corps) et `MailboxDone` (une boîte réinitialisée, `UIDVALIDITY` changée, compte comme modifiée même sans autre changement : `MailboxReport::reset`) ; l'acteur relaie pendant le tour un signal regroupé (`FoldersChanged`, au plus un par `LIVE_REFRESH_INTERVAL` d'une seconde, `LiveRefresh`) et la progression au même rythme, puis un changement encore regroupé est signalé une dernière fois sans attendre l'intervalle (`take_pending`), et, après `reapply` et `purge_placeholders`, les `FolderChanged` de fin et en dernier la progression finale (`SyncProgress` avec `done == total`, DTO `sync_progress`) ; après chaque lot visible, `reapply_mailbox` (actions en attente sur les messages du dossier, port `PendingOpStore`, suite de contrat) rétablit leur effet avant le signal, et `sync_named` le limite au dossier synchronisé ; cadence unique (`LiveRefresh` : `note_change` sur un lot d'en-têtes, `flush_due` à chaque étape — `Headers`, `HeadersDone`, `Bodies` après chaque paquet de corps, progression, fin de dossier — au plus un signal par seconde, changement regroupé rattrapé à l'étape suivante ou en fin de tour ; `MailboxStep`) ; relais en retard (`Lagged`) : `folders_changed` du compte (`lagged_event`) et `outbox_changed` pour la boîte d'envoi (`outbox_lagged_event`) ; l'interface ignore une relecture des dossiers périmée (`loadFolders`) et relance la recherche affichée sur `folders_changed` ; l'interface garde la progression (`MailState::syncing`), l'efface à la fin (`done == total`) ou à la coupure, et l'affiche sous le compte (`role="status"`) | `crates/application/src/sync.rs`, `crates/application/src/account_actor.rs` (`full_sync`), `app/src-tauri/src/mail.rs`, `app/src-tauri/src/ipc.rs`, `app/src/lib/mail.svelte.ts`, `Sidebar.svelte` |

Orchestration : acteur de compte à deux connexions (commandes ; IDLE sur la
boîte de réception), `SyncAccount` boîte par boîte, enregistrement par lots
pour une reprise propre (`crates/application/src/account_actor.rs`,
`sync.rs`).

### Clés des messages

`common_offline`, `sidebar_offline_reason`, `sidebar_syncing`, `sidebar_syncing_label`, `failure_*`, `message_notice_not_available`.

### Commandes

`account.sync`.

### Vérifications et compléments

- Coupure en pleine synchronisation : chaque lot intermédiaire est
  enregistré sans `HIGHESTMODSEQ` ; la reprise compare les UID. Vérifié
  par Toxiproxy (coupure, latence, connexion à moitié fermée).
- `VANISHED` d'UID inconnus localement : ignorés ; dépliage des plages
  borné.
- COMPRESS=DEFLATE : non activé (ADR-002).
- Partie au-dessus du seuil : téléchargée à la demande par la connexion de
  commandes.

## Liste des conversations et boîte unifiée

Fiche : [conversations.md](../fonctionnel/conversations.md).

### Règles et code

| Règle | Où |
|---|---|
| Regroupement JWZ : `References`, puis `In-Reply-To`, puis sujet en dernier recours | `crates/domain/src/conversation.rs` (`thread`) |
| Version incrémentale (`assign`) : un message rejoint toute conversation dont il connaît un identifiant ; fusion si besoin ; converge vers JWZ quel que soit l'ordre d'arrivée (propriété testée) | `conversation.rs` |
| Regroupement par sujet seulement pour une **réponse** (préfixe `Re:`, `Fwd:`… ou références sans correspondance), dans une fenêtre de 31 jours | `conversation.rs` (`SUBJECT_WINDOW_SECS`) |
| Préfixes reconnus : `Re`, `RE`, `Fwd`, `Fw`, `TR`, `AW`, `WG`, `SV`, `VS`, `Antw`, `RIF`, `R`, `RE :`… (liste fixe) | `conversation.rs` (`strip_prefix`) |
| Une conversation n'est jamais scindée quand un message qui la reliait disparaît | ADR-003, `crates/adapters/sqlite/src/conversations.rs` |
| Pages de 500 au plus ; 500 messages au plus par conversation affichée | `crates/domain/src/ports.rs` (`MAX_PAGE_SIZE`, `MAX_CONVERSATION_MESSAGES`) |
| Lecture paginée par curseur (CQRS léger, ADR-008) | ports `ConversationQuery`, `MessageListQuery` |

### Clés des messages

`list_empty`, `mailbox_unified_inbox`, `common_no_subject`, `common_unknown_sender`, `list_marked`.

### Commandes

`conversation.next`, `conversation.previous`, `conversation.open`, `conversation.back`, `mailbox.unified`.

### Vérifications et compléments

- Liste virtualisée : pages demandées au fil du défilement
  (`list_conversations`).
- Mesures (bench, 50 000 messages) : première page ≈ 0,3 ms ; changement
  de dossier de bout en bout 13 à 16 ms.

## Lecture sécurisée

Fiche : [lecture.md](../fonctionnel/lecture.md).

### Règles et code

| Règle | Où |
|---|---|
| Liens ouverts : schémas `http`, `https`, `mailto` uniquement, 2048 caractères au plus | `crates/domain/src/reading.rs` (`MAX_LINK_LEN`) |
| Images distantes : autorisation par adresse `From` (falsifiable : protège du pistage, pas de l'usurpation) | `reading.rs`, ADR-004 |
| Nom de fichier assaini : séparateurs, `..`, noms réservés Windows (ports aux chiffres en exposant `COM¹`, `LPT³`… compris), caractères de contrôle et de sens d'écriture (`exe.pdf` déguisé), 200 octets au plus | `reading.rs` (`safe_file_name`) |
| Pièce sans nom annoncé : nom dérivé de son type quand il est connu (`text/calendar`, `application/ics` → `invitation.ics`), sinon aucun nom (`AttachmentDto::name` à `null`) et libellé traduit par l'interface ; un fichier que Rust doit nommer malgré tout (enregistrement, pièce d'un message transféré, nom inutilisable après assainissement) prend le nom neutre `document`, le même dans les deux langues (ADR-011) | `reading.rs` (`attachment_file_name`, `UNNAMED_FILE_NAME`), `crates/adapters/render/src/mime.rs` (`name_of`), `compose.rs` (`forwarded_attachments`), `app/src-tauri/src/reading.rs` (`attachment_dto`), `app/src/lib/format.ts` (`attachmentName`) |
| Ouverture directe réservée à une liste blanche d'extensions (documents sans macros, images matricielles, texte, sons, vidéos) ; tout le reste s'enregistre seulement | `reading.rs` (`OPENABLE_EXTENSIONS`, `is_unsafe_to_open`) |
| Enregistrement : création exclusive dans le dossier choisi, jamais d'écrasement ni de lien suivi | `app/src-tauri/src/reading.rs`, ADR-004 |
| HTML assaini par liste blanche (`ammonia`), CSS assaini (`@import`, `url()` externes retirés), `cid:` → `mailpart://`, images distantes → espace réservé ou `remote-img://` | `crates/adapters/render/src/sanitize.rs`, `css.rs` ; vecteurs hostiles `crates/adapters/render/tests/hostile_html.rs` ; fuzzing `fuzz/fuzz_targets/sanitize_html.rs`, oracle `crates/adapters/render/src/oracle.rs` (balises actives, attributs `on…`, adresses `javascript:`, `vbscript:` et `data:` hors image matricielle, adresses d'image et de lien inattendues, sortie analysée comme par le tokeniseur HTML) |
| CSP du document : `default-src 'none'`, seul script autorisé : l'agent (empreinte SHA-256) ; cadre `sandbox="allow-scripts"` sans `allow-same-origin` | ADR-004, `app/src-tauri/src/protocols.rs` |
| Conversation restée ouverte : marqués lus les messages affichés non lus à l'ouverture et leurs exemplaires d'autres dossiers (même `Message-ID`) ; un message arrivé depuis, ou étranger à la conversation, n'est pas touché ; repère de l'ouverture `known_until` (plus grand `newest_copy` des messages lus, identifiants croissants à l'arrivée), revalidé par la commande : un exemplaire forgé arrivé pendant le délai, même avec le `Message-ID` d'un message affiché, reste non lu | `crates/domain/src/actions.rs` (`opened_seen_targets`), commande `mark_opened_seen` (`app/src-tauri/src/actions.rs`), `app/src/lib/mail.svelte.ts` |
| Dédoublonnage des messages d'une conversation (même `Message-ID`, tous dossiers) : exemplaire remis le premier (INTERNALDATE, conservée par un déplacement, puis plus petit identifiant), quel que soit l'ordre de lecture ; non lu si un exemplaire l'est ; `newest_copy` = plus grand identifiant du groupe ; exemplaires lus dans l'ordre de remise, `MAX_CONVERSATION_COPIES` au plus, avant de garder les 500 plus récents (un afflux ne fait pas sortir l'original au profit d'un forgé) ; deux lectures dans une transaction (contrat `forged_copy_contract`, faux et SQLite : forgé plus récent, forgé daté du passé, original déplacé après le forgé, afflux) | `crates/domain/src/conversation.rs` (`shown_copies`), `crates/domain/src/ports.rs` (`MAX_CONVERSATION_COPIES`), `crates/adapters/sqlite/src/conversations.rs` (`messages_query`) |
| Marquage après le délai des réglages, sans message ni annulation ; délai compté fenêtre vue seulement (`WindowVisibility` ; dans l'application `windowPresence` : `document.visibilityState` et `visibilitychange`, plus le focus de la fenêtre native Tauri, `isFocused` puis `onFocusChanged`, permissions `core:window:allow-is-focused`, `core:event:allow-listen` et `core:event:allow-unlisten` ; le focus passé dans le cadre du corps ne change pas le focus natif ; focus supposé tant que la lecture initiale n'a pas répondu ou s'il est inaccessible, réponse initiale ignorée si un changement l'a précédée) : suspendu fenêtre cachée ou sans focus (recouverte avec le focus : non détectable, comptée comme vue), repris au retour avec le temps restant, attendu au retour de la fenêtre même avec un délai nul ; écoute retirée au marquage comme à l'annulation ; minuteur annulé si l'on quitte la conversation, si l'utilisateur agit dessus ou si une autre ouverture la dépasse ; rien tant que les réglages ne sont pas chargés ; une action de l'utilisateur attend l'enregistrement du marquage en cours d'envoi, pour l'emporter, mais pas le rafraîchissement qui le suit | `app/src/lib/mail.svelte.ts`, `mail.test.ts` |
| Délai du marquage comme lu : réglage de l'application, 5 s par défaut, 60 s au plus (0 : à l'ouverture ; `None` : jamais, stocké `never`) ; valeur stockée hors bornes ramenée à la valeur par défaut, réglage par réglage (`Settings::sanitized`), valeur illisible lue « jamais » (échec fermé) ; secondes enregistrées avant l'option « jamais » relues telles quelles ; « jamais » revérifié par Rust à chaque marquage automatique (`Settings::auto_marks_seen`, commande `mark_opened_seen`), et relu à l'échéance par l'interface ; champ obligatoire à l'IPC (absent : refusé) ; choix dans les paramètres (immédiatement, 2, 5, 10, 30 s, jamais) | `crates/domain/src/settings.rs` (`mark_seen_delay_secs`, `MAX_MARK_SEEN_DELAY_SECS`, `parse_mark_seen_delay`), `crates/adapters/sqlite/src/preferences.rs` (`app.mark_seen_delay`, `stored_mark_seen_delays_stay_readable`), `app/src/lib/settings.svelte.ts` (`markSeenDelayMs`, `markSeenChoices`), `app/src/components/SettingsDialog.svelte`, `app/src-tauri/src/actions.rs` (`mark_opened_seen`), `app/src-tauri/src/ipc.rs` (`settings_require_the_mark_seen_delay`) |
| Proxy d'images : sans cookies ni `Referer`, User-Agent neutre, taille et types bornés, adresses publiques seulement, autorisation revérifiée à chaque image | `app/src-tauri/src/remote_images.rs` |
| Impression : commande de l'interface (`window.print()`), sans IPC ni capability ; seule la conversation ouverte (`data-print-root`) est imprimée, tout le reste masqué ; cadre du corps inchangé (sandbox, CSP), largeur d'écran gardée pour ne rien couper | `app/src/lib/app.svelte.ts` (`reading.print`), `app/src/styles/tokens.css` (`@media print`), `MessageBody.svelte`, `Reading.test.ts` |
| CSS d'un mail : `@page` et `@custom-media` supprimés, requêtes de média alignées sur l'écran (`print` et caractéristiques propres au papier jamais vraies, `screen` toujours vrai), `print-color-adjust` fixé par Norelly ; l'agent n'a aucun moyen de lancer l'impression ; `Ctrl+P` frappé dans le cadre laissé à WebView2 sous Windows (une seule impression) | `crates/adapters/render/src/css.rs` (`print_media_matches_the_screen`, `page_rules_are_removed`, `print_color_adjustment_is_left_to_norelly`), `crates/adapters/render/src/lib.rs` (`agent_cannot_print`, `backgrounds_are_printed_as_on_screen`), `app/src/lib/agent.ts` (`relayFrameCommand`), `app/src/lib/agent.test.ts` |

### Clés des messages

`message_images_blocked`, `message_show_images`, `message_show_text`, `message_show_html`, `message_open`, `message_save`, `message_saved_as`, `message_attachment_unnamed`, `err_link_refused`, `err_executable_attachment`, `message_unreadable`.

### Commandes

`reading.plain-text`, `reading.print` (`Ctrl+P`).

### Vérifications et compléments

- Cadre isolé servi par le protocole `mailview://` ; corps lus sans poser
  `\Seen` (`BODY.PEEK`).
- Touches pressées dans le cadre relayées par l'agent (`postMessage`) au
  registre de commandes.
- Tests e2e de sécurité (WebKitGTK) : zéro requête vers un serveur canari,
  aucun script du mail exécuté, IPC inaccessible depuis `mailview://`,
  `javascript:` jamais ouvert (`app/e2e/specs/reading-security.e2e.mjs`).

## Actions sur les messages, hors ligne et annulation

Fiche : [actions.md](../fonctionnel/actions.md).

### Règles et code

| Règle | Où |
|---|---|
| « Supprimer » = déplacer vers la Corbeille ; **depuis la Corbeille**, suppression définitive | `crates/domain/src/actions.rs` (`resolve`) |
| « Archiver » = déplacer vers le dossier `\Archive`, sinon vers le dossier de repli choisi par l'utilisateur | `actions.rs` |
| Opération durable (`PendingOp`) enregistrée avec l'état local nécessaire à son annulation ; effet local immédiat (`local_effect`) | `actions.rs` |
| Fenêtre d'annulation : 5 s (`UNDO_WINDOW_SECS`) ; au-delà, « trop tard » | `actions.rs` |
| Annulation : seules les opérations rendues à l'interface par une action récente (au plus 2 000 retenues, chacune annulable une fois) sont annulées, jamais un identifiant arbitraire | `app/src-tauri/src/state.rs` (`remember_undoable`, `take_undoable`), `app/src-tauri/src/actions.rs` |
| Conflits au rejeu (`decide`) : UIDVALIDITY changée, message disparu, dossier de destination supprimé → opération abandonnée, état local rétabli (`revert_effect`) ; la synchronisation suivante fait foi | `actions.rs` |
| Stratégie serveur : `MOVE` ; sinon `COPY` + `STORE \Deleted` + `UID EXPUNGE` (UIDPLUS) ; sinon `EXPUNGE` seulement si aucun autre message de la boîte n'est marqué `\Deleted` (`expunge_is_safe`) | `actions.rs` |
| Drapeaux posés avec `UNCHANGEDSINCE` (CONDSTORE) | `crates/adapters/imap/src/session.rs` |
| Bornes : 1 000 messages par action, 5 essais de rejeu, 10 000 opérations en attente par compte | `actions.rs` (`MAX_ACTION_TARGETS`, `MAX_REPLAY_ATTEMPTS`, `MAX_PENDING_OPS`) |
| Copie provisoire d'un message déplacé : visible dans la destination, retirée à l'annulation ou à l'abandon, remplacée sans trou ni doublon par le vrai message à la synchronisation, ignorée par la synchronisation et les actions | migration 5, `crates/adapters/sqlite/src/actions.rs` |

Cas d'usage : `PerformAction`, `UndoActions`, `ReplayActions`
(`crates/application/src/actions.rs`).

Accès à la souris (interface) :

| Règle | Où |
|---|---|
| Actions de chaque zone : barre du message ouvert et menu « Plus… » (`readerActions`), survol d'une ligne (`rowActions`), menu contextuel (`menuActions`), barre de sélection (`bulkActions`) ; chaque élément exécute une commande du registre | `app/src/lib/visible-actions.ts` |
| Quand la place manque, les boutons passent dans « Plus… » par priorité (`fitByPriority`) ; la barre du message ouvert accepte deux rangées (`readerActions().rows`, passage à la ligne dans l'ordre de la barre, `rowsNeeded`), pour garder ses cinq boutons à 1 280 px avec les largeurs de panneaux par défaut (test vitest et vérification e2e de `captures.e2e.mjs`) ; une action non affichée ne compte pas (`absent`) ; largeurs mesurées sans arrondi (`borderBoxSize` au pixel supérieur, place au pixel inférieur) | `visible-actions.ts`, `app/src/components/ActionBar.svelte` |
| Libellés des bascules selon l'état de toutes les cibles (`subjectOf`) | `visible-actions.ts` |
| Case à cocher d'une ligne sans changer la sélection (`toggleMarkAt`), tout décocher (`clearMarks`) | `app/src/lib/mail.svelte.ts` |
| Glisser-déposer sur un dossier : événements pointeur (souris, stylet), pas le glisser-déposer HTML, que l'interception native des fichiers déposés rend peu fiable dans la webview ; seuil de 5 px (`DRAG_THRESHOLD`) ; conversations emportées : la saisie, ou toutes les cochées si elle l'est, d'un seul compte (`dragPayload`) ; dossiers proposés : même compte, sélectionnable, pas le seul dossier d'origine (`canDrop`, affichage seulement : Rust revalide le déplacement) ; Échap annule ; le clic qui suit un glisser n'ouvre pas la conversation (`suppressClick`) | `app/src/lib/drag-move.svelte.ts` |
| Glisser depuis les résultats de recherche et la conversation ouverte : charge avec sa portée (`hitPayload` : dossier du résultat, `null` sans conversation ; `openedPayload` : `mail.openedScope()`), poignée à côté du titre (`.grip`, le sujet reste sélectionnable ; le corps, dans un cadre `mailview://`, ne transmet pas le pointeur) ; dépôt : `mail.act(move, …, ids, { account, scope })`, hors de la liste affichée, sans toucher aux cochées (Rust revalide) ; étiquette vide → « Sans objet » | `app/src/lib/drag-move.svelte.ts`, `mail.svelte.ts`, `SearchPanel.svelte`, `ConversationView.svelte`, `App.svelte` |
| Défilement automatique du panneau de gauche pendant un glisser : pas par image `edgeScroll` (bande de 48 px, 16 px par image au plus, au moins 1 px dans la bande, nul hors de la largeur du panneau), engagé seulement une fois le pointeur éloigné de la bande depuis le point de saisie (`autoScroll`), boucle `requestAnimationFrame` sur `[data-drop-scroll]`, cible recalculée seulement si le panneau a bougé | `app/src/lib/drag-move.svelte.ts`, `App.svelte`, `ThreePaneLayout.svelte` |
| Glisser au toucher : appui long `LONG_PRESS_MS` (400 ms, avant les 700 ms du menu contextuel), doigt parti avant = défilement natif ; `touchmove` non passif posé seulement pendant l'appui (`touching`) et empêché pendant un glisser ; menu contextuel : retenu si le doigt est parti, ou s'il n'y a pas de menu de l'application derrière (titre, résultat, dossier) ; sinon (ligne de la liste) il l'emporte et le glisser est abandonné (`contextMenu`, `ContextMenu.Root onOpenChange`) ; menu de l'appui long envoyé au lever du doigt après un dépôt : retenu une fois (500 ms) ; `grab` choisit souris/stylet ou doigt et retient le pointeur (`owns` : un autre doigt ne mène ni n'annule le glisser) ; le clic avalé après un glisser ne vaut que pour l'événement qui suit (`suppressClick`, expiré au tour suivant) | `app/src/lib/drag-move.svelte.ts`, `App.svelte`, `ConversationList.svelte` |
| Dépôt = action `move` sur les conversations emportées, sans toucher à la sélection ni à la conversation ouverte (`act(action, done, ids)`) | `app/src/lib/mail.svelte.ts`, `app/src/App.svelte` |
| Cibles du dépôt : attributs `data-drop-folder` / `data-drop-account` des dossiers, trouvés sous le pointeur (`elementFromPoint`) | `app/src/components/Sidebar.svelte`, `App.svelte` |

### Clés des messages

`action_archived`, `action_deleted`, `action_moved`, `action_flagged`, `action_unflagged`, `action_marked_read`, `action_marked_unread`, `action_undo`, `action_undone`, `action_too_late`, `action_nothing`, `err_no_trash`, `err_no_archive`, `err_pending_queue_full`, `action_archive_folder_set`, `action_more`, `action_follow`, `action_unfollow`, `list_marked`, `list_select_row`, `list_selection`, `list_bulk_actions`, `cmd_clear_selection`, `drag_conversations`.

### Commandes

`action.archive`, `action.delete`, `action.flag`, `action.mark-read`, `action.mark-unread`, `action.label`, `action.move`, `action.toggle-mark`, `selection.clear`, `action.undo`, `account.archive-folder`.

### Vérifications et compléments

- Suppressions faites par un autre client pendant un `EXPUNGE` sans
  UIDPLUS : comptées (`ReplayReport::foreign_expunges`), la boîte est
  resynchronisée.

## Étiquettes

Fiche : [etiquettes.md](../fonctionnel/etiquettes.md).

### Règles et code

| Règle | Où |
|---|---|
| Nom validé (`LabelName` : sans blancs de bord, non vide, sans contrôle ni caractère invisible, 40 caractères et mot-clé de 64 octets au plus) ; encodage réversible en mot-clé : UTF-7 modifié des noms de dossiers (RFC 3501, 5.1.3), étendu aux caractères interdits dans un atom (espace, `( ) { " \ % * ]`) et au `$` de tête ; relu seulement s'il est la forme canonique d'un nom valide (`decode_label`), sinon affiché tel quel (`LabelDisplay::Raw`) | `crates/domain/src/labels.rs` |
| Mots-clés de protocole jamais affichés : tout `$…` sauf `$label1` à `$label5`, et `Junk`, `NonJunk`, `NotJunk`, `Forwarded`, `Redirected` (`is_protocol_keyword`) ; `$label1` à `$label5` : étiquettes de Thunderbird, nommées par les catalogues (`LabelDisplay::Builtin`, `BUILTIN_NAMES` pour la recherche, comparés aux catalogues par un test) | `labels.rs`, `app/src-tauri/src/labels.rs` (`builtin_names_match_the_catalogs`) |
| Liste d'un compte : étiquettes enregistrées et mots-clés vus sur les messages, sans les masquées (supprimées de la liste) ni les anciens noms en cours de réécriture (`account_labels`, `hidden_keywords`) ; pastilles filtrées de même (`visible_labels`) ; doublons de nom refusés aux majuscules et accents près, mot-clé comparé à la casse ASCII près (`plan_create`, `plan_rename`) ; nom d'un mot-clé de protocole refusé (`LabelError::Reserved`), et mot-clé de protocole refusé comme étiquette par l'IPC et le domaine (`ActionError::ReservedKeyword`) ; renommage qui ne change que la casse ASCII : sans effet (`LabelError::Unchanged`, sinon le retrait de l'ancien retirerait le nouveau) ; menu « Étiqueter… » : étiquette du même nom reprise (`label_named`, `CreateLabel::existing_or_new`, `create_label(reuse)`) | `labels.rs`, `crates/application/src/labels.rs`, `app/src-tauri/src/labels.rs` |
| Couleur `#rrggbb` seulement (`LabelColor::parse`) ; texte blanc ou noir, celui qui contraste le plus (WCAG, au moins 4,5:1 pour toute couleur, vérifié par proptest) (`LabelColor::text`) ; recontrôlée par l'interface avant tout style (`chipColors`) | `labels.rs`, `app/src/lib/labels.svelte.ts` |
| `PERMANENTFLAGS` lu au `SELECT` en écriture seulement (vide en `EXAMINE`), noté par dossier (`KeywordPermission`, `set_keyword_permission`) ; inconnu : tout est permis (RFC 3501) ; pose refusée par le domaine (`ActionError::KeywordRefused`) et au rejeu (`Conflict::KeywordRefused`) ; retrait toujours permis ; dossier qui n'accepte aucune étiquette : action désactivée avec une raison (`accepts_labels`, `FolderDto::labels_refused`, `Command::unavailable`) | `labels.rs`, `actions.rs`, `crates/adapters/imap/src/session.rs` (`select_rw`), `crates/application/src/actions.rs`, `app/src-tauri/src/reading.rs`, `app/src/lib/commands/describe.ts` |
| Pose et retrait : action `SetLabel` (drapeau `ActionFlag::Keyword`), mêmes file, annulation, fusion et rejeu que Lu et Suivi ; portée : messages de la conversation dans le dossier affiché (`conversation_targets`) ; case cochée si tous les messages visés portent l'étiquette (`label_menu`) | `actions.rs`, `labels.rs`, `crates/application/src/labels.rs` (`LabelMenuFor`) |
| Renommer, retirer de tous les messages : réécriture enregistrée et appliquée en local dans une transaction, opérations en attente sur l'ancien mot-clé comprises (`record_rewrite`, `LabelRewrite::follow`), rejouée par l'acteur du compte après les actions (`ReplayRewrites`, un échec n'empêche pas la relecture des boîtes touchées par les actions) : un `SELECT` par dossier pour toutes les réécritures en attente, `UID SEARCH KEYWORD`, puis par lots de 500 UID (`rewrite_batches`) le nouveau mot-clé posé avant que l'ancien soit retiré ; reprise sûre après une coupure ; dossier qui refuse le nouveau mot-clé ou la commande laissé tel quel (`LabelRewrite::applies_to`), puis relu entièrement à la synchronisation (`forget_flag_state`) ; abandon après 5 essais (`MAX_REWRITE_ATTEMPTS`), retrait et dossiers marqués à relire dans une transaction (`abandon_rewrite`) ; 16 réécritures en attente au plus (`check_rewrites`, `LabelError::RewritesPending`), 1 000 étiquettes enregistrées masquées comprises (`check_stored`) ; liste : étiquettes enregistrées gardées avant les mots-clés vus (`Label::saved`) ; recherche : 32 mots-clés au plus par clause | `labels.rs`, `crates/application/src/labels.rs`, `account_actor.rs`, `crates/adapters/sqlite/src/labels.rs` |
| Pastilles : deux au plus dans la ligne puis « +N » (`rowChips`), toutes sous le sujet (`selectionChips`) ; clic : recherche `étiquette:"nom"` (`labelQuery`, mot-clé si le nom contient un guillemet) | `app/src/lib/labels.svelte.ts`, `LabelChip.svelte`, `ConversationList.svelte`, `App.svelte` |

Cas d'usage : `ListLabels`, `CreateLabel`, `SetLabelColor`, `RenameLabel`,
`DeleteLabel`, `ReplayRewrites`, `LabelMenuFor`
(`crates/application/src/labels.rs`) ; poser et retirer : `PerformAction`.

### Clés des messages

`cmd_label`, `cmd_label_keywords`, `tooltip_unavailable`, `err_label_name_reserved`, `err_label_rewrites_pending`, `label_refused`, `label_builtin_1` à `label_builtin_5`, `label_search_operator`, `label_search`, `label_more`, `label_more_title`, `label_list`, `label_dialog_*`, `label_choice_refused`, `label_applied`, `label_removed`, `settings_labels*`, `settings_label_*`, `err_label_refused`, `err_label_name_invalid`, `err_label_name_too_long`, `err_label_exists`, `err_label_too_many`, `field_label`, `field_label_name`, `field_label_color`.

### Commandes

`action.label`.

### Vérifications et compléments

- Contrat de la session IMAP sur les mots-clés (`labels_session_contract`),
  joué contre le faux serveur et Dovecot ; contrat du stockage
  (`label_store_contract`), joué contre le faux et SQLite.
- Scénario e2e `app/e2e/specs/labels.e2e.mjs` ; captures `label-menu`,
  `label-settings`, `label-reading`, `label-list`.

## Dossiers : création, renommage, déplacement, suppression

Fiche : [dossiers.md](../fonctionnel/dossiers.md).

### Règles et code

| Règle | Où |
|---|---|
| Nom saisi : espaces de bord retirés, non vide, 100 caractères au plus, ni contrôle, ni caractère de mise en forme, ni `*` / `%` ; ni nom interprété par certains serveurs (`is_reserved_folder_name`, `NewFolderError::Reserved` : segment entre `/` qui commence par `~` ou `#` ou vaut `.` / `..`, accolade finale prise pour un littéral IMAP), avec ou sans séparateur annoncé (`folder_label`, `MAX_FOLDER_LABEL_CHARS`) | `crates/domain/src/mailbox.rs` |
| Ordre du panneau de gauche (`folder_display_order`) : en arbre, chaque dossier suivi de ses sous-dossiers par nom ; au premier niveau, dossiers spéciaux dans l'ordre de `MailboxRole::rank`, puis les autres par nom ; un dossier spécial reste au premier niveau même rangé dans un autre (`[Gmail]/Sent Mail`, `INBOX/Sent`) ; parent non listé : plus proche ancêtre listé ; `INBOX` reconnu à la casse près ; appliqué par `FolderTreeQuery::tree` (SQLite et faux, contrat) | `mailbox.rs` |
| Retrait et libellé affichés (`place_in_display_tree`, `DisplayedFolder`, en un passage sur la liste déjà ordonnée par `FolderTreeQuery::tree`) : retrait de l'arbre affiché, pas du nombre de séparateurs ; dossier spécial remonté au premier niveau : retrait 0, dernier segment ; parent non listé : un cran sous le plus proche ancêtre listé, libellé = chemin depuis cet ancêtre (nom complet sans ancêtre listé) ; transmis par `list_folders` (`FolderDto.indent`, `FolderDto.label`), `depth` gardant la profondeur du nom pour `parentName` et `isSameOrUnder` ; repris par le panneau, les emplacements, le glisser-déposer et les messages (`folderLabel`, `parentChoices`) ; nom complet du serveur en info-bulle quand le libellé n'en montre qu'une partie (`folderServerName`) ; « Déplacer vers… » garde le nom complet des dossiers ordinaires, sans retrait ; parent non listé : aucun emplacement n'est l'actuel (`MoveFolderState`) | `mailbox.rs`, `app/src-tauri/src/reading.rs`, `app/src/lib/folder-label.ts` |
| Libellé d'un dossier spécial traduit d'après son rôle (`folderLabel`), nom du serveur en info-bulle s'il diffère (`folderServerName`, sauf `INBOX`) ; repris par le panneau, le titre de la liste, « Déplacer vers… » (recherche sur le libellé et le nom), les emplacements et les notifications ; affichage seulement, le rôle est décidé en Rust | `app/src/lib/folder-label.ts` |
| Nom complet (`new_folder_name`) : parent + séparateur du parent ; au premier niveau, préfixe `INBOX<séparateur>` si tous les autres dossiers sont sous INBOX (Courier, Cyrus) ; séparateur interdit dans le nom ; doublon refusé à la casse près ; parent inconnu, sans hiérarchie ou virtuel (`\All`, `\Flagged`) refusé | `mailbox.rs` |
| Décision prise sur la liste relue par `LIST` juste avant `CREATE`, pas sur la copie locale | `crates/application/src/folders.rs` (`CreateFolder`) |
| `CREATE` sur la connexion de commandes de l'acteur ; relecture de la liste (`sync_folders`) puis `FoldersChanged` ; un dossier créé reste annoncé comme créé si la relecture échoue (reconnexion ensuite) ; une demande abandonnée par l'interface (délai dépassé) avant d'être servie n'est pas envoyée | `crates/application/src/account_actor.rs` |
| Nom envoyé en UTF-7 modifié ; refus `NO` → `ConnectionError::Rejected` | `crates/adapters/imap/src/session.rs` (`create`) |
| Commande IPC : compte et parent revalidés (le parent doit être un dossier du compte), nom vérifié seul avant l'envoi, 30 s au plus (`CREATE_FOLDER_TIMEOUT`), erreurs traduites en codes ; renvoie l'identifiant local du dossier créé, d'après la liste relue (`local_id`, `null` si elle ne l'est pas encore) | `app/src-tauri/src/folders.rs`, `app/src-tauri/src/mail.rs` |
| Emplacements proposés : premier niveau puis dossiers du compte, sans les dossiers virtuels `\All` et `\Flagged` (`canHoldFolders`, `parentChoices`, affichage seulement : la règle est dans le domaine) ; emplacement ou nom proposés à l'ouverture (`NewFolderState.reset`, `AppState.openNewFolder`) | `app/src/lib/new-folder.svelte.ts`, `app/src/lib/app.svelte.ts` |
| « Nouveau sous-dossier… » (commande `folder.new-subfolder`) : création avec le dossier du menu (sinon le dossier affiché) présélectionné comme emplacement, proposée sauf sur les dossiers virtuels | `app/src/lib/app.svelte.ts`, `app/src/lib/visible-actions.ts` |
| « Nouveau dossier… » dans « Déplacer vers… » (`FolderPicker`, `onCreate`) : création dans le compte des conversations visées (`newFolderAccountId`, compte sélectionné inchangé), nom prérempli par la recherche sauf s'il désigne un dossier proposé, bouton « Créer et déplacer » ; conversations visées et portée relevées au choix (`MailState.captureTargets`, `FrozenTargets`) : une liste relue pendant la création ne change pas ce qui est déplacé ; dossier créé : déplacement des conversations relevées vers son identifiant (`AppState.folderCreated`, `MailState.actOn`, même action `move` que le choix d'un dossier, annulable), puis liste des dossiers relue ; identifiant inconnu : rien n'est déplacé, avis | `app/src/components/FolderPicker.svelte`, `app/src/App.svelte`, `app/src/lib/app.svelte.ts` |
| Nouveau nom (`renamed_folder_name`) : même parent, mêmes règles qu'un nouveau dossier ; seul le dossier lui-même peut changer de casse ; nom inchangé : rien n'est envoyé | `mailbox.rs`, `folders.rs` (`RenameFolder`) |
| Déplacement (`moved_folder_name`) : même nom sous le nouveau parent, emplacement calculé comme pour un nouveau dossier (`destination` : parent connu, non virtuel, avec hiérarchie ; préfixe `INBOX<séparateur>` au premier niveau s'il y a lieu) ; ni dans lui-même ni dans un sous-dossier (`IntoItself`, `is_same_or_under` : à la casse près, séparateur du dossier ou du parent visé) ; doublon à l'arrivée refusé à la casse près ; nom conservé (venu du serveur) soumis à `is_reserved_folder_name` s'il change de place (`FolderChangeError::ReservedName`) ; déjà à cet endroit : rien n'est envoyé ; un seul `RENAME`, les sous-dossiers suivent | `mailbox.rs`, `folders.rs` (`MoveFolder`) |
| Dossiers protégés (`FolderChangeError::Protected`) : INBOX et tout rôle autre que `Normal` (SPECIAL-USE ou nom reconnu, dossiers virtuels) ; dossier avec sous-dossiers (casse ignorée) non supprimable (`deletable_folder`, `HasSubfolders`) | `mailbox.rs` |
| Dossier qui contient un dossier spécial, à toute profondeur (casse ignorée, séparateur de l'un ou de l'autre ; un homonyme n'est pas un sous-dossier) : ni renommable ni déplaçable (`relocatable`, `FolderChangeError::ContainsSpecial`, code `FolderContainsSpecial`) | `mailbox.rs` |
| Sous-dossiers relus sur le serveur juste avant `DELETE` (`RemoteMailboxSession::count_subfolders`, `LIST "" "<parent><délim>%"`) : nom illisible ou refusé compté, au-delà de `MAX_MAILBOXES` et niveaux intermédiaires compris ; seule une réponse dont le nom décodé n'est sûrement pas sous le parent (joker dans son nom) est écartée (`is_subfolder`, à la casse près) ; un seul suffit à refuser (`no_listed_subfolder`) | `mailbox.rs`, `folders.rs` (`DeleteFolder`), `crates/adapters/imap/src/session.rs` (`count_children`) |
| Renommage, déplacement et suppression décidés sur la liste relue par `LIST` juste avant `RENAME` / `DELETE` | `folders.rs` (`RenameFolder`, `MoveFolder`, `DeleteFolder`) |
| Une seule commande d'acteur (`FolderChange`) pour créer, renommer, déplacer, supprimer ; dossier renommé ou déplacé et ses sous-dossiers renommés localement juste après le `RENAME`, cache gardé, puis resynchronisés aussitôt (UIDVALIDITY vérifiée) | `account_actor.rs` ; tests `renamed_folder_is_listed_and_synchronised_at_once`, `moved_folder_is_listed_and_synchronised_at_once`, intégration Dovecot `renamed_folder_keeps_its_cache_and_pending_actions` |
| Actions en attente (file `pending_ops`) qui visent un dossier renommé ou déplacé, en source ou en destination, lui ou un sous-dossier : noms réécrits (jamais en `INBOX`, même avec un séparateur hostile) juste après le `RENAME`, dans la même transaction que le renommage des boîtes locales (`PendingOp::follow_folder`, `MailboxName::relocated`, port `MailStore::rename_mailboxes`) : une action enregistrée ensuite vise déjà le nouveau nom, et l'arrêt du compte ne coupe pas la réécriture en deux ; sinon le rejeu ne trouve plus le dossier et abandonne l'action | `crates/domain/src/actions.rs`, `account_actor.rs`, `crates/adapters/sqlite/src/mail.rs`, `crates/adapters/sqlite/src/actions.rs` ; contrats `rename_contract` (`mail_contracts.rs`) et `pending_op_store_contract` |
| Écritures du rejeu sur la file (`complete`, `revert`, `claim`, fusion de `record_all`) filtrées par compte en plus de l'identifiant : une opération d'un autre compte reste intacte | port `PendingOpStore`, `crates/adapters/sqlite/src/actions.rs` ; contrat `pending_op_store_contract` |
| Boîte sélectionnée quittée avant `RENAME` / `DELETE` (`UNSELECT`, sinon `EXAMINE INBOX`, jamais `CLOSE`) : Dovecot coupe la session si la boîte sélectionnée disparaît | `crates/adapters/imap/src/lib.rs` (`leave_selected`) |
| Ligne d'état (`OK`/`NO`/`BAD`/`BYE`/`PREAUTH`) sans littéral : octets non ASCII remplacés par `?` avant l'analyse (Dovecot cite le nom de la boîte en UTF-8 dans un refus) | `crates/adapters/imap/src/connection.rs` (`ascii_status_text`) |
| Texte d'une ligne d'état ou d'une demande de suite (`+`) finissant par une accolade (`… Notes{3}`, nom cité par le serveur) : espace ajoutée avant la fin de ligne, ce n'est pas l'annonce d'un littéral, ni pour notre découpage ni pour celui d'`imap-codec` (sinon attente jusqu'au délai) ; code de réponse non refermé sur la ligne intact ; annonce d'un littéral reconnue avant CRLF ou LF seul, comme `imap-codec` | `connection.rs` (`defuse_text_literal`), `crates/adapters/imap/src/nesting.rs` (`literal_size`) |
| Commandes IPC `rename_folder`, `move_folder`, `delete_folder` : compte, dossier et destination revalidés (dossiers du compte), nom vérifié seul avant l'envoi, 30 s au plus (`FOLDER_CHANGE_TIMEOUT`), code d'échec propre à l'opération | `app/src-tauri/src/folders.rs`, `app/src-tauri/src/mail.rs` |
| Résultat inconnu d'une modification de dossier (création comprise). Point de non-retour : juste avant le `CREATE`, `RENAME` ou `DELETE`, après lecture de la liste et décision du domaine (`FolderChange::execute_if`, garde `proceed`) ; l'acteur y signale le canal `sent` de `Command::Folder` et abandonne sans rien envoyer si l'appelant a renoncé (`FolderFailure::Abandoned`). Délai de 30 s dépassé, ou acteur arrêté sans réponse : `change_folder_within` / `change_folder` ferment `sent` puis le lisent (`undecided`, sans course) → signalé : `FolderFailure::OutcomeUnknown`, la modification se poursuit ; sinon échec ordinaire. Erreur sur la commande elle-même autre qu'un refus `NO` (`ConnectionError::leaves_command_unapplied` ; `BAD` et réponse illisible comprises, l'adaptateur ne les distinguant pas) → `FolderFailure::Interrupted { cause, target }`, connexion rouverte ; renommage ou déplacement interrompu gardé (`Relocation`) et résolu à la reconnexion avant le rejeu (`resolve_relocations`, règle du domaine `relocation_confirmed` : nouveau nom listé, même `\Noselect`, ancien absent ou seulement `\NonExistent` ; un autre client qui aurait supprimé l'ancien et créé un nouveau dossier du même nom pendant la coupure n'est pas distingué → `MailStore::rename_mailboxes`, comme après un renommage confirmé : boîte locale et cache gardés, actions en attente réécrites dans la même transaction, boîte locale qui portait déjà le nouveau nom supprimée et ses actions abandonnées). Les deux deviennent `folder_outcome_unknown` (`detail` : cause brute) ; liste relue et signalée (`FoldersChanged`) ; l'interface relit aussi la liste à réception du code (`folderFailureText`, fenêtres et glisser-déposer) et quitte un dossier affiché disparu de la liste relue (`loadFolders`). Tests : `late_folder_change_*`, `folder_change_stopped_after_it_was_sent_has_an_unknown_outcome`, `folder_change_interrupted_reconnects_and_rereads_the_list`, `pending_move_follows_a_folder_renamed_despite_a_lost_reply`, `interrupted_rename_not_applied_leaves_the_local_folder_alone`, `interrupted_rename_with_both_names_listed_is_not_confirmed`, `interrupted_rename_is_confirmed_only_by_the_new_name_without_the_old`, `change_abandoned_before_it_is_sent_changes_nothing`, `connection_lost_on_the_change_itself_leaves_the_outcome_unknown`, `only_a_refusal_proves_a_command_was_not_applied`, Toxiproxy `late_folder_rename_reports_an_unknown_outcome_then_the_list_shows_it` | `crates/domain/src/connection.rs`, `crates/application/src/account_actor.rs`, `crates/application/src/folders.rs`, `app/src-tauri/src/folders.rs`, `app/src/lib/folder-failure.ts`, `app/src/lib/mail.svelte.ts` |
| Confirmation de suppression sans nombre de messages ni « vide » : le compte local peut être incomplet (dossier pas encore synchronisé) | `app/src/components/DeleteFolderDialog.svelte` |
| Emplacements proposés au déplacement : ceux d'un nouveau dossier, sans le dossier ni ses sous-dossiers (`isSameOrUnder`, à la casse près comme en Rust) ; emplacement actuel présélectionné, **Déplacer** grisé tant qu'il est inchangé ; hiérarchie lue dans les noms, la liste suivant l'ordre des rôles (`destinationChoices`, `MoveFolderState`, affichage seulement : la règle est dans le domaine) | `app/src/lib/folder-edit.svelte.ts` |
| Glisser-déposer d'un dossier : même geste que les conversations (`DragMove`, charge `kind: "folder"`, `folderPayload` : dossiers ordinaires seulement) ; cibles : un dossier du même compte, non virtuel, ni le dossier ni ses sous-dossiers, pas son parent actuel, ou la ligne du compte pour le premier niveau (`DropTarget.folder` à `null`, `data-drop-account`) (`canDrop`, affichage seulement : `move_folder` revalide) ; dépôt : `api.moveFolder` puis même suite que la fenêtre (`dropFolder`, `afterFolderChange`) | `app/src/lib/drag-move.svelte.ts`, `Sidebar.svelte`, `App.svelte` |
| Menu d'un dossier, par « ⋯ » ou clic droit (`CommandContextMenu`, entrées rendues par `CommandMenuItems` comme le « ⋯ » ; dossier non sélectionnable : clic droit reçu par sa ligne ; appui long au doigt : le menu l'emporte sur le glisser si le doigt ne bouge pas, `grab` avec `menu` et `onOpenChange` → `DragMove.contextMenu`), mêmes entrées (`folderMenuActions`) : dossier ordinaire, nouveau sous-dossier, renommer, déplacer, supprimer ; boîte de réception et dossiers spéciaux, nouveau sous-dossier seulement ; dossiers virtuels, pas de menu (`isEditableFolder`, `canHoldFolders`, affichage seulement : la règle est dans le domaine) ; cible des commandes : dossier du menu, sinon dossier affiché (`AppContext.folder`) | `app/src/lib/visible-actions.ts`, `app/src/components/Sidebar.svelte`, `app/src/lib/app.svelte.ts` |

Port : `RemoteMailboxSession::create_mailbox`, `rename_mailbox`,
`delete_mailbox`, `count_subfolders` ; contrat
`folders_session_contract` (`crates/test-support/src/session_contract.rs`),
(dont le déplacement sous un autre parent, sous-dossier et message
compris, et le compte des sous-dossiers, nom refusé compris), joué
contre le faux serveur et contre Dovecot
(`crates/adapters/imap/tests/integration_sync.rs`).

Accès à la souris : menu « ⋯ » d'un compte (`Sidebar.svelte`), fenêtre
`NewFolderDialog.svelte` ; menu « ⋯ » d'un dossier (`Sidebar.svelte`, au
survol, au focus et sur le dossier affiché), fenêtres
`RenameFolderDialog.svelte`, `MoveFolderDialog.svelte` et
`DeleteFolderDialog.svelte`.

### Clés des messages

`cmd_new_folder`, `cmd_new_folder_keywords`, `new_folder_title`, `new_folder_name`, `new_folder_parent`, `new_folder_top_level`, `new_folder_create`, `new_folder_creating`, `action_folder_created`, `err_folder_name_empty`, `err_folder_name_too_long`, `err_folder_name_invalid`, `err_folder_name_reserved`, `err_folder_name_delimiter`, `err_folder_exists`, `err_no_subfolders`, `err_folder_create_failed`, `cmd_rename_folder`, `cmd_rename_folder_keywords`, `cmd_delete_folder`, `cmd_delete_folder_keywords`, `sidebar_folder_menu`, `rename_folder_title`, `rename_folder_name`, `rename_folder_confirm`, `rename_folder_busy`, `action_folder_renamed`, `delete_folder_title`, `delete_folder_explanation`, `delete_folder_irreversible`, `delete_folder_confirm`, `delete_folder_busy`, `action_folder_deleted`, `err_folder_protected`, `err_folder_has_subfolders`, `err_folder_contains_special`, `err_folder_rename_failed`, `err_folder_delete_failed`, `cmd_move_folder`, `cmd_move_folder_keywords`, `move_folder_title`, `move_folder_explanation`, `move_folder_parent`, `move_folder_confirm`, `move_folder_busy`, `action_folder_moved`, `err_folder_into_itself`, `err_folder_reserved_name`, `err_folder_move_failed`.

### Commandes

`account.new-folder`, `folder.rename`, `folder.move`, `folder.delete`.

## Rédaction : nouveau message, réponse, transfert

Fiche : [redaction.md](../fonctionnel/redaction.md).

### Règles et code

| Règle | Où |
|---|---|
| Destinataires de « répondre » : `Reply-To` prioritaire, sinon `From` ; « répondre à tous » ajoute À et Cc ; ses propres adresses exclues, doublons retirés, adresses invalides ignorées ; répondre à son propre message vise ses destinataires | `crates/domain/src/compose.rs` (`reply_recipients`) |
| Sujet : toujours `Re:` / `Fwd:`, sans empilement (préfixes étrangers reconnus puis retirés : `RE :`, `AW:`, `TR:`, `SV:`, `Antw:`…) | `compose.rs` (`reply_subject`, `forward_subject`), ADR-011 |
| `In-Reply-To` et `References` (bornées à 20 : racine et plus récents) | `compose.rs` (`reply_threading`, `MAX_REFERENCES`) |
| Citation : en-tête « Le … a écrit : » construit par l'interface dans la langue de l'utilisateur, inséré tel quel par le domaine | `compose.rs` (`quote`), ADR-011 |
| Destinataire saisi ou collé lu en Rust (`Recipient::parse`, commande `parse_recipient`) : « adresse », « Nom <adresse> », nom entre guillemets ; nom imitant une adresse écarté (`Recipient::new`, aussi pour tout brouillon relu ; champs privés : aucun destinataire construit ni modifié autrement, doctests `compile_fail`) ; l'interface n'en décide pas | `crates/domain/src/compose/draft.rs`, `app/src-tauri/src/compose.rs` |
| Validation avant envoi : au moins un destinataire, 100 au plus ; sujet sans caractère de contrôle, 998 caractères au plus ; corps ≤ 5 Mio ; pièces jointes ≤ 25 Mio au total et 100 au plus | `crates/domain/src/compose/draft.rs` (`check_sendable`) |
| Limite de destinataires (`check_recipient_count`, `MAX_RECIPIENTS`) : une seule règle pour l'envoi, l'enregistrement d'un brouillon (`draft_of`) et l'ajout dans l'éditeur ; commande `check_recipients` interrogée avant d'ajouter un destinataire, une liste dépliée ou des contacts « Écrire à » (total après dédoublonnage) ; refus `too_many_recipients` : rien n'est ajouté, avertissement sous les destinataires avec le nombre et la limite (`MAX_RECIPIENTS` exportée dans les bindings pour le texte seulement), brouillon toujours enregistrable ; avertissement effacé au retrait d'une puce | `crates/domain/src/compose/draft.rs`, `app/src-tauri/src/compose.rs`, `app/src/lib/compose.svelte.ts` (`#fits`), `ComposeDialog.svelte` |
| HTML de l'éditeur réassaini en Rust (liste blanche minimale : p, br, gras, italique, barré, liens http/https/mailto, listes, citations) ; version texte dérivée du HTML assaini ; envoi en `multipart/alternative` | `crates/adapters/render/src/compose.rs`, ADR-010 |
| `Bcc` seulement dans les copies locales, jamais dans les octets transmis ; `Message-ID` aléatoire de 128 bits, sans nom de machine | `render/src/compose.rs` |
| Type MIME des pièces jointes recalculé en Rust d'après le nom ; taille réelle revérifiée ; chemins des fichiers jamais transmis par l'interface (jeton de dépôt) | `crates/application/src/compose.rs` (`QueueMessage`) |
| Transfert : pièces relues depuis le stockage local, message entier téléchargé si le corps est partiel ; mêmes bornes que l'envoi | `compose.rs` (`PrepareReply`), port `RemoteBodyFetcher` |

### Clés des messages

`compose_title_new`, `compose_title_reply`, `compose_title_forward`, `compose_attribution`, `compose_forward_intro`, `err_no_recipient`, `err_too_many_recipients`, `compose_too_many_recipients`, `err_invalid_subject`, `err_body_too_large`, `err_attachments_too_large`, `err_too_many_attachments`, `compose_queued`.

### Commandes

`compose.new`, `compose.reply`, `compose.reply-all`, `compose.forward`.

### Vérifications et compléments

- Éditeur : Tiptap (ADR-010) ; sélecteur de fichiers ouvert depuis Rust.
- HTML saisi littéralement dans l'éditeur : envoyé comme du texte (test
  e2e `compose.e2e.mjs`).
- Brouillon relu depuis la base : revalidé (`check_storable`).

## Brouillons

Fiche : [brouillons.md](../fonctionnel/brouillons.md).

### Règles et code

| Règle | Où |
|---|---|
| Chaque enregistrement local incrémente la révision (`DraftSync::edited`) | `crates/domain/src/compose/draft.rs` |
| Copie sur le serveur seulement si la révision a changé, **au plus toutes les 30 s** (`REMOTE_SAVE_INTERVAL_SECS`) ; elle remplace l'ancienne | `draft.rs` (`remote_save_due`) |
| Sans UIDPLUS, les brouillons restent locaux (pas de remplacement fiable) | `crates/adapters/imap/src/session.rs` |
| Une ancienne copie n'est supprimée que si la boîte a la même UIDVALIDITY et que le message porte `\Draft` | ADR-002 |
| Copie refusée par le serveur (`NO`) ou impossible à construire : journalisée, nouvel essai une heure plus tard ; les brouillons suivants continuent | `draft.rs` (`remote_refused`, `REMOTE_REFUSED_RETRY_SECS`) |
| Brouillon d'un autre client repris avec son fil (`resumed_threading`) | `crates/domain/src/compose.rs`, `crates/application/src/compose.rs` (`PrepareReply::resume`) |

### Clés des messages

`drafts_title`, `drafts_empty`, `drafts_to`, `drafts_server`, `compose_discard`.

### Commandes

`drafts.open`.

### Vérifications et compléments

- Dossier « Brouillons » disparu ou refusé : la boîte est enregistrée avec
  chaque copie (migration 8), les copies en attente de suppression sont
  oubliées.

## Envoi : file d'envoi, nouvelles tentatives, envoi différé

Fiche : [envoi.md](../fonctionnel/envoi.md).

### Règles et code

États (`crates/domain/src/compose/outbox.rs`) :

```text
Queued ──start──▶ Sending ──succeeded──▶ Sent
  ▲                  │
  └──failed (temporaire, injoignable)
                     └──failed (refus, authentification, trop d'essais)──▶ Failed
```

| Règle | Où |
|---|---|
| Serveur injoignable : essai **non compté**, envoi différé | `outbox.rs` |
| Échec temporaire (SMTP 4xx, erreur de protocole) : nouvel essai avec attente croissante (30 s à 1 h), **8 essais** au plus | `outbox.rs` (`MAX_SEND_ATTEMPTS`, `RETRY_BASE_SECS`, `RETRY_MAX_SECS`) |
| Serveur joint puis muet ou connexion coupée, chiffrement en place, avant la transmission (`Closed`, `Timeout(Response \| Write)`) : `SendFailure::Unresponsive`, retenté comme un échec temporaire puis échec définitif sous ce nom ; message `send_failure_unresponsive` | `outbox.rs` (`SendFailure::of`), migration 16 |
| Jusqu'à trois connexions par essai pour un échec passager de la connexion (`ConnectionError::is_transient`) : la deuxième 2 s après la première, la troisième 3 s après la deuxième, puis report au passage suivant ; un seul essai compté, classé par la dernière cause autre que « injoignable » (`SendFailure::of_attempt`) et reporté depuis la fin de l'essai ; jamais pour une transmission commencée (`SendError::Interrupted`), une réponse SMTP ni un échec d'authentification ; serveur injoignable, muet ou coupé avant le chiffrement : les messages suivants du passage ne sont pas tentés | `outbox.rs` (`next_send_connection`, `SEND_CONNECTION_WAITS`, `SendFailure::of_attempt`), `crates/application/src/compose.rs` (`DeliverOutbox::send_with_retries`) |
| Refus `535 5.7.139` (`is_smtp_oauth_disabled`) d'un compte connecté avec Microsoft (OAuth) seulement, sinon refus des identifiants : `SendFailure::MicrosoftSmtpDisabled`, échec immédiat, file du compte suspendue comme après des identifiants refusés (`credentials_hold`) ; message `send_failure_microsoft_smtp_disabled` | `outbox.rs`, `crates/domain/src/oauth.rs` |
| Refus définitif (5xx), authentification, sécurité : échec immédiat | `outbox.rs` |
| Envoi interrompu par l'arrêt de l'application (`Sending` au démarrage) ou transmission interrompue sans réponse : **incertain**, jamais renvoyé automatiquement ; l'utilisateur décide | `outbox.rs` (`SendFailure::Uncertain`), `crates/application/src/compose_worker.rs` (`RecoverOutbox`) |
| Envoi différé : un an au plus ; brouillon gardé avec le message ; repris d'un bloc seulement s'il est encore en attente | `outbox.rs` (`MAX_SCHEDULE_SECS`), migration 10 |
| Adresses et contenu relus dans la file revalidés ; illisibles (base altérée) : message rendu sans adresses, dans son état réel (annulable, modifiable s'il est programmé), en échec à son échéance sans connexion ; les autres partent | `crates/domain/src/ports.rs` (`OutgoingMessage::reread`, `OutboxItem::readable`), `crates/application/src/compose.rs` (`DeliverOutbox`) |
| Annuler : seulement si le message n'est pas en cours d'envoi, retiré d'un bloc s'il est encore dans l'état vérifié | `app/src-tauri/src/compose.rs` (`cancel_send`), `OutboxStore::remove_if` |
| Échec d'envoi journalisé sans adresses, code de réponse gardé | `crates/domain/src/ports.rs` (`SendError::for_log`) |
| Connexion SMTP : TLS implicite (465) ou STARTTLS exigé (587), TLS négocié par `norelly-tls` | ADR-002, `crates/adapters/smtp` |
| Copie dans Envoyés : APPEND, sauf serveurs qui la font eux-mêmes (Gmail, `X-GM-EXT-1`) | `crates/application/src/compose.rs` (`FileSentCopies`) |

### Clés des messages

`outbox_title`, `outbox_empty`, `outbox_state_queued`, `outbox_state_sending`, `outbox_state_sent`, `outbox_state_scheduled`, `compose_send_failed`, `send_failure_*`, `outbox_retry`, `outbox_cancel`, `outbox_edit`, `compose_later`, `compose_schedule`, `compose_scheduled`, `err_schedule_too_far`, `err_outbox_busy`.

### Commandes

`compose.outbox`.

## Recherche plein texte

Fiche : [recherche.md](../fonctionnel/recherche.md).

### Règles et code

Syntaxe (`crates/domain/src/search.rs`, `parse_query`) :

| Syntaxe | Effet |
|---|---|
| mots libres | cherchés partout (sujet, expéditeur, destinataires, texte), **en préfixe** à partir de deux lettres (`fact` trouve « facture ») |
| `"phrase exacte"` | expression ; guillemet final facultatif |
| `from:`, `to:` (À et Cc), `subject:` | sur un champ, suivis d'un mot ou d'une phrase |
| `has:attachment`, `is:unread`, `is:read`, `is:flagged` | filtres |
| `label:`, `étiquette:` (`fold` : accent et casse indifférents) | `Atom::Label` : mots-clés de l'encodage du nom et des étiquettes de Thunderbird de ce nom (`label_keywords`), complétés à la commande des mots-clés connus des comptes (`Query::resolve_labels`) ; SQL : `instr` sur `messages.keywords`, mot-clé en paramètre lié |
| `before:AAAA-MM-JJ`, `after:AAAA-MM-JJ` | `before` exclut le jour, `after` l'inclut ; début du jour selon le fuseau de l'utilisateur |
| `-clause` | exclusion |

| Règle | Où |
|---|---|
| Clauses combinées par « et » ; opérateur inconnu ou valeur invalide (`is:bleu`, `before:hier`) cherchés comme du texte : une faute de frappe ne fait jamais échouer | `search.rs` |
| Requête bornée : 512 caractères, 16 clauses | `search.rs` (`MAX_QUERY_CHARS`, `MAX_CLAUSES`) |
| Casse et diacritiques ignorés (pliage aligné sur `unicode61 remove_diacritics 2`) ; surlignage en segments de texte, jamais en HTML | `search.rs` |
| Chaque clause devient une chaîne FTS5 entre guillemets, en paramètre lié : aucun mot de l'utilisateur n'est lu comme un opérateur | `crates/adapters/sqlite/src/search.rs` |
| Classement BM25 pondéré (sujet 10, expéditeur 5, destinataires 3, texte 1) ; 1 000 résultats au plus ; doublons de `\All` (Gmail) écartés | `search.rs` (sqlite), ADR-003 |
| Texte indexé : partie texte, sinon HTML réassaini réduit au texte, pièces jointes exclues, 100 000 caractères au plus | `crates/adapters/render/src/search_text.rs` |
| Une recherche est interrompue au-delà de 2 s | `crates/adapters/sqlite/src/search.rs` |

### Clés des messages

`search_placeholder`, `search_none`, `search_close`.

### Commandes

`search.open`, `conversation.next`, `conversation.previous`, `conversation.open`, `conversation.back`.

### Vérifications et compléments

- Requêtes hostiles (`OR`, `NEAR`, `col:`, `^`, `*`, parenthèses…) :
  cherchées comme du texte (tests de contrat).
- Requête trop longue : `err_invalid_input`, champ `field_query`.
- Mesure (bench, 50 000 messages de 300 mots) : 0,3 à 89 ms selon la
  requête, seuil 100 ms.

## Carnet d'adresses : contacts, favoris, écrire à un contact, nom des expéditeurs

Fiche : [contacts.md](../fonctionnel/contacts.md). Décision : ADR-012.

### Règles et code

| Règle | Où |
|---|---|
| Fiche validée (`ContactDraft::new`) : au moins une adresse, 20 adresses et 20 téléphones au plus, adresses distinctes à la casse ASCII près, une seule préférée (la première sinon), champs bornés, sans caractère de contrôle ni caractère invisible (`is_invisible` : Cf, Zl, Zp, toute la propriété Default_Ignorable_Code_Point réservés compris, remplisseurs Hangul, blanc braille ; même ensemble qu'à l'import), parties locales d'adresse comprises ; nom affiché, prénom, nom et surnom qui n'imitent pas une adresse (`imitates_address`, `ContactError::NameLooksLikeAddress`) ; champ vide : absent | `crates/domain/src/contacts.rs` |
| Détails d'une fiche (`ContactDraft::new`, `contact_details`) : titre borné ; anniversaire `Birthday` (jour et mois réels, année facultative de 1 à 9999, 29 février sans année ou d'une année bissextile ; lu `AAAA-MM-JJ`, `AAAAMMJJ`, `--MM-JJ`, `--MMJJ`, heure ignorée ; refus `InvalidBirthday`) ; 10 adresses postales au plus, au moins un élément chacune (`EmptyPostalAddress`), rue sur plusieurs lignes bornée à 500 caractères, éléments à 200 ; 10 sites au plus, `website_url` : `http`/`https` seulement selon les règles d'`ExternalLink` (sans espace, contrôle, identifiants ni `\`, 2 048 octets), hôte ASCII seulement (sosies d'une autre écriture refusés, punycode admis), `https://` ajouté sans schéma, tout autre schéma refusé (`InvalidWebsite`) ; titre dans `search_text` ; import : anniversaire illisible, adresse postale vide et site refusé écartés sans rejeter la fiche, adresses postales et sites répétés gardés une fois, au plus 10 chacun, caractère invisible rejeté ; complément d'import et fusion (`DetailsMerge`) : titre et anniversaire manquants remplis, adresses postales (`same_place`) et sites absents ajoutés ; ouverture d'un site : `open_external` (revalidé en Rust) | `crates/domain/src/contact_details.rs`, `crates/domain/src/contacts.rs`, `crates/domain/src/contact_import.rs`, `crates/domain/src/contact_duplicates.rs`, `app/src-tauri/src/contacts.rs`, `app/src/components/ContactCard.svelte` |
| Fiches enregistrées avant ce refus (`clean_invisible`, migration 18) : caractères invisibles retirés des textes ; champ vidé absent, téléphone sans numéro retiré ; adresse qui en contient écartée, jamais transformée ; fiche sans adresse retirée ; fiche invalide pour une autre raison, illisible, ou dont une adresse gardée n'a pas pour clé stockée celle de son adresse (sa réécriture pourrait heurter l'unicité des clés) gardée telle quelle, sans bloquer l'ouverture de la base | `contacts.rs`, `crates/adapters/sqlite/src/contacts.rs` (`clean_invisible_contacts`), `crates/adapters/sqlite/src/lib.rs` |
| Fiche relue du stockage (`ContactDraft::from_stored`) : mêmes règles, un nom imitant une adresse retiré (`ContactInput::drop_names_imitating_address`) au lieu d'être refusé, tri et filtre stockés contrôlés contre la fiche relue ou telle qu'enregistrée (`ContactDraft::keys_as_stored`), curseur de liste pris sur la clé de tri stockée ; garde CI : `from_stored` réservé à l'adaptateur SQLite et aux tests du domaine (`check-domain-deps.sh`) ; migration 19 (`clean_names_imitating_address`) : ces noms retirés des fiches enregistrées, `sort_key` et `search_text` recalculés, une fiche aux caractères invisibles restée telle quelle en version 18 nettoyée des deux ; fiche invalide pour une autre raison ou illisible gardée telle quelle | `contacts.rs`, `crates/adapters/sqlite/src/contacts.rs` (`drop_names_imitating_address`), `crates/adapters/sqlite/src/lib.rs` |
| Nom affiché (`display_label`) : nom affiché, sinon prénom et nom, sinon surnom, sinon adresse préférée ; tri sur ce nom en minuscules (`sort_key`) | `contacts.rs` |
| Une adresse n'appartient qu'à un contact du carnet (`AddressKey`, index unique) : écriture refusée sans effet (`ContactStoreError::DuplicateAddress`) | `contacts.rs`, `crates/adapters/sqlite/src/contacts.rs` |
| Filtre de la liste (`ContactFilter`) : texte borné, sans casse, cherché dans noms, nom complet composé « prénom nom » (`ContactDraft::search_text`, comme `display_label`), organisation et adresses ; favoris seulement ; migration 23 (`index_full_names`, règle `ContactDraft::full_name_reindex`) : `search_text` des fiches enregistrées recalculé, seulement depuis les clés d'avant ; suggestions : fiche trouvée par son nom complet même sous un autre nom affiché (`names_contain`) | `contacts.rs`, `sqlite/src/contacts.rs` |
| Identifiant de contact (`ContactId::new`) : strictement positif, au plus `MAX_CONTACT_ID` (32 bits, ceux de l'interface) ; jamais attribué au-delà ni réattribué (séquence épuisée : création refusée) | `crates/domain/src/contacts.rs`, `crates/adapters/sqlite/src/contacts.rs` |
| Fiche relue invalide (refusée par le domaine, valeur d'un type inattendu, clé d'adresse, clé de tri ou texte cherché incohérents, identifiant hors limites) : seule écartée de la liste (pages pleines, reprise d'un lot relue en SQL dans une transaction, dix lots au plus par page), des fiches par adresse (noms du courrier, suggestions), de l'export et des doublons ; journalisée une fois par son identifiant ; erreur pour `get` et la fusion ; contrat `contact_corruption_contract` (faux et SQLite) | `crates/adapters/sqlite/src/contacts.rs`, `crates/test-support/src/contacts_contracts.rs`, `crates/application/src/contacts.rs` |
| Sélection reçue de l'interface (`contact_selection`) : identifiants valides, dédoublonnés, 1 000 au plus (`MAX_CONTACT_SELECTION`) ; au-delà, code dédié `contact_selection_too_many` (suppression, ajout à une liste, export d'une sélection) | `contacts.rs`, `app/src-tauri/src/contacts.rs` (`selection_error`), `contact_lists.rs`, `contact_export.rs` |
| Cases cochées plafonnées à la borne du domaine, exportée dans les bindings (`MAX_CONTACT_SELECTION`, constante tauri-specta) : case refusée laissée décochée, message dans la barre des contacts cochés jusqu'au prochain décochage ; fiches « Écrire à » hors de la liste relues en parallèle, dans l'ordre visé | `app/src-tauri/src/lib.rs`, `app/src/lib/contacts.svelte.ts`, `ContactList.svelte` |
| Curseur reçu de l'interface (`ContactCursor::parse`) : identifiant valide, clé de tri bornée (`MAX_CONTACT_SORT_KEY_CHARS`) | `crates/domain/src/ports.rs` |
| Taille de page du carnet et des listes (`PageSize`) : bornée par le domaine à `MAX_PAGE_SIZE` (500), une demande plus grande ramenée au plafond ; les ports `ContactDirectory::page` et `ContactListDirectory::list_page` ne reçoivent qu'une taille bornée (contrats `contact_page_size_contract`, `contact_list_page_size_contract`, joués contre le faux et SQLite) | `crates/domain/src/ports.rs`, `app/src-tauri/src/contacts.rs`, `app/src-tauri/src/contact_lists.rs` |
| Cas d'usage : la saisie est validée par le domaine avant toute écriture | `crates/application/src/contacts.rs` |
| Commandes IPC `list_contacts`, `get_contact`, `create_contact`, `update_contact`, `delete_contacts` : entrées revalidées, refus traduits en codes (`contact_no_address`, `contact_invalid`, `contact_too_long`, `contact_name_looks_like_address` avec son champ, `contact_repeated_address`, `contact_duplicate_address`, `contact_not_found`), adresse refusée citée en `detail` | `app/src-tauri/src/contacts.rs`, `app/src-tauri/src/ipc.rs` |
| État de la vue : pages de 100 par curseur, réponse dépassée ignorée, contacts visés (menu d'une ligne, sinon cochés, sinon fiche ouverte), lignes vides non envoyées, nom imitant une adresse expliqué sous son champ (`ContactFormState.fieldError`, effacé quand le champ change), destinataires « Écrire à » (adresse préférée, sans nom si le nom est l'adresse) | `app/src/lib/contacts.svelte.ts`, `app/src/lib/app.svelte.ts` |
| Vue Contacts : commandes du courrier neutralisées (`AppContext` sans conversation visée), retour au courrier par la boîte unifiée ou un dossier | `app/src/lib/app.svelte.ts`, `App.svelte` |
| Actions visibles : barre de la fiche, « Plus… », menu contextuel d'une ligne, barre des contacts cochés, bouton du pied du panneau de gauche | `app/src/lib/visible-actions.ts`, `ContactList.svelte`, `ContactCard.svelte`, `Sidebar.svelte` |
| Saisie affichée en texte, jamais interprétée | `ContactCard.svelte`, `ContactList.svelte` |
| Nom affiché d'un correspondant (`sender_label`) : nom du contact qui porte l'adresse (même `AddressKey`), vide pour une fiche sans nom ; sinon nom de l'en-tête sans caractère invisible (il préremplit « Ajouter aux contacts »), vide s'il imite une adresse (`imitates_address` : `@`, `<`, `>` et leurs sosies, `@` en toutes lettres : `(at)`, `[at]`, `{at}`, `(arobase)`, ` at ` / ` arobase ` suivi d'un domaine ou de `dot`/`point`, après repli des minuscules, des formes pleine largeur, des sosies du point et retrait des caractères de mise en forme) ; nom de l'en-tête contenant un domaine (`names_a_domain` : étiquettes pointées, domaine de premier niveau en lettres ou `xn--…` ; initiales devant un nom propre exclues sauf `WORD_TLDS` ; repli `widened`/`folded` : invisibles (`is_invisible`, ensemble partagé du domaine) et marques combinantes retirés, pleine largeur, symboles mathématiques, sosies du point, des parenthèses et des lettres cyrilliques ou grecques ; `(at)` entre deux mots seulement) : `SenderLabel.show_address` | `crates/domain/src/sender.rs` |
| Adresses cherchées dans le carnet (`sender_keys`) : valides, dédoublonnées dans l'ordre (expéditeurs d'abord), `MAX_CONTACT_LOOKUP` au plus ; carnet non interrogé sans adresse valide | `sender.rs`, `crates/application/src/contacts.rs` (`NameSenders`) |
| Liste des conversations, messages d'une conversation (expéditeur, destinataires) et résultats de recherche et expéditeur des notifications nommés d'après le carnet ; DTO `CorrespondentDto.contact` et `show_address` (adresse affichée avant le nom, partie locale et domaine longs abrégés (adresse complète en infobulle de la ligne), chaque partie isolée du sens d'écriture, dans la liste, la recherche et les notifications : `listedName`, `app/src/lib/format.ts` ; adresse à côté d'un destinataire concerné, `ConversationView.svelte` ; nom non prérempli par « Ajouter au carnet », `ContactFormState.prefill`) ; hors du carnet, nom imitant une adresse écarté | `app/src-tauri/src/reading.rs`, `app/src-tauri/src/search.rs`, `app/src-tauri/src/settings.rs` (`new_mail_event`), `app/src-tauri/src/ipc.rs` |
| Personne visée par « Ajouter au carnet » / « Voir le contact » : celle du menu, sinon l'expéditeur du dernier message ouvert ; fiche préremplie (`ContactFormState.prefill`) ; courrier relu au retour du carnet et après un ajout | `app/src/lib/app.svelte.ts`, `app/src/lib/contacts.svelte.ts`, `App.svelte` |
| Authentification de l'expéditeur (`SenderAuth` : `Pass`, `Fail`, `Unknown`) : seul le **premier** `Authentication-Results` du message compte (RFC 8601, analysé par le domaine : commentaires, guillemets, versions, `none` ; refusé sans `authserv-id` ou au-delà de `MAX_HEADER_LEN` ; `MAX_RESULTS` hors DMARC) et seulement si son `authserv-id` est de confiance (`AuthServTrust::for_imap_host` : domaine de l'hôte IMAP, sans sa première étiquette s'il en a trois ou plus, deuxièmes niveaux de pays exclus (`SECOND_LEVELS`, ou trois lettres au plus sous deux lettres), sous-domaines compris ; adresse IP : aucun ; `PROVIDER_ALIASES` : `mx.google.com` pour Gmail, `*.outlook.com` et `*.protection.outlook.com` pour Office 365) ; DMARC : un `fail` sur le domaine du `From` l'emporte, un `pass` ne vaut que seul et avec `header.from` égal à ce domaine ; sans DMARC, DKIM aligné `pass` (`header.d`, à défaut `header.i` : domaine du `From` ou parent, jamais un premier niveau ni un deuxième niveau de pays) ; `From` absent, multiple (`from_fields`) ou invalide : `Unknown` | `crates/domain/src/sender_auth.rs`, `crates/domain/src/mailbox.rs` |
| Verdict calculé à la réception (`MessageHeaders::sanitize_received`) depuis le `BODY.PEEK[HEADER]` déjà récupéré, avec la confiance de l'hôte de la session ; champs relevés par `received_fields` sur le bloc brut (valeur non UTF-8 remplacée, jamais écartée) ; même calcul par le faux serveur ; contrat `sender_auth_session_contract` joué contre le faux et Dovecot | `crates/adapters/imap/src/session.rs` (`parse_headers`), `crates/adapters/imap/src/lib.rs`, `crates/test-support/src/fake_imap.rs`, `crates/test-support/src/session_contract.rs` |
| Verdict enregistré (`messages.sender_auth`, migration 20 ; messages antérieurs : `unknown`), recopié avec une copie provisoire, relu par `conversation_messages` (valeur inattendue relue `Unknown`, journalisée par l'identifiant du message) (contrats `conversation_query_contract`, `pending_op_store_contract`) | `crates/adapters/sqlite/src/mail.rs`, `crates/adapters/sqlite/src/actions.rs`, `crates/adapters/sqlite/src/conversations.rs` |
| Pastille « Dans vos contacts » décidée par le domaine (`SenderLabel.contact_badge` : contact du carnet et `Pass`, jamais pour un destinataire) ; DTO `CorrespondentDto.auth` et `contact_badge` ; l'interface affiche la pastille si `contact_badge`, « Expéditeur non vérifié » (icône et texte, explication en infobulle) si `auth` vaut `fail`, sans autre décision | `crates/domain/src/sender.rs` (`sender_label_with_auth`, `SenderNames::sender`), `app/src-tauri/src/ipc.rs`, `app/src-tauri/src/reading.rs`, `PersonMenu.svelte` |
| Actions visibles : nom cliquable de l'expéditeur et des destinataires, pastille du carnet, menu contextuel d'une ligne, « Plus… » du message ouvert | `PersonMenu.svelte`, `ConversationView.svelte`, `ConversationList.svelte`, `visible-actions.ts` (`personActions`) |
| Nom d'une fiche qui imite une adresse écarté à l'affichage (`contact_name`), comme un nom d'en-tête, en défense en profondeur (refusé à la saisie, retiré à la lecture) | `sender.rs` |
| Suggestions de destinataires (`recipient_suggestions`) : contacts d'abord (favoris, puis ordre du carnet), nom du carnet ; trouvé par un nom, toutes ses adresses (la préférée d'abord), sinon les adresses qui contiennent la saisie ; puis adresses collectées ; une fois par `AddressKey`, le carnet l'emporte ; adresses invalides écartées ; `MAX_CONTACT_SUGGESTIONS` au plus | `crates/domain/src/suggestions.rs` |
| Cas d'usage `SuggestRecipients` : carnet lu par `ContactDirectory::page` (favoris, puis tous) puis fiches complètes en une lecture (`ContactDirectory::get_many` : ordre demandé, chacune une fois, inconnues omises, `MAX_CONTACT_LOOKUP` identifiants distincts au plus par `lookup_ids`, fiche invalide en erreur ; contrat `contact_get_many_contract`, faux et SQLite), sans jointure SQL avec les messages (ADR-012, écart du lot 4) ; carnet illisible : adresses collectées seules ; banc `contacts_suggestions` (carnet plein, `MAX_CONTACTS` fiches) | `crates/application/src/contacts.rs`, `crates/adapters/sqlite/src/contacts.rs`, `crates/adapters/sqlite/benches/contacts_suggestions.rs` |
| Commande `suggest_contacts` : DTO `RecipientSuggestionDto.contact` ; pastille « Dans vos contacts » (icône et texte, pas la couleur seule) | `app/src-tauri/src/compose.rs`, `app/src-tauri/src/ipc.rs`, `RecipientInput.svelte` |
| Liste de diffusion validée (`ContactListDraft::new`) : nom obligatoire, borné, sans caractère de contrôle ni de mise en forme ; description d'une ligne, bornée ; membres = contacts (identifiants valides), chacun une fois, `MAX_CONTACT_LIST_MEMBERS` (100, la limite d'un envoi) au plus ; liste vide permise | `crates/domain/src/contact_lists.rs` |
| Nom en NFC (`ContactListDraft::new`, port `TextNormalizer` reçu en paramètre : `IcuNfc` en production) avant validation, casse et accents gardés, longueur comptée en NFC ; relu en base, un nom qui n'est pas en NFC rend la liste corrompue ; listes enregistrées avant mises en NFC par la migration 26, la plus récente de deux homonymes suffixée « (2) » sans fusion (`renormalized_list_names`, `normalize_list_names`) | `crates/domain/src/contact_lists.rs`, `crates/adapters/sqlite/src/contact_lists.rs`, `0026_contact_list_names_nfc.sql` |
| Nom unique sans la casse (`name_key`, minuscules Unicode du nom en NFC) : écriture refusée sans effet (`ContactListStoreError::DuplicateName`) ; membre absent du carnet refusé (`UnknownContact`) ; supprimer un contact le retire de ses listes, supprimer une liste garde ses contacts | `contact_lists.rs`, `crates/adapters/sqlite/src/contact_lists.rs`, `0012_contact_lists.sql` |
| Expansion (`expand`) : chaque membre encore au carnet, à son **adresse préférée du moment**, sous son nom du carnet (vide s'il n'en a pas ou s'il imite une adresse) ; une fois par `AddressKey` ; liste sans destinataire refusée (`Empty`) ; choix « en Cci » gardé | `contact_lists.rs` |
| Ajout de contacts à une liste (`with_members`) : absents ajoutés à la suite, borne respectée | `contact_lists.rs`, `crates/application/src/contact_lists.rs` (`AddToContactList`) |
| Liste corrompue en base (refusée par `ContactListDraft::new`, clé de nom qui n'est pas celle du domaine, colonne d'un type inattendu ou texte qui n'est pas de l'UTF-8, membre répété ou illisible, plus de `MAX_CONTACT_LIST_MEMBERS` membres, lus au plus jusqu'à la borne plus un) : elle seule est écartée de la relecture (`get_list` : absente) et des pages, journalisée une fois par lancement, par son identifiant et la nature du défaut, jamais son contenu ; la page lit au-delà des lignes écartées (par grands lots, clé relue octet pour octet) et son curseur reste celui de la dernière liste valide, sans saut ni doublon ; elle ne compte plus dans l'unicité du nom : une création ou un renommage vers ce nom, une fois tous ses refus écartés (`admit`), libère sa clé `name_key` dans la transaction de l'écriture (`release_name` : clé libre commençant par un caractère de contrôle, jamais celle d'un nom ; seule colonne réécrite, nom, description, Cci et membres intacts, la liste reste écartée ; au plus `MAX_RELEASE_ATTEMPTS` clés essayées, sinon erreur de stockage et rien n'est écrit ; libération journalisée par l'identifiant seul) ; elle peut encore être remplacée ou supprimée par son identifiant | `crates/adapters/sqlite/src/contact_lists.rs` (`load`, `list_page`, `admit`, `release_name`) |
| Listes proposées à la saisie (`list_suggestions`, `list_suggestion_limit`) : nom qui contient la saisie, listes vides écartées, `MAX_LIST_SUGGESTIONS` (5) au plus ; requête dédiée à chaque frappe (`ContactListDirectory::suggested_lists`, suite de contrat jouée contre le faux et SQLite) : listes non vides retenues en SQL (`EXISTS` sur les membres), `LIMIT` de la borne, même ordre que les pages, seules les retenues relues et revalidées (une liste corrompue écartée n'entame pas la limite), même résultat que les pages filtrées privées des listes vides, quel que soit le nombre de listes vides avant | `contact_lists.rs`, `SuggestContactLists`, `crates/adapters/sqlite/src/contact_lists.rs`, `crates/test-support/src/contact_lists_contracts.rs` |
| Commandes IPC `list_contact_lists`, `get_contact_list`, `create_contact_list`, `update_contact_list`, `delete_contact_list`, `add_to_contact_list`, `expand_contact_list`, `suggest_contact_lists` : entrées revalidées (`ContactListId`, `contact_selection`, `ContactListCursor::parse`), refus traduits en codes (`contact_list_no_name`, `contact_list_invalid`, `contact_list_too_long`, `contact_list_duplicate_name`, `contact_list_too_many_members`, `contact_list_empty`, `contact_list_not_found`, `contact_not_found`) | `app/src-tauri/src/contact_lists.rs`, `app/src-tauri/src/ipc.rs` |
| Liste choisie à la rédaction : dépliée par Rust (`expand_contact_list`), qui décide aussi du champ (`Expansion::field` : la copie cachée pour une liste « en Cci », quel que soit le champ de saisie) ; chaque membre relu comme une saisie (`parse_recipient`), adresse déjà présente ignorée ; rien n'est ajouté si le brouillon a été refermé ou remplacé entre-temps | `crates/domain/src/contact_lists.rs`, `app/src-tauri/src/contact_lists.rs`, `app/src/lib/compose.svelte.ts` (`addList`), `RecipientInput.svelte` |
| Section « Listes » de la vue Contacts : 3e filtre, liste ouverte à droite, commandes des contacts neutralisées pendant ce temps ; listes visées : menu d'une ligne, sinon liste ouverte | `app/src/lib/contact-lists.svelte.ts`, `app/src/lib/app.svelte.ts`, `ContactList.svelte`, `ContactListCard.svelte` |
| Actions visibles : bouton « Nouvelle liste », barre de la liste ouverte, menu contextuel d'une ligne, « Ajouter à une liste… » dans « Plus… » de la fiche, le menu d'un contact et la barre des contacts cochés | `visible-actions.ts` (`contactListToolbar`, `contactListMenuActions`), `ContactListDialog.svelte`, `AddToListDialog.svelte`, `DeleteContactListDialog.svelte` |
| Import, lecture du fichier (`ContactCodec`, adaptateur `contacts-io`) : vCard 2.1/3.0/4.0 écrit pour le projet (dépliage, sauts souples quoted-printable, `CHARSET`, `ENCODING`, échappements, groupes `item1.` dont le libellé Apple `itemN.X-ABLabel` devient l'étiquette de l'adresse ou du téléphone du groupe (libellés réservés `_$!<Work>!$_`… convertis par `apple_label` en types vCard usuels, `cell` pour un mobile ; libellé illisible, vide, trop long ou avec un caractère refusé par une fiche ignoré, la fiche garde son type ; `MAX_GROUP_LABELS` groupes par fiche et noms de groupe de `MAX_GROUP_BYTES` octets au plus, au-delà ignorés), cartes imbriquées ignorées, `KIND:group` → liste), CSV Google/Outlook/Thunderbird par la crate `csv` (format reconnu à l'en-tête, séparateur `,` `;` tabulation, BOM, repli Windows-1252, UTF-16), LDIF (repli, commentaires, base64, URL ignorées, `groupOfNames` → liste) ; format reconnu au contenu | `crates/adapters/contacts-io/src/{lib,vcard,tabular,ldif,text}.rs` |
| Étiquettes reconnues (`ContactLabelKind::of` : travail, domicile, mobile, fax, bipeur, principal, autre ; synonymes anglais et français d'un seul mot, casse et espaces de bord ignorées ; étiquette composée (`Work Fax`) gardée telle quelle) : genre transmis par l'IPC (`ContactLabelKindDto`, `label_kind` des adresses et téléphones relus, ignoré en saisie), traduit par l'interface (`contactLabel`, catalogues `contact_label_kind_*`), texte enregistré inchangé ; formulaire : étiquette reconnue montrée traduite, texte enregistré renvoyé si la traduction montrée à l'ouverture n'est pas modifiée ; même règle pour les téléphones LDIF exportés (`ldif_phone_label`) | `crates/domain/src/contact_labels.rs`, `app/src-tauri/src/ipc.rs`, `app/src/lib/contact-label.ts`, `app/src/lib/contacts.svelte.ts`, `ContactCard.svelte` |
| Entrées bornées : fichier `MAX_IMPORT_FILE_BYTES` (20 Mio, vérifié avant lecture et lecture bornée), `MAX_IMPORT_CARDS` (25 000) fiches, champ lu `MAX_FIELD_BYTES` (64 Kio), 100 adresses ou téléphones lus par fiche ; au-delà fichier refusé ou fiche illisible, jamais tronqué ; propriété ignorée jamais décodée ; photo démesurée refusée par le domaine sans rendre la fiche illisible | `crates/domain/src/contact_import.rs`, `contacts-io/src/lib.rs`, `app/src-tauri/src/contact_import.rs` (`read_contact_file`) |
| Plan d'import (`plan_import`) : textes en NFC (port `TextNormalizer`, `IcuNfc`), nom imitant une adresse retiré (fiche gardée, comptée), adresses vides ou répétées écartées, une seule préférée, caractères invisibles (Cf, Zl, Zp, sélecteurs de variante, remplisseurs) refusés, fiche revalidée (`ContactDraft::new`) sinon rejetée avec sa raison et un repère nettoyé et borné ; doublons par `AddressKey` contre le carnet et entre fiches du fichier ; « ignorer » ou « compléter » (`complete_contact` : champs vides remplis, adresses et téléphones manquants ajoutés, rien d'écrasé, adresse d'un autre contact jamais prise, limites d'une fiche respectées) | `crates/domain/src/contact_import.rs` |
| Listes importées : groupes vCard (`KIND:group`, `X-ADDRESSBOOKSERVER-KIND:group`) et LDIF (`groupOfNames`, `groupOfUniqueNames`) lus par `contacts-io` (nom, description, `X-NORELLY-BCC`), membres rendus en adresse (`mailto:` décodé, attribut `mail` d'un nom distinctif) ou en rang de la fiche désignée (`UID`/`X-ABUID`, nom distinctif d'un enregistrement du fichier ; `ImportedMember`, sans recopier d'adresse : mémoire proportionnelle au fichier), introuvables comptés, échappements hexadécimaux à deux chiffres seulement (`hex_byte`), identifiant illisible ignoré, membre illisible compté, copie cachée illisible : groupe illisible, au plus `MAX_LIST_MEMBERS_READ` (200) membres lus (`groups.rs` commun) ; plan (`plan_import`, `plan_lists`) : liste revalidée comme la saisie (`list_draft` : caractères invisibles refusés, description ramenée à une ligne, nom imitant une adresse refusé (`ListNameLooksLikeAddress`), `ContactListDraft::new` : NFC), rejet motivé, membres retrouvés par `AddressKey` ou par le contact où leur fiche a fini (`Members`, `ListMember`), chacun une fois, `MAX_CONTACT_LIST_MEMBERS` au plus ; liste du même nom qu'une liste du carnet (lue par `lists_named`) toujours laissée de côté ; deux listes du même nom dans le fichier réunies en complétant, refusées au-delà de la borne (`ListMergeTooLarge`) ; membres introuvables comptés (`missing_members`) | `crates/adapters/contacts-io/src/{vcard,ldif}.rs`, `crates/domain/src/contact_import.rs` |
| Import en une transaction (`ContactBook::import`) : tout ou rien, adresse prise, contact inconnu ou contact à compléter modifié depuis sa lecture (`ContactCompletion::read`, relu dans la transaction, `Conflict`) annule tout ; listes créées dans la même transaction (`import_lists` : nom pris entre-temps `Conflict`, membre disparu `NotFound`, revalidation par `ListImport::resolve`) | `crates/adapters/sqlite/src/contacts.rs`, `crates/test-support/src/contacts_contracts.rs` (`contact_import_contract`) |
| Cas d'usage : aperçu (deux politiques chiffrées, contacts du carnet lus par `by_addresses` par paquets de `MAX_CONTACT_LOOKUP`), import qui recalcule le plan contre le carnet du moment, relu et recalculé si un contact à compléter a changé avant l'écriture (au plus `MAX_IMPORT_ATTEMPTS` tentatives) | `crates/application/src/contact_import.rs` |
| Commandes IPC `preview_contact_import` (sélecteur natif, fichier lu en Rust, aperçu chiffré et jeton) `apply_contact_import` (jeton à usage unique, rendu après un échec) et `discard_contact_import` (fenêtre fermée sans importer : fiches de l'aperçu libérées tout de suite, ou à la fin d'un import en cours sans être rendues s'il échoue (défense en profondeur : la fenêtre ne se ferme pas pendant un import) ; jeton périmé, inconnu ou nul sans effet, un aperçu plus récent est gardé ; jeton attribué et fiches gardées sous un même verrou, compteur qui repart à 1 sans donner deux fois le même jeton, fiches libérées hors du verrou ; appelée par `ContactImportState.close`, échec ignoré) ; codes `contact_import_too_large`, `contact_import_too_many_cards`, `contact_import_unknown_format`, `contact_import_read_failed`, `contact_import_expired`, `contact_import_conflict` ; 100 rejets détaillés au plus, nom de fichier nettoyé | `app/src-tauri/src/contact_import.rs`, `app/src-tauri/src/ipc.rs` |
| Taille maximale du carnet (`MAX_CONTACTS` = 25 000, au plus les bornes de l'export, de la recherche des doublons et de CardDAV, testé ; `contacts_room`, `fits_in_book` : tout ou rien) : fiches comptées par `ContactDirectory::count`, lignes illisibles comprises ; `ContactBook::create` et `import` refusent dans leur transaction toute fiche de trop (`ContactStoreError::BookFull`, rien n'est écrit ; un import qui ne fait que compléter passe) ; aperçu et import refusés avant tout réencodage de photo (`check_room`) ; synchronisation CardDAV : fiche distante qui ne tient pas laissée de côté et comptée à part (`Step::BookFull`, `SyncReport::book_full`, colonne `carddav_sync.book_full` de la migration 28, `CardDavReportDto::book_full`, ligne dédiée de la fenêtre de synchronisation, `leftAside`) ; code `contact_book_full`, message qui cite la taille maximale (constante `MAX_CONTACTS` des bindings) ; suite `contact_capacity_contract` jouée contre le faux et SQLite ; bancs `contacts` (liste, suggestions, import de 25 000 fiches sur un carnet plein) | `crates/domain/src/contacts.rs`, `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/contacts.rs`, `crates/adapters/sqlite/benches/contacts.rs`, `crates/application/src/contact_import.rs`, `crates/application/src/carddav.rs`, `crates/test-support/src/contacts_contracts.rs`, `app/src-tauri/src/contacts.rs`, `app/src-tauri/src/contact_import.rs`, `app/src/lib/errors.ts` |
| Export, règles de sortie (`export_card`) : adresse préférée en tête ; `FN` vCard = nom affiché, vide s'il se replierait sur l'adresse ou dépasserait la longueur d'un nom ; étiquettes vCard en minuscules, séparateurs de la syntaxe remplacés, mots réservés (`pref`, `internet`, `x-…`, encodages) écartés ; étiquettes Google sans « * » de tête ; téléphones LDIF rangés en `work`/`home`/`cell`/`fax`/`pager` ; favori porté en vCard et en CSV Google, pas en LDIF (`ExportCard::favorite`), reconnu à l'import par la catégorie vCard « starred » (`is_favorite_category`, casse et espaces de bord ignorées) ou l'étiquette Google « * starred » (`is_favorite_google_label` : « * » obligatoire, « starred » seul est une étiquette de l'utilisateur), les autres catégories et étiquettes n'étant pas reprises ; colonne « Labels » (ou « Group Membership ») lue seulement dans un CSV de Google ; à l'import, un nouveau contact est favori si l'une de ses fiches du fichier l'est (`plan_import`), le favori d'un contact du carnet n'est jamais changé, même en le complétant ; neutralisation des cellules CSV (`neutralize_csv_cell` : apostrophe devant `=`, `+`, `-`, `@`, signe moins U+2212 et leurs formes de compatibilité NFKC (pleine chasse U+FF1D, U+FF0B, U+FF0D, U+FF20 ; petites U+FE62, U+FE63, U+FE66, U+FE6B ; exposants et indices U+207A, U+207B, U+207C, U+208A, U+208B, U+208C ; plus hébreu U+FB29), tabulation, CR, apostrophes de tête comprises) et son inverse à l'import (`restore_csv_cell`) ; sélection revalidée (`ContactSelection::of`, non vide, `MAX_CONTACT_SELECTION`) ; libellés du sélecteur d'enregistrement reçus de l'interface bornés avant tout traitement (`export_label`, `MAX_EXPORT_LABEL_BYTES` = 1 024 octets, coupe à une frontière de caractère) ; nom de fichier proposé (`export_file_name` : nom de base nettoyé comme un nom de pièce jointe, `safe_file_name_or` de `reading.rs`, points intérieurs remplacés par `_` pour qu'aucune extension intermédiaire n'apparaisse, repli sur `DEFAULT_EXPORT_FILE_STEM` = « contacts » s'il est vide ou inutilisable, extension du format toujours ajoutée, longueur bornée à `MAX_FILE_NAME_BYTES`) ; bornes de l'import (`MAX_EXPORT_CONTACTS`, `MAX_EXPORT_FILE_BYTES`) | `crates/domain/src/contact_export.rs` |
| Détails à l'import et à l'export : vCard `TITLE`, `BDAY` (forme de base en 4.0, étendue en 3.0 ; sans année : `X-APPLE-OMIT-YEAR=1604` écrit en 3.0, année fictive retirée à la lecture), `ADR` (boîte postale et complément versés dans la rue), `URL`, libellés d'Apple ; CSV Google (`Organization Title`, `Birthday`, `Address n - …` dont `Formatted` gardé comme rue seul, `Website n - …`), Outlook anglais et français (`Job Title`/`Fonction`, `Birthday` M/J/AAAA, `Anniversaire` J/M/AAAA, adresses bureau, domicile et autre, `Web Page`), Thunderbird (`Job Title`, adresses domicile et travail, `Web Page 1`/`2`, `Birth Year`/`Month`/`Day`) ; LDIF Thunderbird (`title`, `birthyear`/`birthmonth`/`birthday`, `mozillaHome*` et `street`/`l`/`st`/`postalCode`/`c`, `mozillaHomeUrl`/`mozillaWorkUrl`) ; export LDIF : une adresse postale et un site au domicile, un au travail (`export_card`) ; colonnes CSV des détails écrites seulement si une fiche en a ; suites de contrat et aller-retour par propriétés étendus | `crates/adapters/contacts-io/src/vcard.rs`, `tabular.rs`, `ldif.rs`, `encode/*.rs`, `crates/domain/src/contact_export.rs`, `crates/test-support/src/contact_import_contracts.rs` |
| Écriture des fichiers (`ContactCodec::encode`) : vCard 4.0/3.0 (échappements `\\` `,` `;` saut de ligne, lignes repliées à 75 octets sans couper un caractère, CRLF, `PREF=1` ou `TYPE=PREF`), CSV Google (BOM UTF-8, CRLF, colonnes `Name`… `Notes`, `Labels` (`* myContacts`, groupe « Mes contacts » à l'import Google), `E-mail n - Label/Value`, `Phone n - …`, crate `csv`), LDIF Thunderbird (`dn` échappé RFC 4514, base64 hors `SAFE-STRING`, lignes repliées à 76 octets) ; sortie bornée sans rien produire au-delà | `crates/adapters/contacts-io/src/encode.rs`, `encode/{vcard,csv,ldif}.rs` |
| Listes exportées (`exports_lists` : tout le carnet, vCard ou LDIF ; `export_lists` : membres désignés par leur rang parmi les contacts membres exportés, absents omis) : groupe vCard (`KIND:group` en 4.0, `X-ADDRESSBOOKSERVER-KIND:group` et `N` en 3.0, `MEMBER:mailto:` avec pourcentages, `X-NORELLY-BCC:TRUE`), `groupOfNames` LDIF (`member` = nom distinctif de la fiche, `x-norelly-bcc`) ; fiches et listes comptent ensemble dans `MAX_EXPORT_CONTACTS` (`PrepareContactExport`, `ContactListDirectory::all_lists`) ; aller-retour vérifié par propriété (`decoding_an_export_gives_back_the_lists`) | `crates/domain/src/contact_export.rs`, `crates/adapters/contacts-io/src/encode/{vcard,ldif}.rs`, `crates/application/src/contact_export.rs` |
| Lecture en bloc des fiches (`ContactDirectory::contacts`, tout ou sélection, ordre de la liste, `limit`) | `crates/adapters/sqlite/src/contacts.rs`, `crates/test-support/src/contacts_contracts.rs` (`contact_selection_contract`) |
| Fiches par identifiants (`ContactDirectory::get_many`) : une seule lecture (une transaction), ordre demandé, inconnues omises, identifiants dédoublonnés et bornés par le domaine (`lookup_ids` : `MAX_CONTACT_LOOKUP` distincts au plus) ; comme `get`, une fiche demandée invalide fait échouer la lecture, jamais omise en silence ; membres d'une liste ouverte ou dépliée lus ainsi (`GetContactList`, `ExpandContactList` : une liste pleine tient dans une lecture, vérifié à la compilation) | `crates/domain/src/contacts.rs`, `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/contacts.rs`, `crates/application/src/contact_lists.rs`, `crates/test-support/src/contacts_contracts.rs` (`contact_get_many_contract`, `contact_corruption_contract`) |
| Cas d'usage `PrepareContactExport` (vide refusé, au-delà de 25 000 refusé, décidé avant le sélecteur d'enregistrement) puis `ContactExport::next_chunk` : export par pages de `EXPORT_PAGE_SIZE` (500) fiches, jamais tout le carnet en mémoire (identifiants lus d'abord dans l'ordre de la liste, `ContactDirectory::contact_ids`, fiches invalides comprises puis écartées à la lecture de leur page ; repérage de toutes les pages avant l'écriture pour les colonnes CSV, `ContactEncoder::survey` ; seuls le nom et l'adresse préférée des membres de listes gardés, `ExportMember`, `listed_contacts` ; contacts tous supprimés entre le repérage et l'écriture : `contact_export_empty` ; listes relues après les fiches, `get_list`, une liste supprimée entre-temps n'est pas écrite ; identifiants lus jusqu'à `2 × (MAX_EXPORT_CONTACTS + 1)` pour qu'une fiche valide de trop ne se cache pas derrière des fiches invalides, au-delà refusé plutôt que tronqué ; mise en forme de chaque page hors des fils asynchrones, interrompue : erreur interne ; fiche CSV qui ne tient plus dans les colonnes repérées : refusée, jamais tronquée, `ContactCodecError::NotSurveyed`, code `contact_export_changed`) ; écriture par pages (`ContactCodec::encoder`, `ContactEncoder`) octet pour octet identique à l'écriture d'un seul tenant (jeux d'essai `crates/adapters/contacts-io/tests/data/export`, `export_pages.rs` ; `a_file_written_by_pages_is_the_one_written_at_once`), bornes `MAX_EXPORT_CONTACTS` et `MAX_EXPORT_FILE_BYTES` sur le fichier entier (`contact_paged_encoding_contract`, faux et `contacts-io`) ; commande IPC `export_contacts` : sélection revalidée, chemin choisi par le système seulement, écriture atomique par morceaux (`ExportFile` : morceaux écrits hors des fils asynchrones dans le temporaire, borne revérifiée sur le total (`FileTooLarge` traduit en `contact_export_too_large`), renommé à la fin ; erreur ou fichier trop gros : temporaire retiré, cible intacte ; `write_atomic` : temporaire voisin créé en exclusivité, synchronisé, renommé, lien remplacé sans être suivi ; temporaires laissés par un export interrompu vers la même cible effacés avant l'écriture : nom reconnu par le domaine `is_export_temporary_of` (`.<cible>.<pid>-<n>.tmp`, nom de la cible sans tenir compte de la casse, octets comparés hors UTF-8), verrou consultatif tenu par l'écrivain (`create_temporary`) jusqu'à la fermeture, abandon jugé par `is_stale_export_temporary` (verrou libre `TemporaryLock::Free` et modifié depuis au moins `STALE_EXPORT_TEMPORARY_AGE` = 5 min ; verrou tenu, invérifiable ou âge inconnu : gardé), fichiers ordinaires seulement, ouverts sans suivre de lien ni bloquer (`open_temporary` : `O_NOFOLLOW`, `O_NONBLOCK`), lien, dossier ou fichier spécial jamais effacé, au plus `MAX_EXPORT_FOLDER_SCAN` (50 000) entrées examinées, échec de l'effacement ignoré) ; codes `contact_export_empty`, `contact_export_too_large`, `contact_export_changed`, `write_failed` | `crates/domain/src/contact_export.rs`, `crates/application/src/contact_export.rs`, `app/src-tauri/src/contact_export.rs`, `app/src-tauri/src/ipc.rs` |
| Interface : « Exporter… » dans l'en-tête de la vue (replié dans « Plus… » le premier) et dans la barre des contacts cochés ; carnet vide (`ContactsState.bookEmpty` : liste sans filtre vide ; filtre sans résultat : une fiche relue sans filtre ; échec de lecture : jugé non vide) : « Exporter… » désactivé (`AppContext.contactsEmpty`, raison `contacts_export_unavailable_empty` dans l'infobulle), lancé hors de la vue : message `err_contact_export_empty` après relecture du carnet, sans fenêtre (refus `contact_export_empty` de Rust gardé) ; fenêtre du format (vCard 4.0 par défaut, format repris la fois suivante), titre, filtre et nom de base du fichier proposé tirés des catalogues (`contacts_export_pick_title`, `contacts_export_filter_*`, `contacts_export_file_name`), enregistrement annulé = fenêtre gardée, erreur gardée pour réessayer, message du nombre exporté | `app/src/lib/contact-export.svelte.ts`, `ContactExportDialog.svelte`, `visible-actions.ts` (`contactsHeaderActions`, `contactBulkActions`) |
| Interface : « Importer… » dans l'en-tête de la vue (repli dans « Plus… ») et dans le carnet vide ; aperçu (fichier, format, ajoutés, complétés, doublons, rejetés et leur raison, noms retirés), choix du sort des doublons proposé seulement s'il y en a, import impossible sans rien à écrire, erreur gardée pour réessayer | `app/src/lib/contact-import.svelte.ts`, `ContactImportDialog.svelte`, `ContactList.svelte`, `visible-actions.ts` (`contactsHeaderActions`) |
| Doublons (`find_duplicates`) : même nom (`name_key` : nom affiché sans accents (`without_accents` : NFD par le port `TextNormalizer`, diacritiques combinants U+0300 à U+036F retirés, autres marques combinantes gardées, NFC ensuite), minuscules, mots triés ; fiche sans nom ou nom imitant une adresse écartés, imitation jugée sur le nom sans accents : plus stricte qu'à la saisie de la fiche et à l'affichage d'un expéditeur (`imitates_address` sur le texte brut), où « support (àt) banque.fr » reste admis, écart consigné, risque faible), même numéro (`phone_key`, `MIN_DUPLICATE_PHONE_DIGITS` = 6 chiffres) ou même boîte Gmail (`gmail_key` : `gmail.com` et `googlemail.com` seulement, points de la partie locale ignorés, domaine ramené à `gmail.com` ; `SameGmailAddress`), groupes par transitivité (union-find) après retrait des liens des paires écartées (parcours en largeur des fiches de même clé, coût proportionnel aux fiches et aux paires écartées de la clé), raisons tirées des liens restants ; fiche proposée = la plus complète (`completeness`), puis favorite, puis la plus ancienne, et proposée d'office (`suggest_keep`) seulement si elle-même est liée à un homonyme exact du groupe, hors paires écartées (nom en NFC, minuscules, mots triés, accents compris ; rapproché par le seul téléphone, la boîte Gmail ou un nom aux accents près, « й » et « и » n'étant pas la même lettre : une fiche importée hostile très remplie ne doit pas être gardée sans choix) ; groupes dans l'ordre du nom de leur première fiche ; au plus `MAX_DUPLICATE_GROUPS` (500) groupes de `MAX_DUPLICATE_GROUP_SIZE` (20) fiches, les plus complètes, groupe signalé tronqué | `crates/domain/src/contact_duplicates.rs` |
| Fusion (`merge_contacts`) : champs vides de la fiche gardée complétés dans l'ordre, rien d'écrasé ; adresses réunies (préférée de la fiche gardée), téléphones réunis au chiffre près, notes distinctes bout à bout, favori si l'une l'est ; bornes d'une fiche revérifiées (`ContactDraft::new`) ; demande revalidée (`MergeSelection` : identifiants valides, 1 à `MAX_MERGED_CONTACTS` fiches absorbées distinctes, sans la fiche gardée) | `crates/domain/src/contact_duplicates.rs` |
| Fusion en une transaction (`ContactBook::merge`) : fiches relues et comparées à celles qui ont servi au calcul (changée entre-temps : `Conflict`, rien n'est écrit), fiche gardée réécrite, listes de diffusion reportées (à la place de la fiche absorbée, sans doublon de membre), fiches absorbées supprimées ; fiche inconnue ou adresse d'un contact étranger à la fusion : rien n'est écrit | `crates/adapters/sqlite/src/contacts.rs`, `crates/test-support/src/contact_lists_contracts.rs` (`contact_merge_contract`) |
| Groupe passé (`Dismissal` : identifiants valides, 2 à `MAX_DUPLICATE_GROUP_SIZE` fiches distinctes, toutes leurs paires `DismissedPair`) retenu par le port `DuplicateDismissals` (paire d'une fiche inconnue ignorée, paire retenue de nouveau la plus récente, `MAX_DISMISSED_PAIRS` = 10 000 au plus, les plus anciens groupes oubliés chacun en entier), oublié quand une fiche change ou disparaît (déclencheur et cascade SQL, faux en mémoire à chaque écriture) ; contrats `duplicate_dismissals_contract` et `duplicate_dismissals_bound_contract` (faux et SQLite) | `crates/domain/src/contact_duplicates.rs`, `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/contact_dismissals.rs`, `0022_contact_dismissals.sql`, `crates/test-support/src/contact_dismissals_contracts.rs` |
| Cas d'usage `FindDuplicates` (carnet lu d'un bloc, au-delà de `MAX_DUPLICATE_SCAN` = 25 000 refusé, paires écartées lues), `DismissDuplicates` (groupe passé retenu), `PreviewMerge` (fusion calculée sans écriture) et `MergeContacts` (fiches relues, fusion recalculée par le domaine) ; commandes IPC `find_contact_duplicates` (fiches réduites aux champs affichés, sans les notes, `suggest_keep`), `dismiss_contact_duplicates` (identifiants revalidés par `Dismissal`, refus : `invalid_input` sur `contact`), `preview_contact_merge` (nom et adresse préférée gardés), `merge_contacts` (l'interface ne désigne que des identifiants) ; codes `contact_duplicates_too_many`, `contact_merge_too_large`, `contact_merge_conflict`, `contact_not_found` | `crates/application/src/contact_duplicates.rs`, `app/src-tauri/src/contact_duplicates.rs`, `app/src-tauri/src/ipc.rs` |
| Interface : « Rechercher les doublons… » toujours dans « Plus… » de l'en-tête de la vue ; fenêtre « Doublons possibles », un groupe à la fois (« Groupe n sur N », raisons), fiche gardée choisie (cochée d'office seulement si Rust la propose ; sinon invitation à choisir, « Fusionner » indisponible), fiches à réunir cochées, aperçu « Après la fusion » (nom, adresse préférée) redemandé à chaque changement, réponse périmée ignorée, « Fusionner » (au moins deux fiches et un aperçu valide), groupe tronqué signalé, « Passer » (groupe retenu par Rust avant de présenter le suivant, sauf un groupe tronqué, qui le dit ; échec : message, groupe gardé), erreur gardée pour réessayer, message du nombre de groupes fusionnés | `app/src/lib/contact-duplicates.svelte.ts`, `ContactDuplicatesDialog.svelte`, `visible-actions.ts` (`contactsHeaderActions`) |
| Photos de contact, règles (`contact_photo`) : photo intégrée seulement (`PHOTO` vCard en base64 ou URI `data:` ; une `PHOTO` par adresse est ignorée, aucune requête réseau), `MAX_PHOTO_BYTES` (1 Mio), PNG, JPEG ou WebP reconnus à leur signature (`PhotoFormat::sniff`), type annoncé identique s'il y en a un (`check_embedded` : `Empty`, `TooLarge`, `Unsupported`, `Mismatch`) ; dimensions contrôlées avant décodage des pixels (`check_dimensions` : `MAX_PHOTO_SOURCE_SIDE` 8 192 px, `MAX_PHOTO_SOURCE_PIXELS` 4 096²) ; vignette d'au plus `PHOTO_SIDE` (256 px), proportions gardées, jamais agrandie (`thumbnail_size`) ; JPEG qualité `PHOTO_JPEG_QUALITY`, transparence sur `PHOTO_BACKGROUND` | `crates/domain/src/contact_photo.rs` |
| Plan des photos (`plan_import_with_photos`) : une photo par nouvelle fiche (première fiche du fichier versée en elle qui en porte une) ; contact du carnet complété seulement s'il n'a pas de photo, même si la fiche n'apporte que sa photo ; fiche ignorée ou rejetée : photo ignorée ; photo refusée écartée, fiche importée sans elle ; au plus `MAX_IMPORT_PHOTOS` (2 000) photos placées | `crates/domain/src/contact_import.rs` |
| Lecture de la photo d'une carte (`contacts-io`, `embedded_photo`) : première `PHOTO` intégrée d'une carte de contact (pas d'une liste ni d'une carte imbriquée), type annoncé (`TYPE`, type du `data:`) rendu brut au domaine, contenu illisible rendu vide (refusé), `VALUE=uri`/`url` ou adresse ignorés ; écriture : `PHOTO:data:image/jpeg;base64,…` (4.0), `PHOTO;ENCODING=b;TYPE=JPEG:…` (3.0), photo réencodée seulement, ni CSV ni LDIF (`ExportFormat::keeps_photos`) | `crates/adapters/contacts-io/src/vcard.rs`, `encode/vcard.rs`, `crates/domain/src/contact_export.rs` |
| Réencodage (port `PhotoCodec`, `ImagePhotos`) : crate `image` réduite à PNG, JPEG, WebP ; décodeur du seul format reconnu (`ImageReader::with_format`, jamais deviné) ; `dimensions` lit l'en-tête seul (budget de l'import) ; `Limits` (côtés, mémoire allouée) puis `check_dimensions` sur l'en-tête avant les pixels ; orientation EXIF appliquée aux pixels ; seuls les pixels réencodés en JPEG sont gardés (métadonnées EXIF, XMP, ICC, commentaires et octets ajoutés après l'image disparaissent) ; refus : `Refused(Dimensions)` ou `Undecodable` | `crates/adapters/contacts-io/src/photo.rs` |
| Magasin des photos (port `ContactPhotoStore`, `FsContactPhotoStore`) : `contact-photos/<aa>/<empreinte>.jpg`, empreinte SHA-256 du contenu (idempotent), écriture atomique, lecture bornée à `MAX_PHOTO_BYTES` et empreinte revérifiée (fichier altéré : erreur), ménage (`retain`) des seuls fichiers `<empreinte>.jpg` ordinaires absents de la liste gardée et plus vieux que l'âge demandé, sans suivre de lien (répartiteur ou fichier) ; photo déjà présente réhorodatée | `crates/adapters/blobs/src/photos.rs` |
| Photo d'un contact en base (`contacts.photo`, migration 27) : écrite par `ContactBook::import` dans sa transaction (`PlacedPhoto` : fiche créée ou contact complété), gardée par `update`, par `merge` celle de la fiche gardée sinon d'une fiche absorbée (`merged_photo`), comparée avec la fiche par l'import et la fusion (`Conflict`), valeur invalide lue comme absente ; `ContactDirectory::photo_ids` | `crates/adapters/sqlite/src/contacts.rs`, `crates/domain/src/contacts.rs` (`Contact::photo`) |
| Cas d'usage : import (en-tête lu d'abord, pixels décomptés du budget `DecodeBudget`, `MAX_IMPORT_PHOTO_PIXELS` = 500 Mpx pour tout l'import ; photo de chaque placement réencodée hors des fils asynchrones, une fois par fiche quel que soit le nombre de tentatives, enregistrée puis donnée dans la transaction ; réencodage refusé, budget atteint ou décodeur qui panique : photo écartée, pas l'import ; contact complété par sa seule photo écartée : plus complété), `PrepareContactExport` (photo relue au magasin pour les vCard, absente, illisible ou pas un JPEG (`is_kept_photo`) : omise ; au-delà de `MAX_EXPORT_PHOTO_BYTES` (10 Mio, `PhotoBudget`) les photos suivantes sont omises), `ReadContactPhoto`, `SweepContactPhotos` (au démarrage, après `delete_contacts` et `merge_contacts`, jamais pendant un import de l'instance : `ContactImports::photo_writes` ; `PHOTO_SWEEP_MIN_AGE` pour les autres instances) | `crates/application/src/contact_import.rs`, `contact_export.rs`, `contact_photos.rs`, `app/src-tauri/src/state.rs` (`sweep_contact_photos`) |
| Affichage : protocole `contact-photo://localhost/<contact>` en lecture seule (`GET`, fenêtre principale, `Origin` et `Referer` absents ou de l'interface seulement (un document `mailview://` est refusé ; CSP du rendu sans `contact-photo`, testé), identifiant strict, JPEG vérifié à la signature (`is_kept_photo`), `accepted_type`, `nosniff`, CSP `default-src 'none'; sandbox`), `img-src` de la fenêtre limitée à `'self' data: contact-photo: http://contact-photo.localhost` ; `ContactDto.photo` ; fiche : photo ronde, initiale sans photo ou si elle ne se charge pas | `app/src-tauri/src/protocols.rs`, `app/src-tauri/tauri.conf.json`, `app/src/components/ContactCard.svelte`, `app/src/lib/contact-photo.ts` |
| Photos et synchronisation CardDAV : `PHOTO` d'une fiche du serveur ignorée (`remote_draft` ne lit que la fiche, aucune photo stockée ni décodée) ; photo locale gardée par une mise à jour venue du serveur (`ContactBook::import` sans placement : colonne inchangée) et jamais envoyée (fiche écrite par `export_card`, sans photo ; `merge_card` garde la `PHOTO` distante) ; modifier la photo ne date pas la fiche (`contacts_modified_on_update` ignore la colonne) ; contacts tirés du serveur couverts par le ménage (`photo_ids` lit tout le carnet), relancé après une synchronisation qui a écrit ici (`sync_now`) | `crates/application/src/carddav.rs`, `app/src-tauri/src/carddav.rs`, `crates/application/src/carddav/tests.rs` (`a_photo_from_the_server_is_ignored_and_ours_is_kept`, `a_contact_photo_never_leaves_for_the_server`), `contact_photo_contract` |

### Clés des messages

`contacts_*`, `contact_*`, `delete_contacts_*`, `err_contact_*`,
`field_contact*`, `field_given_name`, `field_family_name`,
`field_nickname`, `field_organization`, `field_notes`, `sidebar_contacts`,
`key_delete`, `cmd_person_*`, `person_menu`, `person_in_contacts`,
`conversation_to_label`, `conversation_message_toggle`,
`compose_suggestions`, `compose_suggestion_contact`, `compose_suggestion_list`,
`compose_list_option`, `lists_*`, `list_*`, `add_to_list_*`,
`delete_list_*`, `err_contact_list_*`, `field_contact_list`,
`field_list_name`, `field_list_description`, `contacts_filter_lists`,
`contacts_import_*`, `contacts_header_actions`, `cmd_contacts_import*`,
`err_contact_import_*`, `contacts_export_*`, `cmd_contacts_export*`,
`err_contact_export_*`, `contacts_duplicates_*`,
`cmd_contacts_find_duplicates*`, `err_contact_duplicates_*`,
`err_contact_merge_*`.

### Commandes

`contacts.open`, `contacts.new`, `contacts.edit`, `contacts.write`,
`contacts.favorite`, `contacts.delete`, `contacts.clear-selection`,
`contacts.add-person`, `contacts.show-person`, `contacts.add-to-list`,
`lists.new`, `lists.edit`, `lists.write`, `lists.delete`, `contacts.import`,
`contacts.export`, `contacts.export-selected`, `contacts.find-duplicates`.

### Vérifications et compléments

- Contrats du carnet joués contre le faux et SQLite
  (`crates/test-support/src/contacts_contracts.rs`), dont la recherche sur
  chaque nom et toutes les adresses d'une fiche, et l'import tout ou rien.
- Contrats de la normalisation NFC et de la lecture des fichiers joués
  contre les faux et `contacts-io`
  (`crates/test-support/src/contact_import_contracts.rs`) ; jeux d'essai
  des exports Gmail (CSV, vCard), Outlook (CSV anglais et français, vCard
  2.1 en Windows-1252), Apple (vCard 3.0) et Thunderbird (CSV, LDIF)
  (`crates/adapters/contacts-io/tests/`) ; propriétés (proptest) et cible
  de fuzzing `contact_import` (lecture puis plan).
- Contrats des photos joués contre les faux et les adaptateurs
  (`crates/test-support/src/contact_photo_contracts.rs` :
  `photo_codec_contract` contre `ImagePhotos`, `contact_photo_store_contract`
  contre `FsContactPhotoStore` ; `contact_photo_contract` du carnet contre
  le faux et SQLite) ; photos piégées (EXIF avec lieu, HTML ou SVG collé
  après l'image, en-tête annonçant des dimensions démesurées, contenu tronqué
  ou d'un autre format) dans `crates/adapters/contacts-io/src/photo/tests.rs` ;
  spec e2e `contacts-photo` (import d'une vCard avec photo, fiche avec photo
  et repli sur l'initiale).
- Contrat de l'écriture des fichiers joué contre le faux et `contacts-io`
  (`contact_encoding_contract` : relu à l'identique dans chaque format,
  photo comprise pour les vCard,
  trop de fiches ou fichier trop gros refusés) ; aller-retour export puis
  import dans un carnet vide par format, favori gardé en vCard et en CSV
  Google mais pas en LDIF, sans autre trace dans la fiche, propriétés
  (relecture à l'identique, réexport stable d'un carnet valide, une
  adresse n'appartenant qu'à un contact) dans
  `crates/adapters/contacts-io/tests/roundtrip.rs` ; cible de fuzzing
  `contact_export` (fichier quelconque lu, fiches validées, exportées et
  relues à l'identique).
- Scénario de bout en bout des doublons
  (`app/e2e/specs/contacts-duplicates.e2e.mjs`) : deux homonymes (prénom
  et nom inversés) et un contact au même téléphone, « Rechercher les
  doublons… » dans « Plus… », fiche la plus complète gardée, fiche
  décochée laissée de côté, fusion, puis nouvelle recherche ; groupe
  passé absent de la recherche suivante, de retour après la modification
  d'une de ses fiches ; groupe Gmail (points, `googlemail.com`) proposé ;
  groupe rapproché par le seul téléphone sans fiche gardée d'office.
- Scénario de bout en bout de l'export
  (`app/e2e/specs/contacts-export.e2e.mjs`) : tout le carnet en vCard 4.0
  depuis l'en-tête, contact coché en CSV depuis la barre de sélection,
  fichier écrit vérifié (CRLF, 75 octets, BOM, colonne `Labels` à
  `* myContacts`, « +33 » neutralisé), puis réimport qui redonne les
  mêmes contacts ; carnet vidé : « Exporter… » de l'en-tête désactivé,
  infobulle explicative.
- Scénario de bout en bout de l'import (`app/e2e/specs/contacts-import.e2e.mjs`) :
  `.vcf` puis CSV Gmail choisis dans le sélecteur natif, doublons
  reconnus, fiche sans adresse rejetée avec sa raison.
- Charges d'injection SQL dans tous les champs d'une fiche, comme filtre
  et comme saisie d'un destinataire, et dans un fichier importé (export
  Thunderbird ; export Google dont les étiquettes d'adresse et de
  téléphone portent une charge, avec des adresses dont la partie locale
  contient `'` ; vCard dont les listes de diffusion portent une charge
  dans leur nom, leur description et l'identifiant de leurs membres),
  relu, importé puis complété, listes exportées en vCard et LDIF puis
  relues (`crates/application/tests/hostile_message_sql.rs`).
- Commandes IPC sur l'application factice : aller-retour complet et
  entrées refusées (`app/src-tauri/src/command_tests.rs`).
- Scénario de bout en bout à la souris (`app/e2e/specs/contacts.e2e.mjs`),
  dont le nom du carnet dans la liste et le message, un nom d'en-tête qui
  imite une adresse, « Voir le contact », « Ajouter au carnet
  d'adresses » et les suggestions de destinataires (contact d'abord, une
  fois par adresse, destinataire collé imitant une adresse).
- Contrat des listes de diffusion joué contre le faux et SQLite
  (`crates/test-support/src/contact_lists_contracts.rs`) : nom unique sans
  la casse, membres inconnus refusés, contact supprimé retiré de ses
  listes, pagination ; liste corrompue écartée seule, injectée en SQL côté
  SQLite, et son nom réutilisable à la création comme au renommage
  (`corrupted_list_contract`) ; schéma
  (`crates/adapters/sqlite/src/contact_lists.rs`).
- Scénario de bout en bout des listes (`app/e2e/specs/contact-lists.e2e.mjs`) :
  création à la souris, nom en double refusé, « Ajouter à une liste… »,
  « Écrire à la liste », liste proposée à la saisie, dépliée en Cci et
  envoyée vers Mailpit (membres en copie cachée seulement), suppression.
- Scénario de bout en bout de la limite de destinataires
  (`app/e2e/specs/recipient-limit.e2e.mjs`) : deux listes de 60 membres ;
  la seconde, qui ferait 120 destinataires, n'est pas insérée et
  l'avertissement s'affiche dès son choix ; retirer une puce l'efface.
- Nom des correspondants sur l'application factice : liste, conversation,
  recherche (`command_tests.rs`, `senders_in_the_book_are_named_from_their_card`).

## Synchronisation du carnet avec un serveur de contacts (CardDAV)

Fiche : [synchronisation-carnet.md](../fonctionnel/synchronisation-carnet.md).
Décision : ADR-014 (à valider).

### Règles et code

| Règle | Où |
|---|---|
| Adresse HTTPS seulement, sans identifiants, requête ni fragment, chemin ASCII sans `.` ni `..` ; nom de domaine seul accepté (`DavUrl::parse`) | `crates/domain/src/carddav.rs` |
| Ressource citée par le serveur suivie sur la même origine seulement (`DavUrl::join`) ; découverte : adresse bien connue depuis la racine, puis la racine (`discovery_candidates`) ; redirection sur la même origine, 3 au plus (`redirect_target`) | `carddav.rs` |
| Identifiant utilisable en HTTP Basic (`DavUsername`), mot de passe non vide et borné (`validate_password`), carnet sur le serveur du compte (`CardDavAccount::new`), nom de carnet nettoyé et borné (`AddressBook::new`) | `carddav.rs` |
| La dernière modification gagne (`newest_side`) : `REV` absent vaut maintenant, date future ramenée à maintenant, égalité au serveur ; `REV` lu dans ses formes courantes (`parse_rev`) | `carddav.rs` |
| Fiche poussée : seules les propriétés connues du carnet (et leur groupe) remplacées dans la fiche du serveur (`managed` : noms, `ORG`, `TITLE`, `EMAIL`, `TEL`, `ADR`, `NOTE`, et `BDAY` ou `URL` que le carnet sait lire ; un anniversaire en texte ou un lien refusé gardé tel quel), `REV` à jour (`merge_card`) ; fiche créée avec UID et `REV` (`new_card`, `new_card_href`) ; fiche distante revalidée comme une fiche importée (`remote_draft`) | `carddav.rs` |
| Plan de synchronisation (`plan_sync`, `hrefs_to_fetch`) : reprises, envois, suppressions, conflits, rapprochement à la première synchronisation, favori gardé, fiches laissées de côté | `carddav.rs` |
| Application du plan : suppressions ici d'abord, écritures conditionnelles, fiche changée entre-temps remise à plus tard, bilan ou échec enregistré | `crates/application/src/carddav.rs` |
| Client CardDAV : HTTPS sans exception de certificat, HTTP Basic, réponses bornées, DTD refusée | `crates/adapters/webdav/src/` |
| Dates de modification et de suppression posées par déclencheurs (migration 24) ; compte, ressources connues, dernière synchronisation | `crates/adapters/sqlite/src/carddav.rs`, `migrations/0024_carddav.sql` |
| Carnet relié choisi parmi ceux de la dernière recherche seulement ; une synchronisation à la fois ; synchronisation au lancement | `app/src-tauri/src/carddav.rs`, `lib.rs` |

### Clés des messages

`carddav_*`, `cmd_contacts_carddav*`, `err_carddav_*`, `field_password`,
`field_carddav_server`, `field_carddav_book`.

### Commandes

`contacts.carddav`.

### Vérifications et compléments

- Règles du domaine : `crates/domain/src/carddav/tests.rs` (adresses,
  même origine, dates, fusion des fiches, plan dans chaque cas).
- Contrat du client (`carddav_client_contract`) joué contre le faux client
  et contre l'adaptateur réel branché sur le faux serveur CardDAV en HTTPS
  (`crates/test-support/src/carddav_server.rs`,
  `crates/adapters/webdav/tests/fake_server.rs`) ; serveur hostile :
  certificat d'une autorité inconnue, redirection et fiches hors du
  serveur, réponses trop grosses, trop de fiches, entité externe.
- Contrat de l'état de synchronisation (`carddav_store_contract`) joué
  contre le faux et SQLite ; montée vers la version 24.
- Cas d'usage sur faux (`crates/application/src/carddav/tests.rs`) et de
  bout en bout sur SQLite, client HTTPS et faux serveur
  (`crates/application/tests/carddav_end_to_end.rs`) : deux
  synchronisations de suite n'écrivent rien la seconde fois.
- Scénario de bout en bout (`app/e2e/specs/carddav.e2e.mjs`) contre le faux
  serveur CardDAV du réseau de test (`app/e2e/carddav.mjs`, certificat
  d'une autorité de test limitée à son nom) : mot de passe refusé, carnet
  trouvé depuis le nom du serveur, fiche reçue, contact envoyé,
  anniversaire d'une fiche du serveur gardé, déconnexion.

## Agenda : vues semaine et jour, navigation, mini-calendrier

Fiche : [agenda.md](../fonctionnel/agenda.md). Décision : ADR-018.

### Règles et code

| Règle | Où |
|---|---|
| Période affichée : jours entiers de minuit à minuit dans le fuseau de l'utilisateur, au moins un jour, au plus `MAX_EXPANSION_DAYS` ; minuit dans un trou suit RFC 5545 (§ 3.3.5) ; fuseau inconnu ou date hors bornes refusés (`PeriodError`) | `crates/domain/src/calendar/period.rs` (`local_days`) |
| Occurrences de la période des agendas affichés, bornées par série et signalées (`truncated`), objets impossibles à développer à part (`failed`) | `crates/application/src/calendar.rs` (`ReadPeriod`) |
| Agendas principaux créés d'office (cet ordinateur, chaque compte), nommés par l'interface dans sa langue, au démarrage et après l'ajout d'un compte ; sans effet s'ils existent | `crates/application/src/calendar.rs` (`EnsurePrimaryCalendars`), `app/src/lib/app.svelte.ts` (`ensurePrimaryCalendars`), `App.svelte` |
| Commandes : dates (`Date::new`), fuseau IANA (`TimeZoneId::new`, puis `local_days`) et noms (`CalendarName::new`) revalidés ; heures rendues en heures murales du fuseau demandé (`JiffTimeZones::to_local`) ; refus en `invalid_input` sur `period`, `time_zone` ou `calendar_name` | `app/src-tauri/src/calendar.rs` (`list_calendars`, `ensure_primary_calendars`, `read_calendar_period`) |
| Fuseau de l'utilisateur : celui du système, lu par la webview (`Intl.DateTimeFormat().resolvedOptions().timeZone`) et revalidé en Rust | `app/src/lib/calendar-format.ts` (`systemTimeZone`) |
| Vues extensibles (`CALENDAR_VIEWS` : jours affichés, pas de navigation) ; semaine au premier jour de la langue (`firstDayOfWeek`) ; une réponse dépassée est ignorée | `app/src/lib/calendar.svelte.ts`, `app/src/lib/calendar-dates.ts` |
| Chevauchements : un groupe d'événements qui se recoupent se partage la largeur, première colonne libre, extension sur les colonnes libres, durée minimale `MIN_EVENT_MINUTES` ; tâche à heure fixe placée avec les événements de son jour comme un événement de `TASK_MINUTES` (`layoutDay`) ; découpage aux minuits ; bandeau pour la journée entière et les événements d'au moins 24 h, barres sur des lignes distinctes | `app/src/lib/calendar-layout.ts` |
| Heures au format de la langue (12 ou 24 h, `Intl`), titre de la période | `app/src/lib/calendar-format.ts` |
| Bascule Courrier / Agenda, barre de l'agenda | `app/src/lib/visible-actions.ts` (`viewSwitchActions`, `calendarToolbar`), `Sidebar.svelte`, `CalendarView.svelte`, `MiniCalendar.svelte`, `CalendarList.svelte` |

### Clés des messages

`sidebar_mail`, `sidebar_calendar`, `sidebar_switch`, `calendar_*`, `cmd_mail*`, `cmd_calendar*`, `group_calendar`, `field_calendar`, `field_calendar_name`, `field_period`, `field_time_zone`, `key_left`, `key_right`.

### Commandes

`mail.open`, `calendar.open`, `calendar.today`, `calendar.previous`, `calendar.next`, `calendar.day`, `calendar.week`.

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/period.rs` (semaine, jour, période
  vide, trop longue, fuseau inconnu, hors bornes).
- Commandes contre SQLite réel (`app/src-tauri/src/calendar/tests.rs`) :
  agendas principaux créés une fois, noms revalidés, semaine lue à Paris
  puis à New York, journée entière, occurrence d'une série avec son
  `RECURRENCE-ID`, entrées refusées.
- Interface : `calendar-dates.test.ts`, `calendar-layout.test.ts`,
  `calendar.test.ts`, `app-calendar.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` ; captures
  `calendar-week` et `calendar-day`.

## Agenda : vues mois et planning, vue retenue

Fiche : [agenda.md](../fonctionnel/agenda.md). Décision : ADR-018.

### Règles et code

| Règle | Où |
|---|---|
| Planning par pages : fenêtres successives de `PLANNING_WINDOW_DAYS` jours ; une occurrence appartient à la fenêtre où elle commence (la première fenêtre de la première page prend aussi celles déjà commencées) ; ordre par `OccurrenceKey` (début, fin, agenda, `UID`, date dans la série) ; curseur = fenêtre + dernière clé rendue ; page de 1 à `MAX_PLANNING_PAGE` ; au plus `PLANNING_SCAN_DAYS` jours parcourus par page, une page vide sur toute cette durée termine le planning | `crates/domain/src/calendar/planning.rs` (`PlanningScan`, `PlanningCursor`, `PlanningPageSize`) |
| Curseur rendu tel quel à l'interface et revalidé (longueur, date, instants, agenda, `UID`) ; refus en `invalid_input` sur `cursor` | `crates/domain/src/calendar/planning.rs` (`PlanningCursor::parse`), `app/src-tauri/src/calendar.rs` (`read_calendar_planning`) |
| Lecture d'une page : chaque fenêtre lue comme une période (`ReadPeriod`, mêmes bornes), objet en échec signalé une fois | `crates/application/src/calendar.rs` (`ReadPlanning`) |
| Vue mois : six semaines complètes ; barres pour la journée entière et les événements d'au moins 24 h, puis les autres par heure de début ; première ligne libre sur tous les jours ; un jour qui déborde réserve sa dernière ligne à « +N autres », qui compte ses événements cachés | `app/src/lib/calendar-month.ts` (`monthWeekLayout`), `CalendarMonth.svelte` |
| Planning groupé par jour de début, un événement déjà commencé au premier jour ; suite au défilement ou par « Afficher la suite » | `app/src/lib/calendar-planning.ts` (`planningDays`), `app/src/lib/calendar.svelte.ts` (`loadMore`), `CalendarPlanning.svelte` |
| Vue retenue d'un lancement à l'autre dans le stockage local de la webview (préférence d'affichage, sans décision de sécurité) ; valeur inconnue ou stockage indisponible : la semaine | `app/src/lib/calendar.svelte.ts` (`CALENDAR_VIEW_KEY`) |
| Barre : précédent et suivant selon la vue (mois : un mois ; planning : une semaine), choix Jour, Semaine, Mois, Planning | `app/src/lib/visible-actions.ts` (`calendarToolbar`), `CalendarView.svelte` |

### Clés des messages

`calendar_previous_month`, `calendar_next_month`, `calendar_view_month`, `calendar_view_agenda`, `calendar_open_day`, `calendar_more`, `calendar_more_label`, `calendar_planning*`, `calendar_loading`, `cmd_calendar_month*`, `cmd_calendar_agenda*`.

### Commandes

`calendar.month` (`3`), `calendar.agenda` (`4`).

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/planning/tests.rs` (ordre des
  clés, curseur relu et curseurs modifiés refusés, pages successives sans
  perte ni doublon, reprise dans la fenêtre de la dernière occurrence,
  fin après un an sans rien, fin des dates).
- Cas d'usage : `crates/application/src/calendar/tests.rs`
  (`read_planning_*`).
- Commande contre SQLite réel (`app/src-tauri/src/calendar/tests.rs`) :
  planning page par page, entrées refusées, planning vide.
- Interface : `calendar-month.test.ts`, `calendar-planning.test.ts`,
  `calendar-views.test.ts`, `app-calendar.test.ts`,
  `visible-actions.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` ; captures
  `calendar-month` et `calendar-agenda`.


## Agenda : agendas par compte et sur cet ordinateur, en couleur

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Gérer ses agendas »).
Décision : ADR-018.

### Règles et code

| Règle | Où |
|---|---|
| Un nom d'agenda n'appartient qu'à un agenda de son propriétaire, à la casse près (comme les listes de diffusion) ; deux propriétaires peuvent avoir le même nom (les principaux des comptes portent tous « Agenda ») | `crates/domain/src/calendar/agenda.rs` (`check_name_free`, `CalendarError::NameTaken`) |
| Un agenda principal ne se supprime pas | `crates/domain/src/calendar/agenda.rs` (`StoredCalendar::can_be_deleted`), `crates/application/src/calendar.rs` (`ManageCalendar::delete`) ; le stockage le refuse aussi (`CalendarStoreError::PrimaryCalendar`) |
| Nouvel agenda : affiché, pas principal, compte propriétaire existant, nom libre | `crates/application/src/calendar.rs` (`CreateCalendar`) |
| Renommer (nom libre chez le propriétaire), couleur, afficher ou masquer, nombre d'événements avant suppression, suppression avec ses événements | `crates/application/src/calendar.rs` (`ManageCalendar`) |
| Commandes : nom (`CalendarName::new`), couleur (`LabelColor::parse`), agenda (`CalendarId::new`) et compte (`AccountId::new`) revalidés ; refus en `calendar_exists` (`calendar_name`), `calendar_primary` (`calendar`), `not_found` (`calendar`, `account`), `invalid_input` (`calendar_name`, `calendar_color`) | `app/src-tauri/src/calendar.rs` (`create_calendar`, `rename_calendar`, `set_calendar_color`, `set_calendar_visible`, `calendar_event_count`, `delete_calendar`) |
| Liste groupée par propriétaire (cet ordinateur, puis les comptes dans leur ordre), palette des couleurs (celles des agendas principaux), formulaire, comptage puis confirmation de suppression ; la liste et la période sont relues après chaque changement | `app/src/lib/calendar-manage.svelte.ts` (`groupCalendars`, `CALENDAR_COLORS`, `CalendarManager`) |
| Éléments visibles : case à la couleur de l'agenda, menu « ⋯ » (sans « Supprimer… » pour un principal), bouton « Nouvel agenda » | `app/src/lib/visible-actions.ts` (`calendarListActions`), `CalendarList.svelte`, `CalendarDialog.svelte`, `DeleteCalendarDialog.svelte`, `app/src/lib/app.svelte.ts` (`openCalendarForm`, `openCalendarDeletion`) |

### Clés des messages

`calendar_new`, `calendar_show`, `calendar_menu`, `calendar_rename`, `calendar_recolor`, `calendar_delete*`, `calendar_dialog_*`, `calendar_field_*`, `calendar_color_*`, `calendar_create`, `calendar_save`, `calendar_saving`, `calendar_deleting`, `calendar_counting`, `cmd_calendar_new*`, `err_calendar_exists`, `err_calendar_primary`, `field_calendar_color`.

### Commandes

`calendar.new`.

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/agenda.rs` (nom libre chez le
  propriétaire, à la casse près, renommage en soi-même).
- Cas d'usage contre les faux (`crates/application/src/calendar/tests.rs`) :
  création pour un compte ou cet ordinateur, nom pris, compte inconnu,
  renommage, couleur, affichage, comptage et suppression, principal
  épargné.
- Commandes contre SQLite réel (`app/src-tauri/src/calendar/tests.rs`) :
  création, renommage, couleur, masquage, entrées refusées, suppression
  avec le nombre d'événements, principal refusé.
- Interface : `calendar-manage.test.ts`, `CalendarList.test.ts`,
  `app-calendar.test.ts`, `visible-actions.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` (créer,
  masquer, renommer, supprimer) ; capture `calendar-new`.

## Agenda : importer un fichier iCalendar

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Importer un agenda »).
Décisions : ADR-018 ; flux de l'import d'un carnet (ADR-012).

### Règles et code

| Règle | Où |
|---|---|
| Fichier importable (`check_importable`) : au moins un objet (`NoEvents`), au plus `MAX_ICALENDAR_EVENTS` événements principaux et occurrences modifiées (`TooManyEvents`, revérifié quel que soit le décodeur), pas un message iTIP autre que `PUBLISH`, `REQUEST`, `ADD` (`NotAnAgenda`) | `crates/domain/src/calendar/import.rs` |
| Plan (`plan_calendar_import`) : objets comparés à ceux de même `UID` de l'agenda de destination, événement par événement (principal à principal, occurrence modifiée à celle de même `RECURRENCE-ID`) ; absent : ajouté ; même contenu (`same_content` : hors `DTSTAMP`, `LAST-MODIFIED`, `CREATED` (lignes repliées comprises, hors sous-composants) et marques du poste) : ignoré ; version plus ancienne (`Revision` : `SEQUENCE` puis `DTSTAMP`) : ignoré ; sinon pris, avec les marques du poste de l'événement remplacé (`Event::with_local_marks_of`) ; événements de l'agenda absents du fichier gardés ; objet fusionné invalide : objet du fichier en entier ; `UID` répété dans le fichier : ignoré ; aucune marque du poste posée par un fichier (`without_local_marks`) | `crates/domain/src/calendar/import.rs`, `crates/domain/src/calendar/event.rs` |
| Source de l'import (`ImportSource`) : quelle que soit la source, un objet de l'agenda reçu par invitation (un événement marqué `invitation`) n'est jamais remplacé, compté ignoré (`ImportSource::protects`) ; pièce jointe d'un mail (`MailAttachment`) : ne remplace qu'un objet sans organisateur ni participants dans l'agenda et dans le fichier, sur tous ses événements, principal et occurrences modifiées (`is_meeting`), tout autre `UID` connu compté ignoré, rappels de l'expéditeur retirés (`without_reminders`), ceux de l'utilisateur gardés pour un objet remplacé (`with_reminders_of`), comparaison faite après ce retrait ; fichier choisi : rappels du fichier gardés, réunion de l'utilisateur remplacée (sauvegarde réimportée) | `crates/domain/src/calendar/import.rs` |
| Bilan sans construire les objets (`count_calendar_import`) : mêmes chiffres que le plan (même parcours `walk`), objets de l'agenda passés par référence, titres d'au plus `MAX_UPDATED_TITLES` objets modifiés | `crates/domain/src/calendar/import.rs` |
| Écriture par lot (`CalendarStore::import_objects`) : tout ou rien dans une transaction (`UnknownCalendar`, `DuplicateUid`, `UnknownObject`) ; lecture par `UID` dans tous les agendas (`CalendarQuery::entries_with_uids` : identifiants et `UID` lus d'abord, contenu des seuls objets cherchés) ; suite `calendar_import_contract` jouée contre le faux et SQLite | `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/calendar.rs`, `crates/test-support/src/calendar_store_contracts.rs` |
| Cas d'usage, quel que soit l'origine des octets et le décodeur (entrée `DecodedCalendar`) : source (`CalendarImportOrigin` : fichier ou pièce jointe, traduite en `ImportSource`) ; aperçu chiffré pour chaque agenda et pour un nouvel agenda (`PreviewCalendarImport` : objets lus une fois, rangés par agenda, comptés sans copie, titres des objets modifiés) ; import (`ApplyCalendarImport`) dans un agenda existant ou un nouvel agenda (`CreateCalendar` : nom libre, compte existant), plan recalculé contre l'agenda relu, relu et recalculé si l'agenda change avant l'écriture (`plan_outdated`, au plus `MAX_CALENDAR_IMPORT_ATTEMPTS`), nouvel agenda retiré si l'import échoue | `crates/application/src/calendar/import.rs` |
| Tâches du fichier (`DecodedTasks`) : fichier de tâches seules importable (`check_file_importable`) ; plan par liste (`plan_task_import`, `count_task_import`) : tâche absente ajoutée ; même contenu (`same_task_content` : hors `DTSTAMP`, `LAST-MODIFIED`, `CREATED`) ou version plus ancienne (`task_revision` : `SEQUENCE` puis `DTSTAMP` lus au premier niveau des propriétés gardées, lignes repliées recollées, valeur illisible comptée zéro) : ignorée ; sinon remplacée ; `UID` répété ignoré ; d'une pièce jointe, aucune tâche connue remplacée et rappels de l'expéditeur retirés, ceux du modèle (rapportés à l'échéance ou à un instant fixé) comme ceux gardés opaques (`Task::without_reminders`), parente gardée seulement si elle est ajoutée par le même import, sinon premier niveau (`Task::without_parent`), nouvelle tâche dont l'`UID` est déjà cité comme parente dans la liste ignorée (`parents`, lus de `task_links` par le cas d'usage) ; fichier choisi : rappels et parentés du fichier gardés | `crates/domain/src/tasks/import.rs`, `crates/domain/src/calendar/import.rs` |
| Tâches lues par `UID` dans toutes les listes (`TaskQuery::tasks_with_uids`) ; écriture par lot (`TaskStore::import_tasks`) : tout ou rien (`UnknownList`, `UnknownTask`, `DuplicateUid`) ; suite `task_import_contract` jouée contre le faux et SQLite ; d'une pièce jointe, parentes citées par chaque liste lues de ses liens (`TaskQuery::task_links`) pour le plan ; aperçu par liste, la liste par défaut d'abord (`PreviewTaskImport`), import dans une liste existante, plan recalculé si la liste change (`ApplyTaskImport`, `task_plan_outdated`) | `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/tasks.rs`, `crates/test-support/src/tasks_contracts.rs`, `crates/application/src/tasks/import.rs` |
| Tâches d'un fichier dans l'IPC : aperçu avec une partie tâches (`CalendarImportPreviewDto.tasks`, `TaskImportPreviewDto` : lues, illisibles, bilan et nom de chaque liste, la liste par défaut d'abord), fichier de tâches seules accepté (`check_file_importable`, aucune lecture des agendas) ; `apply_calendar_import(token, destination?, task_list?)` : chacun exigé seulement si le fichier en porte (`invalid` `calendar` ou `task_list`, aperçu rendu), aucun agenda créé sans événement, liste revalidée (`TaskListId::new`), tâches écrites après les événements, `AppState::task_list_changed` après un import qui écrit des tâches ; bilan `CalendarImportOutcomeDto` (`calendar`, `task_list`, `tasks` optionnels) ; pièce jointe : même chemin (`preview_decoded`) | `app/src-tauri/src/calendar/import.rs`, `app/src-tauri/src/ipc.rs` |
| Interface : « Mes tâches » créée avant l'aperçu (`ensureDefaultTaskList`), proposée d'office ; « Mettre les tâches dans » et bilan des tâches dans la fenêtre d'import, agenda masqué pour un fichier sans événement ; import possible si l'agenda ou la liste reçoit quelque chose ; bilan combiné (`importNotice`) | `app/src/lib/calendar-import.svelte.ts`, `app/src/components/CalendarImportDialog.svelte`, `app/src/lib/task-files.ts` |
| Commandes IPC `preview_calendar_import` (sélecteur natif, fichier ordinaire lu en Rust, `MAX_ICALENDAR_BYTES` vérifié avant lecture et lecture bornée, `read_bounded_file` commun avec l'import d'un carnet ; décodage hors des fils asynchrones ; aperçu chiffré et jeton ; nom de fichier nettoyé), `apply_calendar_import` (destination revalidée par le domaine avant de consommer le jeton : `CalendarId::new`, `CalendarName::new`, `LabelColor::parse`, `AccountId::new` ; jeton à usage unique, rendu après un échec ; rappels replanifiés), `discard_calendar_import` ; `preview_decoded` pour toute autre source d'octets, source gardée avec le jeton jusqu'à l'import ; titres des objets modifiés nettoyés (`server_text`, `CalendarImportTargetDto.updated_titles`) ; créneau d'aperçu générique (`PendingImport<T>`) partagé avec l'import d'un carnet ; codes `calendar_import_too_large`, `calendar_import_too_many_events`, `calendar_import_unknown_format`, `calendar_import_read_failed`, `calendar_import_expired`, `calendar_import_no_events`, `calendar_import_not_an_agenda`, `calendar_import_conflict` | `app/src-tauri/src/calendar/import.rs`, `app/src-tauri/src/contact_import.rs`, `app/src-tauri/src/ipc.rs` |
| Interface : « Importer un agenda… » dans « Plus… » sous la liste des agendas (`calendarListActions().more`), commande `calendar.import` ; aperçu (fichier, nombre d'événements, agenda de destination ou nouvel agenda nommé d'après le fichier, ajoutés, mis à jour, laissés de côté, illisibles, titres des événements modifiés dans l'agenda choisi), import impossible sans rien à écrire ou sans nom, erreur gardée pour réessayer | `app/src/lib/calendar-import.svelte.ts`, `CalendarImportDialog.svelte`, `visible-actions.ts` (`calendarListActions`), `app/src/lib/app.svelte.ts` |

### Clés des messages

`calendar_import*`, `cmd_calendar_import*`, `err_calendar_import_*`.

### Commandes

`calendar.import`.

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/import/tests.rs` (ajoutés,
  ignorés, mis à jour, plus anciens, occurrences modifiées, marques du
  poste, fichier refusé ; invitation reçue jamais remplacée par un
  fichier ni une pièce jointe, objet avec organisateur ou participants
  (dans l'agenda ou le fichier, événement principal ou occurrence
  modifiée) protégé d'une pièce jointe, rappels de l'expéditeur écartés, comptage identique au
  plan, titres bornés).
- Exports réels de Google Agenda, Outlook (fuseau « Romance Standard
  Time »), Apple Calendrier et Thunderbird (`VTIMEZONE` embarqués, tâche
  ignorée) lus puis planifiés : `crates/adapters/calendar/tests/import_samples.rs`
  (`tests/fixtures/import/*.ics`).
- Écriture par lot : `calendar_import_contract` (faux et SQLite).
- Cas d'usage contre les faux : `crates/application/src/calendar/import/tests.rs`
  (aperçu par agenda, nouvel agenda, nom pris, agenda modifié pendant
  l'import, abandon, nouvel agenda retiré, pièce jointe sans effet sur
  une réunion de l'utilisateur ni sur un rendez-vous organisé par un
  tiers, billet sans organisateur mis à jour) ;
  `crates/application/src/tasks/import/tests.rs` (pièce jointe qui ne
  prend pas une sous-tâche de la liste).
- Tâches d'une pièce jointe : parentes hors du fichier retirées, tâche
  attendue comme parente ignorée, par le plan
  (`crates/domain/src/tasks/import/tests.rs`) et par le vrai décodeur
  (`crates/adapters/calendar/tests/tasks.rs`).
- Commandes : `app/src-tauri/src/calendar/import/tests.rs` (codes,
  destination revalidée, lecture bornée, jeton).
- Fuzzing : `fuzz/fuzz_targets/calendar_import.rs` (décodage puis plan,
  réimport sans ajout).
- Interface : `calendar-import.test.ts`, `app-calendar.test.ts`,
  `visible-actions.test.ts` ; scénario de bout en bout
  `app/e2e/specs/calendar-import.e2e.mjs`.

## Agenda : ajouter un fichier d'agenda joint à un mail

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Ajouter un fichier
d'agenda reçu par mail »).
Décisions : ADR-018 ; même aperçu et même confirmation que l'import d'un
fichier choisi.

### Règles et code

| Règle | Où |
|---|---|
| Pièce jointe d'agenda (`is_calendar_attachment`) : type `text/calendar` ou `application/ics`, ou nom en `.ics` quel que soit le type annoncé ; signalée par `AttachmentDto.calendar` pour les `MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE` premières seulement (`calendar_attachments_to_read`) | `crates/domain/src/calendar/attachment.rs`, `app/src-tauri/src/reading.rs` |
| Ce que propose le fichier (`attached_calendar`) : sans méthode ou `PUBLISH` seulement (une invitation garde sa carte), fichier importable (`check_importable`) ; un objet : l'événement qui le décrit (`main_event`), sinon leur nombre (série comptée une fois) | `crates/domain/src/calendar/attachment.rs` |
| Lecture hors des fils asynchrones, en temps borné (`CALENDAR_ATTACHMENT_READ_TIMEOUT`, attente de son tour comprise) ; illisible, démesuré ou trop long : rien n'est proposé ; lecteur partagé (`CalendarAttachmentReader`, dans `CalendarServices`) : une lecture à la fois (sémaphore rendu à la vraie fin de la lecture, même abandonnée : rien ne s'empile derrière une lecture bloquée), au plus `MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE` parties distinctes lues par message, comptées avant leur lecture dans un quota gardé à part du cache pour les `CALENDAR_ATTACHMENT_QUOTA_MESSAGES` derniers messages lus (une partie comptée se relit sans recompter), résultat gardé par message et partie (`CALENDAR_ATTACHMENT_CACHE`) et repris par l'aperçu d'import | `crates/application/src/calendar/attachment.rs`, `app/src-tauri/src/calendar.rs` |
| Commandes IPC `calendar_attachment` (aperçu court : titre, lieu, début dans le fuseau de l'utilisateur ou date d'une journée entière, nombre d'événements) et `preview_calendar_attachment_import` (aperçu d'import et jeton de `preview_decoded`, source `MailAttachment`, confirmé par `apply_calendar_import`) : message, chemin de partie et fuseau revalidés, partie lue en Rust par le message et son chemin (jamais d'octets ni de chemin de fichier venus de l'interface), au plus `MAX_ICALENDAR_BYTES` | `app/src-tauri/src/calendar/attachment.rs` |
| Interface : sur une pièce jointe téléchargée qui propose un ajout, aperçu court et bouton « Ajouter à l'agenda » (à côté d'« Ouvrir » et « Enregistrer… ») qui ouvre la fenêtre d'import ; rien à ajouter ou refus : un message ; un aperçu qui mettrait à jour des événements propose d'abord un nouvel agenda | `app/src/components/MessageBody.svelte`, `app/src/lib/calendar-attachment.ts`, `app/src/lib/calendar-import.svelte.ts` (`fromAttachment`), `app/src/lib/app.svelte.ts` (`addAttachmentToCalendar`) |

### Clés des messages

`message_add_to_calendar*`, `calendar_attachment_*`.

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/attachment/tests.rs` (types et
  noms, sans méthode, `PUBLISH` à un ou plusieurs événements, invitations
  écartées, fichier refusé).
- Cas d'usage : `crates/application/src/calendar/attachment/tests.rs`
  (lecture, invitation, contenu illisible, lecture trop longue, lecture
  bloquée sans lecture empilée, partie lue une fois, nombre de parties
  lues par message, quota gardé après éviction du cache, partie comptée
  relue, ouvertures simultanées, échec de lecture, mémoire bornée).
- Commandes contre SQLite réel : `app/src-tauri/src/calendar/attachment/tests.rs`
  (billet dans le fuseau de l'utilisateur, programme, journée entière,
  invitation, entrées revalidées, ajout puis doublon reconnu par `UID`,
  réunion de l'utilisateur ou d'un tiers intacte après un billet
  piégé) ;
  `app/src-tauri/src/reading.rs` (premiers fichiers d'agenda seulement).
- Message piégé : `crates/application/tests/hostile_message_sql.rs`
  (`trapped_calendar_attachment_cannot_alter_the_database` : `UID`, nom
  de fichier, titres, textes et propriétés `X-` porteurs de charges SQL,
  du mail synchronisé à l'import dans un nouvel agenda puis au réimport ;
  schéma inchangé, base intègre, agenda témoin intact).
- Interface : `calendar-attachment.test.ts`, `calendar-import.test.ts`,
  `app-calendar.test.ts` ; scénario de bout en bout
  `app/e2e/specs/calendar-attachment.e2e.mjs`.

## Agenda : créer, ouvrir, modifier, supprimer un événement

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Créer un événement »,
« Le dialogue d'un événement », « Ouvrir, modifier, supprimer un
événement »). Décision : ADR-018.

### Règles et code

| Règle | Où |
|---|---|
| Lien de visio (`CONFERENCE`, RFC 7986), adresse (`URL`) et disponibilité (`TRANSP`) d'un événement : bornés (`MAX_EVENT_LINK_CHARS`), sans caractère de contrôle ; `UID` désignant un événement revalidé (`check_uid`) | `crates/domain/src/calendar/event.rs` |
| Brouillon (`EventDraft`, `DraftTimes`) : titre et lieu sans blancs autour, description aux fins de ligne `\n`, lien de visio `http` ou `https` seulement (`ExternalLink`), journée entière du premier au dernier jour compris (`DTEND` exclu), fuseau `UTC` écrit en UTC ; création avec l'`UID` reçu et `SEQUENCE` 0 ; modification : même `UID`, `SEQUENCE` + 1, `URL` et propriétés inconnues gardées ; occurrence modifiée reçue sans sa série en lecture seule (`SeriesReadOnly`) ; heures présentées au dialogue (`draft_times` : UTC et flottant dans le fuseau de l'utilisateur, durée ramenée à une fin) | `crates/domain/src/calendar/edit.rs` |
| Cas d'usage : créer, lire (`editable`), modifier dans le même agenda ou vers un autre (créé d'abord, puis retiré), supprimer ; une série se modifie et se supprime en entier, une occurrence reçue sans sa série est refusée sans effet | `crates/application/src/calendar/events.rs` |
| `UID` d'un nouvel événement : 128 bits aléatoires du système (`getrandom`), tirés par la commande (le domaine ne tire pas d'aléa) | `app/src-tauri/src/calendar/events.rs` (`new_uid`) |
| Commandes : agenda, `UID`, dates (`Date::new`), heures (`Time::new`), fuseaux (`TimeZoneId::new`, fuseau de l'utilisateur connu) revalidés, puis le domaine ; refus en codes (`event_end_before_start`, `event_series_read_only`, `invalid_input` sur `event_*`, `time_zone`, `calendar` ; `not_found` sur `event` ou `calendar`) | `app/src-tauri/src/calendar/events.rs` (`create_calendar_event`, `get_calendar_event`, `update_calendar_event`, `delete_calendar_event`) |
| Lecture et écriture iCalendar de `CONFERENCE;VALUE=URI`, `URL`, `TRANSP` (le premier lien de visio ; les autres restent opaques ; `TRANSP` écrit pour « libre » seulement) ; stockage dans le JSON de l'événement, sans migration | `crates/adapters/calendar/src/codec.rs`, `convert.rs`, `crates/adapters/sqlite/src/calendar/record.rs` |
| Création rapide (créneau à la demi-heure, une heure, titre seul, Entrée), dialogue (durée gardée quand le début change, fuseau de fin distinct), fiche ouverte d'un clic sur un événement dans les quatre vues (texte échappé, lien ouvert par `open_external`), suppression confirmée, relecture de la grille après enregistrement | `app/src/lib/event-editor.svelte.ts`, `EventQuickDialog.svelte`, `EventDialog.svelte`, `EventDetailsDialog.svelte`, `CalendarView.svelte` (`onSlot`, `onAllDaySlot`, `onOpen`), `CalendarMonth.svelte`, `CalendarPlanning.svelte` (`onOpen`) |
| Bouton « Nouvel événement » à la place de « Nouveau message » | `app/src/lib/visible-actions.ts` (`calendarCreateAction`), `Sidebar.svelte` |

### Clés des messages

`event_*`, `cmd_calendar_new_event*`, `field_event*`, `err_event_end_before_start`, `err_event_series_read_only`.

### Commandes

`calendar.new-event` (`Maj+C`).

### Vérifications et compléments

- Domaine : `edit.rs` (création, journée entière, UTC et fuseaux
  différents, refus, `SEQUENCE`, occurrence seule en lecture seule, heures du
  dialogue, aller-retour), `event.rs` (`liens_controles`, `uid_designe`).
- Contrats : série riche avec lien de visio, adresse et « libre »
  (`calendar_store_contracts.rs`, faux et SQLite) ; aller-retour
  iCalendar (`crates/adapters/calendar/tests/contracts.rs`,
  `visio_adresse_et_disponibilite_lues_et_ecrites`).
- Cas d'usage : `crates/application/src/calendar/events/tests.rs`.
- Commandes contre SQLite réel (`app/src-tauri/src/calendar/events/tests.rs`) :
  créer, lire, déplacer vers un autre agenda, lire dans la période,
  supprimer ; entrées refusées ; occurrence seule en lecture seule.
- Interface : `event-editor.test.ts`, `app-calendar.test.ts`,
  `visible-actions.test.ts`, `errors.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` (dialogue,
  fiche, modification, suppression, création rapide) ; capture
  `calendar-event-dialog`.

## Agenda : rechercher un événement

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Rechercher un
événement »). Décisions : ADR-003, ADR-018.

### Règles et code

| Règle | Où |
|---|---|
| Requête : mots (en préfixe) et phrases entre guillemets, termes sans lettre ni chiffre ignorés, bornée comme celle du courrier (`MAX_QUERY_CHARS`, `MAX_CLAUSES`) ; les opérateurs du courrier ne sont que du texte | `crates/domain/src/calendar/search.rs` (`EventQuery`) |
| Ordre : à venir (en cours compris, `EventTiming`) par début croissant, puis passés par début décroissant, puis agenda et `UID` ; page de 1 à `MAX_EVENT_SEARCH_PAGE` ; curseur = instant de la première page + dernière clé rendue, revalidé ; au plus `MAX_EVENT_SEARCH_MATCHES` objets par recherche | `crates/domain/src/calendar/search.rs` (`EventSearchKey`, `EventSearchCursor`, `search_page`) |
| Une série, un résultat : sa première occurrence à venir, sinon sa dernière passée, cherchées par périodes de `EVENT_SEARCH_WINDOW_DAYS` jours, au plus `EVENT_SEARCH_WINDOWS` de chaque côté ; objet impossible à développer signalé à la première page seulement | `crates/domain/src/calendar/search.rs` (`upcoming_windows`, `past_windows`), `crates/application/src/calendar/search.rs` (`SearchEvents`) |
| Index plein texte des événements (titre, lieu, description), accents et casse indifférents, tenu à jour dans la transaction de chaque écriture ; termes jamais lus comme syntaxe FTS5 ; agendas affichés seulement ; recherche interrompue au-delà de `SEARCH_BUDGET` | `crates/adapters/sqlite/migrations/0031_agenda_search.sql`, `crates/adapters/sqlite/src/calendar/search.rs` (port `CalendarSearchIndex`) |
| Commande : requête (`EventQuery::parse`), fuseau (`TimeZoneId::new`, fuseau connu) et curseur (`EventSearchCursor::parse`) revalidés ; refus en `invalid_input` sur `query`, `time_zone` ou `cursor` | `app/src-tauri/src/calendar/search.rs` (`search_calendar_events`) |
| Champ toujours visible dans la barre de l'agenda ; « / » cherche dans la vue affichée (agenda ou courrier) ; résultats à la place de la vue, « à venir » puis « passés », couleur et nom de l'agenda ; clic : jour ouvert dans la vue jour ; Échap, croix ou champ vidé : recherche fermée | `app/src/lib/calendar-search.svelte.ts` (`CalendarSearchState`, `searchSections`), `app/src/lib/visible-actions.ts` (`calendarToolbar`), `app/src/lib/app.svelte.ts` (`search.open`), `CalendarView.svelte`, `CalendarSearchResults.svelte` |

### Clés des messages

`calendar_search*`, `cmd_search*`.

### Commandes

`search.open` (`/`) : dans l'agenda, place le curseur dans son champ de
recherche.

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/search/tests.rs` (analyse de la
  requête et bornes, ordre, pages et curseur, curseurs modifiés refusés,
  périodes parcourues et leurs bornes).
- Contrat (`crates/test-support/src/calendar_search_contracts.rs`, faux
  et SQLite) : champs cherchés, accents et casse, préfixe et phrase, tous
  les termes dans un même événement, agenda masqué, syntaxe FTS5
  neutralisée, ordre et borne, index tenu à jour (remplacement,
  suppression, agenda supprimé) ; montée vers la version 31
  (`upgrading_to_v31_indexes_existing_events`).
- Cas d'usage : `crates/application/src/calendar/search/tests.rs` (série
  à sa prochaine ou dernière occurrence, occurrence déplacée, en cours
  d'abord, pages, échecs signalés une fois).
- Commande contre SQLite réel (`app/src-tauri/src/calendar/search/tests.rs`).
- Interface : `calendar-search.test.ts`, `app-calendar.test.ts`,
  `visible-actions.test.ts`.
- Banc : `crates/adapters/sqlite/benches/calendar.rs` (recherche sur
  20 000 événements et 500 séries).
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` ; capture
  `calendar-search`.

## Agenda : créer un événement depuis un mail

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Créer un événement depuis
un mail »). Décision : ADR-018.

### Règles et code

| Règle | Où |
|---|---|
| Préremplissage : titre = sujet sans préfixes de réponse ou de transfert (`strip_reply_prefixes`, borné, une ligne) ; description = attribution reçue de l'interface puis citation `> ` du début du texte brut, bornée à `MAX_MAIL_QUOTE_CHARS` caractères, coupée entre deux mots et terminée par « … » ; aucune date lue dans le texte | `crates/domain/src/calendar/mail_link.rs` (`prefill_from_mail`) |
| Lien vers le mail d'origine (`MailLink`) : compte et `Message-ID` sans chevrons, validé (`valid_message_id`) ; pris à la création seulement, gardé à la modification ; retiré avant un partage (`without_mail_links`, `Event::without_mail_link`) | `crates/domain/src/calendar/mail_link.rs`, `edit.rs` (`EventDraft::mail_link`, `new_event`), `event.rs` (`EventInput::mail_link`) |
| Mail relu localement sans téléchargement (complet, sinon en-têtes : citation vide ; pas encore téléchargé : introuvable) | `crates/application/src/calendar/from_mail.rs` (`PrepareEventFromMail`) |
| Mail retrouvé par compte et `Message-ID` : exemplaire visible (ni masqué ni marqué supprimé), hors corbeille et indésirables d'abord, le plus récent d'abord ; absent : `None` | `crates/domain/src/ports.rs` (`MessageLocator::find_message`), `crates/adapters/sqlite/src/search.rs` (`find_message`), faux `crates/test-support/src/mail_contracts.rs` |
| Stockage du lien dans le JSON de l'événement (clé `mail`), relu et revalidé ; jamais par iCalendar : `X-NORELLY-MAIL` d'un fichier reçu écarté (ni lien ni propriété gardée), lien jamais écrit | `crates/adapters/sqlite/src/calendar/record.rs`, `crates/adapters/calendar/src/codec.rs` (`MAIL_LINK_PROPERTY`) |
| Commandes : message (`MessageId::new`), lien (`AccountId::new`, `MailLink::new`) revalidés, attribution assainie (`server_text`) ; refus en `invalid_input` (`message`, `account`), `not_found` (`message`) ; mail disparu : `null`, sans erreur | `app/src-tauri/src/calendar/from_mail.rs` (`prepare_event_from_message`, `find_linked_mail`), `events.rs` (`EventDraftDto::mail`, `CalendarEventDto::mail`) |
| Commande « Créer un événement » (dernier message de la conversation ouverte ou visée), dialogue prérempli à l'heure pleine qui suit ; fiche : « Ouvrir le mail d'origine » (courrier, dossier du mail, conversation ouverte) ou mail introuvable signalé | `app/src/lib/app.svelte.ts` (`calendar.from-message`, `openLinkedMail`), `app/src/lib/event-editor.svelte.ts` (`openOriginalMail`, `mailMissing`), `EventDetailsDialog.svelte` |
| Éléments visibles : « Plus… » du mail ouvert, menu contextuel d'une conversation | `app/src/lib/visible-actions.ts` (`readerActions`, `menuActions`) |

### Clés des messages

`cmd_calendar_from_message*`, `event_from_mail_attribution`,
`event_open_mail`, `event_mail_missing`.

### Commandes

`calendar.from-message` (sans raccourci : palette, « Plus… », clic droit).

### Vérifications et compléments

- Domaine : `mail_link.rs` (lien, titre, citation bornée, partage sans
  lien), `edit.rs` (lien pris à la création, gardé à la modification).
- Contrats : `find_message_contract` (faux et SQLite) ; série riche avec
  lien (`calendar_store_contracts.rs`) ; exemple iCalendar avec
  `X-NORELLY-MAIL` écarté et lien jamais écrit (`calendar_contracts.rs`),
  `lien_vers_le_mail_ni_lu_ni_ecrit`
  (`crates/adapters/calendar/tests/contracts.rs`).
- Cas d'usage : `crates/application/src/calendar/from_mail/tests.rs`.
- Commandes contre SQLite réel : `app/src-tauri/src/calendar/from_mail/tests.rs`.
- Interface : `app-event-from-mail.test.ts`, `event-editor.test.ts`,
  `visible-actions.test.ts`, `docs.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` (« Plus… »
  → « Créer un événement », « Ouvrir le mail d'origine », clic droit).
- Les correspondants du mail ne deviennent pas des participants de
  l'événement créé (inviter des personnes n'est pas encore possible).

## Agenda : événements répétés dans l'interface

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Répéter un événement »,
« Ouvrir, modifier, supprimer un événement »). Décision : ADR-018 (le
domaine garde les règles d'édition des séries, l'expansion reste dans
l'adaptateur).

### Règles et code

| Règle | Où |
|---|---|
| Choix simple (`SimpleRepeat` : jour, semaine avec jours triés, mois, année ; intervalle ; fin jamais, le jour compris, après N fois) et sa règle (`SimpleRepeat::rule` : seul jour du début omis, `UNTIL` en date pour une journée entière, fin du jour flottante, ou 23:59:59 du fuseau du début en UTC ; refus `Repeat` : jours hors hebdomadaire, fin avant le début, bornes de `RecurrenceRule::new`) ; présentation d'une règle (`repeat_view` : simple, ou personnalisée si `BYxxx` autres que les jours d'une hebdomadaire, rang, fréquence sous le jour, `WKST` utile, `RDATE`) | `crates/domain/src/calendar/repeat.rs` |
| Répétition du brouillon (`Repeat` : `Never`, `Simple`, `Keep`) : `Keep` ou choix identique garde la règle (fin réécrite si le début change de forme, `retimed_rule`), un autre choix la remplace, `Never` retire règle et dates | `crates/domain/src/calendar/edit.rs` (`apply`) |
| Portées (`EditScope`) : « cet événement » (occurrence modifiée `RECURRENCE-ID` copiée de la série ou existante, `SEQUENCE` + 1 ; suppression : `EXDATE`, occurrence modifiée retirée) ; « celui-ci et les suivants » (ancienne série : `UNTIL` la veille d'une journée entière, une seconde avant sinon, en UTC pour un fuseau ; dates et occurrences modifiées à partir de la date retirées ; nouvelle série d'`UID` reçu, `COUNT` restant compté par le port d'expansion par fenêtres bornées, exceptions reprises si l'heure ne change pas ; depuis la première date : « tous ») ; « tous » (série décalée d'autant de jours que l'occurrence, exceptions gardées si le début ne change pas) ; clé revalidée (occurrence modifiée de l'objet, ou engendrée par la série : `NotAnOccurrence`) ; une occurrence seule ne change pas d'agenda (`OccurrenceMove`) | `crates/domain/src/calendar/series.rs` |
| Cas d'usage : lire une occurrence (`ReadOccurrence`), la modifier (`UpdateOccurrence` : nouvelle série créée avant la coupe de l'ancienne), la supprimer (`DeleteOccurrence`) | `crates/application/src/calendar/events.rs` |
| Tâche répétée : règle appliquée à l'échéance (`TaskInput::rule`, sans échéance `RuleWithoutDue`, règle acceptée pour sa forme : `check_rule_fits`, celle des événements) ; saisie par le même choix (`TaskDraft::repeat` : `Never` arrête la répétition, `Simple`, `Keep` ou choix identique garde la règle, `InvalidRepeat`) ; présentation (`task_repeat_view`, `rule_repeat_view` commun aux événements) | `crates/domain/src/tasks/task.rs`, `crates/domain/src/tasks/edit.rs`, `crates/domain/src/tasks/repeat.rs`, `crates/domain/src/calendar/repeat.rs` |
| Tâche répétée cochée (`complete_task`) : l'occurrence faite devient une nouvelle tâche faite, sans règle, d'`UID` reçu, à l'échéance cochée ; la tâche répétée garde son `UID` et sa règle et avance à l'échéance suivante (premier début après l'échéance, calculé par `RecurrenceExpander` sur au plus `MAX_NEXT_DUE_SEARCH_WINDOWS` périodes de `MAX_EXPANSION_DAYS` jours), à faire ; `COUNT` décompté ; dernière occurrence (`COUNT` épuisé, `UNTIL` passé, rien dans la borne) ou tâche déjà faite : la tâche elle-même est cochée, sans suivante | `crates/domain/src/tasks/repeat.rs` |
| Sous-tâches d'une tâche répétée cochée (`subtasks_on_completion`) : tâche avancée, ses sous-tâches faites ou en cours remises à faire (`Task::restarted` : sans fin ni avancement, révision augmentée), avec ou sans « Cocher aussi les sous-tâches » ; elles gardent leur `RELATED-TO` vers l'`UID` de la tâche répétée, l'occurrence faite (nouvel `UID`) n'en a aucune ; tâche qui n'avance pas (non répétée, dernière occurrence) : sous-tâches à faire cochées sur demande seulement | `crates/domain/src/tasks/repeat.rs`, `crates/domain/src/tasks/task.rs` |
| Écriture d'une tâche répétée cochée en une transaction (`TaskStore::advance_task` : tâche avancée et sous-tâches remises à faire à leur place, tâche faite en fin de liste, toutes marquées à synchroniser, refus sans effet : tâche ou sous-tâche absente de la liste, `UID` pris) ; d'une tâche qui n'avance pas cochée avec ses sous-tâches, de même (`TaskStore::complete_tasks` : la tâche et ses sous-tâches cochées à leur place, toutes marquées à synchroniser, liste en lecture seule ou refus sur la dernière sous-tâche sans effet ; pas de borne : la transaction unique rend le coût d'une longue liste négligeable), contrat joué contre le faux et SQLite ; règle stockée dans le JSON de la tâche (`RuleRecord`) ; cas d'usage `CompleteTask` (`execute`, `with_subtasks`) | `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/tasks.rs`, `crates/adapters/sqlite/src/tasks/record.rs`, `crates/test-support/src/tasks_contracts.rs`, `crates/application/src/tasks.rs` |
| `RRULE` d'un VTODO lue seulement si elle part de l'échéance (pas de `DTSTART`, échéance lisible, règle acceptée pour elle, `UNTIL` ramené à sa forme), opaque sinon ; une tâche répétée dans Norelly n'écrit ni `DTSTART` ni autre `RRULE` opaques | `crates/adapters/calendar/src/todo.rs` (`due_rule`, `append_opaque`) |
| Commandes : clé d'occurrence relue strictement (`AAAA-MM-JJ`, `AAAA-MM-JJTHH:MM:SS`, fuseau), `UID` de la nouvelle série tiré par `getrandom` ; refus en codes (`event_occurrence_move`, `invalid_input` sur `event_repeat` ou `event`, `not_found` sur `event`) ; répétition dans `EventDraftDto` (`RepeatInputDto`) et `CalendarEventDto` (`RepeatDto`, `occurrence`) | `app/src-tauri/src/calendar/occurrences.rs` (`get_calendar_occurrence`, `update_calendar_occurrence`, `delete_calendar_occurrence`), `app/src-tauri/src/calendar/events.rs` |
| Tâche répétée par commande : `TaskDto.repeat` (présentation `task_repeat_view`), `TaskDraftDto.repeat` (`RepeatInputDto` revalidé, date de fin illisible ou refus de la règle : `invalid_input` sur `task_repeat`, sans échéance : sur `task_due`) ; `set_task_done` et `complete_task_with_subtasks` cochés par `CompleteTask` (`UID` de l'occurrence faite tiré par `getrandom`, fuseau de l'utilisateur), liste marquée à synchroniser | `app/src-tauri/src/tasks.rs`, `app/src-tauri/src/ipc.rs`, `crates/application/src/tasks.rs` |
| Champ « Répéter » partagé par l'événement et la tâche (`RepeatField`, libellés selon le jour de l'échéance, grisé sans échéance) ; « Se répète : … » sous le titre ; une tâche répétée cochée reste à faire, les tâches faites relues ; cochée sans la question des sous-tâches (`requestDone`), avancement de ses sous-tâches relu | `app/src/components/RepeatField.svelte`, `app/src/components/TaskDialog.svelte`, `app/src/components/TasksView.svelte`, `app/src/lib/tasks.svelte.ts` |
| Champ « Répéter » (choix simples libellés selon le jour du début, personnalisée, règle reçue résumée et gardée), résumé de la fiche, occurrence ouverte à sa date | `app/src/lib/repeat.ts`, `app/src/lib/event-editor.svelte.ts`, `EventDialog.svelte`, `EventDetailsDialog.svelte`, `App.svelte` (`onOpen`) |
| Question de portée réutilisable (`ScopeQuestion.ask`, « cet événement » retiré si la répétition ou l'agenda changent) avant d'enregistrer ou de supprimer une occurrence | `app/src/lib/recurring-scope.svelte.ts`, `RecurringScopeDialog.svelte` |

### Clés des messages

`repeat_*`, `scope_*`, `event_field_repeat`, `field_event_repeat`, `field_task_repeat`, `tasks_repeats`, `tasks_repeat_needs_due`, `err_event_occurrence_move`, `err_event_series_read_only`, `event_series_read_only`.

### Vérifications et compléments

- Domaine : `repeat.rs` (présentation simple ou personnalisée, règle
  construite et relue, refus), `edit.rs` (répétition à la création et à
  la modification, fin réécrite en journée entière), `tasks/repeat/tests.rs`
  (tâche répétée cochée, `COUNT`, dernière occurrence, recherche
  bornée), `tasks/edit.rs` et `tasks/task/tests.rs` (répétition d'une
  tâche saisie, gardée, arrêtée, refusée), `series/tests.rs`
  (chaque portée, première date, occurrence modifiée existante, `COUNT`
  au-delà d'une fenêtre bornée, journée entière, flottant, clé inconnue,
  occurrence seule).
- Cas d'usage : `crates/application/src/calendar/events/tests.rs`
  (occurrence lue, portées, déplacement, découpage refusé sans effet),
  `crates/application/src/tasks/tests.rs` (tâche répétée cochée jusqu'à
  sa dernière occurrence, sous-tâches remises à faire).
- Stockage et traducteur : `task_store_contract` (`advance_task`, sous-tâches
  comprises) et `task_sync_store_contract` (avance marquée à synchroniser)
  contre le faux et SQLite, exemples répétés de `other_tasks` relus à
  l'identique ; `crates/adapters/calendar/tests/tasks.rs` (règle lue,
  gardée opaque, remplacée).
- Commandes contre SQLite réel (`app/src-tauri/src/calendar/events/tests.rs`) :
  série créée et relue, occurrence lue, modifiée, découpée, supprimée,
  clés refusées ; `occurrences.rs` (lecture stricte des clés).
- Commandes des tâches (`app/src-tauri/src/tasks/tests.rs`) : tâche répétée
  aux sous-tâches avancée par la case ou par « Cocher aussi les sous-tâches ».
- Injection SQL : `crates/application/tests/hostile_message_sql.rs`
  (`trapped_task_updates_cannot_alter_the_database` : tâche répétée
  piégée cochée, sous-tâches remises à faire, occurrence faite à l'`UID`
  piégé ; réimport d'un fichier en version plus récente ; priorité et
  tâche en cours ; lecture de l'agenda).
- Interface : `repeat.test.ts`, `recurring-scope.test.ts`,
  `event-editor.test.ts`, `tasks.test.ts` (tâche répétée cochée sans
  question, sous-tâches remises à faire).
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` (série
  quotidienne, « cet événement », « les suivants », « tous »).

## Agenda : rappels

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Rappels »). Décisions :
ADR-018 (rappels seulement quand Norelly tourne, manqués présentés au
lancement, regroupés), ADR-015 (notifications natives).

### Règles et code

| Règle | Où |
|---|---|
| Rappel affiché : décalage du début ou de la fin, ou instant fixé ; au plus quatre semaines (`MAX_REMINDER_OFFSET_SECONDS`), dix par événement (`MAX_REMINDERS_PER_EVENT`, `EventError::TooManyReminders`) | `crates/domain/src/calendar/reminder.rs` (`Reminder`, `ReminderTrigger`), `event.rs` |
| Échéances pour des occurrences fournies (séries comprises) : un rappel par occurrence, le plus tardif ; instant fixé ignoré pour chaque occurrence d'une série ; prochaine échéance ; période à développer élargie de quatre semaines | `reminder.rs` (`due_reminders`, `next_reminder`, `reminder_scan_range`) |
| Rattrapage depuis le dernier passage, borné à une semaine, rien au premier lancement ni si l'horloge recule ; présentation des actifs, plus récents d'abord, au plus cinquante (`MAX_PRESENTED_REMINDERS`), un par occurrence ; report de 1 minute à une semaine ; prochain réveil au plus tard à un jour | `reminder.rs` (`catch_up_from`, `presented`, `SnoozeDelay`, `next_wake`) |
| Brouillon : les rappels saisis remplacent ceux de l'événement modifié, les rappels non affichés restent opaques | `crates/domain/src/calendar/edit.rs` |
| Rappel par défaut d'un nouvel événement (10 minutes, ou aucun), borné à quatre semaines, valeur par défaut si illisible en base | `crates/domain/src/settings.rs` (`default_reminder_minutes`), `crates/adapters/sqlite/src/preferences.rs` (`app.default_reminder`) |
| `VALARM` `ACTION:DISPLAY` (déclencheur durée `RELATED=START`/`END` ou `VALUE=DATE-TIME`, texte et identifiants ignorés) lu dans le modèle dans la borne ; tout autre `VALARM` opaque ; écriture avec `DESCRIPTION` (le titre) | `crates/adapters/calendar/src/codec.rs` (`read_reminder`, `read_trigger`), `convert.rs` (`alarm_component`) |
| Rappels dans le JSON de l'événement ; état des rappels dus (un par occurrence, report) et dernier passage | `crates/adapters/sqlite/src/calendar/record.rs`, `crates/adapters/sqlite/src/reminders.rs` (port `ReminderStore`), migration 32 |
| Passage du planificateur (rappels dus enregistrés, reports échus signalés, plus anciens oubliés), prochain réveil, liste présentée (rappels d'un événement supprimé acquittés), report, ignorer, tout ignorer ; planificateur tokio : sommeil jusqu'au prochain réveil par tranches d'au plus une minute, réveillé à chaque changement d'événement ou d'agenda | `crates/application/src/calendar/reminders.rs` (`Reminders`, `ReminderControl`, `run_scheduler`) |
| Commandes : fuseau, agenda, `UID`, début de l'occurrence (heure UTC) et durée du report revalidés ; rappels d'un brouillon revalidés (`invalid_input` sur `event_reminders`, `reminder`, `time_zone` ; `not_found` sur `reminder`) ; démarrage unique, rattrapage avant le planificateur ; événement `ReminderEventDto` | `app/src-tauri/src/calendar/reminders.rs` (`start_reminders`, `list_reminders`, `snooze_reminder`, `dismiss_reminder`, `dismiss_all_reminders`), `events.rs`, `state.rs` |
| Regroupement des notifications : une par rappel jusqu'à trois, une seule au-delà (le premier et leur nombre), décidé par le domaine et transporté par `ReminderEventDto` | `crates/domain/src/calendar/reminder.rs` (`reminder_notifications`), `app/src-tauri/src/calendar/reminders.rs` (`event_dto`) |
| Texte de chaque notification reçue composé par l'interface : titre et heure, ou nombre de rappels et titre du premier ; manqués présentés ensemble, sans notification | `app/src/lib/reminders.svelte.ts` (`notificationText`, `RemindersState`), `show_notification` (ADR-015) |
| Champ « Rappels » du dialogue, rappels sur la fiche, réglage du rappel par défaut, panneau des rappels avec « Reporter », « Ignorer », « Tout ignorer » ; bouton « Rappels » de la barre | `app/src/lib/event-reminders.ts`, `event-editor.svelte.ts`, `EventReminders.svelte`, `EventDetailsDialog.svelte`, `SettingsDialog.svelte`, `RemindersDialog.svelte`, `app/src/lib/visible-actions.ts` (`calendarToolbar`), `CalendarView.svelte` |

### Clés des messages

`reminder_*`, `reminders_*`, `event_field_reminders`, `event_reminder*`, `settings_default_reminder*`, `cmd_calendar_reminders*`, `field_event_reminders`, `field_reminder`.

### Commandes

`calendar.reminders` (palette).

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/reminder/tests.rs` (bornes,
  échéances, séries et occurrences modifiées, rattrapage, présentation,
  report, réveil), `edit.rs` (`rappels_du_brouillon`), `settings.rs`.
- Contrats : `crates/test-support/src/reminder_contracts.rs` (faux et
  SQLite) ; série riche avec rappels (`calendar_store_contracts.rs`) ;
  rappels de l'exemple iCalendar (`calendar_contracts.rs`) ;
  `crates/adapters/calendar/tests/reminders.rs` (lus, opaques, borne,
  aller-retour).
- Cas d'usage et planificateur sur l'horloge virtuelle de tokio :
  `crates/application/src/calendar/reminders/tests.rs`.
- Commandes contre SQLite réel : `app/src-tauri/src/calendar/reminders/tests.rs`,
  `events/tests.rs` (`reminders_are_saved_replaced_and_read_back`).
- Interface : `event-reminders.test.ts`, `reminders.test.ts`,
  `event-editor.test.ts`, `RemindersDialog.test.ts`,
  `SettingsDialog.test.ts`, `settings.test.ts`, `visible-actions.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` (rappel
  ajouté, fiche, rappel retiré, panneau des rappels).

## Tâches : échéances dans l'agenda et rappels

Décisions : ADR-018 (agenda, rappels seulement quand Norelly tourne,
rattrapage au lancement), ADR-015 (notifications natives).

### Règles et code

| Règle | Où |
|---|---|
| Rappels d'une tâche : décalage de l'échéance (`RELATED=END`) ou instant fixé, dix au plus ; un décalage du début est refusé (gardé opaque par le traducteur) ; un décalage saisi est rapporté à l'échéance | `crates/domain/src/tasks/task.rs` (`TaskError::Reminder`), `edit.rs` (`on_due`) |
| VALARM d'un VTODO lus et écrits : affichés, rapportés à l'échéance ou à un instant fixé, dans le modèle ; les autres opaques | `crates/adapters/calendar/src/todo.rs` (`due_anchored`) |
| Jour d'échéance tel qu'écrit, jours lus élargis de deux jours (écart entre fuseaux), tâche placée si son échéance tombe dans la période (date seule : sur la journée), ordre de l'agenda ; aucune copie en événement | `crates/domain/src/tasks/agenda.rs` (`due_day`, `DueDays`, `in_period`, `sort_agenda`) |
| Rappels dus et prochaine échéance d'une tâche, tant qu'elle n'est ni faite ni annulée ; clé du rappel : la tâche et son échéance (`ReminderSource::Task`) | `agenda.rs` (`rings`, `task_due_reminder`, `task_next_reminder`), `crates/domain/src/calendar/reminder.rs` (`ReminderSource`) |
| Port de requête : tâches par jour d'échéance (index `tasks.due_day`), par jour puis ordre d'ajout, au plus `MAX_AGENDA_TASKS` par lecture, suite au curseur (`DueCursor`, `DueTasks::next`) ; toutes pour l'agenda (troncature journalisée sans rien des tâches), seulement celles qui sonnent et ont un rappel pour les rappels (`DueScope` : ni faites, ni annulées, au moins un rappel), lues en entier page par page par le planificateur (`for_each_due_task`) : des tâches faites, sans rappel ou à rappel reçues en masse ne masquent pas les autres ; colonnes de texte d'une tâche (JSON, propriétés inconnues, `UID`, parente) chargées seulement en deçà de leur borne, ligne écartée sinon ; état des rappels dus des tâches (`task_reminders`), mêmes règles que ceux des événements, supprimé avec la tâche | `crates/domain/src/ports.rs` (`TaskQuery::tasks_due`), `crates/adapters/sqlite/src/tasks.rs`, `reminders.rs`, migration 42 |
| Lecture des tâches d'une période ; passage du planificateur, présentation, report et acquittement des rappels de tâche par le même mécanisme (tâche supprimée, faite ou annulée : rappel acquitté) ; une tâche à rappel sonne malgré la masse des autres (`tache_plus_tardive_sonne_malgre_la_masse_des_rappels`) | `crates/application/src/tasks/agenda.rs` (`ReadAgendaTasks`), `crates/application/src/calendar/reminders.rs` |
| Commandes : `read_calendar_tasks` (jours et fuseau revalidés) ; rappel désigné par la tâche (`task`) au lieu de l'agenda, revalidé ; une tâche écrite ici (`AppState::task_list_changed`) recalcule les rappels | `app/src-tauri/src/calendar/agenda_tasks.rs`, `reminders.rs`, `state.rs` |
| Rappels saisis dans la fiche d'une tâche (`TaskDraftDto.reminders` : absent garde ceux de la tâche, liste vide les retire, au plus `MAX_REMINDERS_PER_EVENT`, chacun revalidé, refus `task_reminders`) et rendus (`TaskDto.reminders`) | `app/src-tauri/src/tasks.rs` (`draft_of`, `task_dto`), `ipc.rs` |
| Interface : choix des rappels rapportés à l'échéance (`ReminderAnchor` `due`, composant des événements réutilisé) ; tâches de la période lues avec les événements, une année pour le planning, cochables, ouvertes par leur identifiant ; réglage « Tâches » retenu (`CALENDAR_TASKS_KEY`) ; alerte d'une tâche : échéance, clé propre, ouvre la tâche | `app/src/lib/event-reminders.ts`, `tasks.svelte.ts` (`TaskReminders`), `calendar.svelte.ts`, `calendar-planning.ts` (`withTasks`), `reminders.svelte.ts` (`isTaskAlert`, `alertKey`), `app.svelte.ts` (`openTaskById`, `calendar.toggle-tasks`), `visible-actions.ts`, `components/CalendarTask.svelte`, `CalendarView.svelte`, `CalendarMonth.svelte`, `CalendarPlanning.svelte`, `TaskDialog.svelte`, `RemindersDialog.svelte` |

### Vérifications et compléments

- Domaine : `crates/domain/src/tasks/agenda/tests.rs`
  (`les_rappels_ne_lisent_que_les_taches_a_rappel`),
  `tasks/task/tests.rs` (`rappels_rapportes_a_l_echeance_ou_a_un_instant`),
  `tasks/edit.rs` (`rappels_ramenes_a_l_echeance`).
- Traducteur : `crates/adapters/calendar/tests/tasks.rs`
  (`rappels_de_l_echeance_lus_et_reecrits`).
- Contrats : `crates/test-support/src/tasks_contracts.rs` (`tasks_due`,
  `due_tasks_contract` : tâches sans rappel en masse, pagination au
  curseur),
  `reminder_contracts.rs` (rappel d'une tâche), joués contre les faux et
  SQLite ; montée depuis la version 40
  (`upgrading_from_v40_fills_task_due_days`), rappels supprimés avec leur
  tâche ; colonnes trop grosses non chargées
  (`crates/adapters/sqlite/src/tasks/tests.rs`,
  `oversized_text_columns_are_not_loaded`).
- Cas d'usage : `crates/application/src/tasks/agenda/tests.rs`,
  `calendar/reminders/tests.rs` (`rappels_d_une_tache_comme_ceux_d_un_evenement`).
- Injection SQL : `crates/application/tests/hostile_message_sql.rs`
  (`trapped_task_updates_cannot_alter_the_database` : tâches piégées
  lues par l'agenda, faites ou non).
- Commandes contre SQLite réel : `app/src-tauri/src/calendar/agenda_tasks/tests.rs`,
  `reminders/tests.rs` (`rappel_d_une_tache_presente_reporte_et_ignore`).
  `app/src-tauri/src/tasks/tests.rs` (`rappels_saisis_gardes_ou_retires`).
- Interface : `app/src/lib/event-reminders.test.ts`, `tasks.test.ts`
  (rappels saisis dans la fiche), `calendar.test.ts` (tâches dans
  l'agenda), `calendar-planning.test.ts`, `reminders.test.ts`,
  `app-tasks.test.ts` ; de bout en bout : `app/e2e/specs/tasks.e2e.mjs`
  (tâche dans l'agenda), capture `calendar-tasks`.

## Agenda : déplacer et redimensionner un événement à la souris

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Déplacer ou changer la
durée à la souris »). Décision : ADR-018 (aucune règle nouvelle côté
Rust : l'écriture passe par la modification d'un événement ou d'une
occurrence, revalidée par le domaine).

### Règles et code

| Règle | Où |
|---|---|
| Point de la grille sous le pointeur (colonne du jour, la plus proche hors de la grille ; minutes bornées à la journée ; jour du bandeau) ; déplacement au quart d'heure (`SNAP_MINUTES`), début calé, durée gardée, passage de minuit ; fin tirée au quart d'heure, au moins `MIN_DURATION_MINUTES` après le début ; bandeau décalé par jour ; décalage du début et de la fin appliqué à la saisie de l'événement (journée entière : par jour), dans le fuseau de chaque borne | `app/src/lib/calendar-drag.ts` |
| Glisser à la souris ou au stylet seulement (au doigt, la grille défile), au-delà de `DRAG_THRESHOLD` (en deçà : clic, la fiche s'ouvre) ; événement lu au début du glisser, en lecture seule : glisser arrêté ; Échap annule et le clic du relâcher est avalé ; relâché à sa place : rien n'est écrit ; relâché ailleurs : `formOf`, décalage, `draftOf`, puis `updateCalendarEvent`, ou question de portée (`ScopeQuestion.ask("edit")`, annulée : rien) et `updateCalendarOccurrence` ; refus : la grille revient en place, l'erreur est affichée ; grille relue après l'enregistrement | `app/src/lib/event-drag.svelte.ts` (`EventDrag`), `app/src/lib/app.svelte.ts` (`eventDrag`) |
| Poignée du bord bas visible au survol (curseur `ns-resize`), événement d'origine pâli, fantôme avec les nouvelles heures (annoncé dans une zone `status`), Échap capturé pendant le glisser ; vues jour et semaine seulement (pas la vue mois) | `CalendarView.svelte` |

### Clés des messages

`calendar_drag_error`, `calendar_drag_read_only`, `calendar_drag_preview`, `calendar_resize_hint`.

### Vérifications et compléments

- Interface : `calendar-drag.test.ts` (quart d'heure, changement de jour,
  minuit, durée minimale, bandeau, point sous le pointeur, décalage de la
  saisie), `event-drag.test.ts` (seuil du clic, aperçu, doigt, Échap,
  relâché en place, déplacé, redimensionné, journée entière, série et
  question annulée, lecture seule, refus, événement introuvable).
- Scénario de bout en bout : `app/e2e/specs/calendar.e2e.mjs` (Échap
  pendant le glisser, déplacé d'une heure, bord bas tiré d'une heure,
  clic qui ouvre toujours la fiche).

## Agenda : exporter un agenda, envoyer un événement par mail

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Exporter un agenda,
envoyer un événement »). Décisions : ADR-018 (iCalendar par le port
`CalendarCodec`), ADR-012 (fichier choisi et écrit en Rust, comme l'export
du carnet).

### Règles et code

| Règle | Où |
|---|---|
| Bornes de l'export : celles d'un fichier lu (`MAX_CALENDAR_EXPORT_EVENTS`, `MAX_CALENDAR_EXPORT_BYTES`) ; agenda sans événement refusé (`Empty`), au-delà refusé (`TooLarge`) ; nom proposé tiré du nom de l'agenda ou du titre de l'événement, rendu sûr comme un nom de pièce jointe, points intérieurs changés en `_`, extension `.ics`, repli `agenda.ics` | `crates/domain/src/calendar/export.rs` (`check_calendar_export`, `check_export_size`, `calendar_file_name`) |
| Compte qui envoie un événement : celui de l'agenda ; « Sur cet ordinateur » : le compte affiché s'il existe, sinon le premier ; aucun compte : refus | `crates/domain/src/calendar/export.rs` (`event_mail_sender`, `event_mail_title`) |
| Fichier d'export : un VCALENDAR sans `METHOD`, `VERSION`, `PRODID`, `X-WR-CALNAME` (nom de l'agenda, échappé), un VTIMEZONE par fuseau utilisé avant les événements, chaque événement horodaté (`DTSTAMP` gardé, sinon celui de l'export), propriétés inconnues réécrites, lignes pliées à 75 octets ; lien vers un mail jamais écrit ; relu par `decode`, mêmes objets | `crates/domain/src/ports.rs` (`CalendarCodec::encode_calendar`), `crates/adapters/calendar/src/codec.rs` (`encode_calendar`, `Mode`) |
| Tous les objets d'un agenda, affiché ou masqué, bornés (un de plus que la borne, pour la détecter) | `crates/domain/src/ports.rs` (`CalendarQuery::calendar_objects`), `crates/adapters/sqlite/src/calendar.rs` |
| Export : agenda lu, contrôlé et mis en forme (hors du runtime async) avant d'ouvrir le sélecteur ; liens vers un mail retirés | `crates/application/src/calendar/export.rs` (`ExportCalendar`) |
| Commande `export_task_list` (liste revalidée, fichier préparé avant le sélecteur d'enregistrement, écrit de façon atomique ; codes `task_list_export_empty`, `task_list_export_too_large`, `not_found` `task_list`) ; « Exporter… » dans le menu « ⋯ » de chaque liste, bilan ou refus affiché (`exportTaskList`) ; lien vers un mail retiré avant l'export (`Task::without_mail_link`) | `app/src-tauri/src/tasks/export.rs`, `app/src/components/TaskLists.svelte`, `app/src/lib/task-files.ts`, `crates/application/src/tasks/export.rs` |
| Export d'une liste de tâches : toutes ses tâches, faites comprises, par ordre d'ajout, lues page après page (un de plus que la borne) ; liste vide refusée (`Empty`), au-delà de `MAX_TASK_EXPORT_TASKS` refusée (`TooLarge`) ; nom proposé tiré du nom de la liste par la règle de l'agenda ; un VTODO par tâche, propriétés inconnues réécrites, horodatage ajouté s'il manque, mis en forme hors du runtime async | `crates/domain/src/tasks/export.rs` (`check_task_list_export`, `task_list_file_name`), `crates/application/src/tasks/export.rs` (`ExportTaskList`), `crates/adapters/calendar/src/todo.rs` (`encode_task_list`) |
| Événement envoyé : objet entier (série et occurrences modifiées), `METHOD:PUBLISH`, horodaté de l'envoi, lien vers un mail retiré ; rangé dans le stockage des pièces jointes du compte qui envoie, type `text/calendar` recalculé d'après l'extension ; brouillon sans destinataire, titre en sujet | `crates/application/src/calendar/export.rs` (`EventForMail`), `app/src-tauri/src/calendar/export.rs` (`prepare_event_mail`, `event_draft`), `app/src-tauri/src/compose.rs` (`content_type_of`) |
| Commandes : identifiants revalidés (`CalendarId::new`, `check_uid`, `AccountId::new`) ; chemin choisi dans le sélecteur du système, jamais par l'interface ; écriture atomique (temporaire privé, synchronisé, renommé ; cible intacte en cas d'échec) ; refus en codes `calendar_export_empty`, `calendar_export_too_large`, `not_found` (`calendar`, `event`, `account`) | `app/src-tauri/src/calendar/export.rs` (`export_calendar`, `share_error`), `app/src-tauri/src/contact_export.rs` (`ExportFile`) |
| « Exporter… » dans le menu « ⋯ » de chaque agenda, bilan sous la liste ; « Envoyer par mail » dans la fiche d'un événement (lecture seule comprise), proposé s'il y a un compte ; éditeur ouvert sur le brouillon | `CalendarList.svelte`, `app/src/lib/calendar-manage.svelte.ts` (`exportCalendar`), `EventDetailsDialog.svelte`, `app/src/lib/event-editor.svelte.ts` (`canMail`, `sendByMail`), `app/src/lib/app.svelte.ts` (`mailEvent`) |

### Clés des messages

`calendar_export`, `calendar_export_pick_title`, `calendar_export_filter`,
`calendar_export_notice`, `event_send_by_mail`, `event_send_by_mail_title`,
`err_calendar_export_empty`, `err_calendar_export_too_large`.

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/export.rs` (nom de fichier, bornes,
  compte qui envoie, titre).
- Contrat du port `CalendarCodec` (export relu à l'identique, trop
  d'événements) joué contre le faux et l'adaptateur ; contrat
  `CalendarQuery::calendar_objects` joué contre le faux et SQLite.
- Adaptateur : `crates/adapters/calendar/tests/export.rs` (nom échappé,
  pas de méthode, horodatage, un VTIMEZONE par fuseau, pliage à 75
  octets sans couper un caractère, échappements, aller-retour d'un
  fichier importé).
- Cas d'usage : `crates/application/src/calendar/export/tests.rs` (agenda
  masqué, lien retiré, vide, trop gros, compte de l'agenda ou affiché,
  sans compte).
- Commandes : `app/src-tauri/src/calendar/export/tests.rs` (codes,
  brouillon) ; `compose.rs` (`.ics` en `text/calendar`).
- Interface : `calendar-manage.test.ts`, `event-editor.test.ts`,
  `CalendarList.test.ts`, `EventDetailsDialog.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/calendar-export.e2e.mjs`.

## Agenda : invitations par mail

Fiche : [invitations.md](../fonctionnel/invitations.md). Décisions :
ADR-018 (modèle calqué sur iCalendar, traducteur `calcard-next`,
entrées hostiles bornées) ; décision du mainteneur du 2026-11-30 : une
invitation reçue entre dans l'agenda dès réception, en attente ; décision
du mainteneur à la revue de sécurité : seulement si elle n'est pas
douteuse ni rangée dans les indésirables, la corbeille ou les envoyés,
jamais avec les rappels de l'expéditeur, et aucun message ne modifie une
réunion organisée par le compte.

### Règles et code

| Règle | Où |
|---|---|
| Modèle iTIP : méthode (`Method`), réponse (`PartStat`, inconnue → `NEEDS-ACTION`), rôle (`AttendeeRole`, inconnu → `REQ-PARTICIPANT`), statut (`EventStatus`), organisateur et participants désignés par une adresse validée, nom d'une ligne borné, paramètres inconnus opaques bornés ; au plus `MAX_ATTENDEES` participants dans le modèle ; marque locale d'invitation reçue (`ReceivedInvitation`, adresse de l'utilisateur parmi les participants, jamais écrite en iCalendar) ; état d'invitation (`Event::invitation_state`, `is_pending_invitation`) | `crates/domain/src/calendar/itip.rs`, `event.rs` (`check_participants`, `received`) |
| Nom d'un organisateur ou d'un participant à afficher (`shown_participant_name`) : nettoyé par la règle commune d'un nom de personne reçu (`received_person_name`, partagée avec l'invitant et les personnes qui ont accès d'un agenda partagé : invisibles et mise en forme retirés sauf un liant entre deux caractères visibles (`clean_single_line`) et les sélecteurs de variante, contrôles remplacés par une espace, blancs réduits ; vide s'il ne garde rien de visible : ni lettre, ni chiffre, ni symbole, seulement blancs, invisibles ou marques combinantes seules, `sender::is_combining`) ; vide aussi s'il imite une adresse (`imitates_address`) ou s'il contient un domaine (`names_a_domain`) ; appliqué à la fiche d'un événement, à la carte d'une invitation et à l'auteur d'une proposition d'horaire | `crates/domain/src/calendar/itip.rs`, `app/src-tauri/src/calendar/events.rs`, `invitations.rs` (`organizer_dto`, `attendee_dto`) |
| Utilisateur parmi les participants (`own_attendee`, adresses sans casse), organisateur vérifié d'après l'expéditeur et `SenderAuth` (`check_organizer` : `Forged`, `Mismatch`, `Unverified`, `Authenticated`) | `crates/domain/src/calendar/itip.rs` |
| Message iTIP : une méthode et un seul objet (`ItipMessage`), texte d'origine borné (`RawInvitation`, `MAX_INVITATION_BYTES`) ; effet sur l'agenda (`effect_of` : `REQUEST` d'un événement absent → ajouté marqué reçu et lié au mail, sans les rappels de l'expéditeur (`mark`, `Event::without_reminders`, `OpaqueProperties::without_alarms`), seulement si `added_on_receipt` (organisateur non douteux, boîte ni indésirables, ni corbeille, ni envoyés : `Reception::mailbox`) et sauf version plus ancienne déjà reçue ; jamais rien pour `REQUEST`, `CANCEL`, `DECLINECOUNTER` d'une réunion organisée par le compte (`organized_by_own`) ; mise à jour et annulation : voir plus bas ; sinon rien) ; conflit (`conflicts`, `Slot::overlaps` : autre `UID`, occupé, ni annulé ni refusé) ; marques locales retirées avant partage (`without_local_marks`) | `crates/domain/src/calendar/itip.rs` |
| `METHOD` lu au décodage (`DecodedCalendar::method`) et écrit (`CalendarCodec::encode_itip`) ; `ORGANIZER`, `ATTENDEE`, `STATUS` dans le modèle, paramètres inconnus gardés dans une propriété relue dans un VEVENT d'emballage ; organisateur ou participant sans adresse électronique, statut inconnu, participants au-delà de la borne gardés opaques | `crates/adapters/calendar/src/itip.rs`, `codec.rs`, `convert.rs` |
| Partie iCalendar d'un corps (`text/calendar` ou `application/ics`, alternative ou pièce jointe, message complet ou partiel), bornée | `crates/adapters/render/src/calendar_part.rs` (port `CalendarPartExtractor`), `mime.rs` (`calendar_content`) |
| Lien message ↔ invitation (port `InvitationStore`, relu avec le rôle de la boîte du message, `MessageInvitation::mailbox_role` ; état « appliquée » gardé quand la même invitation est enregistrée de nouveau), recopié avec un corps Gmail réutilisé ; objet d'un `UID` dans les agendas d'un compte (`CalendarQuery::account_object`, principal d'abord) ; JSON des participants et de la marque d'invitation | `crates/adapters/sqlite/src/invitations.rs`, `mail.rs` (`reuse_body`), `calendar.rs`, `calendar/record.rs`, migration 33 |
| Lecture de l'invitation d'un corps téléchargé hors du runtime, en temps borné (`read_invitation`), à la synchronisation (`SyncAccount::fetch_bodies`) ; application à l'agenda principal du compte (`ApplyReceivedInvitations`, sans agenda principal : en attente) ; carte d'un message (`ReadMessageInvitation` : organisateur vérifié, réponse de l'utilisateur, objet dans l'agenda, première occurrence, conflits des agendas affichés, au plus `MAX_SHOWN_CONFLICTS`) | `crates/application/src/calendar/invitations.rs`, `sync.rs`, `account_actor.rs` (`ActorConfig::invitations`) |
| Commande `message_invitation` (message et fuseau revalidés), invitations appliquées après chaque changement de dossier synchronisé, événement `calendar_changed` ; traducteur et lecteur d'invitations choisis dans `state.rs` ; occurrences « en attente » (`CalendarOccurrenceDto::pending`) | `app/src-tauri/src/calendar/invitations.rs`, `mail.rs`, `state.rs`, `calendar.rs` (`period_dto`), `ipc.rs` (`InvitationDto`) |
| Versions d'une invitation ordonnées par `SEQUENCE` puis `DTSTAMP` (`Revision`, `freshness` : une occurrence `RECURRENCE-ID` comparée à son occurrence modifiée, sinon à la série) ; seul l'organisateur connu modifie ou annule (`from_known_organizer` : même organisateur que l'événement de l'agenda, vérification sans doute) ; mise à jour plus récente appliquée (`updated` : objet entier ou seulement les occurrences désignées, rappels de l'utilisateur gardés et jamais ceux de l'expéditeur, réponse gardée à `SEQUENCE` égale) ; annulation pas plus ancienne : marqué annulé (`cancelled`), retrait proposé (`removal` : objet entier, ou occurrence retirée et date exclue) ; changements avec la valeur précédente (`changes`, `previous_version` : l'agenda s'il est plus ancien, sinon la dernière invitation reçue plus ancienne) ; état et action proposée (`review` : `Standing`, `Proposal`, aucune action sur une réunion du compte) | `crates/domain/src/calendar/itip/updates.rs`, `itip.rs` (`effect_of`, `Reception`) |
| `DTSTAMP` lu dans le modèle (`EventInput::stamp`, UTC seulement) et gardé dans le JSON (clé `stamp`) ; texte d'origine réécrit tel quel, remplacé par l'horodatage du message dans un message iTIP écrit | `crates/adapters/calendar/src/codec.rs`, `crates/adapters/sqlite/src/calendar/record.rs` |
| Invitations d'un même `UID` reçues par le compte (`InvitationStore::uid_invitations`, du dernier message au premier, bornées à `HISTORY_LIMIT`) ; mise à jour ou annulation appliquée à la synchronisation (`ApplyReceivedInvitations`) ; carte complétée (`InvitationCard::review`) ; actions proposées revalidées par le domaine avant d'agir (`AddInvitationToCalendar`, `RemoveCancelledEvent` : refus `NotProposed`) | `crates/adapters/sqlite/src/invitations.rs`, `crates/application/src/calendar/invitations.rs` |
| Coût borné des invitations reçues (message hostile, flot de messages) : historique relu pour une requête seulement, requêtes seules, au plus `MAX_HISTORY_BYTES` octets cumulés, une trop grande sautée (`history_to_read`) ; au plus `MAX_INVITATIONS_PER_PASS` invitations décidées par passe et par compte, les suivantes à la passe d'après ; relecture d'une invitation hors du runtime en au plus `INVITATION_READ_TIMEOUT` (`decode_off_runtime`, illisible au-delà) ; passes d'application dans une tâche à part de la boucle qui relaie les événements de synchronisation, une à la fois, déclenchements fusionnés (`passes`, `PassTrigger`) | `crates/domain/src/calendar/itip/updates.rs`, `itip.rs`, `crates/application/src/calendar/invitations.rs`, `crates/application/src/passes.rs`, `app/src-tauri/src/mail.rs` |
| Commandes `add_invitation_to_calendar` et `remove_cancelled_event` (message revalidé, action refusée si elle n'est plus proposée : `invitation_action_unavailable` ; compte sans agenda principal : `calendar_no_primary`) ; lecture dans `InvitationDto::review` (heures précédentes dans le fuseau de l'utilisateur) | `app/src-tauri/src/calendar/invitation_actions.rs`, `invitations.rs` (`review_dto`), `ipc.rs` |
| Carte d'une mise à jour ou d'une annulation : marque « Mise à jour », changements avec la valeur précédente, état de l'agenda (à jour, version plus récente, non appliquée, absent, marqué annulé), boutons « Ajouter à l'agenda » et « Retirer de l'agenda » quand Rust les propose | `app/src/lib/invitation.ts` (`invitationBadge`, `changeLines`, `reviewNote`), `InvitationCard.svelte`, `MessageBody.svelte` |
| Carte en tête du message (titre, quand, lieu, organisateur, participants, conflits, avertissement, état) prête à recevoir des boutons (`actions`) et un état propre à la méthode (`children`) ; invitations en attente hachurées et nommées dans la semaine, le jour, le mois et le planning ; vue relue sur `calendar_changed` | `app/src/lib/invitation.ts`, `app/src/components/InvitationCard.svelte`, `MessageBody.svelte`, `CalendarView.svelte`, `CalendarMonth.svelte`, `CalendarPlanning.svelte`, `App.svelte` |
| Répondre : on répond à une demande d'un autre organisateur où l'on figure (`can_respond`) ; réponse (`Response` → `PARTSTAT`) de l'utilisateur sous l'adresse où il est invité, série et occurrences modifiées, `SEQUENCE` inchangée (`answer`) ; réponse gardée avec le message (`RecordedResponse` : réponse et commentaire envoyé, `Response::as_str`/`parse`) ; réponse montrée sur la carte : celle de l'agenda, sinon celle gardée avec le message, sinon celle de l'invitation (`own_response`) ; réponses retenues pour une version plus récente que l'agenda mais pas appliquée (`responses_withheld`, `respondable`) ; une invitation refusée depuis le message n'est plus proposée à l'ajout (`proposal_after_response`) ; destinataire de la réponse (`reply_to`) et « Prévenir l'organisateur » décoché d'office pour une invitation douteuse (`notify_by_default`) ; objet du `REPLY` avec l'utilisateur seul parmi les participants et son commentaire en `COMMENT` (`reply_object`, `ReplyComment` borné, sans contrôle ni mise en forme invisible) ; message à l'organisateur depuis l'adresse d'invitation (`reply_mail`, via `ItipMail`) | `crates/domain/src/calendar/reply.rs` |
| Cas d'usage : invitation du message relue, réponse refusée pour une version non appliquée (`Unavailable`), réponse enregistrée dans l'agenda du compte (Accepter, Peut-être : ajoutée à l'agenda principal si absente, depuis l'invitation du message ; Refuser : l'événement est supprimé de l'agenda, sans agenda principal requis), gardée avec le message (`InvitationResponseStore::record_invitation_response`), `REPLY` construit avant l'écriture puis mis en file d'envoi du compte, ou réponse silencieuse (`RespondToInvitation`) ; carte avec la réponse de l'agenda ou celle gardée avec le message (`ReadMessageInvitation`, `InvitationCard::recorded`) ; mise à jour d'une réunion refusée pas remise d'office dans l'agenda (version plus ancienne connue, `effect_of`), proposée à l'ajout sur sa carte | `crates/application/src/calendar/reply.rs`, `invitations.rs` |
| Réponse gardée avec le message (port `InvitationResponseStore`, table `invitation_responses`, supprimée avec le message ; ligne illisible écartée et journalisée sans son contenu) ; contrat `invitation_response_contract` (faux et SQLite) | `crates/adapters/sqlite/src/invitations.rs`, `crates/test-support/src/mail_contracts.rs`, migration 35 |
| Sujet d'un message iTIP (réponse, proposition, invitation, annulation, refus de proposition) tronqué à `MAX_SUBJECT_CHARS` et terminé par « … » (`bounded_subject`), jamais refusé pour sa longueur ; caractère de contrôle toujours refusé | `crates/domain/src/calendar/imip.rs` |
| Commande `respond_to_invitation` (message revalidé, commentaire revalidé avant tout effet ; codes `invitation_action_unavailable`, `calendar_no_primary`, champ `invitation_comment`), envoi réveillé ; carte : `respondable` et `responses_withheld` décidés en Rust, réponse de l'utilisateur parmi les participants, `reply_to`, `notify_by_default`, `response_comment` | `app/src-tauri/src/calendar/invitation_reply.rs`, `invitations.rs`, `ipc.rs` |
| Boutons Accepter, Peut-être, Refuser sur la carte (réponse choisie marquée, `aria-pressed`), commentaire facultatif, « Prévenir l'organisateur » (valeur par défaut donnée par Rust) et adresse à qui part la réponse, commentaire envoyé rappelé ; explication quand les réponses sont retenues ; sujet et texte de la réponse écrits dans la langue de l'utilisateur ; état « Refusée », hors de l'agenda compris | `app/src/components/InvitationResponse.svelte`, `MessageBody.svelte`, `InvitationCard.svelte`, `app/src/lib/invitation.ts` (`replyTexts`, `chosenResponse`, `calendarState`, `replyRecipientNote`, `withheldNote`, `sentCommentNote`) |
| Proposer un autre horaire (`COUNTER`) : participant d'une invitation reçue, organisée par un autre, non annulée, horaire différent ; objet du message à l'horaire proposé, l'utilisateur seul participant, `SEQUENCE` de l'invitation, commentaire facultatif validé comme celui d'une réponse (`ReplyComment`, porté par le `COMMENT` du modèle) ; dernière proposition retenue sur la marque locale (`SentCounter`, remplacée par la suivante), agenda inchangé ; refus reçu (`DECLINECOUNTER`, effet de `effect_of`) retenu seulement s'il vient de l'organisateur connu (`from_known_organizer`), de `SEQUENCE` à jour, sur une proposition pas encore refusée ; proposition gardée par une mise à jour mineure (même `SEQUENCE`), oubliée par une nouvelle version ; horaire présenté comme une saisie (`counter_times`) | `crates/domain/src/calendar/proposal.rs` (`propose_new_time`, `counter_declined`, `counter_times`), `itip.rs` (`ReceivedInvitation::counter`, `effect_of`), `itip/updates.rs` (`replacing`) |
| Envoi par la file du compte qui a reçu l'invitation (`ProposeNewTime` : message `COUNTER` par `ItipMail` et `SendItip`, puis proposition retenue dans l'agenda) ; refus appliqué à la synchronisation (`ApplyReceivedInvitations`, effet `Replace`) ; proposition gardée dans le JSON de l'événement (`CounterRecord`) | `crates/application/src/calendar/proposal.rs`, `invitations.rs`, `crates/adapters/sqlite/src/calendar/record.rs` |
| Commande `propose_new_time` (message, horaire et textes revalidés ; refus en codes ; envoi réveillé) ; proposition sur la carte (`InvitationDto::sent_counter`) | `app/src-tauri/src/calendar/invitations.rs`, `events.rs` (`times_of`), `ipc.rs` (`CounterProposalDto`, `SentCounterDto`) |
| Bouton « Proposer un autre horaire » sur la carte (invitation de l'agenda, autre organisateur, non annulée), dialogue prérempli avec l'horaire prévu (jour, heures ou journée entière, commentaire), horaire identique refusé avant l'envoi, texte lisible du message (horaire proposé, horaire prévu, commentaire) pour les agendas qui ignorent les propositions ; proposition envoyée ou refusée rappelée sur la carte | `app/src/lib/counter-proposal.svelte.ts`, `app/src/components/ProposeTimeDialog.svelte`, `MessageBody.svelte` |

| Message iTIP sortant, toute méthode (`ItipMail` : qui envoie selon la méthode, `sender_role` ; destinataires dans l'événement, sans doublon ni l'expéditeur, au plus `MAX_RECIPIENTS` ; sujet d'une ligne, texte borné) ; objet partagé sans marques du poste ni rappels (`shared_object`) ; destinataires par défaut (`itip_recipients`) ; réunion organisée (`organize` : `ORGANIZER` = compte, `ATTENDEE` requis `RSVP=TRUE`, réponses gardées, autre organisateur refusé, noms nettoyés par `participant_name`) ; nom d'organisateur ou de participant sans guillemet ni circonflexe (`participant_name` pour un nom saisi ou reçu, refus dans `check_participants`) : il ne peut pas ajouter de paramètre à la ligne `ORGANIZER`/`ATTENDEE` écrite ; participants ajoutés à inviter (`invited_attendees`) | `crates/domain/src/calendar/imip.rs`, `edit.rs` (`EventDraft::participants`) |
| `DTSTAMP` de l'envoi écrit dans chaque VEVENT d'un message iTIP, à la place de celui reçu (`encode_itip(method, object, stamp)`) | `crates/adapters/calendar/src/codec.rs` |
| Message iMIP : `multipart/mixed` [`multipart/alternative` [texte, `text/calendar; method=…`], `invite.ics`], `Message-ID` aléatoire, enveloppe = destinataires, copie pour Envoyés identique (port `ItipComposer`) | `crates/adapters/render/src/compose.rs` (`build_itip`) |
| Envoi par la file du compte (`SendItip`) ; invitations préparées avant l'enregistrement d'une réunion et mises en file après (`MeetingInvitations`, `CreateEvent`/`UpdateEvent::execute_inviting`) | `crates/application/src/calendar/imip.rs`, `events.rs` |
| Commandes `create_calendar_event` et `update_calendar_event` avec une réunion (`MeetingDto` : compte, invités revalidés, sujet et texte écrits par l'interface) ; organisateur, compte organisateur et participants de la fiche (`CalendarEventDto`) ; code `EventNotOrganizer` | `app/src-tauri/src/calendar/events.rs`, `ipc.rs` |
| Champ « Participants » (suggestions du compte qui envoie), « Envoyer les invitations depuis » (compte de l'agenda par défaut, figé pour une réunion existante), invitation écrite dans la langue de l'interface, participants d'une invitation reçue en lecture seule | `app/src/lib/event-editor.svelte.ts`, `meeting.ts`, `EventDialog.svelte`, `app.svelte.ts` |
| Réponse reçue par l'organisateur (`replied` : `REPLY`, utilisateur organisateur, expéditeur seul et non falsifié qui est le participant, participant déjà connu ; réponse à la série reportée sur ses occurrences modifiées, à une occurrence sur l'occurrence modifiée de même clé) | `crates/domain/src/calendar/itip/replies.rs` |
| Réponses appliquées à la réunion de l'organisateur après chaque synchronisation (`ApplyReceivedInvitations`) | `crates/application/src/calendar/invitations.rs` |
| Prévenir les participants (`notifiable` ; `update_notices` : `REQUEST` à tous, nouvelle série d'un découpage, `CANCEL` aux retirés ; `deletion_notices` : `CANCEL` de la réunion, d'une occurrence seule (`RECURRENCE-ID`) ou série écourtée ; `cancelled` : `STATUS:CANCELLED`, `SEQUENCE` + 1) ; changement d'horaire prévenu (`rescheduled`, `rescheduled_change` : début, journée entière, fin comparés en instants, répétition, date d'une occurrence ; événement par événement) : chaque participant hors l'organisateur repasse `NEEDS-ACTION`, `RSVP=TRUE` (`Event::awaiting_responses`), dans l'objet enregistré et envoyé ; modification mineure : réponses gardées ; découpage : série écourtée inchangée, nouvelle série comparée à l'occurrence découpée | `crates/domain/src/calendar/notices.rs`, `event.rs`, `object.rs` |
| Messages préparés avant l'enregistrement et mis en file après (`AttendeeNotices`, `execute_notifying` de `UpdateEvent`, `DeleteEvent`, `UpdateOccurrence`, `DeleteOccurrence`) | `crates/application/src/calendar/notices.rs`, `events.rs` |
| Argument `notice` (`AttendeeNoticeDto` : sujets et textes écrits par l'interface) de `update_calendar_event`, `delete_calendar_event`, `update_calendar_occurrence`, `delete_calendar_occurrence` ; compte organisateur retrouvé d'après l'organisateur, demande ignorée sinon | `app/src-tauri/src/calendar/notices.rs`, `events.rs`, `occurrences.rs`, `ipc.rs` |
| Question « Prévenir les participants ? » à l'enregistrement et à la suppression d'une réunion organisée (elle vaut confirmation de la suppression) ; mise à jour et annulation écrites dans la langue de l'interface ; décompte et réponse de chaque participant sur la fiche | `app/src/lib/attendee-notice.svelte.ts`, `meeting.ts` (`noticeOf`), `event-editor.svelte.ts`, `AttendeeNoticeDialog.svelte`, `EventDetailsDialog.svelte`, `App.svelte` |
| Actions des cartes en commandes du registre (groupe « Invitations ») : accepter, peut-être, refuser, proposer un autre horaire, ajouter à l'agenda, retirer de l'agenda, accepter ou refuser une proposition, chacune avec son raccourci (`Maj` + une lettre) ; disponibles seulement quand la carte du message ouvert les propose (`cardActions`, d'après le DTO décidé par Rust ; carte visée : celle du dernier message ouvert qui en propose) ; mêmes effets que les boutons de la carte (infobulle « Libellé — Touche »), aussi dans « Plus… » de la conversation | `app/src/lib/invitation-actions.svelte.ts`, `app.svelte.ts` (`registerAppCommands`, `openedInvitationActions`), `visible-actions.ts` (`readerActions`, `invitationMenuActions`), `MessageBody.svelte`, `InvitationResponse.svelte`, `CounterInvitation.svelte` ; tests `invitation-actions.test.ts`, `app-invitation-actions.test.ts`, `visible-actions.test.ts`, `InvitationResponse.test.ts`, `CounterInvitation.test.ts`, `docs.test.ts` |

### Clés des messages

`invitation_*` (carte et réponse, dont `invitation_change_*`,
`invitation_badge_update`, `invitation_add_to_calendar*`,
`invitation_remove_from_calendar*`), `calendar_pending_invitation` (nom
lu d'une invitation en attente), `imip_*` (sujet et texte d'une
invitation envoyée), `event_field_attendees`, `event_field_sender`,
`event_invitations_note`, `event_no_sender`, `event_organized_by`,
`err_event_not_organizer`, `err_invitation_action_unavailable`,
`err_calendar_no_primary`, `notice_*` (question « Prévenir les
participants ? »), `event_responses`, `event_response_*`,
`event_attendee_response`, `field_invitation_comment`,
`counter_*` (proposition d'un autre horaire).

### Vérifications et compléments

- Domaine : `crates/domain/src/calendar/itip/tests.rs`,
  `crates/domain/src/calendar/itip/updates/tests.rs` (versions, organisateur
  connu, mise à jour, occurrence, annulation, retrait, changements, carte),
  `crates/domain/src/calendar/reply/tests.rs` (réponse),
  `crates/domain/src/calendar/proposal/tests.rs` (proposition, refus reçu).
- Réponse : `crates/application/src/calendar/reply/tests.rs` (envoi,
  réponse silencieuse, changement d'avis, ajout à l'agenda, refus),
  invitation refusée masquée (`read_period_hides_declined_invitations`,
  `declined_invitations_are_not_found`, `invitation_refusee_sans_rappel`),
  `app/src-tauri/src/calendar/invitation_reply/tests.rs` (REPLY en file
  d'envoi contre SQLite réel, codes).
- Contrats : `calendar_codec_itip_contract` (faux et adaptateur),
  `invitation_store_contract` (faux et SQLite), `account_object` dans
  `calendar_store_contract`, invitation recopiée dans
  `gmail_body_reuse_contract`.
- Traducteur : `crates/adapters/calendar/tests/itip.rs` (méthode,
  paramètres inconnus, participants hors modèle, nom hostile, borne).
- Extraction : `crates/adapters/render/src/calendar_part/tests.rs`.
- Cas d'usage : `crates/application/src/calendar/invitations/tests.rs`,
  `crates/application/src/sync/tests.rs`
  (`invitations_received_are_linked_to_their_message`).
- Commandes contre SQLite réel : `app/src-tauri/src/calendar/invitations/tests.rs`,
  `a_pending_invitation_is_marked_in_the_period`,
  `app/src-tauri/src/calendar/invitation_actions/tests.rs` (ajout, retrait,
  annulation d'un autre expéditeur, carte d'une mise à jour).
- Interface : `invitation.test.ts`, `counter-proposal.test.ts`,
  `CalendarPlanning.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/invitations.e2e.mjs`.
- Invitations envoyées : domaine `crates/domain/src/calendar/imip/tests.rs`,
  `edit.rs` (réunion) ; contrat `itip_composer_contract` (faux et
  `lettre`, `crates/adapters/render/tests/imip.rs`, relu par
  l'extracteur des invitations reçues) ; interopérabilité sur des
  invitations Google et Outlook `crates/adapters/calendar/tests/imip_interop.rs` ;
  cas d'usage `crates/application/src/calendar/imip/tests.rs`,
  `events/meeting_tests.rs` ; Mailpit
  `crates/application/tests/integration_imip.rs` ; commandes
  `app/src-tauri/src/calendar/events/meeting_tests.rs` ; interface
  `meeting.test.ts`, `event-editor-meeting.test.ts`,
  `EventDialogMeeting.test.ts` ; scénario « organiser une réunion » de
  `invitations.e2e.mjs`.
- Mises à jour et annulations reçues : scénario « mises à jour et
  annulations reçues » de `invitations.e2e.mjs`.
- Une mise à jour d'un événement retiré par l'utilisateur ne l'y remet
  pas d'office : la carte propose de l'ajouter. Une annulation marque
  l'événement annulé sans le supprimer : la carte propose de le retirer.
- Réponses et participants prévenus : domaine
  `crates/domain/src/calendar/itip/replies/tests.rs`,
  `crates/domain/src/calendar/notices/tests.rs` ; cas d'usage
  `invitations/reply_tests.rs`, `events/notice_tests.rs` ; commandes
  `app/src-tauri/src/calendar/notices/tests.rs` ; interface
  `attendee-notice.test.ts`, `meeting.test.ts`,
  `event-editor-notice.test.ts`, `AttendeeNoticeDialog.test.ts`,
  `EventDetailsDialog.test.ts` ; scénario « suivre les réponses,
  prévenir les participants » de `invitations.e2e.mjs`.
- Une réponse ou une proposition d'horaire reçue vise la réunion que le
  compte organise où qu'elle soit rangée : dans ses agendas d'abord,
  sinon dans ceux de cet ordinateur (agenda proposé par défaut) ; que le
  compte l'organise est vérifié par le domaine (`organized_object`,
  `crates/application/src/calendar/invitations.rs` ; cas d'usage
  `invitations/reply_tests.rs`, `counter/tests.rs`).
- Les réponses des participants restent dans la boîte de réception
  (ni rangées ni marquées lues).
- Une invitation dont l'expéditeur n'est pas l'organisateur entre quand
  même dans l'agenda, comme dans Gmail ; la carte l'avertit.

### Proposition d'un autre horaire reçue (organisateur)

| Règle | Où |
|---|---|
| Commentaire (`COMMENT`, le premier) dans le modèle de l'événement, borné et contrôlé comme une description, lu et réécrit par le traducteur, gardé par le stockage | `crates/domain/src/calendar/event.rs` (`EventInput::comment`, `MAX_EVENT_COMMENT_CHARS`), `crates/adapters/calendar/src/codec.rs`, `convert.rs`, `crates/adapters/sqlite/src/calendar/record.rs` |
| Seul un participant connu propose (`check_attendee_sender` : un seul expéditeur, non falsifié, parmi les participants de la réunion de l'agenda) ; seul l'organisateur traite (`review_counter` : réunion organisée par une adresse du compte) ; état (`CounterState` : à traiter, acceptée, refusée, dépassée par une `SEQUENCE` plus récente, série ou occurrence affichée seulement) ; acceptée, la réunion prend l'horaire proposé, `SEQUENCE` + 1, chaque participant (hors l'organisateur) doit répondre de nouveau (`accepted_counter`, par la règle commune `notices::rescheduled`) ; une seule fois (`ensure_pending`) | `crates/domain/src/calendar/counter.rs` |
| Suite donnée gardée avec le message (port `CounterDecisionStore`, table `counter_decisions`, supprimée avec le message) | `crates/adapters/sqlite/src/invitations.rs`, migration 34 |
| Accepter : `REQUEST` à tous les participants ; refuser : `DECLINECOUNTER` au participant ; messages construits par le compositeur iTIP générique avant tout enregistrement (`AnswerCounter`) ; carte du message avec la proposition et l'horaire actuel (`ReadMessageInvitation`, `CounterView`) | `crates/application/src/calendar/counter.rs`, `invitations.rs` |
| Commandes `accept_counter`, `decline_counter` (message revalidé, sujet et texte écrits par l'interface, erreurs en codes dont `counter_not_pending`, envoi réveillé) ; `InvitationDto::counter` | `app/src-tauri/src/calendar/invitations.rs`, `ipc.rs` (`CounterDto`, `CounterStateDto`) |
| Carte « Proposition d'un autre horaire » : qui propose, horaire proposé et actuel, message du participant, état ; boutons visibles « Accepter la proposition » et « Refuser » tant qu'elle est à traiter ; sujet et texte lisible des messages dans la langue de l'utilisateur ; avertissement d'une proposition non reconnue | `app/src/lib/invitation-counter.ts`, `invitation.ts` (`organizerWarning`), `app/src/components/CounterInvitation.svelte`, `MessageBody.svelte` |

Clés des messages : `proposal_*`, `err_counter_not_pending`.

Vérifications : `crates/domain/src/calendar/counter/tests.rs`,
`counter_decision_contract` (faux et SQLite),
`crates/adapters/calendar/tests/itip.rs`
(`commentaire_lu_dans_le_modele_et_reecrit`),
`crates/application/src/calendar/counter/tests.rs`,
`app/src-tauri/src/calendar/invitations/tests.rs`,
`invitation-counter.test.ts`, `invitation.test.ts`, scénario
« proposition d'un autre horaire reçue » de
`app/e2e/specs/invitations.e2e.mjs`.

### Agenda en ligne qui envoie lui-même les invitations

ADR-019 (« Invitations (RFC 6638) »).

| Règle | Où |
|---|---|
| Envoi annoncé par le serveur (`ServerScheduling` : `calendar-auto-schedule` lu dans l'en-tête `DAV`, `schedule-inbox-URL` et `schedule-outbox-URL` citées revalidées par `SecretOrigin::cite`, adresses `mailto:` de `calendar-user-address-set`, au plus `MAX_SCHEDULING_ADDRESSES`) ; le serveur envoie pour une adresse (`sends_for` : annonce, boîte d'envoi, adresse du compte) | `crates/domain/src/calendar/remote/scheduling.rs` |
| Voie d'un message iTIP (`invitation_route` : `REQUEST`, `CANCEL`, `REPLY` par le serveur s'il envoie pour l'expéditeur, sinon par mail ; `COUNTER`, `DECLINECOUNTER` toujours par mail) ; agent écrit sur une réunion enregistrée (`schedule_agent_for` : `ScheduleAgent::Server`, aucun paramètre `SCHEDULE-AGENT`, sinon `CLIENT`) | `crates/domain/src/calendar/remote/scheduling.rs`, `remote.rs` (`ScheduleAgent`), `crates/adapters/calendar/src/codec.rs` (`set_schedule_agent`) |
| Envoi mémorisé avec les réglages du compte (port `ServerSchedulingStore`, table `caldav_scheduling`, oubliée en déliant ; `calendar_scheduling` : agenda relié en écriture seulement) ; lu par `CalDavClient::scheduling` (`PROPFIND` du principal : `schedule-inbox-URL`, `schedule-outbox-URL`, `calendar-user-address-set`, au plus `MAX_USER_ADDRESSES` ; `OPTIONS` : en-tête `DAV`, au plus `MAX_DAV_HEADERS` valeurs) ; boîte de réception jamais proposée comme agenda | `crates/domain/src/ports.rs`, `crates/adapters/sqlite/src/calendar/scheduling.rs`, migration 38, `crates/adapters/webdav/src/caldav.rs` (`scheduling`), `xml.rs` (`SCHEDULING_PROPFIND`), `client.rs` (`Answer::dav`) |
| Synchronisation de l'agenda en ligne : envoi relu à chaque passage (sans réponse : le dernier mémorisé), réunions écrites avec l'agent du compte (`schedule_agent_for`) seulement si elles ont été modifiées ici après la liaison de leur agenda (`push_agent`, date de liaison `linked_at` posée par la base, migration 39), sinon `CLIENT` : une réunion déjà là à la liaison n'est jamais renvoyée par le serveur ; boîte de réception traitée après les agendas, échec sans effet sur la synchronisation et journalisé sans détail ; adresses du compte et traducteur fournis au point d'assemblage (`ServerSchedulingSupport`) | `crates/application/src/calendar/online.rs` (`with_server_scheduling`, `refresh_scheduling`), `crates/domain/src/calendar/remote.rs` (`push_agent`), `crates/adapters/sqlite/migrations/0039_date_de_liaison.sql`, `app/src-tauri/src/calendar/online.rs` (`server_scheduling`), `state.rs` |
| Cas d'usage des réunions : la voie consultée avant tout mail (`MeetingInvitations::prepare_for`, `AttendeeNotices::prepare_for`, `CreateEvent`, `UpdateEvent`, `DeleteEvent`, `UpdateOccurrence`, `DeleteOccurrence`, `RespondToInvitation`, `AnswerCounter::accept`) | `crates/application/src/calendar/events.rs`, `imip.rs`, `notices.rs`, `reply.rs`, `counter.rs` |
| Boîte de réception d'agenda (`ProcessServerInbox`) : lue seulement si le serveur envoie et que la boîte est sur l'origine du compte, au plus `MAX_MULTIGET_HREFS` messages par passage, lus hors du runtime en temps borné, appliqués par le même chemin que le courrier (`apply_itip` ; expéditeur présumé `inbox_sender`, sans attestation) ; seuls les messages appliqués sont supprimés (`If-Match`), les autres laissés sur le serveur et sautés tant que leur ETag ne change pas (`SeenInboxMessages`, en mémoire par compte, oubliée en déliant ; les messages vus ne prennent pas la place des nouveaux) ; envoi relu et mémorisé (`RefreshServerScheduling`) | `crates/domain/src/calendar/remote/scheduling.rs` (`SeenInboxMessages`), `crates/application/src/calendar/scheduling.rs`, `online.rs` (`inbox_seen`), `invitations.rs` (`apply_itip`, `Delivery`) |
| Commande `invitation_route` (agenda et compte revalidés, `InvitationRouteDto`) ; note du dialogue « Votre agenda en ligne enverra l'invitation… » relue quand l'agenda, le compte ou la présence d'invités change, réponse périmée ignorée | `app/src-tauri/src/calendar/scheduling.rs`, `app/src/lib/event-editor.svelte.ts` (`refreshInvitationRoute`), `EventDialog.svelte` |

Clés des messages : `event_invitations_note_server`.

Vérifications : `crates/domain/src/calendar/remote/scheduling/tests.rs`,
`crates/adapters/calendar/tests/resource.rs`,
`server_scheduling_store_contract` et `caldav_scheduling_contract`
(faux, SQLite et client HTTPS : `crates/adapters/webdav/tests/caldav.rs`),
`crates/application/src/calendar/scheduling/tests.rs`,
`crates/application/src/calendar/online/tests.rs`,
tests `*aucun_mail` de `crates/application/src/calendar/events/`,
`reply/tests.rs`, `counter/tests.rs`, `event-editor-meeting.test.ts`,
scénario `app/e2e/specs/online-calendar-scheduling.e2e.mjs` (faux serveur
qui annonce `calendar-auto-schedule`, note de la fenêtre d'une réunion).

## Agenda : import d'un fichier vCalendar 1.0 (.vcs)

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Importer un ancien
fichier d'agenda (.vcs) »). Décision : ADR-018 (lecture par le port
`CalendarCodec`, entrées hostiles bornées).

### Règles et code

| Règle | Où |
|---|---|
| `UID` absent : empreinte stable du début, de la fin, du titre et de la répétition (deux FNV-1a de 64 bits, champs préfixés de leur longueur), suffixe `@vcalendar.norelly` ; même fichier, mêmes `UID`, doublons reconnus par le plan d'import | `crates/domain/src/calendar/codec.rs` (`derived_uid`) |
| Reconnaissance (`BEGIN:VCALENDAR` en tête, `VERSION:1.0` avant le premier composant), texte du fichier (BOM UTF-8 ou UTF-16, UTF-8, repli Windows-1252), puis traduction en iCalendar relu par le même chemin (mêmes validations, mêmes bornes `MAX_ICALENDAR_BYTES` et `MAX_ICALENDAR_EVENTS`, événements écartés à la traduction ajoutés à `skipped`) | `crates/adapters/calendar/src/codec.rs` (`decode`), `crates/adapters/calendar/src/text.rs`, `crates/adapters/calendar/src/vcal.rs` (`is_vcalendar_1`, `translate`) |
| Lignes dépliées (espace en tête, saut souple quoted-printable, linéaire), `ENCODING=QUOTED-PRINTABLE` (ou paramètre nu) et `CHARSET` décodés, échappements 1.0 résolus puis réécrits pour iCalendar | `crates/adapters/calendar/src/vcal.rs` (`logical_lines`, `Property`, `unescape`, `escape`) |
| Heures : `Z` gardé ; heure sans `Z` rapportée en UTC par `TZ` et les périodes `DAYLIGHT` (au plus `MAX_DAYLIGHT_PERIODS`, décalage d'au plus `MAX_OFFSET_HOURS`), flottante sans `TZ` ; journée entière (date seule, minuit à minuit ou à 23 h 59 en heure locale, `X-EPOCAGENDAENTRYTYPE` `ANNIVERSARY` ou `EVENT` à minuit) : début, fin exclue, `UNTIL` et exceptions en dates | `crates/adapters/calendar/src/vcal.rs` (`parse_moment`, `Zone`, `VEvent::all_day`) |
| `RRULE` 1.0 (`D`, `W`, `MP`, `MD`, `YM`, `YD`, rangs `n+`/`n-`, `LD`, `$` ignoré, au plus `MAX_RULE_TOKENS` morceaux) → `FREQ`, `INTERVAL`, `BYDAY`, `BYMONTHDAY`, `BYMONTH`, `BYYEARDAY` ; `#n` → `COUNT`, `#0` sans fin, date → `UNTIL`, rien → `COUNT=2` (valeur par défaut de vCalendar 1.0) ; règle illisible, seconde règle ou liste d'heures : événement écarté | `crates/adapters/calendar/src/vcal.rs` (`translate_rule`) |
| Sélecteur du système : extension `.vcs` proposée avec les extensions iCalendar, libellé du filtre et refus de format nommant les deux formats | `app/src-tauri/src/calendar/import.rs` (`CALENDAR_FILE_EXTENSIONS`), `app/messages/{fr,en}.json` (`calendar_import_pick_filter`, `err_calendar_import_unknown_format`) |
| Premier `DALARM`, sinon `AALARM` : rappel `DISPLAY` relatif au début (même repère UTC ou local, sinon ignoré) | `crates/adapters/calendar/src/vcal.rs` (`alarm_offset`, `duration`) |
| Repris : `DESCRIPTION`, `LOCATION`, `CATEGORIES`, `RESOURCES` (listes `;` → `,`), `CLASS`, `PRIORITY`, `SEQUENCE`, `STATUS` (`CONFIRMED`, `TENTATIVE`), `TRANSP` (0 occupé, sinon libre), `DCREATED` → `CREATED`, `LAST-MODIFIED` (UTC), `URL`, `EXDATE`, `RDATE`, propriétés `X-` de nom sûr ; ignorés : participants, pièces jointes, `EXRULE`, autres alarmes ; `VTODO` et composants imbriqués sautés, événement non fermé écarté | `crates/adapters/calendar/src/vcal.rs` (`VEvent::read`, `translate`) |

### Vérifications et compléments

- Domaine : `codec.rs` (`UID` dérivé stable, valide, séparation des
  champs).
- Adaptateur : `vcal.rs` (reconnaissance, décalages, heures, durées,
  règles, tâches et composants imbriqués, échappements, propriété de
  traduction sans panique), `text.rs` (encodages).
- Exports réels : `crates/adapters/calendar/tests/import_vcalendar.rs`
  sur `tests/fixtures/import/{outlook,nokia,sony_ericsson}.vcs` (import
  puis réimport ignoré, `TZ`/`DAYLIGHT`, journées entières, règles,
  rappels, quoted-printable, Windows-1252, UTF-16, fins de ligne CRLF,
  `UID` dérivés, borne d'événements, traduction plus grande que la
  borne d'octets refusée) ; propriété `codec.rs`
  (`translation_is_bounded_like_a_file` : traduction lue seulement si
  elle tient sous la borne).
- Fuzzing : `fuzz/fuzz_targets/ical_parse.rs` rejoue chaque entrée
  précédée d'un en-tête vCalendar 1.0.
- Commande : `app/src-tauri/src/calendar/import/tests.rs` (`.vcs` proposé
  par le sélecteur, fichier vCalendar décodé).
- Scénario de bout en bout : `app/e2e/specs/calendar-import.e2e.mjs`
  (export `.vcs` d'Outlook importé dans un nouvel agenda, réimporté sans
  doublon).

## Agenda : s'abonner à un agenda publié par lien

Fiche : [agenda.md](../fonctionnel/agenda.md) (« S'abonner à un agenda
publié »). Décision : ADR-018 ; transport comme CardDAV (ADR-002,
ADR-014).

### Règles et code

| Règle | Où |
|---|---|
| Lien du flux : `webcal://`, `webcals://` traduits en `https://`, sans schéma HTTPS supposé, `http://` et autres schémas refusés, sans identifiants, hôte validé (refusé s'il se termine par un nombre sans être une IPv4 pointée complète : `2130706433`, `127.1`, `0x7f000001`), chemin canonique sans `.` ni `..`, requête gardée (jeton), fragment retiré ; un `://` dans la requête n'est pas un schéma ; chemin et requête gardés en `Secret`, `expose` rend un `Secret` ; `Debug` limité à l'origine, pas de `Display` ; origine (crochets autour d'une IPv6) relue à l'identique | `crates/domain/src/calendar/subscription.rs` (`FeedUrl::parse`, `FeedUrl::expose`, `FeedUrl::origin`, `FeedOrigin`) |
| Redirection : HTTPS seulement, toute origine (flux public) sauf, depuis un hôte public, une adresse IP littérale locale ou réservée, ou `localhost` et ses sous-domaines ; `MAX_FEED_REDIRECTS` au plus ; flux public (d'après l'adresse de la première réponse, sans mandataire) : redirections résolues vers des adresses publiques seulement ; derrière un mandataire, jamais en direct | `subscription.rs` (`FeedUrl::redirect`, `FeedUrl::redirects_stay_public`), `crates/domain/src/reading.rs` (`is_public_address`) |
| Validateurs du rafraîchissement conditionnel (`ETag`, `Last-Modified`) : ASCII visible, bornés ; jamais renvoyés à une autre origine après une redirection | `subscription.rs` (`FeedValidators`, `FeedValidators::toward`) |
| Lien rangé au trousseau sous l'identifiant de son lien, jamais repris (un abonnement ne lit jamais le lien d'un abonnement supprimé) ; échec gardé `link_unavailable` quand il y manque ou n'y est plus lisible | `crates/domain/src/ports.rs` (`SecretKey::for_calendar_feed`), `subscription.rs` (`FeedLinkId`, `FeedFailure::LinkUnavailable`) |
| Rappels (`VALARM`) d'un flux jamais repris | `subscription.rs` (`feed_objects`), `crates/domain/src/calendar/object.rs` (`CalendarObject::without_reminders`) |
| Échéance : `REFRESH_INTERVAL_SECONDS` après un succès, `RETRY_INTERVAL_SECONDS` après un échec, tout de suite s'il n'a jamais été essayé ou si l'horloge a reculé ; prochain réveil du planificateur | `subscription.rs` (`Subscription::refresh_due`, `next_refresh_at`) |
| Un abonnement par lien (écritures d'un même lien confondues, vérifié par le stockage sur l'empreinte, même en cas de course) ; nom saisi, ou l'hôte du lien ; un objet par `UID` dans un flux ; cause d'un échec gardée (`FeedFailure`, code stable) | `subscription.rs` (`SubscriptionError`, `subscription_name`, `feed_objects`, `FeedFailure`), `CalendarSubscriptionStore::is_subscribed_to`, `CalendarStoreError::AlreadySubscribed` |
| Agenda abonné en lecture seule : stockage (`CalendarStoreError::ReadOnlyCalendar`), cas d'usage (création, modification, déplacement, suppression ; fiche non modifiable) | `subscription.rs` (`is_read_only`), `crates/application/src/calendar/events.rs` (`check_writable`, `editable_in`), `crates/adapters/sqlite/src/calendar.rs` |
| Ports : récupération conditionnelle (`CalendarFeedFetcher`, `FeedFetch`, `FeedError` sans adresse) et stockage (`CalendarSubscriptionStore` : création atomique de l'agenda et de l'abonnement, `AlreadySubscribed` pour un lien déjà abonné, contenu remplacé d'un seul tenant, flux inchangé, échec, liens des abonnements supprimés à effacer du trousseau) | `crates/domain/src/ports.rs` |
| Client HTTPS : `https_only`, certificats de la plateforme sans exception, ni cookies ni `Referer`, User-Agent `Norelly`, redirections jamais automatiques, `If-None-Match` et `If-Modified-Since` (à l'origine qui les a donnés seulement), corps borné à `MAX_FEED_BYTES` ; redirections d'un flux public par un client sans mandataire dont la résolution DNS ne rend que des adresses publiques, sauf derrière un mandataire (`HTTPS_PROXY`, `ALL_PROXY`, détecté au point d'assemblage) où elles restent sur le client du mandataire | `crates/adapters/webdav/src/feed.rs` (`CalendarFeedClient`, `PublicOnly`), `app/src-tauri/src/state.rs` (`https_proxy_configured`) |
| Table `calendar_subscriptions` (migration 36) : identifiant de lien jamais repris (`AUTOINCREMENT`), origine et empreinte SHA-256 unique du lien, jamais le lien ; supprimée avec son agenda, chaque suppression retenue dans `calendar_feed_links_to_forget` (déclencheur) ; contenu remplacé dans une transaction | `crates/adapters/sqlite/src/calendar/subscriptions.rs` (`feed_fingerprint`) |
| S'abonner (flux lu avant toute création ; lien rangé au trousseau, rien de créé sans lui, un lien refusé reste à effacer), rafraîchir (lien relu du trousseau ; un échec garde la dernière version et sa cause), abonnements dus, se désabonner ; liens des abonnements supprimés effacés du trousseau (tenus pour effacés seulement si le trousseau l'a fait) en tâche de fond après une suppression, après un abonnement raté par une erreur du trousseau propre à son lien, et au démarrage dans une tâche à part du planificateur, sans verrou commun avec l'abonnement ; arrêt au premier refus d'un trousseau verrouillé ou indisponible (une seule invite), demandes simultanées fusionnées (au plus une passe de plus), indisponibilité journalisée une fois par session ; décodage hors du runtime async ; planificateur (pause minimale, réveil quand un abonnement change) | `crates/application/src/calendar/subscriptions.rs` (`Subscriptions`, `Subscriptions::forget_links`, `Subscriptions::forget_links_reported`, `SubscriptionFailure::relaunches_forgetting`, `run_subscription_scheduler`), `crates/domain/src/ports.rs` (`SecretStoreError::concerns_whole_keyring`) |
| Commandes `subscribe_calendar`, `refresh_calendar_subscription`, `unsubscribe_calendar` (lien, nom, couleur revalidés ; erreurs en codes `calendar_feed_*`, `calendar_already_subscribed`, `calendar_read_only`, `secret_store`) ; `unsubscribe_calendar` et `delete_calendar` lancent l'effacement du lien sans l'attendre, `subscribe_calendar` aussi après un refus du trousseau propre au lien ; `CalendarDto::subscription` (hôte, dernier succès, cause d'échec dont `link_unavailable` ; jamais le lien) ; planificateur lancé au démarrage, `CalendarSubscriptionEventDto` ; trousseau des liens (`FeedLinks` : effacement réel exigé), trousseau du système recherché de nouveau s'il manquait (`KEYRING_REOPEN_DELAY`), trousseau en mémoire pour les tests | `app/src-tauri/src/calendar/subscriptions.rs` (`SubscriptionServices::forget_links_later`), `calendar.rs` (`list_calendars`, `delete_calendar`), `lib.rs`, `state.rs` (`AppSecretStore`, `FeedLinks`, `AppKeyring`), `test_app.rs`, `ipc.rs` |
| « S'abonner à un agenda… » sous la liste des agendas (commande `calendar.subscribe`), dialogue (lien, nom facultatif, couleur) ; icône de lecture seule et d'échec ; menu « ⋯ » : Rafraîchir, Renommer…, Changer la couleur…, Se désabonner… ; agenda abonné jamais proposé pour un nouvel événement ; fiche d'un événement abonné expliquée | `app/src/lib/visible-actions.ts` (`calendarListActions`), `app/src/lib/app.svelte.ts`, `app/src/lib/calendar-manage.svelte.ts` (`writableCalendars`, `feedFailureText`), `CalendarList.svelte`, `CalendarDialog.svelte`, `DeleteCalendarDialog.svelte`, `EventDetailsDialog.svelte`, `App.svelte` |

Clés des messages : `calendar_subscri*`, `calendar_unsubscribe*`,
`calendar_refresh*`, `calendar_field_url`, `calendar_url_placeholder`,
`calendar_field_name_optional`, `calendar_name_from_link`,
`calendar_read_only_event`, `cmd_calendar_subscribe*`,
`field_calendar_feed_url`, `err_calendar_feed_*`,
`err_calendar_already_subscribed`, `err_calendar_read_only`.

Vérifications : `crates/domain/src/calendar/subscription/tests.rs`,
`calendar_subscription_contract` (faux et SQLite),
`crates/adapters/sqlite/src/calendar/tests.rs`
(`the_feed_link_never_reaches_the_database`,
`a_feed_fingerprint_is_the_sha256_of_the_canonical_link`,
`a_reused_calendar_id_never_reuses_a_feed_link`),
`app/src-tauri/src/state.rs`
(`a_feed_link_is_not_forgotten_while_the_keyring_is_unavailable`,
`a_keyring_started_after_the_application_is_found_later`,
`a_missing_keyring_is_not_searched_for_at_every_secret`),
`calendar_feed_fetcher_contract` (faux client et client HTTPS contre le
faux serveur de flux, `crates/adapters/webdav/tests/feed.rs`, dont
`validators_do_not_follow_a_redirect_to_another_origin` et
`a_public_feed_never_redirects_to_the_local_network` ; résolution
publique : `only_public_addresses_are_kept`,
`a_name_of_the_local_machine_is_refused` dans `feed.rs`),
`crates/application/src/calendar/subscriptions/tests.rs`,
`crates/application/tests/hostile_message_sql.rs`
(`trapped_subscriptions_cannot_alter_the_database`),
`crates/application/src/calendar/events/tests.rs`
(`a_subscribed_calendar_is_read_only`),
`app/src-tauri/src/calendar/subscriptions/tests.rs`,
`calendar-manage.test.ts`, `CalendarList.test.ts`,
`visible-actions.test.ts`, cible de fuzz `feed_url`, scénario
`app/e2e/specs/calendar-subscription.e2e.mjs`.

## Agenda en ligne d'un compte (CalDAV)

Fiche : [agenda.md](../fonctionnel/agenda.md) (« Agenda en ligne d'un
compte »). Décision : ADR-019 ; transport comme CardDAV (ADR-002,
ADR-014).

### Règles et code

| Règle | Où |
|---|---|
| Adresse et identifiant proposés d'après l'adresse du compte (fournisseur connu, sinon son domaine) | `crates/domain/src/calendar/remote.rs` (`link_proposal`, `Provider::for_domain`) |
| Découverte : table des fournisseurs, puis cible SRV `_caldavs._tcp` (`srv_server`), enfin adresse bien connue et racine du serveur saisi (`discovery_candidates`, `CandidateSource`) ; aucune recherche SRV depuis le serveur d'un fournisseur connu (`srv_lookup_wanted`) ; refus `401` ou `403` (`CalDavError::Unauthorized`) d'une adresse essayée avec le secret : arrêt, aucun autre hôte essayé, même reçu avant tout envoi du secret (`403` direct, `401` sans défi Basic) ; `404`, `5xx` ou réponse sans agenda : adresse suivante ; hôte à confirmer sondé sans identifiants qui refuse ainsi : adresse suivante (`OnlineCalendars::explore`, `status_error`) ; mot de passe envoyé seulement après un défi `401` Basic ; toute adresse suivie (citée, redirection, `MAX_DAV_REDIRECTS` au plus) admise par l'origine du secret (`SecretOrigin::allows`, `SecretOrigin::cite`) | `remote.rs`, `crates/domain/src/discovery.rs` (`SrvService::Caldavs`), `crates/adapters/webdav/src/caldav.rs` |
| Hôte à confirmer avant l'envoi du secret : cible SRV qui n'est ni l'origine saisie (hôte et port, `DavUrl::same_origin`) ni un hôte du fournisseur connu du domaine, ou mot de passe du courrier vers un hôte qui n'est ni le serveur ni un hôte autorisé du fournisseur du domaine (`requires_host_confirmation`) ; sondé sans identifiants (`CalDavClient::probe`), montré (`confirmation_host`) ; confirmé ou écarté (« Ne pas envoyer » : origine écartée pour toute la découverte, adresse suivante essayée) avec l'hôte montré et l'identifiant de l'étape (`DiscoveryStep::ConfirmHost { step }`, `confirm_step`), seulement comparés à ceux gardés en Rust (`OnlineCalendarError::HostChanged` s'ils diffèrent, rien d'envoyé ni retiré ; l'interface oublie alors la recherche, `forgetOnlineCalendarSearch`) ; une étape à la fois (`DiscoveryState::Exploring`), numéro de recherche (`generation`) : une étape lente d'une recherche remplacée ou oubliée n'est jamais remise, son exploration s'arrête avant toute nouvelle requête (`is_current`), la liaison n'oublie que la découverte qu'elle relie et, sous le verrou de synchronisation du compte, refuse un compte déjà relié avant tout accès au trousseau (`AlreadyLinked` : le secret en service n'est jamais remplacé) ; liaison en échec : mot de passe effacé du trousseau, sauf si le compte se trouve relié avec exactement les réglages de cette liaison (enregistrée avant l'erreur : erreur rendue, mot de passe gardé), le mot de passe du courrier est lu au trousseau après l'inscription de la découverte dans l'état `DiscoveryState::ReadingSecret` (refusé par la confirmation et la liaison ; un oubli, une purge ou une nouvelle recherche pendant la lecture l'emportent, le secret lu est oublié ; lecture en échec : découverte retirée), une confirmation rejouée ne retire pas les agendas trouvés ; découverte gardée `DISCOVERY_TTL_SECONDS` au plus (`discovery_expired`, horloge en paramètre), purgée pour tous les comptes à chaque découverte et à chaque réveil du planificateur (`purge_expired_discoveries`), oubliée à la fermeture de la fenêtre ; délai de purge : sans fermeture de la fenêtre ni nouvelle découverte, le secret d'une découverte échue reste en mémoire jusqu'au réveil suivant du planificateur, soit environ `DISCOVERY_TTL_SECONDS` + `MAX_CALENDAR_SYNC_SLEEP` (10 + 5 min), davantage si une synchronisation longue retarde ce réveil ; une découverte échue n'est plus reprise (confirmation, refus, liaison : `discovery_expired` vérifié à chaque appel) | `remote.rs`, `crates/adapters/webdav/src/caldav.rs` (`probe`), `client.rs` (`send_anonymous`), `crates/application/src/calendar/online.rs` (`OnlineCalendars::discover`, `confirm_host`, `skip_host`, `forget_discovery`, `purge_expired_discoveries`, `run_calendar_sync_scheduler`, `DiscoveryStep`) |
| « Même mot de passe que le courrier » refusé pour un compte OAuth (`OnlineCalendarError::MailPasswordOAuth`, code `online_calendar_mail_password_oauth`) : la clé du courrier y garde le jeton de rafraîchissement ; case masquée dans la fenêtre | `online.rs` (`OnlineAccount`), `app/src-tauri/src/calendar/online.rs`, `OnlineCalendarDialog.svelte` |
| Agendas proposés : collections d'événements seulement (`accepts_events` ; les listes de tâches sont proposées à part, ligne suivante), lecture seule sans `write-content` (`writable`), nom nettoyé et couleur relue (`clean_calendar_name`, `parse_calendar_color`), agenda par défaut (`schedule-default-calendar-URL`) relié à l'agenda principal du compte (`proposed_calendars`, `plan_links`) ; choix revalidé parmi la dernière découverte gardée en Rust (`chosen_calendars`, `LinkChoiceError`) | `remote.rs`, `crates/application/src/calendar/online.rs` |
| Listes de tâches (complément du 2026-12-04) : collections dont l'ensemble des composants cite `VTODO` proposées à part (`accepts_tasks`, `proposed_task_lists`, `RemoteCalendar::tasks`, `DiscoveryStep::Calendars` et `OnlineCalendarSearchDto.task_lists`), une collection mixte l'étant aussi comme agenda ; choix des agendas et des listes revalidé parmi la dernière découverte, des listes seulement admis, rien refusé (`chosen_collections`) ; chaque liste reliée à une nouvelle liste locale nommée sans collision (`plan_task_list_links`) ; liaison défaite si les listes ne peuvent pas être reliées (`link_with_task_lists`) ; même moteur que les agendas, plan générique (`SyncObject`, `plan_sync`, `guard_actions`, `remote_view`, `fetch`), ressource reprise seulement si elle porte une seule tâche (`read_task_resource`), et comme événement seulement si elle ne porte aucune tâche, lue ou écartée (`read_resource` ; symétrique pour une liste, `read_task_resource`) : ressource mixte non conforme marquée (`FetchedResource::foreign_part`), laissée de côté, jamais réécrite ni supprimée, même reliée et modifiée ou supprimée ici (`plan_sync` : remise à plus tard, version jamais retenue ; suppression ici sans suppression sur le serveur), tests `a_resource_that_also_holds_a_task_is_never_rewritten`, `a_linked_event_whose_server_version_gains_a_task_is_never_written` ; ressource inchangée à réécrire ou supprimer (objet relié modifié, absent ou supprimé ici) relue d'abord dans une collection modifiable, pour qu'un lien noué par une version qui ne voyait pas la tâche ne la réécrive jamais sans elle (`hrefs_to_fetch`, `plan_sync` : part de l'autre lien, jamais écrite ; lecture remise à plus tard, écriture en attente), tests `resources_about_to_be_written_over_are_read_first`, `an_unchanged_resource_read_again_with_a_task_is_never_written`, `an_anterior_link_to_a_mixed_resource_is_not_rewritten`, `an_anterior_link_to_a_mixed_resource_is_not_deleted`, dates d'un VTODO (`last_modified`), tâches égales aux horodatages près (`same_task`) ; déliaison et suppression d'une liste : lien oublié, listes et tâches gardées ici, rien supprimé sur le serveur ; modification locale d'une liste reliée : son compte dû (`LocalTaskChanges`, `CalendarSyncControl::local_task_change`, `AppState::task_list_changed`) ; port `TaskSyncStore`, tables `caldav_task_lists` et `caldav_task_resources`, révision et date des tâches posées par déclencheur (migration 44) ; `NoTaskSync` : aucune liste | `crates/domain/src/calendar/remote/tasks.rs`, `remote.rs`, `crates/domain/src/ports.rs`, `crates/adapters/webdav/src/caldav.rs`, `crates/adapters/sqlite/src/tasks/remote.rs`, `crates/adapters/sqlite/migrations/0044_taches_en_ligne.sql`, `crates/application/src/calendar/online.rs` (`sync_task_list`, `apply_task`), `app/src-tauri/src/calendar/online.rs`, `state.rs` |
| Liste de tâches reliée sans droit d'écriture en lecture seule (`is_task_list_read_only`) : création, modification, case, suppression, import et tâche répétée refusés par le stockage avant toute écriture (`TaskStoreError::ReadOnlyList`, code `task_list_read_only`), la synchronisation seule l'écrit ; `TaskListSummary.read_only` et `TaskListDto.read_only` décidés en Rust ; interface : cadenas dans le panneau, vue en consultation (ni champ d'ajout, ni case active, ni Modifier ni Supprimer, note) ; la liste se renomme et se supprime ici ; tâche reprise : lien vers un mail d'ici gardé, jamais envoyé (`pulled_task`) | `crates/domain/src/ports.rs`, `crates/domain/src/calendar/remote/tasks.rs`, `crates/adapters/sqlite/src/tasks.rs` (`is_list_read_only`, `touches_read_only_list`), `crates/test-support/src/tasks_contracts.rs`, `app/src-tauri/src/tasks.rs`, `ipc.rs`, `app/src/lib/errors.ts`, `TaskLists.svelte`, `TasksView.svelte` |
| Fenêtre « Agenda en ligne… » : listes de tâches proposées sous les agendas, toutes cochées, nom de repli d'une liste (`online_calendar_list_fallback_name`), listes seules admises (`canLink`), état : listes reliées et celles en lecture seule | `app/src/lib/online-calendar.svelte.ts` (`listChoices`, `chosenLists`, `toggleList`, `link`), `app/src/components/OnlineCalendarDialog.svelte` |
| Synchronisation : la dernière modification gagne (`last_modified`, révision et date posées par déclencheur), rien ne disparaît sans suppression d'un côté, écritures conditionnelles (`If-Match`, `If-None-Match: *`), jeton `sync-collection` refusé : liste complète ; état de la collection retenu seulement après une synchronisation achevée (un agenda en lecture seule n'attend aucune écriture : ses objets d'ici restent ici, `guard_actions`) ; objets du serveur lus hors du runtime async en au plus `OBJECT_READ_TIMEOUT`, au-delà laissés de côté (`read_off_runtime`, `ReadTimedOut`) ; au plus `MAX_READ_TIMEOUTS_PER_SYNC` lectures trop longues par synchronisation d'un compte, les objets restants remis au passage suivant, jamais supprimés ; marques propres au poste jamais reprises du serveur (`pulled_object`, `CalendarObject::with_local_marks_of`) ; adresses d'agenda relues en base revalidées contre l'origine des réglages avant tout envoi du secret, sinon signalées et sautées (`allowed`) ; bornes `MAX_REMOTE_OBJECTS`, `MAX_OBJECT_BYTES`, `MAX_MULTIGET_HREFS` ; objet ou tâche d'ici illisible (ligne abîmée, colonne au-delà de sa borne, jamais chargée : `local_objects` et `local_tasks` bornés, `TASK_COLUMNS`, `LOCAL_EVENTS`) rendu à part par son `UID` (`LocalObjects::unreadable`, `unnamed` si l'`UID` lui-même ne se lit pas) et jamais pris pour une suppression ici : `hold_unreadable` remet à plus tard toute action sur sa ressource reliée (ni `DeleteRemote`, ni `PushUpdate`, ni reprise, ni oubli du lien) et toute reprise du même `UID`, tests `linked_object_unreadable_here_is_never_deleted_there`, `a_linked_object_unreadable_here_stays_on_the_server`, `une_tache_reliee_illisible_ici_reste_sur_le_serveur`, `unreadable_tasks_are_reported_apart_to_the_sync`, `unreadable_objects_are_reported_apart_to_the_sync` | `remote.rs`, `crates/domain/src/calendar/object.rs`, `crates/adapters/sqlite/src/tasks/remote.rs`, `crates/application/src/calendar/online.rs`, `crates/application/src/calendar.rs` (`read_off_runtime`), `crates/adapters/webdav/src/caldav.rs`, `crates/adapters/sqlite/src/calendar/remote.rs` |
| Mot de passe au trousseau seulement (`SecretKey::for_caldav`, `caldav:<compte>:password`), recopié depuis celui du courrier en Rust (`PasswordChoice::SameAsMail`), effacé à la déliaison et à la suppression du compte | `crates/domain/src/ports.rs`, `online.rs`, `crates/application/src/accounts.rs` |
| Liaison en erreur : le mot de passe rangé n'est gardé que si la relecture des réglages prouve que cette liaison est enregistrée ; relecture elle-même en échec, il est effacé (la liaison, si elle était enregistrée, reste sans mot de passe : la synchronisation échoue jusqu'à ce que l'agenda soit délié puis relié) | `online.rs` (`link`), tests `a_link_recorded_before_an_error_keeps_its_password`, `a_link_not_recorded_forgets_its_password`, `a_failed_link_whose_settings_cannot_be_reread_forgets_its_password`, `a_recorded_link_whose_settings_cannot_be_reread_is_left_without_password` |
| Ports `CalDavClient` et `CalendarSyncStore` ; tables `caldav_accounts`, `caldav_calendars`, `caldav_resources` (migration 37) ; agenda en lecture seule refusé à l'écriture | `ports.rs`, `crates/adapters/sqlite/migrations/0037_agenda_en_ligne.sql`, `crates/adapters/sqlite/src/calendar.rs` (`is_read_only`) |
| Agenda en ligne sans droit d'écriture en lecture seule (`remote::is_read_only`), comme un agenda abonné, dans les cas d'usage (`ReadOnlyCalendars` : `check_writable`, `editable_in`) et dans `CalendarDto.read_only` décidé en Rust ; interface : jamais destination d'un nouvel événement, d'un déplacement ou d'un import (`writableCalendars`), cadenas dans la liste, fiche en consultation expliquée | `crates/domain/src/calendar/remote.rs`, `crates/application/src/calendar/events.rs`, `app/src-tauri/src/calendar.rs` (`list_calendars`), `ipc.rs`, `calendar-manage.svelte.ts`, `CalendarList.svelte`, `EventDetailsDialog.svelte` |
| Un seul client WebDAV (même configuration TLS) pour l'agenda en ligne et son partage, créé au point d'assemblage | `app/src-tauri/src/state.rs` |
| Planification : au lancement, toutes les `SYNC_INTERVAL_SECONDS`, `LOCAL_CHANGE_DELAY_SECONDS` après une modification locale (rapprochées regroupées), seulement pour le compte de l'agenda modifié (`LocalChanges`, par agenda) ; une synchronisation à la fois par compte | `online.rs` (`OnlineCalendars::due_accounts`, `OnlineCalendars::sync`, `OnlineCalendars::is_syncing`, `CalendarSyncControl`, `run_calendar_sync_scheduler`), `app/src-tauri/src/state.rs` (`AppState::calendar_changed`) |
| Commandes `propose_online_calendar`, `find_online_calendars`, `confirm_online_calendar_host` et `skip_online_calendar_host` (hôte montré en paramètre, seulement comparé ; `OnlineCalendarSearchDto` : hôte à confirmer ou agendas), `forget_online_calendar_search`, `link_online_calendars`, `online_calendar_status`, `sync_online_calendar`, `unlink_online_calendar` (entrées revalidées, erreurs en codes `online_calendar_*`) ; `OnlineCalendarEventDto` après une synchronisation de fond | `app/src-tauri/src/calendar/online.rs`, `ipc.rs`, `lib.rs` |
| « Agenda en ligne… » dans le menu « ⋯ » d'un compte (`account.online-calendar`), « Synchroniser maintenant » dans « Plus… » sous la liste des agendas (`calendar.sync-online`) ; fenêtre : adresse, identifiant, même mot de passe coché (absent pour un compte OAuth), hôte à confirmer (« Envoyer le mot de passe à ce serveur », « Ne pas envoyer » qui continue la recherche), choix des agendas, état, Délier ; recherche oubliée à la fermeture | `app/src/components/Sidebar.svelte`, `app/src/lib/visible-actions.ts` (`calendarListActions`), `app/src/lib/online-calendar.svelte.ts`, `app/src/components/OnlineCalendarDialog.svelte`, `app/src/lib/app.svelte.ts`, `App.svelte` |

Clés des messages : `online_calendar_*`, `err_online_calendar_*`,
`field_online_calendar_*`, `cmd_account_online_calendar*`,
`cmd_calendar_sync_online*`, `calendar_sync_online`,
`sidebar_online_calendar`, `calendar_online_read_only*`, `online_calendar_list_*`,
`online_calendar_unnamed_list`, `online_calendar_linked_lists`,
`online_calendar_read_only_lists_count`, `tasks_list_read_only`,
`tasks_read_only_note`, `err_task_list_read_only`.

Vérifications : `crates/domain/src/calendar/remote/tests.rs`,
`caldav_client_contract` (faux client et client HTTPS contre le faux
serveur CalDAV, `crates/adapters/webdav/tests/caldav.rs`, dont la sonde
sans identifiants), `calendar_sync_store_contract` (faux et SQLite,
`sqlite_calendar_sync_store_passes_contract`),
`crates/application/src/calendar/online/tests.rs`,
`crates/application/src/accounts/tests.rs` (secret effacé avec le
compte), `crates/application/tests/hostile_message_sql.rs`
(`trapped_online_calendar_cannot_alter_the_database` : adresses, ETag,
`getctag`, jetons, `UID`, noms, boîte de réception d'agenda,
`calendar-user-address-set` et agenda partagé accepté piégés, dans
`caldav_accounts`, `caldav_calendars`, `caldav_resources`,
`caldav_scheduling`), `app/src-tauri/src/calendar/online/tests.rs`,
`online-calendar.test.ts`, `visible-actions.test.ts`, `errors.test.ts`,
`ReadOnlyCalendars` (`events/tests.rs`), `crates/domain/src/calendar/remote/tasks/tests.rs`,
`task_sync_store_contract` (faux et SQLite,
`sqlite_task_sync_store_passes_contract`, `upgrading_to_v44_tracks_task_writes`),
`crates/application/src/calendar/online/task_tests.rs`,
`task_sync_store_contract` (liste en lecture seule), `app/src-tauri/src/tasks/tests.rs`
(`une_liste_en_lecture_seule_refuse_les_modifications`), `Tasks.test.ts`,
`CalendarList.test.ts`,
`EventDetailsDialog.test.ts`, `calendar-manage.test.ts`,
scénario `app/e2e/specs/online-calendar.e2e.mjs`.

## Agenda : partager un agenda en ligne

Fiche : [partage-agenda.md](../fonctionnel/partage-agenda.md). Décision :
ADR-019 (agenda en ligne du compte, même politique de transport).

### Règles et code

| Règle | Où |
|---|---|
| Partage proposé seulement pour un agenda en ligne de l'utilisateur, ni partagé avec lui ni en lecture seule, sur un serveur qui le permet ; sinon la raison (`SharingUnavailable`) ; agenda d'un autre principal reconnu partagé avec l'utilisateur (`owned_by_someone_else` : `DAV:owner` comparé à `current-user-principal`, même origine, chemins décodés) | `crates/domain/src/calendar/remote/sharing.rs` (`sharing_available`, `server_sharing`, `owned_by_someone_else`), `crates/adapters/webdav/src/sharing.rs`, `sharing_xml.rs` (`SHARES_PROPFIND`) |
| Personne invitée : adresse revalidée, jamais l'adresse du compte, au plus `MAX_SHAREES` personnes ; personne à retirer cherchée dans la liste relue sur le serveur ; nom d'une personne qui a accès relu comme celui de l'invitant (`inviter_name`) | `sharing.rs` (`invite`, `removal`, `ShareeId`, `bounded_sharees`) |
| Invitations reçues : nom de l'invitant nettoyé par `received_person_name` (vide sans rien de visible) et écarté s'il imite une adresse, ou s'il nomme un domaine sans adresse connue (`inviter_name`, règles `imitates_address` et `names_a_domain` de `sender.rs`), adresse toujours affichée à côté du nom ; nom de l'agenda de l'invitation écarté s'il imite une adresse, nom de domaine admis (`invited_calendar_name`) ; agenda cité admis par l'origine du secret (`SecretOrigin::cite`), en attente seulement, sans doublon, au plus `MAX_SHARE_INVITATIONS` ; agenda accepté désigné par le serveur, sinon l'unique agenda nouveau ; agenda sans nom nommé par Rust d'après l'invitant (`shared_calendar_name` : « nom (adresse) », nom raccourci en gardant l'adresse entière, adresse seule trop longue réduite à son domaine sans partie locale tronquée (`shorten_address` : « …@domaine »), domaine ou hôte trop long privé de ses premiers labels entiers (`keep_labels`), sinon l'hôte ; au plus `MAX_CALENDAR_NAME_CHARS`), montré avant l'acceptation (`ShareInvitationDto::fallback_name`), jamais fourni par l'interface | `sharing.rs` (`read_invitation`, `pending_invitations`, `accepted_calendar`, `shared_calendar_name`) |
| Ports `CalendarSharing` (personnes, changement, boîte des invitations, réponse) et `CalendarShareStore` (agenda accepté relié au compte) | `crates/domain/src/ports.rs` |
| Requêtes et lecture XML (CalendarServer et ownCloud) : DTD refusée, profondeur et nombre d'éléments bornés, notifications sous la boîte et sur la même origine, `MAX_NOTIFICATION_BYTES` chacune ; principal et dossier des agendas vérifiés avant tout envoi du mot de passe | `crates/adapters/webdav/src/sharing.rs`, `sharing_xml.rs` |
| Agenda accepté inséré avec son lien dans une transaction (`AlreadyLinked`, `NotLinked`) | `crates/adapters/sqlite/src/calendar/sharing.rs` |
| Cas d'usage : état du partage de chaque agenda, personnes, inviter, retirer, invitations, réponse (identifiants repris du trousseau, nouvelle découverte après acceptation) ; adresse de l'agenda relue en base revalidée contre l'origine des réglages du compte, sinon l'agenda vaut non relié | `crates/application/src/calendar/sharing.rs` |
| Commandes `calendar_sharing_support`, `calendar_shares`, `share_calendar`, `unshare_calendar`, `calendar_share_invitations`, `reply_calendar_share` (entrées revalidées, erreurs en codes `calendar_share_*` ; changement refusé par le serveur : `SharingError::Refused`, code `calendar_share_forbidden`, distinct d'un mot de passe refusé) ; synchronisation demandée après une acceptation | `app/src-tauri/src/calendar/sharing.rs`, `lib.rs`, `state.rs`, `ipc.rs` |
| « Partager… » dans le menu « ⋯ » de l'agenda, ou la raison à sa place ; fenêtre de partage (libellé de « Retirer » : nom et adresse quand l'adresse est connue, `calendar_share_remove_named_label`) ; invitations reçues sous la liste des agendas (Accepter, Refuser) | `app/src/lib/calendar-sharing.svelte.ts`, `CalendarList.svelte`, `CalendarShareDialog.svelte`, `App.svelte`, `app.svelte.ts` |

Clés des messages : `calendar_share*`, `err_calendar_share_*`.

Vérifications : `crates/domain/src/calendar/remote/sharing/tests.rs`,
`calendar_sharing_contract` (faux et client HTTPS contre le faux serveur
CalDAV, `crates/adapters/webdav/tests/caldav_sharing.rs`),
`calendar_share_store_contract` (faux et SQLite,
`sqlite_calendar_share_store_passes_contract`),
`crates/adapters/webdav/src/sharing_xml.rs` (tests),
`crates/application/src/calendar/sharing/tests.rs`,
`app/src-tauri/src/calendar/sharing/tests.rs`,
`calendar-sharing.test.ts`, `CalendarList.test.ts`, `errors.test.ts`,
scénario `app/e2e/specs/calendar-sharing.e2e.mjs`.

## Agenda : disponibilités et proposition de créneaux

Fiche : [disponibilites.md](../fonctionnel/disponibilites.md).
Décisions : ADR-018 (agenda), ADR-019 (agenda en ligne, transport).

### Règles et code

| Règle | Où |
|---|---|
| Ce qui occupe : événement occupé (`TRANSP:OPAQUE`), ni annulé ni refusé par l'utilisateur ; occurrences des séries et occurrences modifiées selon leur propre événement ; la réunion modifiée (`UID` exclu) n'occupe pas son créneau ; périodes triées et fusionnées | `crates/domain/src/calendar/availability.rs` (`blocks_time`, `busy_periods`, `merge_busy`) |
| Jours examinés : de 1 à `MAX_AVAILABILITY_DAYS`, de minuit à minuit dans le fuseau de l'utilisateur ; heures de travail par défaut du lundi au vendredi, de 9 h à 18 h ; durée de la réunion de `MIN_MEETING_MINUTES` à `MAX_MEETING_MINUTES` | `availability.rs` (`AvailabilityWindow`, `WorkingHours`, `MeetingLength`) |
| Moments libres : hors des périodes occupées, pendant les heures de travail, jamais avant l'instant courant (reçu en paramètre), début sur le pas `SLOT_STEP_SECONDS` compté depuis le début de la journée de travail, au moins la durée de la réunion, au plus `MAX_FREE_SLOTS` ; créneaux proposés : le début de chaque moment libre assez long, au plus `MAX_SUGGESTIONS` | `availability.rs` (`free_slots`, `suggest_slots`) |
| Requête des disponibilités (RFC 6638) : `VFREEBUSY` iTIP `REQUEST`, identifiant de requête revalidé, participants dédoublonnés sans l'organisateur, au plus `MAX_FREEBUSY_ATTENDEES`, lignes pliées à 75 octets | `crates/domain/src/calendar/freebusy.rs` (`FreeBusyRequest`) |
| Réponses du serveur hostiles : destinataire `mailto:` revalidé, statut `2.x` seulement, `FREEBUSY` en UTC seulement (hors `FBTYPE=FREE`), période ou durée illisible refusée, au plus `MAX_FREEBUSY_DATA_BYTES` et `MAX_BUSY_PERIODS` par participant ; réponse refusée ou absente : disponibilités inconnues, jamais libres ; occupation commune des disponibilités connues | `freebusy.rs` (`read_answers`, `parse_free_busy`, `combined_busy`) |
| Port `FreeBusyClient` : requête postée sur la boîte d'envoi annoncée pour l'envoi des invitations (`ServerScheduling::outbox`, citée revalidée par l'origine du secret), réponse `schedule-response` bornée (`MAX_SCHEDULE_RESPONSE_BYTES`, `MAX_FREEBUSY_ATTENDEES` destinataires, DTD refusée) et rendue brute au domaine | `crates/domain/src/ports.rs`, `crates/adapters/webdav/src/freebusy.rs`, `crates/adapters/webdav/src/xml.rs` (`parse_schedule_response`) |
| Cas d'usage : disponibilités de l'utilisateur lues dans l'agenda local (occurrences des séries, budget du passage), puis celles des participants par le serveur du compte qui organise ; non relié, sans boîte d'envoi ou sans réponse : participants inconnus et cause rendue (`AttendeeSource`), la lecture n'échoue pas ; accès au serveur : mot de passe du trousseau, boîte d'envoi mémorisée sinon relue (`RefreshServerScheduling`), son absence retenue jusqu'à la synchronisation suivante du compte, boîte relue en base revalidée contre l'origine des réglages | `crates/application/src/calendar/availability.rs` (`ReadAvailability`), `crates/application/src/calendar/online.rs` (`OnlineCalendars::remote_access`) |
| Commande `calendar_availability` : fuseau, jours, durée, compte, participants (au plus `MAX_FREEBUSY_ATTENDEES`, `too_many_recipients`) et `UID` exclu revalidés ; identifiant de requête aléatoire ; heures rendues en heures locales du fuseau demandé | `app/src-tauri/src/calendar/availability.rs`, `ipc.rs` (`AvailabilityRequestDto`, `AvailabilityDto`) |
| Bandeau par personne (de 8 h à 19 h, jour de la réunion), avis sur la provenance, créneaux proposés cliquables qui règlent l'horaire au fuseau de l'utilisateur ; relu quand les participants, l'horaire ou le compte changent ; réponse périmée ignorée | `app/src/lib/meeting-availability.svelte.ts` (`MeetingAvailability`, `busyBlocks`, `sourceNotice`), `app/src/lib/event-editor.svelte.ts` (`setSlot`), `MeetingAvailabilityPanel.svelte`, `EventDialog.svelte` |
| « Envoyer mes disponibilités… » dans « Plus… » sous la liste des agendas (commande `calendar.send-availability`) : moments libres de la semaine, texte écrit par l'interface dans sa langue (un jour par ligne, fuseau), échappé dans un nouveau message avant la signature | `app/src/lib/visible-actions.ts` (`calendarListActions`), `app/src/lib/app.svelte.ts` (`sendAvailability`), `meeting-availability.svelte.ts` (`availabilityMail`), `app/src/lib/compose.svelte.ts` (`prefill`) |

Clés des messages : `availability_*`, `calendar_send_availability`,
`cmd_calendar_send_availability*`.

Vérifications : `crates/domain/src/calendar/availability/tests.rs`,
`crates/domain/src/calendar/freebusy/tests.rs`,
`free_busy_client_contract` (faux client,
`crates/test-support/src/freebusy_contracts.rs`, et client HTTPS contre
le faux serveur CalDAV, `crates/adapters/webdav/tests/freebusy.rs`),
`crates/adapters/webdav/src/xml.rs` (`a_schedule_response_is_read`),
`crates/application/src/calendar/availability/tests.rs`,
`crates/application/src/calendar/online/tests.rs`
(`the_remote_access_serves_the_free_busy_query`),
`app/src-tauri/src/calendar/availability/tests.rs`,
`meeting-availability.test.ts`, `event-editor-meeting.test.ts`,
`compose.test.ts`, `app-availability.test.ts`,
`MeetingAvailabilityPanel.test.ts`, `visible-actions.test.ts`,
`docs.test.ts`.

## Tâches : noter, cocher et ranger ses tâches

Fiche : [taches.md](../fonctionnel/taches.md).
Décision : ADR-018 (types civils, traducteur iCalendar, bascule
Courrier / Agenda / Tâches).

### Règles et code

| Règle | Où |
|---|---|
| Tâche calquée sur VTODO (RFC 5545 § 3.6.2) : `UID` obligatoire, titre obligatoire, notes, échéance (jour, heure flottante, UTC ou d'un fuseau connu), état (`NEEDS-ACTION`, `IN-PROCESS`, `COMPLETED`, `CANCELLED`), instant de fin UTC ; textes bornés, sans caractère de contrôle ; faite = `COMPLETED`, ou sans état avec une fin | `crates/domain/src/tasks/task.rs` (`Task::new`, `Task::is_done`) |
| Cocher : `COMPLETED` et instant de fin (gardé si déjà faite) ; décocher : `NEEDS-ACTION`, fin retirée | `crates/domain/src/tasks/task.rs` (`completed_at`, `reopened`) |
| Modification locale (saisie, case cochée ou décochée) : `SEQUENCE` de premier niveau remplacée par la suivante, le reste des propriétés gardé ; un réimport d'une sauvegarde plus ancienne n'écrase pas la tâche | `crates/domain/src/tasks/import.rs` (`next_sequence`, `task_revision`), `edit.rs` (`edited_task`), `task.rs` |
| Saisie : titre sans blancs autour, notes aux fins de ligne normalisées ; une tâche modifiée garde son `UID`, son état, sa fin et ses propriétés inconnues | `crates/domain/src/tasks/edit.rs` (`new_task`, `edited_task`) |
| Listes : nom obligatoire et borné, libre à la casse près ; une seule liste par défaut, jamais supprimée ; créée d'office si absente | `crates/domain/src/tasks/list.rs` (`check_list_name_free`, `needs_default_list`, `StoredTaskList::can_be_deleted`), `crates/application/src/tasks.rs` |
| Pages de tâches par curseur (identifiant croissant = ordre d'ajout), à faire et faites lues à part, taille bornée | `crates/domain/src/tasks/page.rs` |
| Ports `TaskStore` (écritures) et `TaskQuery` (lectures d'écran) ; `UID` unique dans une liste | `crates/domain/src/ports.rs` |
| Traducteur : VTODO lus à part des événements (`DecodedCalendar::tasks`), bornés (`MAX_ICALENDAR_TASKS`), refusés, en double ou occurrences (`RECURRENCE-ID`) écartés et comptés ; propriétés hors modèle (priorité, rappel, état inconnu) gardées et réécrites telles quelles ; écriture d'une tâche (ressource) et d'une liste (export) | `crates/adapters/calendar/src/todo.rs` |
| Stockage : migration 40 (`task_lists`, `tasks`), une liste par défaut (index unique partiel), suppression en cascade ; tâche en JSON revalidée à la lecture (`Task::from_stored`, réservé à l'adaptateur SQLite et aux tests du domaine par `check-domain-deps.sh`) ; ligne illisible écartée et journalisée sans couper les pages | `crates/adapters/sqlite/src/tasks.rs`, `crates/adapters/sqlite/src/tasks/record.rs` |
| Commandes : listes (`TaskListId::new`, `TaskListName::new`), tâches (`TaskId::new`), échéance (`Date::new`, `Time::new`, fuseau de l'utilisateur revalidé) revalidés ; `UID` tiré à l'entrée ; refus en `task_list_exists` (`task_list_name`), `task_list_default` (`task_list`), `invalid_input` (`task_title`, `task_notes`, `task_due`, `task_list`, `task`, `cursor`, `time_zone`), `not_found` | `app/src-tauri/src/tasks.rs` |
| Interface : liste choisie, pages, section des tâches faites dépliable, repliée quand la liste n'en a plus (`#foldWhenNoneDone`), ajout par le titre, case, modification, suppression ; champs de l'échéance (jour, heure facultative) ; aucune décision | `app/src/lib/tasks.svelte.ts` |
| Éléments visibles : bouton **Tâches** de la bascule, listes du panneau avec leur menu « ⋯ » (sans « Supprimer la liste… » pour la liste par défaut), bouton **Nouvelle liste**, champ et bouton **Ajouter**, case, boutons **Modifier** et **Supprimer** de chaque tâche, **Afficher les tâches faites** | `app/src/lib/visible-actions.ts` (`viewSwitchActions`), `Sidebar.svelte`, `TaskLists.svelte`, `TasksView.svelte`, `TaskDialog.svelte`, `TaskListDialog.svelte`, `DeleteTaskListDialog.svelte` |
| Sous-tâches (`RELATED-TO;RELTYPE=PARENT`, RFC 5545 § 3.8.4.5) : parente validée comme un `UID`, jamais la tâche elle-même (`OwnParent`) ; parente reçue illisible ou soi-même neutralisée, la tâche gardée (`received_parent`) ; nouvelle sous-tâche (`new_subtask`) | `crates/domain/src/tasks/task.rs`, `crates/domain/src/tasks/subtasks.rs` |
| Plan d'une liste (`TaskOutline`) : un seul niveau affiché, niveaux plus profonds à plat sous la tâche du premier niveau ; parente absente : premier niveau ; boucle rompue à l'affichage à la tâche ajoutée la première ; avancement (« 2 sur 5 »), sous-tâches à tous les niveaux (`descendants`), page des tâches du premier niveau ; sous-tâches à montrer (`group`) : une passe du bas vers le haut (ce que chacune emporte, avancement sur toutes), bornées à `MAX_SUBTASKS_SHOWN` avec le nombre des autres (`hidden`) ; sous-tâches d'une page (`page_groups`) bornées toutes ensemble à `MAX_PAGE_SUBTASKS_SHOWN`, dans l'ordre de la page, les autres comptées dans `hidden`, avancement sur toutes : avec titres et notes au plus long, une page reste de quelques mégaoctets | `crates/domain/src/tasks/subtasks.rs` |
| Traducteur : premier lien de parenté (`RELTYPE=PARENT` ou sans `RELTYPE`) lu, un second écarté, autres liens opaques ; parente réécrite en `RELATED-TO;RELTYPE=PARENT` | `crates/adapters/calendar/src/todo.rs` (`is_parent_link`) |
| Stockage : migration 43 (`tasks.parent_uid`), liens d'une liste (`task_links`), tâches par identifiants (`tasks_by_id`), suppression groupée (`delete_tasks`, `json_each` lié) | `crates/adapters/sqlite/src/tasks.rs`, `crates/domain/src/ports.rs` |
| Cas d'usage : ajouter une sous-tâche (rattachée à la tâche du premier niveau), cocher une tâche avec ses sous-tâches à faire, supprimer une tâche avec toutes ses sous-tâches, page des tâches du premier niveau avec leurs sous-tâches à plat (`outline`) | `crates/application/src/tasks.rs` (`create_subtask`, `complete_with_subtasks`, `delete`, `ReadTasks::outline`) |
| Commandes `create_subtask`, `complete_task_with_subtasks` (identifiants revalidés, liste marquée à synchroniser) ; `list_tasks` rend les tâches du premier niveau et leurs sous-tâches (`SubtaskGroupDto`, `below` : sous-tâches emportées par une suppression ; `items` bornées, `hidden` : nombre des autres) | `app/src-tauri/src/tasks.rs`, `app/src-tauri/src/ipc.rs` |
| Interface : bouton **Ajouter une sous-tâche** et champ sous chaque tâche, sous-tâches en retrait avec case, **Modifier**, **Supprimer**, avancement, « + n autres sous-tâches » au-delà de la borne ; dialogue de la case (sous-tâches à faire comptées sur toutes : **Cocher aussi les sous-tâches**, **Cocher seulement la tâche**) et de la suppression (nombre de sous-tâches) ; aucune décision | `app/src/lib/tasks.svelte.ts`, `app/src/components/TaskSubtasks.svelte`, `app/src/components/TaskConfirmDialogs.svelte`, `app/src/components/TasksView.svelte` |

### Clés des messages

`sidebar_tasks`, `group_tasks`, `cmd_tasks*`, `tasks_*`, `field_task*`,
`err_task_list_exists`, `err_task_list_default`.

### Commandes

`tasks.open` (`Ctrl+3`), `tasks.new-list`.

### Vérifications et compléments

- Domaine : `crates/domain/src/tasks/` (tâche, saisie, listes, pages).
- Traducteur : contrat `task_codec_contract`
  (`crates/test-support/src/tasks_contracts.rs`) joué contre le faux et
  `ICalendarCodec` ; VTODO hostiles et hors modèle
  (`crates/adapters/calendar/tests/tasks.rs`).
- Stockage : contrat `task_store_contract` joué contre
  `InMemoryTaskStore` et `SqliteTaskStore` ; ligne illisible
  (`crates/adapters/sqlite/src/tasks/tests.rs`) ; montée depuis chaque
  version (`upgrade_from_every_previous_version_keeps_data`).
- Cas d'usage contre les faux (`crates/application/src/tasks/tests.rs`).
- Commandes contre SQLite réel (`app/src-tauri/src/tasks/tests.rs`).
- Interface : `tasks.test.ts`, `app-tasks.test.ts`,
  `visible-actions.test.ts`, `docs.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/tasks.e2e.mjs` ; captures
  `tasks-*`.

## Tâches : créer une tâche depuis un mail

Fiche : [taches.md](../fonctionnel/taches.md) (« Créer une tâche depuis
un mail »). Décision : ADR-018 (même lien vers le mail que les
événements).

### Règles et code

| Règle | Où |
|---|---|
| Préremplissage : titre = sujet sans préfixes de réponse ou de transfert ; notes = attribution reçue de l'interface (expéditeur, date) puis citation `> ` du début du texte, bornée ; aucune échéance ni rien d'autre lu dans le texte (même règle que l'événement, `prefill_from_mail`) | `crates/domain/src/tasks/from_mail.rs` (`prefill_task_from_mail`) |
| Lien vers le mail d'origine (`MailLink` : compte et `Message-ID`) : pris à la création seulement (`TaskDraft::mail`), gardé à la modification ; retiré pour un partage (`Task::without_mail_link`) | `crates/domain/src/tasks/edit.rs` (`new_task`, `edited_task`), `task.rs` (`TaskInput::mail_link`) |
| Mail relu localement sans téléchargement (complet, sinon en-têtes : citation vide ; pas encore téléchargé : introuvable), lecture partagée avec l'événement | `crates/application/src/tasks/from_mail.rs` (`PrepareTaskFromMail`), `crates/application/src/calendar/from_mail.rs` (`read_mail`) |
| Stockage du lien dans le JSON de la tâche (clé `mail`), relu et revalidé (ligne écartée si invalide) ; sans migration | `crates/adapters/sqlite/src/tasks/record.rs` |
| Jamais par iCalendar : lien jamais écrit dans un VTODO (ressource synchronisée, export) ; `X-NORELLY-MAIL` d'un fichier reçu écarté, ni lien ni propriété gardée | `crates/adapters/calendar/src/todo.rs` (`todo_model_owned`, `read_task`) |
| Commandes : message (`MessageId::new`) et lien (`AccountId::new`, `MailLink::new`) revalidés, attribution assainie (`server_text`) ; refus en `invalid_input` (`message`, `account`), `not_found` (`message`) ; mail rouvert par `find_linked_mail` (disparu : `null`, sans erreur) | `app/src-tauri/src/task_from_mail.rs` (`prepare_task_from_message`), `app/src-tauri/src/tasks.rs` (`TaskDraftDto::mail`, `TaskDto::mail`) |
| Commande « Créer une tâche » (dernier message de la conversation ouverte ou visée) : vue Tâches, fenêtre **Nouvelle tâche** préremplie, créée dans la liste affichée ; fenêtre d'une tâche : « Ouvrir le mail d'origine » (courrier, dossier du mail, conversation ouverte) ou mail introuvable signalé | `app/src/lib/app.svelte.ts` (`tasks.from-message`, `newTaskFromMail`, `openTaskMail`), `app/src/lib/tasks.svelte.ts` (`create`), `TaskDialog.svelte` |
| Éléments visibles : « Plus… » du mail ouvert, menu contextuel d'une conversation | `app/src/lib/visible-actions.ts` (`readerActions`, `menuActions`) |

### Clés des messages

`cmd_tasks_from_message*`, `task_from_mail_attribution`,
`task_open_mail`, `task_mail_missing`, `tasks_new_dialog_title`.

### Commandes

`tasks.from-message` (sans raccourci : palette, « Plus… », clic droit).

### Vérifications et compléments

- Domaine : `crates/domain/src/tasks/from_mail.rs`, `edit.rs` (lien pris
  à la création, gardé à la modification), `task/tests.rs` (partage
  sans lien).
- Traducteur : `crates/adapters/calendar/tests/tasks.rs`
  (`lien_vers_le_mail_jamais_ecrit_ni_lu`).
- Stockage : `crates/adapters/sqlite/src/tasks/record.rs`
  (`lien_vers_le_mail_garde`).
- Cas d'usage : `crates/application/src/tasks/from_mail.rs`.
- Commandes : `app/src-tauri/src/task_from_mail/tests.rs`,
  `app/src-tauri/src/tasks/tests.rs`
  (`une_tache_creee_depuis_un_mail_garde_son_lien`).
- Interface : `app-task-from-mail.test.ts`, `tasks.test.ts`,
  `visible-actions.test.ts`, `docs.test.ts`.
- Scénario de bout en bout : `app/e2e/specs/tasks.e2e.mjs`
  (« crée une tâche depuis un mail »).

## Tâches : priorités, état et filtres

Fiche : [taches.md](../fonctionnel/taches.md).
Décisions : ADR-018 (agenda, types civils, instant courant reçu en
paramètre).

### Règles et code

| Règle | Où |
|---|---|
| Priorité (`PRIORITY`, 0 à 9) gardée telle que reçue ; trois niveaux à l'affichage : haute (1 à 4), normale (5), basse (6 à 9), aucun pour 0 ou absente (`TaskPriority::level`) ; un niveau choisi écrit 1, 5 ou 9, sauf si la priorité reçue est déjà de ce niveau (`priority_for`, `Task::with_priority`) ; rang de tri 1 à 9, puis 10 sans priorité (`priority_rank`) | `crates/domain/src/tasks/priority.rs`, `crates/domain/src/tasks/task.rs` |
| « En cours » (`STATUS:IN-PROCESS`) : marquer retire l'instant de fin ; démarquer remet à faire une tâche en cours, sans effet sur une autre (`Task::in_process`) ; avancement (`PERCENT-COMPLETE`, 0 à 100) gardé tel que reçu (`TaskPercent`) | `crates/domain/src/tasks/task.rs`, `crates/domain/src/tasks/priority.rs` |
| Traducteur : `PRIORITY` et `PERCENT-COMPLETE` lus et écrits par le modèle ; hors bornes, gardés parmi les propriétés inconnues et réécrits, remplacés sans doublon quand l'utilisateur choisit un niveau | `crates/adapters/calendar/src/todo.rs` |
| Échéance en nombres comparables (`TaskDueKey::of`) : date seule = dernière seconde de son jour en heure murale, heure flottante = heure murale, heure UTC ou d'un fuseau = instant (fuseau inconnu : lue flottante) ; instant courant dans le fuseau de l'utilisateur reçu en paramètre (`TaskNow::new`, jour courant de minuit à minuit, `TaskNow::utc` pour l'export) ; aujourd'hui (`is_today`), en retard (`is_overdue`), clé de tri d'échéance au décalage courant (`due_sort`) | `crates/domain/src/tasks/page.rs` |
| Filtres (`TaskFilter` : à faire, aujourd'hui et en retard parmi les tâches à faire, faites, toutes) et ordres (`TaskOrder` : ajout, échéance puis sans échéance, priorité puis échéance) ; curseur portant la clé de tri et l'identifiant (`TaskCursor`) ; page de référence (`TaskView::page_of`) ; même vue pour les tâches de premier niveau d'un arbre de sous-tâches (`TaskOutline::top_level_page`) | `crates/domain/src/tasks/page.rs`, `crates/domain/src/tasks/subtasks.rs` |
| Stockage : rang de priorité et clé d'échéance rangés à chaque écriture (création, remplacement, import), fuseaux résolus par le port `TimeZones` ; filtre, ordre, instant courant et curseur en paramètres liés d'une seule requête (`TASK_PAGE_SQL`) ; contrat : chaque filtre et chaque ordre, pages de toute taille, égal à la page de référence | `crates/adapters/sqlite/src/tasks.rs`, `crates/adapters/sqlite/migrations/0041_taches_filtres.sql`, `crates/test-support/src/tasks_contracts.rs` (`task_store_contract`, `task_import_contract`) |
| Cas d'usage : régler la priorité (`EditTasks::set_priority`), marquer en cours (`EditTasks::set_in_process`), page selon une vue (`ReadTasks::page`, `ReadTasks::outline`) | `crates/application/src/tasks.rs` |
| Commandes : page filtrée et triée (`view_tasks`, instant courant pris à l'horloge, fuseau revalidé, curseur opaque revalidé : clé de tri et identifiant), niveau de priorité (`set_task_priority`), en cours (`set_task_in_process`) ; synchronisation demandée après chaque écriture (`AppState::task_list_changed`) ; niveau de priorité et « en cours » dans `TaskDto` | `app/src-tauri/src/tasks.rs`, `app/src-tauri/src/ipc.rs` |
| Notes dans une page bornées : extrait de `MAX_NOTES_EXCERPT_CHARS` caractères au plus, coupé sur une frontière de caractère, `truncated` si les notes sont plus longues ; budget de `MAX_PAGE_NOTES_BYTES` octets pour tous les extraits d'une page, tâches du premier niveau d'abord puis sous-tâches, extraits vides au-delà (`NotesBudget`) ; `list_tasks` et `view_tasks` n'envoient que l'extrait et `notes_truncated` ; notes complètes par `get_task` et dans la tâche rendue par une écriture ; les écritures (priorité, en cours, cocher, cocher avec les sous-tâches, tâche répétée avancée) partent de la tâche enregistrée, jamais du DTO de page ; la fiche **Tâche** relit la tâche (`get_task`) avant de l'afficher, son enregistrement ne peut donc pas remplacer les notes par l'extrait ; l'agenda (`read_calendar_tasks`) n'envoie pas de notes | `crates/domain/src/tasks/page.rs`, `app/src-tauri/src/tasks.rs`, `app/src-tauri/src/ipc.rs`, `app/src/lib/app.svelte.ts` (`openTask`), `app/src/components/TasksView.svelte` |
| Interface : menus **Afficher** et **Trier par** toujours visibles au-dessus de la liste, gardés d'une liste à l'autre ; vue par défaut (à faire, ordre d'ajout) avec la section des tâches faites, autre vue relue après chaque changement ; étiquettes de priorité et « En cours » dans la liste ; **Priorité** et **En cours** dans la fenêtre **Tâche** | `app/src/lib/tasks.svelte.ts`, `app/src/components/TasksView.svelte`, `app/src/components/TaskDialog.svelte` |

Vérifications : `crates/domain/src/tasks/priority.rs`,
`crates/domain/src/tasks/task/tests.rs`,
`crates/domain/src/tasks/page/tests.rs`,
`crates/domain/src/tasks/subtasks.rs`,
`crates/adapters/calendar/tests/tasks.rs`
(`priorite_et_avancement_lus_valeur_recue_gardee`),
`crates/adapters/sqlite/src/tasks/tests.rs`,
`crates/adapters/sqlite/src/tasks/record.rs`,
`crates/application/src/tasks/tests.rs`,
`app/src-tauri/src/tasks/tests.rs` (`priorite_et_en_cours_reglables`,
`vue_filtree_et_triee_par_pages`,
`une_page_ne_porte_qu_un_extrait_borne_des_notes`,
`les_ecritures_partent_de_la_tache_enregistree_pas_de_l_extrait`,
- `une_page_maximale_aux_titres_et_notes_maximaux_reste_bornee`),
`app/src/lib/tasks.test.ts`, `app/src/lib/app-tasks.test.ts`,
`app/src/components/Tasks.test.ts`, `app/e2e/specs/tasks.e2e.mjs`.

## Notifications des nouveaux messages

Fiche : [notifications.md](../fonctionnel/notifications.md).

### Règles et code

| Règle | Où |
|---|---|
| Seuls les messages **non lus** comptent (un message lu ailleurs n'est pas signalé) | `crates/domain/src/notify.rs` |
| Rien à la **première synchronisation** d'une boîte | `notify.rs` |
| Arrivées d'une synchronisation **regroupées** : un nombre et, au plus, le message le plus récent | `notify.rs` |
| Confidentialité : contenu retiré **en Rust** (`NewMail::without_content`) avant d'atteindre l'interface | `notify.rs`, `app/src-tauri/src/settings.rs` (`new_mail_event`) |
| Expéditeur nommé d'après le carnet (`NameSenders`, `SenderNames::label`) comme dans la liste ; carnet illisible : nom de l'en-tête filtré, la notification part quand même ; carnet non interrogé sans contenu (confidentialité) | `app/src-tauri/src/settings.rs` (`new_mail_event`), `crates/domain/src/sender.rs` |
| Texte composé par l'interface dans la langue de l'utilisateur, revalidé par la commande `show_notification` (balisage freedesktop neutralisé) | ADR-011, `app/src-tauri/src/settings.rs` |
| Affichage par `notify-rust` (sans zbus) depuis Rust seulement, aucune permission de plugin accordée à l'interface | ADR-015, `app/src-tauri/src/settings.rs` (`show_notification`) |

### Clés des messages

`notify_new_one`, `notify_new_many`, `notify_latest`, `settings_notifications`, `settings_privacy`.

### Vérifications et compléments

- Balisage dans le sujet ou l'expéditeur : neutralisé.
- Affichage réel vérifié à la main (`docs/MANUAL-TESTS.md`).

## Paramètres, langue et mises à jour

Fiche : [parametres.md](../fonctionnel/parametres.md).

### Règles et code

| Règle | Où |
|---|---|
| Recherche de mises à jour : demandée au premier lancement, « oui » présélectionné (`UpdateCheck::PROPOSED`), modifiable | `crates/domain/src/settings.rs`, ADR-006 |
| Vérification au plus une fois par jour, sans identifiant envoyé ; mise à jour signée (minisign) vérifiée avant installation | `settings.rs` (`UPDATE_CHECK_INTERVAL_SECS`), `app/src-tauri/src/updates.rs` |
| Jamais de préversion proposée à une version stable installée ; une préversion installée reçoit les versions plus récentes, stables ou non | `settings.rs` (`update_offer_allowed`, `a_stable_install_is_never_offered_a_prerelease`), `app/src-tauri/src/updates.rs` (`offer_accepted`, `only_newer_versions_allowed_by_the_domain_are_accepted`) |
| Module de mise à jour compilé seulement avec la fonctionnalité `updater` (NSIS) | ADR-006, `app/src-tauri/Cargo.toml` |
| Une seule instance : verrou du répertoire de données pris avant la base ; un second lancement envoie une ligne fixe et se termine, l'instance ramène sa fenêtre (rien d'autre n'est lu) ; sans réponse, verrou réessayé quelques secondes (relance après mise à jour) | `app/src-tauri/src/single_instance.rs` (`claim`, `answer`, `is_show_request`), `app/src-tauri/src/lib.rs` (`run`), ADR-006 (complément du 2026-12-04) |
| Instance unique, cas limites : verrou impossible (montage sans verrous, droits) journalisé (`instance_lock_failed`) sans fenêtre ni base ; second lancement sans réponse journalisé (`instance_no_answer`) ; écoute jamais arrêtée par une erreur passagère (nouvel essai après 100 ms, erreur journalisée une fois puis au plus une fois par minute) ; Linux : le second lancement essaie la socket de son `XDG_RUNTIME_DIR` puis celle du répertoire de données, une socket impossible à créer dans le premier l'est dans le second | `single_instance.rs` (`log_startup`, `retry`, `RepeatedError`, `Endpoint::with_runtime_dir`, `bind`), tests `single_instance/tests.rs` (canal nommé : `mod windows`, joué en CI Windows) ; harnais e2e : `app/e2e/wdio.conf.mjs` attend la fin de l'application avant le scénario suivant |
| Seuil de rapatriement entre 64 Kio et 64 Mio ; valeur illisible ou hors bornes remplacée par la valeur par défaut | `settings.rs`, port `SettingsStore` |
| Langue : choix de la locale parmi les préférences du système, anglais en repli ; dates, heures, tailles par `Intl` avec la locale active | `app/src/lib/i18n.ts`, ADR-011 |

### Clés des messages

`settings_title`, `settings_restart_note`, `update_question`, `update_available`, `update_install`, `update_later`, `err_update_failed`.

### Commandes

`settings.open`.

## Commandes : souris, clavier, palette, accessibilité

Fiche : [clavier.md](../fonctionnel/clavier.md).

### Règles et code

| Règle | Où |
|---|---|
| Un identifiant ou un raccourci déjà pris est refusé à l'enregistrement : un raccourci ne déclenche jamais deux commandes (`Ctrl+K` et `mod+k` sont le même) | `app/src/lib/commands/registry.ts` |
| `Maj` ignoré pour les caractères qui en dépendent (`?`), pas pour les lettres (`Maj+I` ≠ `i`) | `app/src/lib/commands/shortcut.ts` |
| Le registre ne prend aucune décision de sécurité : une commande appelle l'interface ou une commande IPC revalidée en Rust | `registry.ts` |
| Messages `postMessage` de l'agent validés (source, schéma, taille) | `app/src/lib/agent.ts`, ADR-004 |
| Chaque commande figure dans l'aide-mémoire de la documentation utilisateur, dans les deux langues | `app/src/docs.test.ts` (via `scripts/check-docs.sh`) |
| Infobulle « Libellé — Touches » et état d'un élément visible, tirés du registre | `app/src/lib/commands/describe.ts` |
| Les composants relisent le registre à l'abonnement (commandes enregistrées avant) | `app/src/lib/commands/watch.svelte.ts` |
| Touches de la fenêtre de rédaction et de l'éditeur, affichées dans les infobulles et l'aide | `app/src/lib/fixed-shortcuts.ts` |
| Bouton Fermer de chaque fenêtre, dernier dans l'ordre de tabulation | `app/src/components/Modal.svelte` |
| Bouton « ? », « Nouveau message », menu « ⋯ » des comptes, « Ajouter un compte », « Paramètres » et menu « Aide » toujours visibles ; haut du panneau (titre, bascule des vues, bouton principal) collé en haut pendant le défilement | `app/src/components/Sidebar.svelte`, `app/e2e/specs/panes-layout.e2e.mjs` |
| Actions de survol d'une ligne de la liste à l'écart du bord droit, hors d'une barre de défilement superposée | `app/src/components/ConversationList.svelte`, `app/e2e/specs/panes-layout.e2e.mjs` |
| Page de retour OAuth du navigateur : constante, bilingue, mise en forme en ligne (thème clair et sombre), CSP sans chargement ni script (feuille de style désignée par son empreinte, ni cadre, ni formulaire), `Referrer-Policy: no-referrer` ; aucune valeur de la requête dans la page | `crates/adapters/oauth/src/lib.rs` (`DONE_PAGE`, `respond`), `crates/adapters/oauth/src/tests.rs` |
| Menu « Aide » : guide, aide des raccourcis, site | `app/src/lib/visible-actions.ts` (`helpMenuActions`) |
| Guide et site : l'interface ne choisit qu'une page (`home`, `guide`) et une langue (`fr`, `en`, celle de l'interface ; même type des deux côtés), listes fermées revalidées par les DTO ; l'adresse est construite en Rust sous `https://norelly.fr`, passée par `ExternalLink`, puis ouverte dans le navigateur du système (`open_site_page`) ; échec : `open_failed` dans la bande d'information | `crates/domain/src/site.rs` (`site_page_url`), `app/src-tauri/src/reading.rs` (`open_site_page`), `app/src/lib/app.svelte.ts` |

### Clés des messages

`palette_placeholder`, `palette_empty`, `help_title`, `help_palette_hint`, `help_group_compose_window`, `help_send`, `help_close_compose`, `tooltip_shortcut`, `common_close`, `key_shift`, `key_escape`, `key_space`, `key_enter`, `sidebar_account_menu`, `sidebar_sync`, `sidebar_remove`, `sidebar_settings`, `sidebar_help`, `cmd_help_guide`, `cmd_help_website`, `search_button`.


### Commandes

| Groupe | Identifiants (raccourci) |
|---|---|
| Général | `palette.open` (`Ctrl+K`), `help.shortcuts` (`?`), `help.guide`, `help.website`, `settings.open` (`Ctrl+,`) |
| Lecture | `conversation.next` (`j`), `conversation.previous` (`k`), `conversation.open` (`Entrée`), `conversation.back` (`Échap`), `search.open` (`/`), `mailbox.unified`, `reading.plain-text`, `reading.print` (`Ctrl+P`) |
| Actions | `action.archive` (`e`), `action.delete` (`#`), `action.flag` (`s`), `action.mark-read` (`Maj+I`), `action.mark-unread` (`Maj+U`), `action.move` (`v`), `action.toggle-mark` (`x`), `selection.clear`, `action.undo` (`z`) |
| Rédaction | `compose.new` (`c`), `compose.reply` (`r`), `compose.reply-all` (`a`), `compose.forward` (`f`), `drafts.open`, `compose.outbox` |
| Comptes | `account.add`, `account.new-folder`, `folder.rename`, `folder.move`, `folder.delete`, `account.archive-folder`, `account.sync`, `account.remove` |

Accessibilité : listes en `listbox`/`option` avec `aria-activedescendant`.

## Vocabulaire : termes fonctionnels et noms dans le code

| Terme fonctionnel | Dans le code |
|---|---|
| Action | `MessageAction`, `PendingOp` |
| Boîte, dossier | `Mailbox` (rôle : attributs SPECIAL-USE, sinon nom) |
| Brouillon | `Draft`, `DraftSync` |
| Compte | `Account` |
| Conversation | algorithme JWZ (`conversation.rs`) |
| Empreinte de certificat | `CertificateFingerprint` |
| Envoi incertain | `SendFailure::Uncertain` |
| File d'actions | table `pending_ops` |
| File d'envoi | `outbox` |
| Rapatriement | `fetch_policy` |
| Suivre | drapeau IMAP `\Flagged` |
| Trousseau | port `SecretStore` |

Termes sans équivalent fonctionnel :

- **Agent** : seul script autorisé dans le cadre d'un message
  (`crates/adapters/render/src/agent.js`) ; il transmet la hauteur, les
  clics sur les liens et les touches à l'interface par `postMessage`.
- **Blob** : message brut (`.eml`) compressé (`.zst`), stocké hors de la
  base, par compte et par empreinte de contenu.
- **Port** : trait du domaine implémenté par un adaptateur (voir
  [l'architecture](architecture.md)).
- **UID, UIDVALIDITY, MODSEQ** : identifiants IMAP d'un message dans une
  boîte, de la « génération » de la boîte et de la version de ses drapeaux.
  Un changement d'UIDVALIDITY oblige à tout resynchroniser.
