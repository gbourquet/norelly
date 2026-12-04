# Architecture

[← Documentation technique](README.md)

Norelly suit une **architecture hexagonale dosée** (ADR-008) : un domaine
pur entouré de ports, des adaptateurs qui les implémentent, des cas d'usage
qui les orchestrent et un point d'assemblage Tauri. Les schémas ci-dessous
sont en Mermaid (rendus par GitHub et la plupart des éditeurs).

## Vue d'ensemble

```mermaid
flowchart LR
  subgraph UI["app/src : interface Svelte 5 (présentation seulement)"]
    reg["Registre de commandes"]
    views["Vues : liste, lecture, rédaction, recherche"]
  end
  subgraph Shell["app/src-tauri : adaptateur entrant + assemblage"]
    ipc["Commandes IPC (ipc.rs, *.rs)"]
    proto["Protocoles mailview:// mailpart:// remote-img://"]
    state["AppState : assemblage des adaptateurs"]
  end
  subgraph App["crates/application : cas d'usage async"]
    uc["SyncAccount, PerformAction, QueueMessage, ReadMessage…"]
    actor["Acteur de compte, travailleur de rédaction"]
  end
  subgraph Domain["crates/domain : règles pures + ports (traits)"]
    rules["sync, actions, conversation, compose, search, security, discovery…"]
    ports["ports.rs"]
  end
  subgraph Adapters["crates/adapters/*"]
    imap & smtp & tls & sqlite & blobs & keyring & discovery & render & oauth & webdav
  end
  UI -- "invoke (bindings TS générés)" --> ipc
  UI -- "iframe sandbox" --> proto
  ipc --> uc
  proto --> uc
  uc --> rules
  uc --> ports
  Adapters -. implémentent .-> ports
  state --> Adapters
```

Règle de dépendance : `domain` ne dépend de rien d'autre que `thiserror`
et `serde` (vérifié par `scripts/check-domain-deps.sh`) ; `application`
dépend du domaine ; les adaptateurs dépendent du domaine ; seul
`app/src-tauri` connaît tout le monde.

## Les couches

### Domaine (`crates/domain`)

Règles métier pures, **sans aucune E/S**, et ports. C'est la zone de
relecture prioritaire du mainteneur.

| Module | Contenu |
|---|---|
| `address`, `account`, `credentials`, `endpoint` | Valeurs validées : adresse, compte, secret masqué, point de connexion |
| `security`, `capabilities`, `auth`, `connection` | Confiance TLS et exceptions, consentement au clair, STARTTLS, choix SASL, erreurs structurées |
| `discovery` | Stratégie d'autodécouverte |
| `mailbox`, `sync`, `fetch_policy` | Boîtes, UID, drapeaux ; rapprochement de synchronisation ; rapatriement ; reconnexion (`Backoff`) |
| `conversation` | Fils JWZ, version incrémentale, boîte unifiée |
| `reading` | Liens, images distantes, noms et ouverture des pièces jointes |
| `actions` | Sémantique des actions, application optimiste, file durable, conflits |
| `labels` | Étiquettes : nom encodé en mot-clé, mots-clés réservés, couleur et contraste, `PERMANENTFLAGS`, menu « Étiqueter… », réécriture par lots |
| `compose` (`draft`, `outbox`) | Réponses, sujets, fils, citation ; brouillon ; file d'envoi |
| `search` | Syntaxe des requêtes, surlignage |
| `contacts` | Fiche du carnet d'adresses validée, clé d'adresse, nom affiché, filtre et ordre de la liste (ADR-012) |
| `contact_export` | Règles de sortie de l'export (`export_card` : adresse préférée en tête, ce que chaque format retient), sélection revalidée, neutralisation des cellules CSV et son inverse, bornes de l'import ; export par pages (`EXPORT_PAGE_SIZE`, membres de listes réduits à `ExportMember`) |
| `contact_import` | Plan d'import d'un carnet : noms en NFC (port `TextNormalizer`), nom imitant une adresse retiré, caractères invisibles refusés, doublons par `AddressKey`, rejets motivés, politique « ignorer » ou « compléter » ; listes de diffusion revalidées comme la saisie, membres retrouvés par adresse, doublons de nom |
| `contact_photo` | Photos de contact : photo intégrée seulement, taille, formats (signature PNG, JPEG, WebP), dimensions bornées avant décodage, taille de la vignette réencodée ; plan des photos de l'import (`plan_import_with_photos`) |
| `notify`, `settings` | Notifications à émettre ; paramètres |
| `calendar` | Agenda (ADR-018) : dates civiles sans dépendance (`time` : date, heure, instant UTC, identifiant de fuseau IANA validé par sa forme), heure dans un trou ou en double selon RFC 5545 § 3.3.5 (`zone`, port `TimeZones`), événement validé (`event` : journée entière, flottant, UTC ou fuseau, `UID`, `SEQUENCE`, propriétés inconnues opaques), règle `RRULE` validée (`recurrence`), série et occurrences modifiées, plage possible de leurs occurrences calculée sans les fuseaux pour le stockage (`object`, `CalendarObject::span`), période et nombre d'occurrences bornés, troncature signalée (`expansion`, port `RecurrenceExpander`), bornes iCalendar (`codec`, port `CalendarCodec`), agenda (`agenda` : nom, couleur, affiché, compte ou « Sur cet ordinateur » ; agenda principal créé d'office, non supprimable, `missing_primary_owners`, `primary_calendar`), planning par pages (`planning` : fenêtres successives, clé d'ordre des occurrences, curseur revalidé, `PlanningScan`), recherche (`search` : requête `EventQuery`, ordre à venir puis passés, curseur revalidé, périodes où chercher l'occurrence d'une série), rappels (`reminder` : déclencheur relatif ou fixé, échéances pour des occurrences fournies, rattrapage borné, présentation plafonnée, report, prochain réveil) ; abonnement par lien (`subscription` : lien du flux `FeedUrl` traduit de `webcal://` en HTTPS, jamais montré en entier, redirections, validateurs, échéances, lecture seule) ; ports de stockage `CalendarStore`, `CalendarQuery`, `CalendarSearchIndex`, `ReminderStore` (rappels dus non acquittés, dernier passage) et `CalendarSubscriptionStore`, port de récupération `CalendarFeedFetcher` |
| `ports` | Tous les traits (≈ 27) : `RemoteMailboxConnector`, `RemoteMailboxSession`, `MailSender`, `SecretStore`, `MailStore`, `BlobStore`, `PendingOpStore`, `DraftStore`, `OutboxStore`, `SearchIndex`, carnet (`ContactBook`, `DuplicateDismissals`), requêtes d'écran (`FolderTreeQuery`, `ConversationQuery`, `MessageListQuery`, `ContactDirectory`)… |

Les ports asynchrones renvoient `impl Future + Send` (dispatch statique dans
les chemins chauds) ; `dyn` n'est utilisé qu'au point d'assemblage.

### Cas d'usage (`crates/application`)

Orchestration async des ports, sans règle métier propre :

| Module | Rôle |
|---|---|
| `accounts`, `discover_settings`, `test_connection` | `AddAccount`, `RemoveAccount`, `DiscoverSettings`, `TestConnection` |
| `account_actor` | Un acteur par compte : connexion de commandes + connexion IDLE, événements `SyncEvent` |
| `sync` | `SyncAccount`, boîte par boîte, enregistrement par lots |
| `reading` | `ReadMessage`, `allow_remote_images`, `DownloadPart` |
| `actions` | `PerformAction`, `UndoActions`, `ReplayActions` |
| `labels` | `ListLabels`, `CreateLabel`, `SetLabelColor`, `RenameLabel`, `DeleteLabel`, `ReplayRewrites` (réécriture sur le serveur, rejouée par l'acteur), `LabelMenuFor` |
| `compose`, `compose_worker` | `SaveDraft`, `QueueMessage`, `PrepareReply`, `DeliverOutbox`, `RecoverOutbox`, `FileSentCopies`, `SyncDrafts` ; un travailleur par compte |
| `contacts` | `CreateContact`, `UpdateContact`, `DeleteContacts`, `ListContacts`, `GetContact` |
| `calendar` | `ReadPeriod` (objets de la période par `CalendarQuery`, occurrences par `RecurrenceExpander`, triées ; troncatures et échecs signalés), `ReadPlanning` (une page du planning : fenêtres lues par `ReadPeriod` selon `PlanningScan`, curseur de la page suivante), `EnsurePrimaryCalendars` (agendas principaux de cet ordinateur et des comptes, au démarrage et après l'ajout d'un compte), `search::SearchEvents` (objets trouvés par `CalendarSearchIndex`, une occurrence par série par `RecurrenceExpander`, page selon le curseur), `reminders` (`Reminders` : passage, prochain réveil, liste présentée, report, acquittement ; `run_scheduler` : planificateur tokio qui dort jusqu'au prochain rappel, réveillé par `ReminderControl` quand les événements changent), `subscriptions` (`Subscriptions` : s'abonner, rafraîchir, abonnements dus, se désabonner ; `run_subscription_scheduler` : rafraîchissement périodique, réveillé par `SubscriptionControl`) |

### Adaptateurs (`crates/adapters/*`)

| Crate | Implémente | Notes sécurité |
|---|---|---|
| `tls` | `ClientConfig` rustls : vérificateur de la plateforme + exception par empreinte | fichier sensible |
| `imap` | `RemoteMailboxConnector`, `RemoteMailboxSession` : pilote d'E/S maison au-dessus d'`imap-next` (lignes bornées, délais, rejet des octets reçus après `STARTTLS`) | fichier sensible (`connection.rs`) |
| `smtp` | `MailSender` : TLS par `norelly-tls`, puis `lettre` | STARTTLS exigé |
| `sqlite` | `MailStore`, `AccountRepository`, requêtes d'écran, `PendingOpStore`, `DraftStore`, `OutboxStore`, `SearchIndex`, `SettingsStore`, `ContactBook`, `ContactDirectory`, `DuplicateDismissals`, `CalendarStore`, `CalendarQuery` (agendas, objets d'agenda par `UID`, séries en règle et exceptions, lecture par période sur la plage possible des objets), `CalendarSearchIndex` (FTS5 des événements), `ReminderStore` (rappels dus, report, dernier passage), `CalendarSubscriptionStore` (abonnements, contenu d'un agenda abonné remplacé d'un seul tenant)… | SQL paramétré uniquement (`check-sql.sh`) |
| `blobs` | `BlobStore` : `.eml.zst` par compte et empreinte, écriture atomique ; `ContactPhotoStore` : photos de contact réencodées par empreinte, lecture bornée et revérifiée | — |
| `keyring` | `SecretStore` : Secret Service, Credential Manager ; fichier 0600 en dérogation | — |
| `discovery` | `AutoconfigClient`, `SrvResolver`, `PortProber` | HTTPS seulement |
| `oauth` | `OAuthClient` : navigateur du système (`BrowserOpener`), redirection locale sur `127.0.0.1` (port éphémère), PKCE S256, échange et rafraîchissement des jetons par HTTPS (`norelly-tls`) | `state` vérifié par le domaine, retour forgé ignoré, corps des réponses jamais recopié (ADR-013) |
| `render` | Rendu MIME → vue, assainissement HTML et CSS, agent, construction MIME sortante, extraction du texte indexé | fichiers sensibles (`sanitize.rs`, `css.rs`, `agent.js`) |
| `webdav` | `CalendarFeedFetcher` : flux d'un agenda abonné par lien, en `GET` conditionnel (`If-None-Match`, `If-Modified-Since`), sans identifiant, corps borné, redirections revalidées par le domaine en HTTPS (`feed`) ; `CardDavClient` : découverte des carnets (`/.well-known/carddav`, principal, dossier des carnets), liste des fiches et ETag, `addressbook-multiget`, écritures conditionnelles (`If-Match`, `If-None-Match: *`), HTTP Basic sur HTTPS (`norelly-tls`, vérification de la plateforme sans exception) | adresses citées par le serveur revalidées sur l'origine du carnet par le domaine, redirections suivies en découverte seulement, réponses bornées, DTD refusée (ADR-014) |
| `calendar` | `TimeZones` (`jiff`, base IANA embarquée), `RecurrenceExpander` (`calcard-next`, `expand_dates_between` ; début d'une série sans `COUNT` avancé jusque peu avant la période), `CalendarCodec` (lecture et écriture iCalendar par `calcard-next`, fuseaux propriétaires ramenés à IANA, propriétés inconnues gardées et réécrites dans leur VEVENT, VTIMEZONE ajoutés) | seul à dépendre de `calcard-next` et `jiff` ; entrées hostiles bornées (taille, événements, occurrences), fuzzé (`ical_parse`, `rrule_expand`) ; fichier sensible |
| `contacts-io` | `ContactCodec` (lecture vCard, CSV Google/Outlook/Thunderbird, LDIF ; écriture vCard 4.0/3.0, CSV Google, LDIF Thunderbird, d'un seul tenant ou par pages, `ContactEncoder`), `TextNormalizer` (NFC, NFD), `PhotoCodec` (photos réencodées en JPEG par la crate `image`, PNG, JPEG et WebP seulement) | entrées et sorties bornées, fuzzé (`contact_import`, `contact_export`) ; fichier lu et écrit par le shell, jamais d'URL suivie |

### Point d'assemblage et adaptateur entrant (`app/src-tauri`)

- `state.rs` : `AppState` ouvre la base, les blobs, le trousseau, démarre les
  acteurs et travailleurs ; c'est le seul endroit qui choisit les
  implémentations, et leurs délais : le test de connexion reçoit ses
  propres connecteurs IMAP et SMTP, aux délais courts (`connection_test`),
  la synchronisation et l'envoi les délais par défaut.
- `ipc.rs` : **contrat IPC** (DTO), sans dépendance de `specta` dans le
  domaine ; toute entrée est revalidée par les constructeurs du domaine.
- `commands.rs`, `reading.rs`, `actions.rs`, `compose.rs`, `search.rs`,
  `settings.rs`, `updates.rs` : commandes `#[tauri::command]`.
- `protocols.rs`, `remote_images.rs` : protocoles personnalisés (voir
  [données](donnees.md#protocoles-personnalisés)).
- `mail.rs` : relais des événements des acteurs vers l'interface.
- `single_instance.rs` : instance unique (ADR-006) ; verrou du répertoire
  de données pris avant `AppState::open`, canal local qui ramène la
  fenêtre quand Norelly est relancé.
- `ipc-commands.rs`, `permissions/main-window.toml`,
  `capabilities/default.json` : liste de contrôle d'accès (seule la
  fenêtre `main`, depuis l'origine de l'application, peut appeler les
  commandes).

### Interface (`app/src`)

Présentation seulement, Svelte 5 en runes. **Aucune décision de sécurité.**

- `lib/app.svelte.ts` : état global et **registre de commandes**
  (`registerAppCommands`), qui alimente raccourcis, palette, aide, barres
  d'actions, menus « Plus… », menus des comptes et menu contextuel ;
- `lib/visible-actions.ts` : actions proposées à la souris dans chaque
  zone (barre du message ouvert et « Plus… », survol d'une ligne, menu
  contextuel, barre de sélection), priorité de repli dans « Plus… »
  (`fitByPriority`) ; `lib/commands/describe.ts` (libellé, infobulle
  « Libellé — Touches », disponibilité), `lib/commands/watch.svelte.ts`
  (relecture du registre par les composants), `lib/fixed-shortcuts.ts`
  (touches de la fenêtre de rédaction) ;
- `lib/mail.svelte.ts`, `compose.svelte.ts`, `search.svelte.ts`,
  `settings.svelte.ts`, `updates.svelte.ts` : états par domaine d'écran ;
- `lib/ipc/bindings.ts` (généré, commité) et `lib/ipc/api.ts` (enveloppe :
  `Result` → exception `IpcFailure`) ;
- `lib/errors.ts` : traduction des codes d'erreur IPC ;
- `lib/agent.ts` : validation des messages `postMessage` de l'agent ;
- `components/*.svelte` ; `styles/tokens.css`.

## Contrat IPC

```mermaid
sequenceDiagram
  participant V as Vue Svelte
  participant A as api.ts
  participant B as bindings.ts (généré)
  participant C as Commande Rust
  participant D as Domaine
  V->>A: api.performAction(...)
  A->>B: commands.performAction(...)
  B->>C: invoke("perform_action", DTO)
  C->>D: revalidation (constructeurs du domaine)
  D-->>C: valeur valide ou erreur
  C-->>B: Result<DTO, IpcError{code, field, detail}>
  B-->>A: {status: "ok" | "error"}
  A-->>V: valeur, ou IpcFailure
  V->>V: errorText(code) → texte du catalogue (fr/en)
```

- Types définis en Rust (`app/src-tauri/src/ipc.rs`), exportés en
  TypeScript par `tauri-specta` dans `app/src/lib/ipc/bindings.ts` (commité).
  Le test `bindings_are_up_to_date` échoue s'ils sont périmés ;
  `./scripts/gen-bindings.sh` les régénère.
- **Aucun texte destiné à l'utilisateur ne vient de Rust** (ADR-011) : les
  erreurs sont des codes (`ErrorCodeDto`) avec un champ (`FieldDto`) et un
  `detail` technique brut facultatif, affiché tel quel.
- Événements Rust → interface : `SyncEventDto`, `ComposeEventDto`,
  `UpdateEventDto`.
- Listes paginées côté Rust (curseur) : jamais de transfert en masse
  (ADR-001).
- Les chemins de fichiers ne traversent jamais l'IPC depuis l'interface :
  les sélecteurs sont ouverts par Rust, un dépôt de fichier est désigné par
  un jeton.

## Flux principaux

### Synchronisation

```mermaid
sequenceDiagram
  participant Act as Acteur de compte
  participant S as SyncAccount
  participant Dom as domain::sync
  participant I as Adaptateur IMAP
  participant DB as SQLite (MailStore)
  participant UI as Interface
  Act->>I: connexion de commandes (TLS, auth)
  Act->>S: synchroniser le compte
  loop pour chaque boîte
    S->>DB: état local (UIDVALIDITY, HIGHESTMODSEQ, UIDNEXT)
    S->>Dom: select_request(état)
    S->>I: SELECT (CONDSTORE / QRESYNC)
    S->>Dom: plan(réponse) → SyncPlan
    S->>I: requêtes du plan (FETCH drapeaux, UID SEARCH…)
    S->>Dom: reconcile(rapport) → SyncOutcome
    S->>DB: enregistrement par lots (+ conversations, index FTS par déclencheurs)
    S->>I: corps selon fetch_policy (plus récents d'abord)
    S-->>UI: SyncEvent::FolderChanged
  end
  Note over Act,I: connexion IDLE sur INBOX : changement → sync de INBOX,<br/>renouvelée toutes les 25 min ; reconnexion avec Backoff
```

### Lecture sécurisée

```mermaid
sequenceDiagram
  participant UI as Interface
  participant F as iframe sandbox="allow-scripts"<br/>(origine opaque)
  participant P as Protocole mailview://
  participant R as ReadMessage + render
  participant Px as remote-img:// (proxy)
  UI->>F: src = mailview://localhost/<id>
  F->>P: GET
  P->>R: corps (blobs) + préférences + autorisation images
  R->>R: mail-parser → meilleure alternative → ammonia + CSS assaini
  R-->>P: HTML assaini, cid: → mailpart://, images distantes → espace réservé ou remote-img://
  P-->>F: HTML + CSP (default-src 'none', script = agent par empreinte)
  F->>UI: postMessage (hauteur, lien cliqué, touche) via l'agent
  UI->>UI: validation (source, schéma, taille)
  UI->>P: open_external(lien) : Rust vérifie http/https/mailto
  F->>Px: image autorisée (index du dernier rendu)
  Px->>Px: expéditeur autorisé ? adresse publique ? taille et type bornés
```

### Actions hors ligne

```mermaid
sequenceDiagram
  participant UI as Interface
  participant PA as PerformAction
  participant Dom as domain::actions
  participant Q as pending_ops (SQLite)
  participant Act as Acteur (ReplayActions)
  participant I as IMAP
  UI->>PA: archiver (cibles)
  PA->>Dom: resolve(action, dossier) → Effect
  PA->>Q: PendingOp (avec état d'annulation)
  PA->>Q: local_effect (optimiste) + copie provisoire
  PA-->>UI: notice « Archivé. » + Annuler (5 s)
  alt Annuler dans les 5 s
    UI->>PA: undo → revert_effect
  else délai passé, serveur joignable
    Act->>Q: opérations dues
    Act->>Dom: decide(op, état serveur)
    alt pas de conflit
      Act->>I: MOVE, ou COPY + STORE \Deleted + UID EXPUNGE, ou EXPUNGE sûr
    else conflit (UIDVALIDITY, message ou dossier disparu)
      Act->>Q: abandon + revert_effect
    end
    Act->>Act: resynchroniser les boîtes touchées
  end
```

### Envoi

```mermaid
sequenceDiagram
  participant UI as Interface
  participant Qm as QueueMessage
  participant O as outbox (SQLite)
  participant W as Travailleur de rédaction
  participant Rd as render (MIME)
  participant S as SMTP
  participant I as IMAP
  UI->>Qm: send_draft(brouillon)
  Qm->>Qm: check_sendable, tailles réelles, types MIME recalculés
  Qm->>O: Queued (+ brouillon gardé si programmé)
  W->>O: prochain message dû
  W->>Rd: HTML réassaini + texte → multipart/alternative (Bcc hors octets)
  W->>S: connexion (TLS/STARTTLS par norelly-tls), envoi
  alt succès
    W->>O: Sent
    W->>I: APPEND dans Envoyés (sauf Gmail), retrait de la copie du brouillon
  else temporaire / injoignable
    W->>O: Queued, attente croissante (injoignable : non compté)
  else refus, auth, trop d'essais
    W->>O: Failed → l'interface le signale
  end
  Note over W,O: au démarrage, Sending → Failed(Uncertain), jamais renvoyé seul
```

## Agenda (en construction)

Architecture décidée par l'ADR-018. En place : le module
`domain::calendar`, les ports `TimeZones`, `RecurrenceExpander`,
`CalendarCodec`, `CalendarStore`, `CalendarQuery` et `CalendarSearchIndex`, l'adaptateur
`calendar`, le stockage SQLite (`sqlite::calendar`), les cas d'usage
`ReadPeriod`, `ReadPlanning`, `SearchEvents` et `EnsurePrimaryCalendars`, leurs faux et suites de contrat
(`test-support`, `calendar_contracts`, `calendar_store_contracts`,
`calendar_search_contracts`). À
venir : commandes et vues.

```mermaid
flowchart LR
  ui["app/src : vues jour, semaine, mois, planning"] --> cmd["Commandes IPC de l'agenda"]
  cmd --> uc["Cas d'usage de l'agenda"]
  uc --> dom["domain::calendar : dates civiles, événement, règle, découpage de série, exceptions, rappels dus"]
  uc --> store["sqlite : CalendarStore, CalendarQuery (lecture par période), CalendarSearchIndex (FTS5)"]
  uc --> exp["calendar : RecurrenceExpander (calcard-next), borné"]
  dom -. port .-> tz["calendar : TimeZones (jiff, base IANA embarquée)"]
  uc --> codec["calendar : CalendarCodec (iCalendar)"]
```

- Le domaine ne dépend d'aucune crate de dates : il reçoit l'instant
  courant en paramètre et convertit heure locale et instant par le port
  `TimeZones`, puis applique la règle de RFC 5545 pour une heure dans un
  trou ou en double.
- Une série est stockée comme règle et exceptions ; ses occurrences sont
  calculées à la lecture par `RecurrenceExpander`, dans l'adaptateur
  `calendar` (dérogation à l'ADR-008), sur une période et un nombre
  d'occurrences bornés.
- Lecture d'une période (`ReadPeriod`) : `CalendarQuery::objects_in` rend
  les objets des agendas affichés dont la plage possible
  (`CalendarObject::span`, écrite par le stockage) recoupe la période,
  puis le cas d'usage en calcule les occurrences par
  `RecurrenceExpander` : SQLite n'appelle jamais l'adaptateur `calendar`.
  Bancs : `cargo bench -p norelly-sqlite --bench calendar` (requête) et
  `cargo bench -p norelly-application --bench calendar_period` (requête
  et développement), sur 20 000 événements et 500 séries.
- Recherche (`SearchEvents`) : port de requête dédié,
  `CalendarSearchIndex::search_events`, implémenté par un index FTS5 des
  événements (titre, lieu, description) tenu à jour par des déclencheurs ;
  il rend les objets trouvés des agendas affichés, rangés d'après leur
  plage et bornés. Le cas d'usage calcule l'occurrence qui représente
  chaque objet (la prochaine, sinon la dernière) par `RecurrenceExpander`
  sur des périodes bornées, puis la règle du domaine
  (`domain::calendar::search`) range les résultats (à venir, puis passés)
  et découpe la page ; le curseur garde l'instant de la première page.
  Banc : `cargo bench -p norelly-sqlite --bench calendar`.
- Planning (`ReadPlanning`) : pagination par curseur sans port
  supplémentaire. Le planning est lu par fenêtres successives d'un mois,
  chacune comme une période (`ReadPeriod`, mêmes bornes) ; la règle
  (`domain::calendar::planning`) range les occurrences par clé (début,
  fin, agenda, `UID`, date dans la série), rattache chacune à la fenêtre
  où elle commence et reprend après la dernière clé rendue, dans sa
  fenêtre. Le curseur est un texte opaque pour l'interface, revalidé par
  le domaine à chaque page ; une page parcourt au plus un an.
- Agendas principaux : `EnsurePrimaryCalendars` crée celui de cet
  ordinateur et de chaque compte qui n'en a pas (règle :
  `missing_primary_owners`), avec le nom choisi par l'interface dans la
  langue de l'utilisateur.
- `crates/adapters/calendar` est le seul crate qui dépend de
  `calcard-next` et de `jiff`.

## Pour aller plus loin

- Choix et alternatives écartées : [DECISIONS.md](../DECISIONS.md).
- Règles par fonctionnalité : [documentation fonctionnelle](../fonctionnel/README.md), reliée au code par [la traçabilité](tracabilite.md).
- Données et protocoles : [donnees.md](donnees.md).
