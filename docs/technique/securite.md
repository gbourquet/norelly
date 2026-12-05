# Sécurité

[← Documentation technique](README.md)

Un client de messagerie lit des données écrites par n'importe qui et parle
à des serveurs à travers des réseaux non fiables. La sécurité est donc le
premier critère de conception : **toute décision de sécurité est prise en
Rust**, l'interface ne fait que présenter (ADR-001, ADR-008).

## Modèle de menace

| Adversaire | Capacité supposée | Objectifs à contrer |
|---|---|---|
| **Expéditeur malveillant** | Envoie un message arbitraire : HTML, CSS, MIME malformé, en-têtes hostiles, noms de fichiers piégés, pièces jointes exécutables | Exécuter du code, atteindre l'IPC, pister la lecture, sonder le réseau local, faire planter ou ralentir l'application, injecter du SQL ou de la syntaxe de recherche, usurper l'interface |
| **Réseau hostile** (Wi-Fi public, FAI) | Intercepte, modifie, rejoue le trafic ; falsifie le DNS | Lire le mot de passe ou les messages (STARTTLS retiré, certificat substitué, injection avant la poignée de main), rediriger l'autodécouverte |
| **Serveur hostile ou défaillant** | Réponses IMAP/SMTP arbitraires, tronquées, énormes | Plantage, boucle, consommation mémoire, corruption de l'état local |
| **Autoconfiguration falsifiée** | Réponse XML ou SRV choisie par l'attaquant | Envoyer le mot de passe à un serveur tiers |
| **Page ou programme local** | Envoie des requêtes à la redirection OAuth locale ; lit l'URL d'autorisation | Faire accepter un code forgé (CSRF), annuler la connexion, voler le code d'autorisation |
| **Organisateur usurpé** (invitations iTIP/iMIP, ADR-018) | Envoie une invitation, une mise à jour, une annulation ou une réponse au nom d'un autre (organisateur annoncé qui n'est pas l'expéditeur, expéditeur falsifié, adresse du compte lui-même) ; connaît l'`UID` d'une réunion à laquelle il est invité ; fait classer son message en indésirables | Remplir l'agenda d'événements et de rappels non sollicités (« calendar spam »), déplacer ou annuler une réunion de l'utilisateur, en changer le lien de visio ou les participants pour se faire prévenir, provoquer un envoi automatique |
| **Auteur d'une liste de tâches** (fichier iCalendar joint à un mail, serveur d'agenda en ligne) | Écrit des tâches (`VTODO`) arbitraires : `UID` d'une tâche de l'utilisateur, rappels, propriétés inconnues, lien vers un mail, ressources qui mêlent tâches et événements | Remplacer ou effacer les tâches de l'utilisateur, déclencher des notifications, faire réécrire ou supprimer sur le serveur les événements d'une ressource mixte, faire lire ou divulguer un mail du poste |
| **Chaîne d'approvisionnement** | Dépendance ou action CI compromise, mise à jour substituée | Exécuter du code chez l'utilisateur |

Hors périmètre : un attaquant qui contrôle déjà la session de l'utilisateur
(lecture du dossier de données, du trousseau déverrouillé). La base locale
n'est pas chiffrée (ADR-003) : on s'appuie sur le chiffrement du disque.

## Défenses en place

### Transport (ADR-002)

- TLS par `rustls` (1.2 minimum), vérificateur de la plateforme ; exception
  par **hôte + empreinte SHA-256**, décidée par l'utilisateur ; empreinte
  changée signalée (`crates/domain/src/security.rs`,
  `crates/adapters/tls`).
- STARTTLS **obligatoire** s'il est demandé ou annoncé : aucun repli en
  clair ; données reçues après la réponse à `STARTTLS` et avant la poignée
  de main rejetées ; capacités relues après TLS
  (`crates/adapters/imap/src/connection.rs`, `crates/adapters/smtp`).
- Clair refusé sans consentement explicite par serveur.
- Pilote d'E/S IMAP maison : lignes et littéraux bornés, délais, aucune
  panique sur réponse malformée.
- Délais : chaque lecture ou écriture de l'ouverture d'une connexion IMAP
  ou SMTP (salutation, `STARTTLS`, authentification) a son propre délai,
  plus court que celui d'une session ouverte, et l'ouverture entière a une
  durée totale bornée (un serveur qui envoie un octet de temps en temps ne
  bloque pas le compte) ; le test de connexion a des délais courts
  (poignée de main TLS comprise) et une durée totale plafonnée par
  serveur ; la synchronisation et l'envoi gardent une poignée de main
  large pour les liaisons dégradées (`app/src-tauri/src/state.rs`,
  `connection_test`). Un délai plus court ne change aucune vérification :
  un essai abandonné ferme sa connexion, et le suivant repart de zéro (TLS,
  certificat, STARTTLS) ; les octets écrits et lus par le pilote IMAP sont
  effacés même quand l'essai est abandonné (`Zeroizing`).
- L'authentification par mot de passe attend au moins
  `PASSWORD_AUTH_TIMEOUT`, plus que les retards qu'appliquent les serveurs
  à un refus : un mot de passe refusé lentement est lu comme un refus, non
  renvoyé à un nouvel essai.
- Les identifiants ne sont jamais rejoués aussitôt : une coupure (fermeture,
  réinitialisation, `* BYE`) ou un silence une fois `LOGIN`, `AUTHENTICATE`
  ou `AUTH` envoyé donne `AuthError::Interrupted`, que le test de connexion
  ne réessaie pas (un serveur qui bloque un compte après N échecs le
  bloquerait sinon plus vite) ; seuls les échecs qui précèdent l'envoi des
  identifiants sont réessayés (`ConnectionPhase`, domaine). La file
  d'envoi en fait un échec définitif (`SendFailure::AuthenticationInterrupted`)
  et, après un refus ou une interruption, n'envoie plus rien pour ce
  compte pendant `CREDENTIALS_HOLD_SECS` (15 min) sauf action de
  l'utilisateur (`credentials_hold`) : les messages suivants ne
  présentent pas les mêmes identifiants coup sur coup. Le travailleur de
  rédaction applique la même attente à sa connexion IMAP (copie des
  brouillons enregistrés toutes les deux secondes, dépôt dans
  « Envoyés ») : `connection_hold`. L'acteur de
  synchronisation attend au moins `CREDENTIALS_RETRY_MS` (15 min) avant de
  se reconnecter après un mot de passe refusé ou interrompu
  (`Backoff::next_delay_after`, `replay_risks_lockout`).
- Une coupure ou un silence avant la fin du chiffrement (échange en clair
  précédant STARTTLS, borné en entier par le délai d'ouverture, ou poignée
  de main : `ClosedBeforeEncryption`, `Timeout(BeforeEncryption)`,
  `Timeout(TlsHandshake)`) ne laisse jamais ajouter un compte OAuth avec
  « envoi non vérifié » : c'est ce que produirait un réseau hostile ; à
  l'envoi, son échec répété est nommé (`SendFailure::EncryptionInterrupted`).
  Un réseau perdu (hôte injoignable) n'est pas requalifié.
- Niveau `TRACE` supprimé à la compilation : `imap-next` y journaliserait
  les mots de passe ; test `credentials_never_appear_in_logs_or_debug`.
- Secrets : type `Secret` sans `Display`, `Debug` masqué, non sérialisable,
  effacé (`zeroize`) ; stockés dans le trousseau du système.

### Connexion OAuth (ADR-013)

- Jeton d'accès porteur : il n'est envoyé qu'aux serveurs IMAP et SMTP de
  son fournisseur, en TLS ou STARTTLS, jamais en clair, même consenti
  (`crates/domain/src/oauth.rs`, `token_destination_allowed`, vérifié par
  les adaptateurs IMAP et SMTP avant toute authentification) ; un compte
  OAuth n'utilise que XOAUTH2.
- Code d'autorisation protégé par PKCE S256 ; `state` aléatoire
  (128 bits) vérifié avant tout le reste ; retour forgé ou illisible
  ignoré sans annuler la connexion ; redirection `localhost` écoutée sur
  `127.0.0.1` et `::1` au même port (aucun autre programme ne peut
  occuper l'une des deux ; `127.0.0.1` seul sans IPv6, ADR-013), port
  éphémère, requête bornée en taille (8 Kio) et en durée (5 s pour la
  requête entière), une tâche par connexion, 32 au plus à la fois (les
  suivantes attendent dans la file du système), erreur d'acceptation
  passagère : un client local lent ou un afflux de connexions ne bloque
  pas l'attente (`crates/adapters/oauth`). Fenêtre d'ajout fermée ou
  annulée : l'attente s'arrête et l'écoute est refermée
  (`cancel_oauth_sign_in`, `TokenBroker::cancel_sign_in`), la connexion
  gardée d'un essai échoué est oubliée ; une annulation arrivée pendant
  le test des serveurs empêche l'enregistrement du compte et la garde de
  la connexion (contrôle sous le verrou de `pending`). Requête du
  navigateur (code) et corps de la réponse des jetons lus dans des
  tampons réservés d'emblée et effacés (`SecretBytes`), jetons lus
  directement en `Secret` ; les morceaux reçus du client HTTP ne sont pas
  effacés. Client HTTP en clair réservé aux tests (`#[cfg(test)]`).
  Limite connue : sous Windows, l'écoute n'est pas exclusive
  (`SO_EXCLUSIVEADDRUSE` exigerait `socket2` en dépendance directe) ; un
  code intercepté reste inutilisable sans le vérificateur PKCE.
- Compte vérifié : la connexion interactive demande aussi `openid email
  profile` (Google : `openid email`) ; l'`id_token` reçu du point d'accès des jetons (HTTPS vérifié,
  en échange du code et du vérificateur PKCE, donc signature non
  vérifiée) doit porter l'adresse du compte en `preferred_username` ou
  `email`, sinon les jetons sont refusés avant tout test, stockage ou
  remplacement, à l'ajout comme à la reconnexion
  (`crates/domain/src/oauth.rs`, `verify_sign_in`, `verify_identity`). Un
  code d'un autre compte injecté dans la redirection locale est ainsi
  refusé. Google : `iss` de Google (`https://accounts.google.com` ou
  `accounts.google.com`), `aud` égal à l'identifiant client et
  `email_verified` exigés (`check_identity_claims`) ; Microsoft : `aud`
  égal à l'identifiant client, `tid` égal au locataire des comptes
  personnels (`OAuthConfig::tenant`, `MICROSOFT_CONSUMERS_TENANT`) et
  `iss` émis par ce locataire
  (`https://login.microsoftonline.com/<tid>/v2.0`), comme le demande
  OpenID Connect Core (section 3.1.3.7). La suite de contrat du client
  OAuth (`oauth_client_contract`) exige qu'une connexion interactive
  rapporte une identité acceptée par `verify_sign_in`, contre le faux et
  contre l'adaptateur réel.
- Compte Microsoft reconnu à son identifiant stable : `oid` de l'`id_token`
  (`OAuthSubject`, ASCII visible, 128 caractères au plus ; illisible =
  absent), et non `sub`, propre à chaque identifiant client chez
  Microsoft. Enregistré à l'ajout, ou à la première reconnexion réussie
  d'un compte qui n'en a pas, seulement si `preferred_username` est
  l'adresse (`subject_to_record`) : l'`email` seul, plus facile à
  modifier, ne lie pas le compte pour toujours. Ensuite, la reconnexion
  exige ce même `oid` (`verify_reconnection`), sans comparer l'adresse, que
  l'utilisateur peut changer chez Microsoft ; `oid` absent : refus
  (`TokenError::Protocol`). Un identifiant enregistré n'est jamais
  remplacé (`record_oauth_subject`, mise à jour conditionnelle, faite avant
  le rangement des jetons). Limites connues : l'`oid` n'est unique qu'à
  l'intérieur d'un locataire et il est stocké sans `tid` ; c'est sûr tant
  que `check_identity_claims` impose le seul locataire des comptes
  personnels, et à revoir si Norelly s'ouvre aux comptes professionnels.
  Un ajout Microsoft sans `oid` reste accepté et le compte reste reconnu à
  son adresse (pas de blocage si Microsoft omettait la revendication).
  Google n'est pas concerné (`OAuthProvider::has_stable_subject`) : son
  adresse est vérifiée (`email_verified`) et ne change pas.
  Connexion Google sans le scope de messagerie (consentement granulaire) :
  refusée (`require_mail_access`). Version compilée sans les identifiants
  d'un fournisseur : rien ne lui est envoyé, ni jeton de rafraîchissement
  ni ouverture du navigateur (`TokenBroker`, `AuthError::ProviderNotConfigured`,
  refus définitif sans nouvel essai). Le
  rafraîchissement redemande les seuls scopes de messagerie chez
  Microsoft ; Google garde les scopes accordés (`openid email` compris),
  le jeton ne partant de toute façon que vers les serveurs de Gmail.
- Ajout d'un compte OAuth : l'interface n'envoie pas le fournisseur ; le
  cas d'usage le déduit de l'adresse (`OAuthProvider::for_address`), et
  une adresse sans fournisseur est refusée avant toute connexion.
- Compte supprimé pendant une reconnexion OAuth : la reconnexion ne tient
  le compte (`AccountLocks`, partagé avec `remove_account`) qu'au retour
  du navigateur, le relit, et ne range le jeton qu'ensuite ; supprimé
  entre-temps, elle rapporte `NotFound`, sans écriture au trousseau ni
  relance de la synchronisation. La garde (`Reconnected::held`) couvre
  la relance de la synchronisation ; une suppression demandée ensuite
  l'attend puis l'arrête. Un emplacement de jetons oublié
  (`TokenCache::discard`) reste marqué, sans jeton : défense en
  profondeur contre une écriture tardive.
- Identifiant client public embarqué (application de bureau). Microsoft :
  sans secret. Google : identifiant et `client_secret` du client
  « application de bureau » fournis à la compilation (secrets de la CI,
  jamais dans le dépôt ; ADR-013), masqués dans `Debug` ; le secret n'est
  pas confidentiel (même valeur
  dans chaque copie de l'application, toléré par Google pour les
  applications installées) et ne protège rien : le code d'autorisation
  reste protégé par PKCE et `state`, et le jeton n'est présenté qu'aux
  serveurs de Gmail. Jeton de rafraîchissement dans le trousseau seulement ; jeton
  d'accès en mémoire ; aucun jeton dans les journaux (fichier `norelly.log`
  du dossier des données, borné, niveau INFO au plus, TRACE supprimé à la
  compilation), les erreurs ni
  `Debug` ; le corps des réponses du fournisseur n'est jamais recopié, et
  un code d'erreur n'est repris que s'il est court et imprimable.
- Point d'accès des jetons en HTTPS, vérificateur de la plateforme, sans
  redirection ; rafraîchissement borné à 30 s, un verrou par compte.
- Ajout de compte échoué après la connexion chez le fournisseur : jetons
  gardés en mémoire seulement (jamais dans le trousseau ni sur disque), un
  seul ajout à la fois, rendus une seule fois et pour la même adresse et le
  même fournisseur, dix minutes au plus.

### Autodécouverte

HTTPS uniquement ; seul le domaine est transmis à l'ISPDB ; serveur SRV hors
du domaine de l'adresse soumis à confirmation ; XML hostile sans panique
(fuzzé) (`crates/domain/src/discovery.rs`, `crates/adapters/discovery`).

### Rendu des messages (ADR-004, « A+ »)

- HTML assaini par liste blanche (`ammonia`), CSS assaini (échappements
  résolus, `@import`, `@custom-media`, `@page` et `url()` externes
  retirés ; requêtes de média alignées sur l'écran : `print` et les
  caractéristiques qui changent sur le papier (`update`, `device-*`,
  résolution, couleurs, `prefers-color-scheme`) jamais vraies, `screen`
  toujours vraie ; `print-color-adjust` imposé par Norelly, fonds imprimés
  comme à l'écran : un mail ne peut rien montrer seulement à
  l'impression) ; suite de 57 vecteurs
  hostiles (`crates/adapters/render/tests/hostile_html.rs`) ; fuzzing
  nocturne (`fuzz/fuzz_targets/sanitize_html.rs`) dont l'oracle
  (`crates/adapters/render/src/oracle.rs`) analyse la sortie comme le
  tokeniseur HTML du navigateur (casse, guillemets, références de
  caractères, texte brut de `<style>`), signale d'office les contextes
  que le navigateur analyse autrement, et y refuse les balises actives (`<script>`, `<iframe>`,
  `<object>`, `<embed>`, `<base>`, `<meta>`, `<link>`, `<form>`…), le
  SVG, le MathML, `<noscript>`, `<select>`, `<template>` et les éléments
  de texte brut autres que `<style>` (dont l'analyse ne se modélise pas
  simplement), tout attribut `on…`, les adresses `javascript:`,
  `vbscript:` ou `data:` (hors image matricielle en base64 dans `src`), et
  toute adresse inattendue (`src` hors `mailpart://`, `remote-img://` si
  les images distantes sont autorisées, ou image en ligne ; `href` hors
  `http`, `https`, `mailto`).
- Cadre `sandbox="allow-scripts"` sans `allow-same-origin` (origine opaque),
  servi par `mailview://` avec une CSP stricte ; seul l'agent s'exécute
  (empreinte SHA-256 vérifiée).
- Messages `postMessage` de l'agent validés par l'interface (source, type,
  taille, schéma).
- Images distantes bloquées par défaut ; proxy `remote-img://` sans cookies
  ni `Referer`, adresses publiques seulement, taille et type bornés,
  autorisation par expéditeur revérifiée en Rust à chaque image.
- Liens : `http`, `https`, `mailto` seulement, ouverts par Rust dans le
  navigateur du système ; navigation de la webview bloquée
  (`navigation_guard`).
- Pièces jointes : nom assaini par le domaine, ouverture directe réservée à
  une liste blanche d'extensions, écriture par création exclusive dans le
  dossier choisi.
- Photos de contact (fichier importé, tiers) : intégrées seulement (une
  `PHOTO` par adresse n'est jamais suivie), taille, format (signature PNG,
  JPEG ou WebP, type annoncé cohérent) et dimensions contrôlés par le
  domaine avant décodage (`contact_photo.rs`) ; décodées par le seul
  décodeur du format reconnu, mémoire bornée, puis **réencodées** en JPEG
  de 256 px au plus : métadonnées (lieu, appareil), polyglotte ou octets
  ajoutés disparaissent ; seule la vignette est stockée
  (`contact-photos/`, empreinte revérifiée à la lecture). Affichage par
  `contact-photo://` en lecture seule : photo relue par le carnet,
  servie seulement si c'est un JPEG et un type matriciel accepté
  (`accepted_type`, comme `mailpart://`), CSP `default-src 'none';
  sandbox`, `nosniff`, refusée à un document de message (`Origin` ou
  `Referer` autres que l'interface) ; `img-src` de la fenêtre limitée à
  elle-même, `data:` et ce protocole. Travail borné par import (2 000
  photos, 500 Mpx décodés en tout, en-tête lu d'abord) ; une panique d'un
  décodeur écarte la photo.
- Impression : `window.print()` de la fenêtre principale, lancé par
  l'interface seulement (l'agent ne relaie aucune demande d'impression,
  test `agent_cannot_print`) ; aucune commande IPC, aucune capability, cadre
  inchangé (sans `allow-modals`), aucune requête de plus. La feuille
  `@media print` masque tout sauf la conversation ouverte
  (`data-print-root`), y compris les fenêtres, menus et notifications
  affichés par-dessus.
- Interface : jamais de `{@html}`, d'`innerHTML` ni d'`eval`.

### Expéditeur et carnet d'adresses

L'adresse `From` est falsifiable : le nom du carnet s'affiche d'après elle,
mais la pastille « Dans vos contacts » n'est accordée qu'à un expéditeur
authentifié par le serveur du compte (`crates/domain/src/sender_auth.rs`,
décision du mainteneur du 2026-11-16) :

- seul le **premier** `Authentication-Results` du message compte (le
  dernier posé, par le serveur de remise) ; il doit venir d'un
  `authserv-id` du domaine de l'hôte IMAP du compte (sans sa première
  étiquette, jamais un deuxième niveau de pays comme `co.uk` ou `asso.fr`),
  ou d'un alias constant du fournisseur (`mx.google.com` pour Gmail). Un en-tête du
  dessus étranger, sans `authserv-id` (forme de Microsoft 365), trop long ou
  illisible ne laisse jamais décider un en-tête plus bas : verdict
  `Unknown` ;
- `Pass` : un unique résultat DMARC `pass` dont `header.from` est le domaine
  du `From`, ou, sans résultat DMARC, une signature DKIM valide d'un
  domaine aligné ; `Fail` : un DMARC `fail` sur ce domaine (il l'emporte
  sur tout `pass` injecté) ; plusieurs champs `From`, `From` invalide ou
  domaine internationalisé non convertible : `Unknown` ;
- l'interface n'affiche que l'état reçu (`CorrespondentDto.contact_badge`,
  `auth`) ; les messages enregistrés avant la migration 20 valent
  `Unknown`.

Risques résiduels, acceptés avec la décision du mainteneur :

- un message qui n'est jamais passé par un serveur posant
  `Authentication-Results` (ajouté par `APPEND` par un autre client ou un
  outil d'import, hébergeur sans vérification DKIM ni DMARC, envoi interne
  non vérifié) est jugé sur un en-tête que l'expéditeur a pu écrire avec
  l'`authserv-id` attendu ; la RFC 8601 (§ 5) impose au serveur de retirer
  ces en-têtes, ce que tous ne font pas ;
- un serveur de confiance qui recopie sans échappement une donnée de
  l'expéditeur dans son en-tête peut y laisser injecter un résultat ; un
  `fail` l'emporte et plusieurs résultats DMARC ne valent rien, mais un
  résultat DKIM injecté reste possible sans résultat DMARC ;
- les comptes Microsoft 365 et Outlook.com, dont l'en-tête n'a pas
  d'`authserv-id`, restent en `Unknown` (ni pastille, ni avertissement).

Un fichier de contacts importé peut marquer ses nouvelles fiches comme
favorites (catégorie vCard « starred », étiquette Google « * starred »,
`crates/domain/src/contact_export.rs`) : elles passent alors devant les
autres dans les suggestions de destinataires. Risque faible, accepté :
l'utilisateur importe lui-même le fichier, l'adresse reste affichée, et
un fichier ne change jamais le favori d'un contact déjà au carnet, même
en le complétant (`plan_import`).

### Données

- SQL : paramètres liés uniquement (`scripts/check-sql.sh`) ; requêtes de
  recherche traduites en chaînes FTS5 citées, en paramètre lié ; tests
  `hostile_message_sql.rs` avec des charges dans chaque champ stocké,
  jusqu'à l'agenda (mail piégé → événement créé → recherche).
- Tout texte venu du serveur est assaini et borné à l'entrée du domaine
  (`mailbox.rs`, `conversation.rs`).
- Agenda : textes d'un événement reçus (fichier, serveur, mail cité)
  nettoyés des caractères de contrôle et de mise en forme invisibles ou
  bidirectionnels (`clean_single_line`, `clean_multi_line`) ; un
  événement saisi qui en contient est refusé (`Event::new`), de même un
  nom d'agenda (`CalendarName`). Seule exception : un liant U+200C ou
  U+200D placé entre deux caractères visibles (émojis composés, persan,
  écritures indiennes) est gardé ; il ne change pas le sens d'écriture.
  Le courrier garde la règle stricte (`is_format_char`). L'`UID` reçu
  n'est jamais réécrit : refusé par `check_uid`, l'événement est écarté.
- Exemplaires d'un même `Message-ID` : le premier remis par le serveur
  (date de remise, que l'expéditeur ne choisit pas) l'emporte, dans une
  conversation (`shown_copies`) comme pour le lien d'un événement vers son
  mail d'origine (`original_copy`), où que l'original soit rangé, même à
  la corbeille : un message forgé qui reprend ce `Message-ID` avec un
  en-tête `Date` récent ne prend pas sa place.
- Bornes partout : profondeur MIME, nombre de parties, tailles, nombre de
  clauses, de destinataires, de pièces jointes, d'opérations en attente,
  durée d'une recherche (2 s).
- Carnet d'adresses : au plus `MAX_CONTACTS` fiches (25 000, la borne
  d'un fichier importé), tous chemins d'écriture confondus, pour qu'une
  suite d'imports ou de synchronisations CardDAV ne fasse pas grossir la
  base et ralentir la liste et les suggestions sans limite ; un carnet
  plein reste exportable, réimportable, parcouru par la recherche des
  doublons et synchronisé en entier (bornes liées par un test du
  domaine). Règle du domaine (`fits_in_book`), appliquée par le carnet dans
  la transaction qui crée (`ContactBook::create`, `import` : `BookFull`,
  rien n'est écrit, lignes illisibles comptées) ; l'aperçu et l'import la
  vérifient aussi avant de réencoder les photos ; une fiche CardDAV qui ne
  tient pas est laissée de côté. Valeur fixée d'après les bancs
  `contacts` (`docs/technique/tests.md`).
- Étiquettes : nom revalidé par le domaine (`LabelName`), encodé en
  atom ASCII avant tout envoi au serveur (`keyword_atom` le revérifie) ;
  mot-clé reçu de l'interface revalidé (`Keyword::parse`) ; mot-clé du
  serveur jamais interprété (affiché en texte échappé s'il n'est pas un nom
  canonique) ; couleur stockée et transmise en `#rrggbb` seulement
  (`LabelColor`, `CHECK` SQL, contrôle redoublé dans l'interface avant le
  style) ; recherche par étiquette en paramètres liés, 32 mots-clés au
  plus par clause (`MAX_SEARCH_KEYWORDS`) ; réécriture d'un mot-clé par
  lots bornés (`REWRITE_BATCH`), jamais sur un ensemble d'UID vide ;
  bornes : 500 étiquettes listées, les enregistrées toujours avant les
  mots-clés vus sur le serveur (qui ne peuvent pas les évincer),
  1 000 lignes enregistrées masquées comprises (`MAX_STORED_LABELS`),
  16 réécritures en attente (`MAX_PENDING_REWRITES`) ; une réécriture
  abandonnée marque tous les dossiers à relire dans la même transaction
  (`abandon_rewrite`) ; charges d'injection dans les mots-clés, la couleur,
  `PERMANENTFLAGS`, la recherche et les réécritures couvertes par
  `hostile_message_sql.rs`.
- Invitations par mail (iTIP/iMIP, `crates/domain/src/calendar/itip.rs`,
  `itip/updates.rs`) :
  - l'organisateur annoncé est comparé à l'expéditeur et à
    l'authentification posée par le serveur du compte
    (`check_organizer`) ; une invitation douteuse (`Mismatch`,
    `Forged`) est signalée sur sa carte ;
  - une invitation nouvelle n'entre d'elle-même dans l'agenda (en attente
    de réponse) que si son organisateur n'est pas douteux et si son
    message n'est ni dans les indésirables, ni dans la corbeille, ni dans
    les envoyés (`added_on_receipt`, rôle de la boîte relu avec
    l'invitation) ; sinon la carte propose l'ajout, sur action explicite ;
  - les rappels de l'expéditeur (`VALARM`, affichés ou opaques) ne sont
    jamais repris d'un objet reçu, à l'ajout comme à une mise à jour ;
    seuls ceux que l'utilisateur a mis restent ;
  - une mise à jour, une annulation ou un refus de proposition ne vient
    que de l'organisateur connu de l'événement de l'agenda, non douteux
    (`from_known_organizer`), et ne s'applique jamais à une réunion dont
    l'organisateur est une adresse du compte (`organized_by_own`) : ni la
    copie d'une invitation envoyée, ni un participant qui se fait passer
    pour l'utilisateur ne la modifient ;
  - une réponse (`REPLY`) ne change que la réponse du participant qui
    l'envoie, jamais la liste des participants ;
  - aucun message iTIP n'est envoyé sans action explicite de
    l'utilisateur (répondre, proposer, prévenir les participants) ;
  - une invitation retirée de l'agenda n'y revient pas quand son message
    est relu : l'état « appliquée » est gardé tant que méthode, `UID` et
    texte sont inchangés ;
  - charges d'injection dans l'`UID`, les noms, commentaires et
    propriétés inconnues d'une invitation, d'une réponse et d'une
    proposition couvertes par `hostile_message_sql.rs`.
- Fichiers d'agenda joints à un mail (billet, programme ; ADR-018,
  `crates/domain/src/calendar/import.rs`, `calendar/attachment.rs`) :
  écrits par l'expéditeur, ils s'ajoutent par l'import, sur action
  explicite, mais jamais avec plus de pouvoir qu'une invitation :
  - l'import (fichier choisi ou pièce jointe) ne remplace jamais un
    événement reçu par invitation : seuls les messages de son
    organisateur connu le modifient, avec les contrôles iTIP ci-dessus
    (sinon la marque « invitation reçue » resterait sur un contenu, un
    lien de visio et un organisateur choisis par l'expéditeur) ; il est
    compté parmi les objets laissés de côté ;
  - une pièce jointe (`ImportSource::MailAttachment`) ne remplace qu'un
    objet sans organisateur ni participants, dans l'agenda **et** dans
    le fichier, sur tous ses événements (principal et occurrences
    modifiées, `is_meeting`) ; tout autre `UID` déjà dans l'agenda est
    compté ignoré : un expéditeur qui connaît l'`UID` d'une réunion de
    l'utilisateur ou d'un programme organisé par un tiers ne peut ni le
    réécrire avec une `SEQUENCE` plus haute, ni le transformer en
    réunion. Un objet nouveau s'ajoute (sans rappels) ; un billet sans
    organisateur se met à jour. Limite voulue : un expéditeur qui connaît
    l'`UID` d'un rendez-vous personnel (sans organisateur ni
    participants) peut le remplacer par une pièce jointe. Atténuations :
    l'import reste une action explicite, l'aperçu nomme les événements
    modifiés et propose d'abord un nouvel agenda (où rien n'est
    remplacé), les rappels de l'utilisateur sont gardés, et le résultat
    compte les mises à jour (scénario « un billet modifié… » de
    `app/e2e/specs/calendar-attachment.e2e.mjs`) ;
  - ses rappels (`VALARM` affichés ou opaques) ne sont jamais repris :
    objet ajouté sans rappel, objet remplacé avec les rappels de
    l'utilisateur ; la comparaison avec l'agenda se fait après ce
    retrait ;
  - un fichier choisi par l'utilisateur garde ses rappels et peut
    remplacer une réunion de l'utilisateur (sauvegarde réimportée) ;
  - l'aperçu nomme (titres nettoyés par `server_text`, affichés échappés)
    au plus `MAX_UPDATED_TITLES` événements que l'import modifierait ;
    l'interface propose alors d'abord un nouvel agenda ;
  - travail borné à l'ouverture d'un message : au plus
    `MAX_CALENDAR_ATTACHMENTS_PER_MESSAGE` parties distinctes lues par
    message, comptées avant leur lecture (ouvertures simultanées
    comprises) et gardées à part du cache, pour les
    `CALENDAR_ATTACHMENT_QUOTA_MESSAGES` derniers messages lus (mémoire
    bornée) : lire d'autres messages ne rouvre pas le quota, résultat gardé par message et partie (rouvrir le message ou demander
    l'aperçu ne relit rien), une seule lecture à la fois : une lecture
    qui dépasse `CALENDAR_ATTACHMENT_READ_TIMEOUT` continue hors du
    runtime mais garde la place, et les suivantes abandonnent au lieu de
    s'empiler (`CalendarAttachmentReader`) ; l'aperçu compte chaque
    agenda sans copier ses objets (`count_calendar_import`).
- Agenda, iCalendar reçu (ADR-018, `crates/adapters/calendar/src/codec.rs`) :
  une propriété à valeur unique d'un VEVENT (RFC 5545 § 3.6.1 : `UID`,
  `DTSTART`, `DTEND` ou `DURATION`, `RRULE`, `RECURRENCE-ID`, `SUMMARY`,
  `DTSTAMP`…) en double est écartée, seule la première compte ; un
  composant imbriqué autre que `VALARM`, `PARTICIPANT`, `VLOCATION`,
  `VRESOURCE` est écarté ; l'écriture refait ce tri sur les propriétés
  inconnues gardées, pour ne jamais republier un objet ambigu (autre
  `UID`, autre début, règle démesurée). Le lien vers le mail d'origine
  ne vit que dans SQLite : `X-NORELLY-MAIL` est écarté à la lecture
  (un fichier ne relie jamais un événement à un mail du poste) et jamais
  écrit. Invariants rejoués par le fuzzing (`ical_parse.rs`). Un
  fichier vCalendar 1.0 est traduit en iCalendar avant d'être lu ; la
  traduction peut grossir le fichier (échappements doublés, octet
  Windows-1252 relu en trois octets UTF-8) : le texte traduit est borné
  comme un fichier (`MAX_ICALENDAR_BYTES`, sinon `TooLarge`) avant
  d'atteindre `calcard`, pour un fichier choisi, une pièce jointe ou un
  agenda abonné. Le format est reconnu sur les octets, sans recopie
  d'un fichier iCalendar 2.0. Charges d'injection dans l'`UID`, le nom
  de fichier, les titres, textes et propriétés `X-` d'un fichier joint
  à un mail, importé puis réimporté : `hostile_message_sql.rs`.
- Récurrences de l'agenda (`RRULE` reçue d'un fichier ou d'un serveur) :
  le calcul parcourt toutes les occurrences possibles de chaque période
  de la règle, même hors de la période affichée. Le domaine refuse une
  règle de plus de 5 000 occurrences possibles par période
  (`MAX_RULE_CANDIDATES_PER_PERIOD`, `TooDense` : chaque seconde de
  chaque jour de l'année en compte 31 millions) ; l'adaptateur avance le
  début d'une série sans `COUNT` jusque peu avant la période affichée, à
  toutes les fréquences (au 1er du mois ou de l'année pour une règle
  mensuelle ou annuelle, ses jours tirés du début écrits dans la règle),
  et une série comptée est bornée par `MAX_RECURRENCE_COUNT`. Cela ne
  borne ni une série comptée (calculée depuis son début : 3,6 s pour une
  règle à la seconde filtrée par l'heure, datée de l'an 1), ni la
  recherche de l'occurrence suivante (jusqu'à cent mille périodes vides :
  14 s pour un 30 février à la seconde), ni le cumul des séries d'un
  passage. Le domaine majore donc le travail du calcul de chaque objet
  (`expansion_cost`, en pas d'environ 5 ns : appel, périodes traversées
  selon la fréquence, occurrences possibles), infini pour une règle dont
  il ne borne pas l'écart entre deux occurrences (plus fine que le jour
  avec `BYMONTHDAY`, `BYYEARDAY` ou `BYSETPOS`, filtrée par l'heure ou la
  minute avec un intervalle qui ne divise pas la minute ou l'heure).
  Chaque passage (vue, page du planning, page de recherche, passage du
  planificateur des rappels ; revalidation d'une occurrence et comptage
  avant le découpage d'une série) calcule les objets les moins coûteux
  d'abord, tant que leur somme tient dans `MAX_EXPANSION_COST` (20
  millions de pas, environ 0,1 s en release au pire mesuré) ; les autres
  sont signalés en échec, sans calcul. Le calcul d'un passage se fait
  hors du runtime async (`spawn_blocking`). Test chronométré des règles
  de la revue, seules et cumulées : `crates/adapters/calendar/tests/cost.rs`.
  Cible de fuzzing `rrule_expand` : début de série et écart avec la
  période (jusqu'à 9 999 ans) choisis par le fuzzer, seuls les objets
  admis par le budget calculés, délai de libFuzzer de 2 s (une estimation
  trop basse plante), corpus de départ `fuzz/corpus/rrule_expand/`.
- Suppression d'un dossier : refusée s'il a un sous-dossier, d'après la
  liste du compte puis un `LIST "<parent><délim>%"` relu juste avant
  `DELETE`, où tout nom illisible ou refusé compte
  (`RemoteMailboxSession::count_subfolders`, `no_listed_subfolder`).
  Limite propre à IMAP, sans commande atomique : un sous-dossier créé par
  un autre client entre ce `LIST` et `DELETE` n'est pas vu.
- Renommage et déplacement d'un dossier : refusés s'il contient un dossier
  spécial ou s'il irait sous lui-même, à la casse près et selon le
  séparateur de l'un ou de l'autre (`relocatable`, `is_same_or_under`).

### Rédaction

HTML de l'éditeur réassaini en Rust (ADR-010) ; `Bcc` jamais transmis ;
`Message-ID` aléatoire sans nom de machine ; chemins de fichiers jamais
reçus de l'interface ; types MIME recalculés.

### Application Tauri

- **Instance unique** (ADR-006, complément du 2026-12-04) : un fichier
  verrou du répertoire de données (`norelly.lock`), pris avant
  l'ouverture de la base et tenu toute la vie du processus, empêche deux
  processus d'ouvrir la même base, c'est-à-dire le même répertoire de
  données (`single_instance.rs`). Il ne protège rien au-delà : deux
  répertoires de données différents (autre `XDG_DATA_HOME`, par exemple)
  ont chacun leur instance, mais partagent le trousseau du système, dont
  le service est une constante (`crates/adapters/keyring`) ; ce
  comportement est antérieur à l'instance unique.
  Verrou impossible à prendre pour une autre raison qu'une instance
  déjà lancée (droits, montage réseau ou FUSE sans verrous : `ENOLCK`,
  `EOPNOTSUPP`) : Norelly ne démarre pas, sans fenêtre ni base ouverte,
  et l'écrit dans son journal (code `instance_lock_failed`, cause
  brute) ; aucun texte natif n'est affiché, Rust n'en produit pas
  (ADR-011). Second lancement resté sans réponse (environ 7 s) : il se
  termine en journalisant `instance_no_answer`.
  Le canal local qui ramène la fenêtre est une **surface d'entrée** :
  - Linux : socket Unix 0600, dans `XDG_RUNTIME_DIR` seulement s'il est
    un répertoire absolu, réel (pas un lien), à l'utilisateur et sans
    droit pour les autres ; sinon (ou si la socket ne peut pas y être
    créée, par exemple un chemin de plus de 107 octets, longueur maximale
    d'une adresse de socket) dans le répertoire de données (0700). Le second lancement essaie les deux emplacements, celui de
    son `XDG_RUNTIME_DIR` (mêmes contrôles) puis celui du répertoire de
    données, et s'arrête au premier accusé : une instance lancée sans
    `XDG_RUNTIME_DIR` (ou avec un autre) est donc jointe par un lancement
    qui en a un. L'inverse (instance dans `XDG_RUNTIME_DIR`, lancement
    sans lui) ne l'est pas : la fenêtre ne revient pas, le verrou protège
    toujours la base. Une socket restée d'un plantage est remplacée (le
    verrou est tenu). Les droits 0600 sont posés juste après la création
    de la socket : l'intervalle n'est pas exploitable, le répertoire
    parent étant déjà en 0700 (les poser avant demanderait de changer le
    masque de création du processus, donc un appel `unsafe`).
  - Windows : canal nommé `\\.\pipe\norelly-<empreinte>` (FNV-1a du
    répertoire de données), clients distants refusés, première instance
    exigée ; le second lancement s'y connecte avec le niveau
    d'usurpation « identification » (défaut de `tokio`). La liste
    d'accès est celle par défaut des canaux nommés (contrôle total au
    créateur, à SYSTEM et aux administrateurs, **lecture** pour tous) :
    une liste réservée à l'utilisateur exigerait un appel `unsafe` ou une
    dépendance nouvelle. Risque restant accepté : un autre utilisateur de
    la machine peut ouvrir le canal en lecture (il n'en reçoit rien :
    seul l'accusé d'un octet part, après une demande écrite qu'il ne peut
    pas envoyer), ou créer ce nom avant Norelly. Il peut aussi **occuper**
    le canal en l'ouvrant en lecture, en boucle (deux connexions
    suffisent, les connexions étant traitées une à une) : même effet que
    le squattage du nom, la fenêtre n'est pas ramenée et la relance par
    l'utilisateur se termine sans rien afficher. Dans tous ces cas, le
    verrou protège toujours la base, ni le trousseau ni l'instance ne
    sont touchés, et le second lancement n'envoie que la ligne fixe.
    Une instance suivante du canal impossible à créer n'arrête pas
    l'écoute : nouvel essai toutes les 100 ms, erreur journalisée une
    fois puis au plus une fois par minute.
    Passage au premier plan **non garanti** : Windows peut refuser
    `SetForegroundWindow` à un processus qui n'a pas reçu la dernière
    action de l'utilisateur ; la fenêtre est restaurée et affichée, mais
    peut seulement clignoter dans la barre des tâches. Le garantir
    demanderait `AllowSetForegroundWindow` dans le second lancement, donc
    un appel `unsafe` ou une dépendance nouvelle.
  - Une seule demande reconnue, la ligne fixe `NORELLY SHOW 1` : au plus
    64 octets lus, en 500 ms, une connexion à la fois ; tout le reste est
    ignoré. Aucun argument, chemin ni donnée n'est lu, interprété ou
    journalisé. Un processus de l'utilisateur ne peut donc que ramener la
    fenêtre ; un flot de connexions est traité en série, sans
    consommation de ressources sans limite.
- Liste de contrôle d'accès : les commandes ne sont accordées qu'à la
  fenêtre `main`, depuis l'origine de l'application (`ipc-commands.rs`,
  `permissions/main-window.toml`, test `acl_tests`).
- Aucune permission de plugin accordée à l'interface : dialogues et mises à
  jour appelés depuis Rust. Notifications par `notify-rust` (ADR-015),
  depuis la seule commande `show_notification`, qui revalide le texte
  (contrôles retirés, longueur bornée, balisage freedesktop échappé).
  Les rappels de l'agenda arrivés ensemble ne produisent jamais plus de
  trois notifications : au-delà, le domaine les regroupe en une seule
  (`reminder_notifications`) et l'interface n'en compose que le texte.
- Noyau Tauri réduit au strict usage de l'interface, sans l'ensemble
  `core:default` : écoute et retrait des événements
  (`core:event:allow-listen`, `core:event:allow-unlisten`) et lecture du
  focus de la fenêtre (`core:window:allow-is-focused`). Émettre un
  événement, lire ou modifier les fenêtres et vues, résoudre des chemins,
  créer des menus, icônes ou images est refusé : le test `acl_tests`
  vérifie chaque commande de plugin connue de l'ACL, d'après le manifeste
  généré à la compilation.
- L'écoute des événements n'est pas limitée par nom ni par fenêtre (Tauri
  ne le permet pas) : l'interface peut écouter `tauri://drag-drop`, dont la
  charge contient les chemins des fichiers déposés, alors que Rust ne lui
  transmet qu'un jeton. Fuite mineure, possible seulement depuis une
  interface déjà compromise, qui a de toute façon accès aux commandes de
  l'application. Une seconde fenêtre aurait sa propre capability, et
  aucun événement sensible ne lui serait émis.
- Les schémas personnalisés (`mailview://`, `mailpart://`,
  `remote-img://`…) comptent comme locaux pour l'ACL de Tauri : une requête
  présentée avec une telle origine sur la fenêtre `main` serait accordée.
  L'isolation de `mailview://` ne repose donc pas sur la capability, mais
  sur le cadre sans `allow-same-origin` (origine `null`, refusée par le
  transport IPC par protocole), l'absence de la clé d'invocation dans le
  cadre et la CSP (e2e `reading-security`) ; sur le transport de repli par
  `postMessage`, seules la clé absente et la CSP protègent.
- Le raccourci des outils de développement que Tauri ajoute en
  développement (Ctrl+Maj+I) est refusé ; ils restent ouverts par le clic
  droit. La commande n'existe pas dans les versions publiées.
- Toute entrée IPC revalidée par les constructeurs du domaine.
- `unsafe` interdit dans tout le workspace.

### Chaîne d'approvisionnement et distribution

- `cargo deny` : licences (ADR-009) et avis RUSTSEC ; exceptions commentées
  et validées par le mainteneur dans `deny.toml`. Le workspace de fuzzing
  (`fuzz/`, verrouillé séparément par `fuzz/Cargo.lock`) est contrôlé avec
  la même politique ; `--locked` impose que son lockfile reste à jour, et
  `scripts/check-fuzz-lock.mjs` qu'il reprenne les versions du verrou
  racine (le fuzzing porte sur les versions livrées). Le job nocturne
  refuse un verrou du fuzzing périmé.
- Sources : crates.io seulement, plus une seule source git admise
  (`allow-git`, `unknown-git = "deny"`) : le fork `gbourquet/imap-codec`
  d'`imap-codec`/`imap-types` (ADR-016), figé par commit complet dans le
  `[patch.crates-io]` du `Cargo.toml` racine.
- Identifiant Gmail (`X-GM-MSGID`, ADR-016) : lu seulement si la session
  annonce `X-GM-EXT-1` ; un corps n'est recopié qu'entre messages du même
  compte, de même identifiant et de même taille. Un serveur qui ment ne
  peut afficher, dans son propre compte, qu'un contenu qu'il a lui-même
  fourni.
- Versions figées côté front ; actions GitHub et images Docker figées par
  empreinte. Paquets apt de l'image e2e figés par un instantané daté de
  l'archive Ubuntu (date `snapshot=` de `app/e2e/Dockerfile`), signatures
  de l'archive vérifiées comme d'habitude ; seule la connexion TLS à
  l'instantané s'appuie sur le ca-certificates de l'archive courante, pris
  dans une étape jetable de la construction. Cette connexion TLS est un vrai
  contrôle : les `InRelease` d'Ubuntu n'expirent pas, et elle seule empêche
  un intermédiaire de servir un instantané plus ancien à l'URL datée (ne
  jamais désactiver la vérification du certificat). Contrepartie : les correctifs
  de sécurité Ubuntu n'entrent dans l'image qu'avec une montée de la date,
  au moins mensuelle et immédiate pour un avis touchant un paquet de
  l'image (WebKitGTK, libsoup, OpenSSL, curl…) ; `scripts/check.sh`
  avertit au-delà de 35 jours (`scripts/check-apt-snapshot.mjs`) ;
  procédure dans `docs/technique/tests.md`. Chaîne Rust (`rust-toolchain.toml`, nightly du fuzzing daté)
  et outils cargo de la CI (`outil@X.Y.Z`, binaire du manifeste vérifié
  ou compilation depuis crates.io, jamais de binaire `cargo-binstall`
  non vérifié) figés, contrôlés par `scripts/check-toolchain.mjs` et
  montés par PR ; restent flottants Node.js et pnpm (version majeure),
  et les paquets apt des jobs de la CI
  ([méthode](methode.md#versions-figées-de-la-chaîne-et-des-outils)).
- Actions GitHub : chaque action des workflows et des actions composites du
  dépôt (celles de `.github`, l'action racine, et toute action locale
  citée, lue à son tour) est figée par une empreinte de commit complète
  suivie de sa version en commentaire (`@<sha> # v5`), vérifié par
  `scripts/check-actions.mjs` (lancé par `scripts/check.sh`). Il refuse
  aussi une forme de `uses:` qu'il ne sait pas lire (échec fermé), une
  action locale absente ou hors du dépôt, et un lien symbolique sous
  `.github`. `check.sh full` vérifie en plus, par le réseau
  (`git ls-remote --tags`), que chaque empreinte est celle d'une
  étiquette du dépôt amont correspondant à la version du commentaire :
  ni commit d'un fork, ni version annoncée à tort. Exception :
  `dtolnay/rust-toolchain`, sans étiquette, figée sur un commit de sa
  branche `master` (`# master`), dont l'historique n'est pas réécrit. Ses
  branches de canal (`stable`, `nightly`) sont régénérées par leur auteur
  et sont refusées : une empreinte qui y était figée finissait hors de
  tout historique. Risque résiduel : le contrôle par le réseau ne lit que
  les étiquettes, une empreinte de fork sur cette action ne serait donc
  vue qu'à la relecture.
- Mises à jour des actions signalées par Dependabot
  (`.github/dependabot.yml`, écosystème `github-actions` seulement) : une
  fois par semaine, une PR remplace l'empreinte et le commentaire de
  version, à relire et à faire passer par la CI comme toute autre
  modification ; une version publiée depuis moins de 7 jours n'est pas
  proposée (`cooldown`) ; correctifs et versions mineures regroupés,
  version majeure proposée seule, cinq PR ouvertes au plus, commits
  préfixés `deps:`. Le reste du message est en anglais, écrit par
  Dependabot : c'est une exception à la règle des commits en français,
  acceptée par le mainteneur le 2026-11-22.
  `dtolnay/rust-toolchain` est exclue (pas d'étiquette de version) et se
  met à jour à la main. Le vérificateur exige ces réglages : délai de 1 à
  30 jours, aucune limite de PR à 0, aucun `ignore` à motif hors versions
  majeures, et le dossier de chaque action composite locale dans la
  surveillance (`directories`). Dependabot ne s'active que depuis la branche par défaut ;
  ses mises à jour de sécurité, qui ignorent le délai et la limite de PR,
  s'activent dans les réglages du dépôt (alertes et mises à jour de
  sécurité Dependabot).
- Mises à jour (NSIS) signées **minisign**, signature faite dans un
  environnement de publication séparé de la compilation ; délais bornés
  (`docs/CODE_SIGNING.md`). La signature envoyée est ensuite vérifiée
  avec la clé publique embarquée, dans un job séparé sans secret
  (`update-signature`), par un outil à dépendances minimales
  (`tools/verify-update-signature`) : une clé du secret qui ne serait pas
  celle du dépôt arrête la publication ; un test vérifie que la clé
  embarquée se lit et que son commentaire cite son propre identifiant. Une version stable installée n'accepte
  jamais une préversion, même publiée par erreur comme dernière version
  (`update_offer_allowed`, comparateur du module). Préversion
  (`X.Y.Z-suffixe`) : brouillon marqué préversion, ni .rpm ni manifestes
  winget ; une version stable exige ses deux paquets Linux.
- Provenance des versions (`release.yml`, sans clé ni secret) : le job
  `assets` met à plat les fichiers des artefacts et écrit `SHA256SUMS`
  (`scripts/release-assets.sh` : noms restreints à `[A-Za-z0-9._+-]`, sans
  tiret initial ; doublon, même à la casse près, lien, fichier spécial ou
  `SHA256SUMS` déjà présent refusés ; testé par `release-assets.test.sh`),
  puis
  `actions/attest` produit **une** attestation de provenance SLSA
  (`https://slsa.dev/provenance/v1`) dont les sujets sont tous les
  fichiers publiés, `SHA256SUMS` compris. Elle est signée par Sigstore
  (instance publique, certificat éphémère émis pour l'identité OIDC du
  workflow `release.yml@refs/tags/v…`, inscrit au journal de transparence
  Rekor), enregistrée sur GitHub et jointe à la version
  (`Norelly_<version>_provenance.sigstore.json`). Seul ce job reçoit
  `id-token: write` et `attestations: write`, sans droit d'écriture sur le
  dépôt ; le job `publish` (`contents: write`, sans jeton OIDC) revérifie
  avant de créer le brouillon : `sha256sum --check`, aucun fichier hors de
  `SHA256SUMS` (sauf l'attestation), et `gh attestation verify` de chaque
  fichier contre l'identité exacte du certificat (`--cert-identity`,
  égalité : `--signer-workflow` n'est qu'un préfixe dans les versions de
  `gh` antérieures à 2.102), ce tag, ce commit, runner hébergé par GitHub.
  La version du tag est contrôlée (semver) avant d'entrer dans les noms
  de fichiers. Vérification par l'utilisateur, sans compte (`cosign`
  2.4 ou plus, `verify-blob-attestation`) ou avec `gh` 2.102 ou plus,
  toujours par l'identité exacte, numéro de version lu sur la page des
  versions (une ancienne version authentique passerait aussi) :
  `docs/utilisateur/*/install.md`. Ce que prouve l'attestation : chaque
  fichier a été haché par le job `assets` du `release.yml` **du commit
  tagué**, sur un runner hébergé par GitHub. Elle ne prouve ni que ce
  commit a été relu ou est sur `master` (rien ne l'impose à un tag), ni
  l'innocuité des dépendances, ni la reproductibilité ; les jobs de build
  `linux` et `windows` ne sont pas attestés séparément. La barrière réelle
  est la règle des tags `v*` (création, modification et suppression
  réservées aux administrateurs) : un tag posé sur un commit dont le
  `release.yml` serait modifié (par exemple sans l'environnement
  `release`) produirait des fichiers attestés. L'attestation prouve
  l'origine, pas la publication : elle est inscrite (Rekor, stockage de
  GitHub) avant la relecture du brouillon, et reste valide si le brouillon
  est rejeté ; le numéro de version d'un brouillon rejeté n'est donc jamais
  réutilisé (un tag dont le workflow a échoué avant toute attestation,
  sans brouillon, peut être reposé). La placer après la relecture donnerait le jeton OIDC au job
  qui a `contents: write`. La commande `gh` documentée vérifie en plus que
  le runner est hébergé par GitHub, ce que la commande `cosign` ne fait
  pas (tous les jobs de `release.yml` le sont).
- Signal au site (`release.yml`, job `site`) : seul job qui tourne à la
  publication d'une version stable par le mainteneur (`release: released`,
  qui couvre aussi la promotion d'une préversion), sans aucune permission du
  `GITHUB_TOKEN` (`permissions: {}`), sans dépôt extrait ni action
  tierce. Il reçoit seul le secret `SITE_DISPATCH_TOKEN` (environnement
  `site`, limité aux tags `v*`) : jeton fin limité à
  `gbourquet/norelly-site`, permission « Actions » en écriture
  seulement : il lance le workflow `deploy.yml` du site sur `main`
  (`workflow_dispatch`), sans pouvoir modifier le code du site ni donc les
  liens de téléchargement de norelly.fr. Volé, il permettrait encore de
  lancer un workflow du site sur une autre branche, d'annuler, relancer ou
  désactiver ses workflows, et de supprimer artefacts, journaux et caches
  (blocage d'une mise en ligne) ; l'envoi sur le serveur n'a lieu que
  depuis `main` (environnement `production` limité à `main`), pour le
  dernier commit, après une construction vérifiée, et le jeton expire
  vite. Pas de relecture obligatoire : indisponible pour le dépôt privé
  du site avec l'offre GitHub gratuite. Aucune donnée
  transmise : le site relit lui-même le dernier tag de version stable
  (`scripts/lib/ref.mjs` du site : tags `vX.Y.Z` seulement, jamais une
  préversion). Le tag est
  revérifié (version stable) avant l'envoi. Secret absent ou réponse autre
  que 204 : échec explicite. Les tags `v*` sont protégés par une règle du
  dépôt (création réservée au mainteneur), car l'environnement `site`
  accepte tout tag `v*`.
- Caches de la CI enregistrés depuis `master` seulement, jamais utilisés
  par `release.yml`. Cache de build de l'e2e réduit au dossier de build
  de la copie de travail (`target-<empreinte>/`, `app/e2e/target-name.sh`)
  et aux archives `.crate`, revérifiées contre `Cargo.lock` à chaque
  lancement (`app/e2e/verify-crates.sh` : cargo ne le fait qu'au
  téléchargement) ; aucune configuration de cargo, refusée aussi par
  `app/e2e/run.sh`. En local, chaque conteneur ne voit que le dossier de
  build de sa copie de travail ; sources extraites du registre et `HOME`
  éphémères ; dépôts git des dépendances (`cargo/git`) retirés à chaque
  lancement, car cargo réutilise une extraction sans la revérifier ; image de l'e2e renouvelée chaque semaine et
  acceptée seulement sous son tag attendu. Risque résiduel accepté : un
  dossier de build empoisonné depuis `master` (build script compromis)
  servirait jusqu'à la semaine suivante, dans un job sans secret.

## Synchronisation CardDAV (ADR-014)

- Transport : HTTPS seulement (une adresse `http://` est refusée par le
  domaine, `https_only` côté client), vérification des certificats de la
  plateforme **sans exception** : un certificat refusé arrête tout, rien
  n'est envoyé. Pas de cookies, ni `Referer`, User-Agent neutre.
- Identifiants : mot de passe d'application au trousseau (`SecretStore`,
  clé `carddav:password`), jamais en base, dans les journaux, les erreurs
  ni au retour de l'IPC ; présenté en HTTP Basic (`reqwest::basic_auth`,
  en-tête marqué sensible). Identifiant sans `:` (RFC 7617) ; adresse
  sans identifiants (`https://user:pass@…` refusé). Pendant la
  découverte, le mot de passe ne part qu'une fois **demandé** par le
  serveur (`401` avec `WWW-Authenticate: Basic`) : un nom de domaine saisi
  qui désigne un site web tiers ne le reçoit jamais. Limites acceptées :
  la valeur base64 de l'en-tête, construite par `reqwest`, n'est pas
  effacée de la mémoire à la fin de la requête ; la recherche des carnets
  accepte toute adresse, réseau local compris (choisie par l'utilisateur,
  commande réservée à la fenêtre principale).
- Destination du mot de passe : la seule **origine** (hôte et port) de
  l'adresse saisie. Toute adresse citée par le serveur (redirection,
  principal, dossier, carnet, fiche) passe par `DavUrl::join`, qui refuse
  une autre origine, un autre schéma, `//hôte`, `..`, requête ou fragment ;
  adresses comparées en forme canonique (`%XX` des caractères non
  réservés décodés, autres en majuscules) ; une fiche n'est reprise,
  écrite ou supprimée que sous le chemin du carnet (`DavUrl::contains`),
  les autres réponses sont omises et comptées. Les redirections ne sont
  jamais suivies par le client HTTP ; la découverte les suit elle-même,
  sur la même origine, 3 au plus. Le carnet relié doit être l'un de ceux
  que la dernière recherche a proposés pour ce serveur et cet identifiant
  (`CardDavServices::proposed`) : l'interface ne peut pas désigner une
  autre adresse.
- Réponses hostiles : tailles bornées avant et pendant la lecture (liste
  16 Mio, fiches 21 Mio par lot de 20, fiche 1 Mio, découverte 1 Mio),
  25 000 fiches, 100 carnets, profondeur XML 32, DTD refusée (aucune
  entité externe ni expansion), seules les cinq entités prédéfinies et les
  références de caractère admises ; nom de carnet nettoyé (caractères de
  contrôle et de mise en forme) et borné ; fiche distante revalidée comme
  une fiche importée (`plan_import` : NFC, nom imitant une adresse
  retiré, caractères invisibles refusés) ; ETag en ASCII visible seulement.
  Mémoire : au plus 64 Mio de fiches téléchargées par synchronisation (les
  suivantes sont remises à la synchronisation suivante), fiches distantes
  enregistrées lues une à une, à la demande, pas de fiche gardée pour une
  ressource laissée de côté.
- Photos : une `PHOTO` d'une fiche du serveur n'est jamais reprise dans le
  carnet ni décodée en image (le base64 est lu puis jeté avec la fiche) ;
  elle n'est gardée que dans la fiche brute de `carddav_links.remote`,
  texte opaque qui sert seulement de base à `merge_card` (pour ne pas la
  retirer du serveur), jamais servi ni rangé dans le magasin des photos.
  La photo d'un contact (import) n'est jamais envoyée (`export_card` ne
  la porte pas, testé pour la création et la mise à jour), elle est
  gardée par une mise à jour venue du serveur (contrat
  `contact_photo_contract`, faux et SQLite), et le ménage est relancé
  après une synchronisation qui a supprimé ou modifié des contacts ici.
- Intégrité du carnet : aucune suppression dans le carnet quand la liste
  du serveur n'est pas sûre (réponse omise, liste vide) ou qu'elle en
  emporterait plus de la moitié au-delà de 10 (`guard_deletions`) ; une
  fiche déplacée sur le serveur (nouvelle ressource aux mêmes adresses)
  reste reliée à son contact au lieu d'être supprimée puis ignorée.
- Écritures : conditionnelles (`If-Match`, `If-None-Match: *`), jamais
  inconditionnelles : une fiche changée sur le serveur n'est pas écrasée
  (partie opaque d'une ETag faible en `If-Match`). Une fiche modifiée dans
  Norelly ne remplace que les propriétés connues du carnet (`FN`, `N`,
  `NICKNAME`, `ORG`, `EMAIL`, `TEL`, `NOTE`, et leur groupe), en gardant
  les composantes de `N` et d'`ORG` qu'il ne connaît pas ; une version
  distante illisible plus récente que le contact n'est pas écrasée.
  Limites : les paramètres `TYPE` inconnus du carnet des adresses et des
  téléphones remplacés sont perdus, et une fiche vCard 2.1 est récrite en
  3.0.

## Agendas abonnés par lien

- Transport : HTTPS seulement ; `webcal://` et `webcals://` sont traduits
  en `https://` par le domaine (`FeedUrl::parse`), `http://` et tout autre
  schéma refusés, identifiants dans l'adresse refusés, hôte validé
  (`Host`), chemin canonique sans `.` ni `..`, fragment retiré. Un hôte
  dont le dernier label est un nombre (décimal, ou `0x…`) sans être une
  adresse IPv4 pointée complète et canonique est refusé : un client HTTP
  qui suit les règles des navigateurs (WHATWG) lirait `2130706433`,
  `127.1` ou `0x7f000001` comme 127.0.0.1 (règle propre aux flux,
  `Host::parse` partagé avec les comptes et CardDAV inchangé). Même
  client que CardDAV (`crates/adapters/webdav/src/feed.rs`) : certificats
  de la plateforme vérifiés **sans exception**, `https_only`, ni cookies
  ni `Referer`, User-Agent neutre (`Norelly`), aucun identifiant envoyé,
  délais de connexion et de requête bornés.
- Redirections : jamais suivies par le client HTTP ; chaque cible est
  revalidée par le domaine (`FeedUrl::redirect`) : HTTPS seulement, 5 au
  plus. Une autre origine est permise (le flux est public, aucun secret
  n'est présenté), sauf, depuis un hôte qui n'est pas lui-même une adresse
  IP locale, une adresse IP littérale de boucle locale, de réseau privé,
  de lien local ou réservée (`is_public_address`, la règle du proxy des
  images distantes), et `localhost` ou `*.localhost` (sauf depuis
  `localhost` même) : un serveur public ne fait pas sonder le réseau de
  l'utilisateur. Défense en profondeur contre les noms : quand le flux est
  public (`FeedUrl::redirects_stay_public` : aucun mandataire, ni adresse
  IP locale, ni `localhost`, et première réponse servie par une adresse
  publique), les redirections passent par un second client dont la
  résolution DNS ne rend que des adresses publiques (`PublicOnly`, un nom
  qui mène au réseau local, rebinding compris, est refusé) et sans
  mandataire (la résolution s'y ferait hors de ce filtre). Derrière un
  mandataire (`HTTPS_PROXY`, `https_proxy`, `ALL_PROXY` ou `all_proxy`
  renseignée, que le client HTTP honore ; détecté au point d'assemblage,
  `https_proxy_configured` dans `state.rs`), l'adresse de la première
  réponse est celle du mandataire : les redirections restent sur le
  client du mandataire, jamais en direct, pour ne pas dévoiler l'adresse
  réelle de l'utilisateur. Les validateurs (`If-None-Match`,
  `If-Modified-Since`) ne sont renvoyés qu'à l'origine qui les a donnés
  (`FeedValidators::toward`). Limites acceptées : le lien, choisi par
  l'utilisateur, peut viser le réseau local, et ses redirections restent
  alors libres ; derrière un mandataire, la première requête et les
  redirections passent par lui et leurs noms ne sont pas filtrés à la
  résolution (seules les adresses IP littérales locales et `localhost`
  restent refusées par le domaine) ; `NO_PROXY` est ignoré par prudence :
  un flux qu'il exclurait du mandataire est traité comme mandaté (filtre
  DNS perdu, adresse réelle jamais dévoilée).
- Secret du lien : un lien privé porte souvent un jeton (chemin ou
  requête). Il est rangé **au trousseau** (`SecretStore`, clé
  `calendar-feed-link:<lien>`, avec le repli fichier consenti de la
  dérogation du 2026-11-02 quand aucun trousseau ne répond), relu à chaque
  rafraîchissement, jamais dans SQLite : `calendar_subscriptions` ne garde
  que l'origine (`https://hôte[:port]`, affichage) et une empreinte
  SHA-256 de l'adresse mise en forme (`feed_fingerprint`, index unique :
  un lien ne s'abonne qu'une fois, même par deux demandes simultanées,
  refus traduit en `calendar_already_subscribed`). Le trousseau
  indisponible, l'abonnement n'est pas créé ; un lien perdu ou illisible
  au rafraîchissement est un échec gardé (`link_unavailable`), sans
  requête. L'identifiant du lien (`FeedLinkId`, `calendar_subscriptions.id`
  en `AUTOINCREMENT`) n'est jamais repris, au contraire de celui d'un
  agenda : un abonnement interrompu entre son enregistrement et le
  rangement de son lien (application arrêtée) reste sans lien
  (`link_unavailable`) et ne lit jamais celui d'un abonnement supprimé ;
  l'effacement des liens à oublier ne peut pas toucher celui d'un
  abonnement vivant, il n'a donc pas de verrou commun avec l'abonnement.
  Toute suppression d'un abonnement (désabonnement, suppression ordinaire
  de l'agenda, abonnement raté après l'enregistrement) inscrit son lien
  par déclencheur dans `calendar_feed_links_to_forget` ; il en sort
  seulement quand le trousseau du **système** l'a effacé (`FeedLinks` :
  indisponible, l'effacement échoue au lieu d'être tenu pour fait, alors
  que la suppression du mot de passe d'un compte reste tolérée). Cet
  effacement (`Subscriptions::forget_links`) est lancé en tâche de fond
  après un désabonnement, la suppression d'un agenda ou un abonnement
  raté par une erreur du trousseau propre à son lien (une invite de
  déverrouillage ne retient pas l'interface ; arrêté en route, il reprend
  au démarrage suivant), et au démarrage dans une tâche à part du
  planificateur (une invite laissée ouverte ne retient pas les
  rafraîchissements). Un trousseau verrouillé (accès refusé) ou
  indisponible arrête l'effacement au premier refus
  (`SecretStoreError::concerns_whole_keyring`) : une seule invite pour
  tous les liens ; un abonnement raté pour cette raison ne relance pas
  l'effacement. Une erreur propre à une clé laisse effacer les autres.
  Les demandes arrivées pendant un effacement ne l'attendent pas : elles
  lui sont confiées et donnent au plus une passe de plus. Limite
  acceptée : sans trousseau du système (secrets rangés dans le fichier
  consenti), aucun lien ne sort de la liste à effacer (un trousseau qui
  reviendrait pourrait encore le contenir) ; l'avertissement n'est
  journalisé qu'une fois par session. Un trousseau du système
  introuvable au lancement est recherché de nouveau au plus toutes les
  30 secondes (`KEYRING_REOPEN_DELAY`) : un service démarré après
  l'application est trouvé sans redémarrage (pour tous les secrets, comme
  après un redémarrage). En mémoire, chemin et requête sont
  un `Secret` (effacé à la destruction) ; le lien n'est jamais journalisé,
  jamais dans une erreur (erreurs `reqwest` sans adresse, `FeedError` sans
  adresse), ni au retour de l'IPC (seul l'hôte est renvoyé) ; `FeedUrl`
  n'a pas de `Display` et son `Debug` ne montre que l'origine. Les tests
  de l'application (`test_app`, `state`) utilisent un trousseau en
  mémoire propre à chaque état (`AppKeyring::Memory`, compilé pour les
  tests seulement) : jamais le trousseau du développeur, rien de partagé
  entre processus.
- Rappels : les `VALARM` d'un flux ne sont jamais repris
  (`feed_objects` → `without_reminders`) : l'éditeur d'un flux ne peut
  pas déclencher de notification sur le poste.
- Réponses hostiles : corps borné avant et pendant la lecture (10 Mio,
  comme un fichier iCalendar), décodé hors du runtime async par le
  traducteur iCalendar (10 000 événements au plus, objets revalidés par le
  domaine, un seul par `UID`) ; validateurs (`ETag`, `Last-Modified`)
  gardés seulement en ASCII visible et bornés avant d'être renvoyés en
  en-tête. Un échec garde la dernière version reçue.
- Lecture seule : les objets d'un agenda abonné ne s'écrivent que par le
  rafraîchissement ; création, modification, suppression et déplacement
  d'un de ses événements sont refusés par le stockage et par les cas
  d'usage (`check_writable`), et l'interface ne les propose pas.
- Fuzzing : `fuzz/fuzz_targets/feed_url.rs` (lien saisi et cible d'une
  redirection, origine relue). Injection SQL : scénario abonnement de
  `crates/application/tests/hostile_message_sql.rs` (lien, nom,
  validateurs, causes d'échec et événements d'un flux piégés).

## Tâches

- Tâches reçues d'un fichier joint à un mail (écrit par son
  expéditeur, qui peut connaître l'`UID` d'une tâche de l'utilisateur) :
  une tâche déjà présente dans la liste n'est **jamais remplacée**
  (comptée ignorée) ; seules les nouvelles tâches sont ajoutées, **sans
  leurs rappels** (`VALARM`) : l'expéditeur ne peut ni modifier une tâche
  existante ni déclencher de notification sur le poste. Un fichier
  choisi par l'utilisateur garde ses rappels (sauvegarde réimportée) et
  ne remplace une tâche que par une version plus récente (`SEQUENCE`,
  puis `DTSTAMP`) : un vieux fichier n'efface jamais une version plus
  récente (`crates/domain/src/tasks/import.rs`).
- Lien vers un mail : propre au poste, il n'est **jamais lu** d'un
  fichier ni d'un serveur (la propriété `X-NORELLY-MAIL` reçue est
  ignorée), **jamais exporté** dans un fichier ni envoyé au serveur ;
  une tâche reprise garde le lien de la tâche locale. Un `UID` ou un
  `Message-ID` reçu ne peut donc pas faire ouvrir ni divulguer un
  message du poste.
- Listes de tâches d'un agenda en ligne (CalDAV) : une liste sans droit
  d'écriture sur le serveur est en **lecture seule** ici : ses tâches ne
  se créent, ne se modifient, ne se cochent ni ne se suppriment (refus du
  stockage, interface en consultation) ; seule la synchronisation les
  écrit, et rien n'est envoyé au serveur. Une ressource qui porte à la
  fois des événements (`VEVENT`) et des tâches (`VTODO`), ou un élément
  écarté, n'est pas reprise dans la liste et n'est **jamais réécrite ni
  supprimée** sur le serveur, même modifiée ou supprimée ici : la
  réécrire perdrait la part de l'autre lien. Une ressource n'est reprise
  que si elle porte une seule tâche, sans méthode iTIP, sous la borne de
  taille d'un objet. Délier l'agenda en ligne garde les listes et leurs
  tâches ici et ne supprime rien sur le serveur.
- Écriture d'une tâche : les propriétés inconnues gardées d'une tâche
  reçue sont réécrites dans leur composant d'origine, sans pouvoir
  ajouter un autre composant (`VTODO`, `VEVENT`) au fichier ou à la
  ressource envoyée.
- Injection SQL : scénarios « tâches » de
  `crates/application/tests/hostile_message_sql.rs` (import, réimport
  d'une version plus récente, plan et sous-tâches, rappels, export,
  lecture de l'agenda, priorité, tâche en cours, tâche répétée cochée
  avec ses sous-tâches, tâche créée depuis un mail, synchronisation
  CalDAV des listes).

## Fichiers sensibles

Signalés au mainteneur dans chaque PR qui les touche (ADR-008) :

- `crates/domain/src/security.rs`, `discovery.rs`, `reading.rs`,
  `credentials.rs`, `oauth.rs`, `auth.rs`, `sender_auth.rs`, `labels.rs`
  (encodage des mots-clés, couleurs) ;
- Gmail : `crates/domain/src/gmail.rs` (réutilisation d'un corps),
  `crates/adapters/sqlite/src/mail.rs` (`reuse_body`), `Cargo.toml`
  (`[patch.crates-io]` du fork d'imap-codec) ;
- `crates/adapters/oauth/src/lib.rs`, `crates/application/src/oauth.rs` ;
- synchronisation CardDAV : `crates/domain/src/carddav.rs` (adresses,
  même origine, fusion des fiches), `crates/adapters/webdav/src/`,
  `crates/application/src/carddav.rs`, `app/src-tauri/src/carddav.rs`,
  `app/e2e/carddav.mjs` et `app/e2e/run.sh` (autorités de test) ;
- `crates/adapters/tls/src/lib.rs`, `crates/adapters/imap/src/connection.rs`,
  `crates/adapters/smtp/src/stream.rs` ;
- `crates/adapters/render/src/sanitize.rs`, `css.rs`, `compose.rs`,
  `agent.js`, `oracle.rs` (oracle du fuzzing de l'assainissement) ;
- agenda : `crates/adapters/calendar/src/` (lecture et écriture
  iCalendar hostile, développement borné des récurrences),
  `crates/domain/src/calendar/` (bornes, validation d'un événement, coût
  d'un calcul), `crates/application/src/calendar.rs` (budget d'un
  passage), `fuzz/fuzz_targets/ical_parse.rs`, `rrule_expand.rs`,
  `calendar_import.rs` ; import d'un agenda :
  `crates/domain/src/calendar/import.rs` (plan, marques du poste jamais
  posées par un fichier, objets protégés selon la source, rappels de
  l'expéditeur), `app/src-tauri/src/calendar/import.rs` (fichier
  choisi lu en Rust, borné, jeton à usage unique, source gardée avec le
  jeton) ; fichier d'agenda joint : `crates/domain/src/calendar/attachment.rs`,
  `crates/application/src/calendar/attachment.rs` (lecture bornée,
  sérialisée, gardée), `app/src-tauri/src/calendar/attachment.rs` ;
- agenda en ligne (CalDAV, ADR-019) : `crates/domain/src/calendar/remote.rs`
  (origine du secret, adresses citées, plan de synchronisation),
  `crates/adapters/webdav/src/caldav.rs` et `xml.rs`,
  `crates/adapters/sqlite/src/calendar/remote.rs`,
  `crates/adapters/sqlite/migrations/0037_agenda_en_ligne.sql`,
  `crates/application/src/calendar/online.rs` (mot de passe du courrier
  recopié au trousseau, agendas choisis parmi la dernière découverte),
  `app/src-tauri/src/calendar/online.rs`, `app/e2e/caldav.mjs` ;
- agendas abonnés par lien : `crates/domain/src/calendar/subscription.rs`
  (lien du flux, redirections, lecture seule),
  `crates/adapters/webdav/src/feed.rs` (requête HTTPS du flux),
  `crates/adapters/sqlite/src/calendar/subscriptions.rs`,
  `crates/application/src/calendar/subscriptions.rs`,
  `app/src-tauri/src/calendar/subscriptions.rs`,
  `fuzz/fuzz_targets/feed_url.rs` ;
- partage d'un agenda en ligne : `crates/domain/src/calendar/remote/sharing.rs`
  (personnes et invitations revalidées, adresses citées admises par
  l'origine du secret), `crates/adapters/webdav/src/sharing.rs` et
  `sharing_xml.rs` (requêtes et lecture XML hostile),
  `crates/application/src/calendar/sharing.rs`,
  `crates/adapters/sqlite/src/calendar/sharing.rs`,
  `app/src-tauri/src/calendar/sharing.rs` ;
- disponibilités des participants (RFC 6638) :
  `crates/domain/src/calendar/freebusy.rs` (requête `VFREEBUSY`, réponses
  du serveur hostiles bornées et revalidées),
  `crates/adapters/webdav/src/freebusy.rs` et `xml.rs`
  (`parse_schedule_response`), `crates/application/src/calendar/availability.rs`,
  `app/src-tauri/src/calendar/availability.rs` ;
- tâches : `crates/domain/src/tasks/` (tâche validée, import :
  `import.rs`, tâches d'une pièce jointe jamais remplacées et sans
  rappels ; export : `export.rs`), `crates/adapters/calendar/src/todo.rs`
  (lecture et écriture des `VTODO` hostiles, propriétés inconnues
  réécrites par `append_opaque`, lien vers un mail jamais lu ni écrit),
  `crates/adapters/sqlite/src/tasks.rs`, `tasks/record.rs`,
  `crates/adapters/sqlite/migrations/0040_taches.sql` à
  `0044_taches_en_ligne.sql`, `crates/application/src/tasks/` (import en
  une transaction, export), `app/src-tauri/src/tasks.rs`,
  `tasks/export.rs` (fichier exporté), `task_from_mail.rs`,
  `calendar/agenda_tasks.rs` ; listes de tâches d'un agenda en ligne :
  `crates/domain/src/calendar/remote/tasks.rs` (ressource reprise
  seulement si elle ne porte qu'une tâche, ressources mixtes jamais
  réécrites, lecture seule), `crates/adapters/sqlite/src/tasks/remote.rs`,
  synchronisation des listes dans `crates/application/src/calendar/online.rs` ;
- invitations par mail : `crates/adapters/render/src/calendar_part.rs`
  (partie iCalendar d'un message), `crates/adapters/sqlite/src/invitations.rs`,
  `app/src-tauri/src/calendar/invitation*.rs`,
  `app/src-tauri/src/calendar/notices.rs` ;
- export de l'agenda : `crates/domain/src/calendar/export.rs`,
  `app/src-tauri/src/calendar/export.rs` (fichier exporté, événement
  joint à un message) ;
- `crates/adapters/contacts-io/src/` (lecture et écriture de fichiers
  externes, décodage des photos `photo.rs`),
  `crates/domain/src/contact_import.rs`, `contact_export.rs`,
  `contact_photo.rs` ; `crates/adapters/blobs/src/photos.rs` (photos
  stockées) ; `app/src-tauri/tauri.conf.json` (CSP de la fenêtre) ;
- instance unique : `app/src-tauri/src/single_instance.rs` (verrou,
  canal local, surface d'entrée) ;
- `app/src-tauri/src/protocols.rs`, `remote_images.rs`, `reading.rs`
  (pièces jointes), `contact_import.rs` (fichier importé),
  `contact_export.rs` (fichier exporté), `ipc.rs`,
  `capabilities/`, `permissions/` ;
- `app/src/lib/agent.ts` ;
- infrastructure : `deny.toml`, `.github/workflows/*.yml`,
  `scripts/check-apt-snapshot.mjs`,
  `scripts/check-packaging.sh`, `scripts/check.sh`,
  `scripts/check-fuzz-lock.mjs` (et ses tests), `fuzz/Cargo.lock`,
  `app/e2e/Dockerfile`, cache de build de l'e2e (`app/e2e/run.sh`,
  `target-name.sh`, `prune-targets.sh`, `verify-crates.sh`),
  `scripts/release-assets.sh`, `tools/verify-update-signature/`, `rust-toolchain.toml`,
  `scripts/check-toolchain.mjs`, `scripts/check-toolchain-cli.mjs`,
  `scripts/check-toolchain.test.mjs`, `.github/dependabot.yml`,
  `scripts/check-actions.mjs` (et son test).

## Revues

Toute modification d'une zone sensible passe par une revue de l'agent
`security-reviewer` (`.claude/agents/security-reviewer.md`) ; les constats
critiques et hauts sont corrigés avant la PR, les autres reportés dans le
suivi des sujets ouverts, avec leur gravité.

Signaler une vulnérabilité : voir [SECURITY.md](../../SECURITY.md)
(signalement privé GitHub), jamais dans une issue publique.
