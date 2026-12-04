# Décisions d'architecture (ADR)

Format court : contexte, options, décision, conséquences. Toute dérogation
à une décision « Acceptée » doit être validée par le mainteneur avant
d'être implémentée, puis consignée ici dans une nouvelle entrée.

Contexte général : client IMAP/SMTP desktop (Windows, Linux), open source,
budget nul, faible empreinte, boîtes d'environ 50 000 messages sur 2 ou 3
comptes. Le mainteneur maîtrise Rust (et Qt/Dart), pas TypeScript. Le code
est majoritairement écrit par Claude et relu par le mainteneur.

---

## ADR-001 : framework applicatif Tauri 2

- **Statut** : Acceptée (2026-11-01)
- **Contexte** : il faut un moteur web pour le HTML des mails, une
  faible empreinte et des licences permissives.
- **Options** : Tauri 2 (Rust + webview système) ; Rust natif (iced/gpui)
  + webview embarqué ; Rust + Qt/QML (cxx-qt) ; Flutter + Rust ;
  Electron (écarté : empreinte).
- **Décision** : **Tauri 2.x** (stable, pas la 3.0 alpha), cœur en Rust,
  interface web légère.
- **Conséquences** :
  - Toute la logique métier et toutes les décisions de sécurité sont en
    Rust. Le TypeScript ne fait que de la présentation.
  - Risque WebKitGTK sous Linux (performances, versions selon les
    distributions) : les paquets .deb et .rpm utilisent celui de la
    distribution (ADR-006).
  - Les listes doivent être paginées côté Rust, jamais transmises en masse
    par l'IPC.

## ADR-002 : bibliothèques IMAP, SMTP, MIME et TLS

- **Statut** : Acceptée (2026-11-01)
- **Contexte** : extensions requises (IDLE, CONDSTORE, QRESYNC, UIDPLUS,
  MOVE, SPECIAL-USE, COMPRESS) ; données reçues hostiles par nature.
- **Options IMAP** : `async-imap` (éprouvée, QRESYNC incomplet) ;
  `imap-codec` + `imap-next` (codec strict, fuzzé, extensions modélisées) ;
  parseur maison (rejeté).
- **Décision** :
  - IMAP : `imap-codec` + `imap-next` (feature `ext_condstore_qresync`,
    `starttls`), avec une couche de session maison derrière un port
    `RemoteMailbox` ;
  - SMTP : `lettre` (et construction des messages MIME) ;
  - MIME : `mail-parser` ;
  - TLS : `rustls` 0.23 + `rustls-platform-verifier`, avec un vérificateur
    qui gère les exceptions par empreinte ;
  - autres : `keyring`, `hickory-resolver`, `reqwest` (rustls),
    `quick-xml`.
- **Conséquences** :
  - Plus de code à écrire pour la session IMAP (pipelining, IDLE,
    reconnexion).
  - L'interopérabilité est sous notre responsabilité : on la vérifie contre
    Dovecot et un faux serveur scripté (ADR-007).
  - TLS 1.0 et 1.1 ne sont pas supportés : message d'erreur explicite.
  - Couverture effective des extensions : voir la vérification
    ci-dessous. Si une extension manque, on le signale avant de la
    contourner.
- **Vérification** (2026-11-01, `imap-next` 0.3.4,
  `imap-codec` 2.0.0-alpha.9, `imap-types` 2.0.0-alpha.7, `lettre`
  0.11.23), faite dans le code source :

  | Extension | Couverture | Où |
  |---|---|---|
  | IDLE | complète (commande, `+`, `DONE`) | `CommandBody::Idle`, `Client::set_idle_done` |
  | CONDSTORE / QRESYNC | complète avec `ext_condstore_qresync` : paramètres de SELECT/EXAMINE, `CHANGEDSINCE`, `VANISHED`, `UNCHANGEDSINCE`, `HIGHESTMODSEQ`, `MODSEQ` | `command.rs`, `response.rs` |
  | UIDPLUS | complète : `UID EXPUNGE`, codes `APPENDUID` / `COPYUID` | `CommandBody::ExpungeUid`, `Code::AppendUid` |
  | MOVE | complète (`MOVE`, `UID MOVE`) | `CommandBody::Move` |
  | ENABLE | complète (`ENABLE`, réponse `ENABLED`) | `CommandBody::Enable` |
  | SPECIAL-USE | **partielle** : attributs `\Sent`, `\Drafts`… lus comme attributs d'extension génériques, capacité lue comme capacité inconnue ; `LIST … RETURN (SPECIAL-USE)` et `CREATE … (USE …)` non modélisés | `FlagNameAttribute::Extension` |
  | COMPRESS | **partielle** : commande et capacité `COMPRESS=DEFLATE` modélisées dans le codec, mais aucune compression dans la couche d'E/S d'`imap-next` | `extensions/compress.rs` |

  Manques signalés au mainteneur, **sans contournement** :
  - SPECIAL-USE : on s'appuiera sur les attributs renvoyés par un `LIST`
    ordinaire (vérifié contre Dovecot, voir plus bas) et sur l'heuristique
    de nom déjà prévue ; `RETURN (SPECIAL-USE)` à demander en amont si
    nécessaire.
  - COMPRESS=DEFLATE : optimisation non indispensable au MVP, reportée.
    L'activer demanderait un flux de décompression dans notre pilote d'E/S
    (avec une borne contre les bombes de décompression).

  Défauts trouvés et contournés (contournements validés par le mainteneur
  le 2026-12-04, à signaler en amont) :
  - `imap-next` journalise en TRACE chaque fragment envoyé, **mot de passe
    compris** (`src/fragment.rs`, sans garde `debug_assertions`). Le niveau
    TRACE est supprimé à la compilation pour tout le binaire
    (`tracing/max_level_debug`, `Cargo.toml` du workspace). Le test
    `credentials_never_appear_in_logs_or_debug` échoue si on retire ce
    plafond (vérifié).
  - `imap-codec` 2.0.0-alpha.9 utilise des fonctions `nom` de la feature
    `alloc` sans l'activer : `nom` est ajouté en dépendance directe du crate
    `imap` avec cette feature.
  - Le flux `imap_next::stream::Stream` n'est pas utilisé (feature `stream`
    désactivée) : tampon de lecture non borné, et pas de contrôle des
    octets reçus avant STARTTLS. Notre pilote d'E/S
    (`crates/adapters/imap/src/connection.rs`) fournit les lignes une à une
    à la machine d'états, borne les tailles, applique les délais et rejette
    toute donnée reçue après la réponse à `STARTTLS`.
  - `imap-next` 0.3.4 ne libère une commande à littéral synchrone
    (`APPEND`) que si le serveur la refuse par `BAD` avant la
    continuation ; sur un `NO` (`[TRYCREATE]`…), le littéral reste en
    attente et toutes les commandes suivantes sont bloquées. Constaté par le test
    `append_sends_a_literal_and_reads_appenduid`.
    Contournement : une réponse étiquetée reçue avant `CommandSent`
    renvoie bien `Rejected`, mais la session est ensuite déclarée
    inutilisable (`literal_pending`) et seulement fermée ; l'appelant se
    reconnecte. À signaler en amont.
  - `lettre` 0.11.23 n'accepte pas de `rustls::ClientConfig` fourni par
    l'appelant (`TlsParameters` aux champs privés ; seuls des réglages
    `dangerous_accept_invalid_*` sont exposés). Contournement par l'API
    publique `AsyncSmtpConnection::connect_with_transport` : la
    négociation TLS (et STARTTLS) est faite par `norelly-tls`, puis le flux
    chiffré est confié à `lettre` ; après STARTTLS, une bannière `220`
    locale est placée devant le flux car `lettre` en attend une. `lettre`
    est compilé sans backend TLS. À proposer en amont : un constructeur
    `TlsParameters` à partir d'un `ClientConfig`.

- **Vérifications contre Dovecot** (2026-11-02, Dovecot 2.4.5) :
  - SPECIAL-USE : un `LIST "" "*"` ordinaire renvoie bien les attributs
    `\Sent`, `\Drafts`, `\Trash`, `\Junk` (test
    `dovecot_special_use_attributes_are_read_from_plain_list`) ; le rôle
    est déduit de ces attributs, puis du nom à défaut. `RETURN
    (SPECIAL-USE)` reste inutile.
  - QRESYNC : le `SELECT … (QRESYNC (uidvalidity modseq))` est envoyé
    **sans** liste d'UID connus. Avec elle, le serveur ne signale que les
    changements parmi ces UID (RFC 7162, 3.2.5.1) et omet les nouveaux
    messages : défaut révélé par la suite de contrat contre Dovecot. Les
    `VANISHED` d'UID inconnus localement sont ignorés par le domaine, et
    leur dépliage est borné.
  - COMPRESS=DEFLATE : toujours reporté (voir ci-dessus) ; la
    synchronisation fonctionne sans.

- **Dérogation validée par le mainteneur (2026-11-02)** : sans trousseau
  du système (aucun Secret Service sous Linux), les mots de passe peuvent
  être enregistrés dans un fichier **non chiffré**
  (`<données>/mots-de-passe.json`, droits 0600, écriture atomique), après
  consentement explicite dans le parcours d'ajout de compte. Le trousseau
  reste prioritaire : le fichier ne sert que s'il ne répond pas. Solution
  provisoire : à remplacer par mieux (fichier chiffré par un mot de passe
  principal, ou saisie à chaque lancement).

## ADR-003 : stockage local et recherche plein texte

- **Statut** : Acceptée (2026-11-01)
- **Options** : SQLite + FTS5 ; SQLite + Tantivy ; base clé-valeur +
  Tantivy.
- **Décision** :
  - **une base SQLite globale** (`rusqlite`, SQLite embarqué), en mode
    WAL, avec un seul thread rédacteur et plusieurs lecteurs ;
  - migrations avec `rusqlite_migration` ;
  - FTS5 à contenu externe, tokenizer `unicode61 remove_diacritics 2`,
    préfixe automatique sur les termes ;
  - mails bruts hors base, en fichiers `.eml.zst` classés par compte et
    par empreinte de contenu ;
  - pas de chiffrement au repos au MVP (on s'appuie sur le chiffrement
    disque de l'OS).
- **Conséquences** :
  - La recherche reste derrière le port `SearchIndex`, ce qui permet de
    passer à Tantivy plus tard.
  - Pas de racinisation ni de tolérance aux fautes au MVP.
  - L'objectif des 200 ms repose sur des index composites et des
    conversations précalculées.

- **Mise en œuvre (2026-11-02)** : conversations précalculées
  (migration 3). Le rattachement d'un message est décidé à l'insertion
  par le domaine (`conversation::assign`, version incrémentale de JWZ :
  identifiants connus par conversation, fusion, sujet en dernier recours
  pour une réponse seulement, dans une fenêtre de 31 jours) ; les agrégats
  par dossier (`conversation_mailboxes`, index par dossier et par rôle
  pour la boîte unifiée) sont tenus par des déclencheurs SQLite, quel que
  soit le chemin d'écriture. Une propriété vérifie que la version
  incrémentale converge vers JWZ quel que soit l'ordre d'arrivée. Une
  conversation n'est jamais scindée quand un message qui la reliait
  disparaît. Mesure (bench, 50k messages) : première page de
  conversations ≈ 0,3 ms, boîte unifiée ≈ 0,3 ms.

- **Mise en œuvre (2026-11-03)** : recherche derrière le port
  `SearchIndex`, requête analysée par le domaine (`search::parse_query`,
  arbre sans syntaxe de moteur). Migration 7 : table de contenu
  `message_texts` et index FTS5 `message_search` (préfixes 2 et 3 indexés),
  tenus par des déclencheurs dans la transaction de chaque écriture ; texte
  du corps extrait par l'adaptateur `render` (port `SearchTextExtractor`,
  passé en `&dyn` aux cas d'usage) et enregistré avec le corps. Chaque
  clause de texte devient une chaîne FTS5 entre guillemets, en paramètre
  lié : aucun mot de l'utilisateur n'est lu comme un opérateur. Classement
  BM25 pondéré (sujet 10, expéditeur 5, destinataires 3, texte 1),
  pagination par décalage plafonnée à 1 000 résultats. Mesure (bench,
  50k messages avec leur texte) : 0,4 à 43 ms selon la requête.

- **Dérogation validée par le mainteneur (2026-11-16)** : une migration
  publiée n'est jamais modifiée, sauf l'étape Rust de la migration 18
  (`clean_invisible_contacts`), corrigée après publication. Une fiche
  dont la clé d'adresse stockée avait été modifiée à la main pouvait,
  réécrite, heurter l'unicité des clés : la migration échouait, et la
  base ne s'ouvrait plus. Comme à la migration 19, une fiche dont une
  adresse gardée n'a pas pour clé stockée celle que calcule le domaine
  est désormais laissée telle quelle, quel que soit l'ordre des fiches. Le fichier
  `0018_contacts_invisible.sql` ne change pas ; une base déjà en version
  18 n'est pas concernée (la migration ne s'y rejoue pas).

## ADR-004 : rendu sécurisé du HTML des mails (« A+ »)

- **Statut** : Acceptée (2026-11-01)
- **Options** : iframe `srcdoc` avec `allow-same-origin` (A) ; iframe
  `sandbox=""` opaque sans agent (B) ; webview Tauri séparé (C, rejeté :
  overlays masqués, clavier perdu, API `unstable`) ; conversion en texte
  (D).
- **Décision** :
  - **A+** : `<iframe src="mailview://msg/<id>" sandbox="allow-scripts">`,
    **sans** `allow-same-origin`, donc origine opaque ;
  - le protocole Rust `mailview://` sert le HTML assaini par `ammonia`,
    avec la CSP en en-tête HTTP : `default-src 'none'`,
    `script-src 'sha256-<agent>'`, `img-src mailpart: remote-img: data:`,
    `style-src 'unsafe-inline'` ;
  - un seul script autorisé : notre agent, qui communique par
    `postMessage` (hauteur, clic sur lien, touches de raccourci) ;
  - images `cid:` servies par `mailpart://`, images distantes par le
    proxy Rust `remote-img://` (sans cookies ni Referer, User-Agent
    neutre, taille bornée), sur autorisation par expéditeur décidée en
    Rust ;
  - liens ouverts par une commande Rust qui valide le schéma (`http`,
    `https`, `mailto`), dans le navigateur système ;
  - mode texte brut (D) disponible en option utilisateur.
- **Conséquences** :
  - Le protocole `postMessage` est une surface critique : messages
    validés côté interface (source, schéma, taille).
  - Tests end-to-end obligatoires : zéro requête vers un serveur canari,
    aucun script du mail exécuté, IPC Tauri inaccessible depuis
    `mailview://`. Si WebKitGTK se comporte différemment : repli
    documenté vers A, après validation du mainteneur.

- **Mise en œuvre (2026-11-02)** :
  - Adresses des protocoles selon la plateforme : `scheme://localhost/`
    sous Linux (WebKitGTK), `http://scheme.localhost/` sous Windows
    (WebView2) ; la CSP du document et celle de la fenêtre principale
    (`frame-src`) couvrent les deux formes.
  - L'agent (`crates/adapters/render/src/agent.js`) est embarqué tel quel ;
    son empreinte SHA-256 est calculée par `build.rs` et vérifiée par un
    test indépendant. CSP du document : `default-src 'none'`, agent par
    empreinte, `style-src 'unsafe-inline'`, images `mailpart:`,
    `remote-img:` et `data:` seulement, `form-action`, `base-uri`,
    `connect-src`, `frame-src`… à `'none'`.
  - Le CSS des mails est assaini en plus de la CSP (défense en
    profondeur) : échappements résolus, `@import` supprimé, `url()`
    externes retirées.
  - `remote-img://<message>/<index>` : l'index renvoie à la liste
    d'adresses établie par le dernier rendu (le mail ne peut pas désigner
    une adresse arbitraire) ; l'autorisation de l'expéditeur est revérifiée
    à chaque image. Le proxy n'accepte que des adresses publiques
    (résolution DNS filtrée, adresses IP littérales et redirections
    vérifiées) : un mail ne peut pas faire sonder le réseau local.
  - L'autorisation porte sur l'adresse `From`, falsifiable : elle ne
    protège que contre le pistage, les images passant toujours par le
    proxy sans cookies ni `Referer`.
  - Ouverture des liens et des pièces jointes : crate `open` (xdg-open,
    ShellExecute) appelé depuis Rust. `tauri-plugin-opener` est écarté car
    il tire zbus 5 (RUSTSEC-2026-0370 à 0372, voir `deny.toml`). Sélecteur
    de dossier : `tauri-plugin-dialog`, appelé depuis Rust seulement
    (aucune permission accordée à l'interface).
  - Pièces jointes : écriture par création exclusive dans le dossier
    choisi (jamais d'écrasement ni de lien suivi), nom assaini par le
    domaine ; les types exécutables ou à macros ne s'ouvrent pas, ils
    s'enregistrent seulement. Les pièces ouvertes sont écrites dans un
    dossier privé du cache de l'application.
  - Messages partiels : chaque partie est téléchargée avec ses
    en-têtes MIME (`BODY.PEEK[n.MIME]`), ce qui permet de rendre le corps
    et d'extraire une pièce jointe sans le message complet ; les parties
    différées sont téléchargées à la demande par la connexion de
    commandes de l'acteur du compte.
  - Impression (2026-11-17) : `window.print()` de la fenêtre principale,
    feuille `@media print` qui ne garde que la conversation ouverte ; le
    cadre n'est pas modifié (pas d'`allow-modals`), l'agent ne reçoit
    rien. Un webview dédié à l'impression (variante de C) et un message
    d'impression de l'agent ont été écartés : ils relâchaient une barrière.
    Le CSS d'un mail perd `@page` et `@custom-media`, ses requêtes de
    média sont alignées sur l'écran et l'impression des fonds est fixée
    par Norelly, pour que le papier montre ce que l'écran montre.
  - Résultats des tests end-to-end sous WebKitGTK :
    `app/e2e/specs/reading-security.e2e.mjs` (serveur canari
    `app/e2e/canary.mjs`) : A+ tient tel que décrit, sans repli vers A.

## ADR-005 : interface utilisateur

- **Statut** : Acceptée (2026-11-01)
- **Options** : Svelte 5 ; SolidJS ; React 19.
- **Décision** :
  - **Svelte 5** (runes) + TypeScript strict + Vite, gestionnaire de
    paquets pnpm ;
  - `bits-ui` pour les primitives accessibles ;
  - virtualisation maison au-dessus de `@tanstack/virtual-core` ;
  - jetons de design en variables CSS et CSS scopé, **sans Tailwind** ;
  - police système, icônes Lucide embarquées, aucune ressource réseau ;
  - contrat IPC généré depuis Rust par `tauri-specta` ;
  - **registre de commandes central**, qui alimente la palette Ctrl+K,
    les raccourcis (style Gmail), les menus contextuels et l'aide ;
  - thème clair ou sombre selon le système.
- **Conséquences** :
  - Le mainteneur relit le contrat côté Rust.
  - Pas de syntaxe Svelte 4.
- **Mise en œuvre (2026-11-02)** :
  - `tauri-specta` 2.0.0-rc.26, `specta` 2.0.0-rc.26 et
    `specta-typescript` 0.0.13, versions figées (RC). Le contrat est dans
    `app/src-tauri/src/ipc.rs` (vues, sans dépendance de `specta` dans le
    domaine) ; les bindings sont commités dans
    `app/src/lib/ipc/bindings.ts` et le test `bindings_are_up_to_date`
    échoue s'ils sont périmés (`./scripts/gen-bindings.sh` les régénère).
  - `specta` dépend de `paste`, signalé non maintenu (RUSTSEC-2024-0436,
    sans vulnérabilité) : exception ajoutée dans `deny.toml`, validée par
    le mainteneur le 2026-11-02, à réévaluer à chaque montée de specta.
- **Mise en œuvre (2026-11-06)** : le registre alimente aussi les
  éléments visibles à la souris (barres d'actions libellées, menus
  « Plus… » et « ⋯ » des comptes, boutons au survol, barre de sélection),
  décrits par zone dans `app/src/lib/visible-actions.ts` : aucune action
  n'est réservée au clavier.

## ADR-006 : packaging et mises à jour

- **Statut** : Acceptée (2026-11-01), révisée le 2026-11-25 (canaux Linux).
- **Options** : artefacts directs non signés (avec AppImage) ; canaux
  libres et gratuits ; magasins d'applications.
- **Décision** :
  - **Windows** : NSIS par utilisateur, signé via SignPath Foundation
    (dès que le projet est accepté), et winget ;
  - **Linux** : paquets .deb et .rpm joints aux versions GitHub,
    **pas d'AppImage** ;
  - `tauri-plugin-updater` (signature minisign) pour NSIS uniquement, le
    module étant désactivé à la compilation pour les autres canaux ;
  - vérification des mises à jour **demandée au premier lancement**
    (oui présélectionné), modifiable dans les paramètres, sans aucun
    identifiant envoyé ;
  - identifiant d'application : `io.github.gbourquet.Norelly`.
- **Conséquences** :
  - Binaires Windows non signés tant que SignPath n'a pas validé le
    projet.
  - Sous Linux, les paquets .deb et .rpm ne se mettent pas à jour seuls :
    la personne retélécharge chaque version. Les autres canaux possibles
    (dépôts de paquets, autres magasins) sont à l'étude.
- **Révision (2026-11-25, décision du mainteneur)** : Flathub, prévu
  comme canal Linux principal, est abandonné avant toute soumission. Sa
  politique sur l'IA générative interdit les manifestes écrits ou
  assistés par une IA et les demandes de soumission préparées par un
  agent, ce que le mainteneur refuse. Le Flatpak, qui n'existait que pour
  Flathub, est retiré du dépôt avec ses scripts, ses contrôles et ses
  dérogations (accès au Secret Service, accès aux fichiers).
- **Complément (2026-12-04, décision du mainteneur)** : une seule
  instance de Norelly par utilisateur.
  - **Origine** : la revue de sécurité de l'agenda en ligne (ADR-019) a
    relevé que deux instances sur la même base et le même trousseau
    peuvent relier en même temps le même compte (le verrou de la liaison
    ne vaut que dans un processus), et laisser le compte relié sans mot de
    passe. Plus généralement, deux processus sur la même base sont une
    source de courses.
  - **Verrou** : au démarrage, avant l'ouverture de la base, Norelly
    verrouille exclusivement le fichier `norelly.lock` de son répertoire
    de données (`std::fs::File::try_lock`), et le tient toute la vie du
    processus. Le système le libère à la fin du processus, même après un
    plantage : aucun fichier « pid » à nettoyer. C'est la garantie : deux
    processus n'ouvrent jamais la même base.
  - **Canal local** : l'instance qui tient le verrou écoute sur un point
    propre à l'utilisateur et à son répertoire de données : socket Unix
    0600 dans `XDG_RUNTIME_DIR` s'il est privé (répertoire de
    l'utilisateur, 0700), sinon dans le répertoire de données (0700) ;
    canal nommé local sous Windows (clients distants refusés). Un second
    lancement qui ne peut pas prendre le verrou y envoie une **ligne fixe**
    (`NORELLY SHOW 1`) et se termine sans ouvrir de fenêtre ni la base.
    L'instance lit au plus 64 octets en 500 ms, une connexion à la fois,
    ignore tout ce qui n'est pas exactement cette ligne, et ne fait
    qu'une chose : restaurer, afficher et donner le focus à sa fenêtre,
    puis renvoyer un accusé d'un octet. **Aucun argument**, chemin ni
    donnée du second lancement n'est transmis, interprété ni journalisé.
  - **Instance en train de se fermer** : sans accusé dans les 2 s (pas de
    point local, instance figée ou sans fenêtre), le second lancement
    réessaie le verrou pendant 5 s au plus, puis se termine. Cela couvre
    la relance par l'installateur après une mise à jour et les
    scénarios e2e lancés à la suite.
  - **Plugin officiel écarté** : `tauri-plugin-single-instance` tire
    zbus 5 sous Linux (avis RUSTSEC-2026-0370 à 0372), exclu par
    l'ADR-015. Mécanisme maison, sans dépendance nouvelle (`std`,
    `tokio`), sans commande IPC ni permission.
  - **Réexamen** : passer au plugin officiel quand il dépendra de zbus 6
    (ou d'aucun zbus non maintenu) et sera accepté par `cargo deny` sans
    exception.
  - **Précisions factuelles** (mise en œuvre, sans changer la décision) :
    - le verrou dépend du répertoire de données, pas du trousseau : la
      « même base » de l'origine est celle d'un même répertoire de
      données ; deux répertoires différents (autre `XDG_DATA_HOME`) ont
      chacun leur base et leur instance, mais partagent le trousseau du
      système, dont le service est une constante (comportement
      antérieur, hors de ce complément) ;
    - verrou impossible pour une autre raison qu'une instance lancée
      (montage réseau ou FUSE sans verrous, droits) : Norelly ne démarre
      pas et l'écrit dans son journal (code `instance_lock_failed`), sans
      fenêtre ni base ouverte ; le détail journalisé est le chemin du
      verrou (ou du répertoire de données) de ce processus et la cause
      système, jamais une donnée reçue par le canal local ; un second
      lancement n'écrit dans le journal qu'en ajout, sans jamais le faire
      tourner ni le vider : seule l'instance principale le fait
      tourner ; un second lancement resté sans réponse
      journalise `instance_no_answer` avant de se terminer ; en ajout
      seul, rien n'est écrit (ni `instance_lock_failed` ni
      `instance_no_answer`) si le journal a déjà atteint sa borne ;
    - Linux : le second lancement essaie la socket de son
      `XDG_RUNTIME_DIR` puis celle du répertoire de données ; toute
      erreur à un emplacement fait passer au suivant : une socket
      impossible à créer dans `XDG_RUNTIME_DIR` (chemin trop long,
      droits) ou à rendre privée (échec du passage en 0600, la socket
      créée étant alors retirée) est créée dans le répertoire de
      données ;
    - Windows : un autre utilisateur peut aussi occuper le canal en
      l'ouvrant en lecture, même effet que le squattage du nom : la
      fenêtre n'est pas ramenée ; le passage au premier plan n'est pas
      garanti (`AllowSetForegroundWindow` exigerait `unsafe`) ; une
      instance suivante du canal impossible à créer n'arrête pas
      l'écoute (nouvel essai après 100 ms) ;
    - une instance qui répond encore gagne : un lancement qui reçoit son
      accusé se termine aussitôt, même si elle était sur le point de se
      fermer (le harnais e2e attend donc la fin de l'application de la
      session précédente avant d'en lancer une autre).

## ADR-007 : stratégie de tests

- **Statut** : Acceptée (2026-11-01)
- **Options serveurs** : GreenMail (extensions insuffisantes) ; Dovecot +
  Mailpit + Toxiproxy + faux serveur scripté ; Stalwart tout-en-un.
- **Décision** :
  - **Rust** : `cargo nextest`, `proptest`, `cargo-fuzz` (job nocturne) ;
  - **front** : `vitest` + `@testing-library/svelte` ;
  - **end-to-end** : `tauri-driver` + WebdriverIO, sous Linux ;
  - **performance** : `criterion` + générateur de boîte de 50k messages ;
  - **intégration** via `testcontainers`, dans des fichiers de test nommés
    `tests/integration*.rs`, exclus du profil nextest par défaut et lancés
    par `--profile integration`. Les briques :
    - Dovecot et Mailpit ;
    - faux serveur scripté et certificats `rcgen` ;
    - Toxiproxy ;
    - Stalwart dans le job nocturne ;
  - **tests de contrat** : chaque port est testé contre son faux en
    mémoire et contre son implémentation réelle.
- **Dérogation validée par le mainteneur (2026-11-05)** : l'image Stalwart
  du job nocturne est figée en v0.11.8 (par empreinte,
  `crates/test-support/src/containers.rs`). C'est la dernière version
  configurable par un seul `config.toml` ; les suivantes demandent une
  configuration par l'API au démarrage. À réexaminer si une version
  récente permet de nouveau une configuration déclarative simple.
- **Mise en œuvre de l'end-to-end (2026-11-02)** : WebKitWebDriver
  n'est pas fourni par toutes les distributions (absent d'Arch, par
  exemple). `pnpm -C app e2e` (`app/e2e/run.sh`) exécute donc tauri-driver
  et WebdriverIO dans une image Ubuntu 24.04 (`app/e2e/Dockerfile`), avec
  Xvfb, D-Bus et GNOME Keyring (vrai Secret Service), contre Dovecot et
  Mailpit sur un réseau Docker interne (`--internal`, sans accès extérieur ; la
  compilation se fait avant, dans une étape séparée), avec des certificats autosignés
  générés à chaque exécution.
- **Conséquences** :
  - Tests d'intégration uniquement sous Linux (les runners Windows
    n'exécutent pas de conteneurs Linux).
  - Le seuil des 200 ms est vérifié en local et dans le job nocturne, pas
    à chaque commit.
  - Tests manuels sur Gmail, Fastmail et Outlook, sans identifiants en
    CI.

## ADR-008 : architecture hexagonale dosée

- **Statut** : Acceptée (2026-11-01)
- **Contexte** : le mainteneur relit en priorité le domaine Rust et veut
  pouvoir remplacer une brique d'infrastructure.
- **Décision** :
  - **`crates/domain`** : règles pures, sans E/S, et ports (traits). Il
    contient :
    - le rapprochement de synchronisation ;
    - la file d'actions hors ligne ;
    - les fils de conversation (JWZ) ;
    - les règles de rédaction ;
    - les politiques de sécurité ;
    - la stratégie d'autodécouverte ;
    - l'analyse des requêtes de recherche.

    Dépendances autorisées : `thiserror`, `serde` (vérifié en CI).
  - **`crates/application`** : cas d'usage async qui orchestrent les
    ports.
  - **`crates/adapters/*`** : implémentations des ports.
  - **`app/src-tauri`** : adaptateur entrant et point d'assemblage.
  - **CQRS léger** : les écritures passent par le domaine ; les lectures
    d'écran passent par des ports de requête taillés pour l'écran
    (pagination par curseur), implémentés en SQL.
  - Dispatch statique dans les chemins chauds, `dyn` au point
    d'assemblage.
- **Conséquences** :
  - Environ 10 à 15 % de code en plus.
  - Le code de sécurité vit aussi dans l'infra : TLS, STARTTLS,
    assainisseur, protocoles personnalisés, écriture des pièces jointes.
    Ces fichiers sont signalés au mainteneur dans chaque PR qui les
    touche.
- **Dérogation (2026-11-22, acceptée par le mainteneur)** : l'oracle du
  fuzzing de l'assainisseur HTML (`norelly_render::oracle`) vit dans
  l'adaptateur `render`, alors qu'il ne sert qu'aux tests.
  - Il n'est compilé que pour les tests du crate (`cfg(test)`) ou avec
    la fonctionnalité `fuzz-oracle`, que seul `fuzz/` active.
  - Le binaire de l'application ne le contient donc pas.
  - Il ne pouvait pas aller dans `crates/test-support`, qui ne peut pas
    dépendre de `render`.
- **Dérogation (2026-11-23, acceptée par le mainteneur)** : l'outil de
  publication `tools/verify-update-signature` est une crate du workspace
  hors des couches.
  - Il vérifie, dans `release.yml`, la signature minisign de l'installateur
    avec la clé publique embarquée ; il ne fait partie ni de l'application
    ni des tests.
  - Il ne dépend que de `minisign-verify`, `base64` et `serde_json`, et
    d'aucune crate de Norelly : sa compilation dans la chaîne de
    publication reste minimale (en exemple de `norelly-app`, il tirait les
    dépendances de test de l'application).
- **Dérogation (2026-11-30, acceptée par le mainteneur)** : l'expansion
  des récurrences de l'agenda (occurrences d'une série sur une période)
  est calculée dans l'adaptateur `calendar`, derrière le port
  `RecurrenceExpander`, et non dans le domaine. Le domaine garde les
  règles d'édition des séries. Détail : ADR-018.

## ADR-009 : licence et politique de dépendances

- **Statut** : Acceptée (2026-11-01)
- **Décision** :
  - application sous **`MIT OR Apache-2.0`** ;
  - dépendances permissives ; MPL-2.0 tolérée ; LGPL tolérée si liée
    dynamiquement ; **GPL et AGPL refusées** ;
  - contrôle par `cargo-deny` (licences et avis de sécurité) et
    `pnpm audit`.
- **Conséquences** : les serveurs de test sous AGPL (Stalwart) sont
  admis, car ils ne sont pas liés à notre code.
- **Dérogation temporaire validée par le mainteneur (2026-11-06)** :
  l'avis RUSTSEC-2026-0440 (`astral-tokio-tar` non maintenu depuis le
  2026-11-03, sans vulnérabilité connue) est ignoré dans `deny.toml`. La
  bibliothèque est tirée par `testcontainers` 0.28.0, dernière version, et
  ne sert qu'aux tests d'intégration. Un correctif est proposé chez
  testcontainers-rs : à la prochaine version, mettre à jour
  `testcontainers` et retirer l'exception.
- **Dérogation validée par le mainteneur (2026-11-17)** : l'avis
  RUSTSEC-2026-0543 (`chrono` non maintenu, toutes versions, sans
  vulnérabilité connue ni version sûre) est ignoré dans `deny.toml`. La
  bibliothèque est tirée par `imap-codec` et `imap-types`, via
  `imap-next`, et fait donc partie de l'application livrée. Aucun
  remplacement n'est possible sans changer de bibliothèque IMAP : retirer
  l'exception quand `imap-codec` abandonnera `chrono`.
- **Précision validée par le mainteneur (2026-11-22)** : la licence
  University of Illinois/NCSA (permissive, de type BSD, ancienne licence
  de LLVM) est admise dans `deny.toml`, par une exception limitée à
  `libfuzzer-sys`. Cette crate est une dépendance de cargo-fuzz dans le
  workspace `fuzz/`, contrôlé lui aussi par `cargo deny`, et n'est jamais
  distribuée. Une dépendance de l'application sous cette licence reste
  refusée.

## ADR-010 : éditeur de rédaction

- **Statut** : Acceptée (2026-11-01)
- **Options** : Tiptap avec mise en forme minimale ; texte brut seul.
- **Décision** :
  - **Tiptap** (ProseMirror, MIT) : gras, italique, liens, listes,
    citation ;
  - le HTML produit est réassaini en Rust ;
  - envoi en `multipart/alternative` avec une version texte.
- **Conséquences** : dépendance front supplémentaire ; notre propre HTML
  est traité comme non fiable.

## ADR-011 : internationalisation

- **Statut** : Acceptée (2026-11-02)
- **Contexte** : au moment de la décision, l'interface est écrite en dur en
  français. `app/src/lib/format.ts` impose `"fr-FR"`, et les erreurs
  passent à l'interface sous forme de texte français produit par le
  `Display` des erreurs Rust (`ErrorDto.message`, `Failed.message`). Le
  coût d'une reprise augmente à chaque écran. La rédaction fait aussi
  entrer la langue dans le domaine : préfixes de réponse étrangers et
  en-tête de citation.
- **Options** : Paraglide JS (catalogues compilés, typés) ; `svelte-i18n`
  (ICU à l'exécution, stores Svelte 4) ; catalogues maison ; traduction
  côté Rust (Fluent) avec du texte prêt à afficher envoyé par l'IPC.
- **Décision** :
  - **La traduction se fait uniquement dans l'interface.** Le front est
    déjà la couche de présentation. Fluent côté Rust demanderait une
    seconde chaîne d'outils et ferait transiter du texte par l'IPC.
  - **Paraglide JS 2** (inlang) :
    - chaque message devient une fonction TypeScript typée ;
    - une clé absente ou un paramètre manquant fait échouer
      `pnpm -C app check` ;
    - aucun moteur ne s'exécute au rendu, les catalogues inutilisés sont
      éliminés au build ;
    - les pluriels suivent ICU. La version est figée et la licence
      contrôlée à l'ajout (ADR-009).
  - Catalogues dans `app/messages/{fr,en}.json`. **Le français est la
    langue source** ; l'anglais sert de repli pour toute autre locale.
  - **Choix de la langue** : la langue du système (`navigator.language`
    dans la webview) par défaut, puis une préférence enregistrée dans les
    paramètres. Dates, heures, tailles et nombres passent par `Intl` avec
    la locale active, jamais une locale écrite en dur.
  - **Contrat IPC** : Rust n'envoie **aucun texte destiné à
    l'utilisateur**.
    - Les erreurs et les issues deviennent des **codes énumérés avec
      des paramètres structurés** (hôte, protocole, dossier…).
    - Un champ `detail: Option<String>` peut transporter un texte
      technique brut, par exemple la réponse `NO` d'un serveur IMAP. Il
      est affiché tel quel, comme une citation, et n'est jamais traduit.
    - Le `Display` des erreurs Rust reste en français et sert uniquement
      aux journaux.
  - **Domaine** : il ne connaît aucune langue, sauf deux exceptions
    explicites.
    - **Reconnaissance des préfixes de sujet** (`Re`, `RE`, `Fwd`, `Fw`,
      `TR`, `AW`, `WG`, `SV`, `VS`, `Antw`, `RIF`, `R`, et `RE :` avec
      espace avant les deux-points…) : c'est une liste de données fixe,
      testée par `proptest`, qui sert à ne pas empiler les préfixes.
      **Les préfixes produits restent toujours `Re:` et `Fwd:`**, quelle
      que soit la langue (usage RFC 5322, et lisibles par tous les
      clients).
    - **En-tête de citation** (« Le … a écrit : ») : l'interface le
      construit avec la langue et le format de date de l'utilisateur, et
      le transmet au domaine comme une donnée de rédaction ; le domaine
      ne fait que l'insérer.
  - **Textes émis hors de la fenêtre** (notifications natives) : ils sont produits par l'interface à partir d'un événement
    Rust, car la webview tourne encore quand la fenêtre est masquée. Si
    ce n'est pas possible, on reviendra devant le mainteneur avant
    d'introduire un catalogue côté Rust.
- **Conséquences** :
  - Le contrat IPC change : `ErrorDto`, `AddAccountResultDto::Failed`
    et `TestConnectionOutcome` passent à des codes. C'est un changement
    cassant, mais les bindings sont régénérés et l'application n'est pas
    encore distribuée.
  - Une nouvelle chaîne d'interface = une clé dans les deux catalogues.
    Un test front vérifie que `fr.json` et `en.json` ont exactement les
    mêmes clés, et `./scripts/check.sh` l'exécute.
  - Les tests end-to-end tournent avec la locale `fr` imposée et ciblent
    de préférence les rôles ARIA plutôt que les textes.
  - Les métadonnées AppStream et le fichier `.desktop` sont traduits.

## ADR-012 : carnet d'adresses

- **Statut** : Acceptée (2026-11-07) ([plan de l'epic](plans/carnet-adresses.md)).
- **Contexte** : les seules adresses connues sont calculées à la volée à
  partir des messages (expéditeurs reçus, destinataires envoyés), pour
  l'autocomplétion. Il manque un carnet que l'utilisateur alimente,
  importe depuis son ancien client (Gmail, Outlook, Thunderbird, Apple) et
  exporte, ainsi que des listes de diffusion.
- **Options** :
  - stockage : local (SQLite) ; local et synchronisé en CardDAV ;
  - portée : un carnet unique ; un carnet par compte ;
  - formats : bibliothèque vCard existante ; analyseur écrit pour le
    projet.
- **Décision** :
  - **Carnet local** dans la base SQLite, modèle calqué sur vCard
    (nom affiché, prénom, nom, surnom, plusieurs adresses dont une
    préférée, téléphones, organisation, notes, favori) pour qu'une
    synchronisation **CardDAV** puisse s'ajouter plus tard sans reprise
    du schéma ;
  - **un carnet unique** pour tous les comptes (la boîte unifiée affiche
    le même nom quel que soit le compte) ;
  - règles (validation, nom affiché, plan d'import, doublons, listes) dans
    le domaine ; lectures d'écran par un port de requête paginé ;
  - formats dans un adaptateur `contacts-io` derrière un port
    `ContactCodec` : vCard 2.1/3.0/4.0 et LDIF **écrits pour le projet**
    (formats simples, limites et fuzzing maîtrisés), CSV Google, Outlook
    et Thunderbird par la crate **`csv`** (MIT ou Unlicense) ;
  - le fichier est choisi par le sélecteur natif et lu en Rust ;
    l'interface ne reçoit qu'un aperçu chiffré.
- **Conséquences** :
  - deux migrations (contacts, listes) ; nom du carnet dans les listes
    d'écran du courrier : **dérogation validée par le mainteneur le
    2026-11-07 (lot 3)**, pas de jointure SQL sur l'adresse normalisée
    mais une requête par page par `ContactDirectory::by_addresses` (index
    unique sur `address_key`), pour que la comparaison des adresses reste
    celle du domaine (`AddressKey`) ; requêtes du courrier et bancs 50k
    inchangés ;
  - suggestions de destinataires : **écart au plan validé par le
    mainteneur le 2026-11-07 (lot 4)**, `ContactQuery::suggest` reste
    limité aux adresses collectées ; le cas d'usage lit le carnet par
    `ContactDirectory::page` (favoris, puis tous) et une règle du domaine
    fusionne les deux listes (carnet d'abord, une fois par `AddressKey`),
    sans nouvelle requête SQL ni jointure entre contacts et messages ;
  - un nom de fiche qui imite une adresse est écarté à l'affichage
    (courrier, suggestions), comme un nom d'en-tête ; le refus à la
    saisie attend l'import (lot 6) et l'assainissement des fiches
    existantes ;
  - le nom du carnet s'affiche pour une adresse `From` qui peut être
    falsifiée : il ne vaut pas preuve d'identité (constat à porter par la
    revue de sécurité) ;
  - listes de diffusion : **écart au plan validé par le mainteneur le
    2026-11-07 (lot 5)**, une liste regroupe des **contacts**, pas des
    adresses : pas d'adresse choisie par membre, chacun est écrit à son
    adresse préférée au moment de l'envoi (modifier une fiche ne laisse
    jamais une adresse périmée dans une liste). L'envoi en Cci est une
    propriété de la liste, choisie dans son dialogue ; les listes sont
    proposées par une commande à part (`suggest_contact_lists`),
    `suggest_contacts` restant inchangé. Unicité du nom (**décision du
    mainteneur, 2026-11-18**) : le nom est mis en **NFC seul** (casse et
    accents gardés dans le nom, clé en minuscules comme avant) par le
    port `TextNormalizer` reçu en paramètre, sans dépendance nouvelle
    dans le domaine ; l'adaptateur SQLite le reçoit à l'ouverture de la
    base (revalidation à la lecture, migration 26). Deux listes
    existantes devenues homonymes : la plus récente reçoit le suffixe
    « (2) », aucune fusion ;
  - import (lot 6) : **écarts au plan validés par le mainteneur le
    2026-11-08**. La forme NFC des noms importés est décidée par
    `plan_import` à travers un port `TextNormalizer` (le domaine
    n'embarque pas les tables Unicode), implémenté dans `contacts-io` par
    `icu_normalizer`, déjà présent dans l'arbre (`idna`, licence
    Unicode-3.0) ; un nom importé qui imite une adresse est **retiré**, la
    fiche gardée (les exports de Gmail mettent souvent l'adresse comme
    nom) ; les caractères invisibles (Cf, Zl, Zp, sélecteurs de variante,
    remplisseurs) font rejeter une fiche **importée** seulement : la
    saisie et les fiches existantes gardent la règle de
    `ContactDraft::new`. Les deux politiques de doublons (« ignorer »,
    « compléter » sans rien écraser) sont livrées, choisies dans
    l'aperçu ; les listes d'un fichier ne sont pas importées (levé
    ensuite, voir plus bas : listes importées et exportées) ; jeux
    d'essai **reconstitués** dans la structure des exports réels avec des
    données fictives, et non de vrais exports anonymisés (écart validé
    par le mainteneur après coup, le 2026-11-08) ;
  - export (lot 7) : **choix validés par le mainteneur le 2026-11-08**,
    avant le code sauf mention contraire. Formats vCard 4.0 (par défaut)
    et 3.0, CSV aux colonnes de Google (plus `Name` pour le nom affiché :
    écart validé **après coup**), LDIF de
    Thunderbird, écrits pour le projet sans nouvelle dépendance (la crate
    `csv` écrit les cellules). Ce que chaque format retient est une règle
    du domaine (`export_card`) : adresse préférée écrite en premier
    partout ; étiquettes vCard en minuscules ; pas d'étiquette d'adresse
    en LDIF, téléphones rangés dans les attributs de Thunderbird
    (étiquette inconnue → `telephoneNumber`) ; `FN` vCard toujours écrit
    (nom composé à défaut de nom affiché, vide sans nom ou trop long :
    règle validée **après coup**). Le favori est écrit et relu en vCard
    (catégorie `CATEGORIES:starred`) et en CSV (étiquette « * starred »
    de la colonne `Labels`, à côté de « * myContacts »), comme dans les
    exports de Google ; pas en LDIF, que Thunderbird ne sait pas porter
    (décision du mainteneur du 2026-11-18, qui remplace « le favori n'est
    pas exporté »). Les autres catégories et étiquettes lues ne sont pas
    reprises.
    Toute cellule CSV qui commence par `=`, `+`, `-`, `@`, tabulation ou
    CR, téléphones compris, est préfixée d'une apostrophe ; de même, à
    titre préventif (décision du mainteneur), pour le signe moins `−` et
    les caractères que la normalisation de compatibilité ramène à l'un de
    ces signes (formes pleine chasse, petites, exposants, indices, plus
    hébreu), qu'aucun tableur courant n'évalue. L'import
    retire cette apostrophe (aller-retour exact dans Norelly ; Gmail ou
    Outlook montrent « '+33… »). Les bornes de l'export sont celles de
    l'import (25 000 fiches, 20 Mio) : tout export se réimporte.
    « Exporter… » dans l'en-tête de la vue Contacts (repli dans
    « Plus… ») et dans la barre des contacts cochés, format choisi dans
    une fenêtre ; listes de diffusion non exportées (levé ensuite, voir
    plus bas). Conséquence vue sur
    les captures, validée **après coup** : à 1 280 px, « Importer… »
    passe aussi dans « Plus… » de l'en-tête (gardé tel quel) ;
  - listes importées et exportées : groupes vCard (`KIND:group`, et
    `X-ADDRESSBOOKSERVER-KIND:group` d'Apple) et LDIF (`groupOfNames`,
    `groupOfUniqueNames`) lus et écrits par `contacts-io`, membres
    désignés dans le fichier par une adresse (`MEMBER:mailto:`), par
    l'identifiant d'une autre carte (`UID`, `X-ABUID`) ou par un nom
    distinctif (`member: cn=…,mail=…`), rendus au domaine en adresses ;
    le plan (`plan_import`) valide chaque liste comme la saisie
    (`ContactListDraft::new`, nom en NFC, caractères invisibles refusés
    comme pour une fiche importée) et retrouve ses membres par
    `AddressKey` ou par le rang de leur fiche (le contact où elle a fini)
    parmi le carnet et les fiches créées ; un nom qui imite une adresse est
    refusé ; une liste du même nom qu'une liste du carnet est toujours
    laissée de côté (un fichier ne modifie jamais une liste existante : un
    nom se devine, constat de la revue de sécurité) ; deux listes du même
    nom dans le fichier sont réunies en complétant, refusées au-delà de la
    borne ; tout est écrit dans la transaction de l'import. La copie cachée est écrite dans une propriété
    propre à Norelly (`X-NORELLY-BCC`, `x-norelly-bcc`) pour qu'un
    aller-retour ne la perde pas. Listes exportées avec tout le carnet
    seulement (pas avec une sélection), ni en CSV ; fiches et listes
    comptent ensemble dans la borne de 25 000. Les membres d'un groupe
    vCard 3.0 sont écrits en `mailto:` : Contacts d'Apple attend
    l'identifiant d'une carte (`urn:uuid:`), que l'export n'écrit pas (un
    identifiant stable et unique demanderait un aléa ou un condensat) ; le
    fichier se relit dans Norelly ;
  - doublons (lot 8) : **règles validées par le mainteneur le
    2026-11-08, avant le code**. Écart au plan : deux contacts ne
    partagent jamais une adresse (index unique, l'import « ignorer »
    écarte la fiche entière), le critère « adresses qui se recoupent »
    est remplacé par le **téléphone**. Sont proposés comme doublons les
    contacts de **même nom** (nom affiché comparé mot à mot en NFC, sans
    casse ni ordre des mots, un seul mot suffit ; fiche sans nom ou nom
    imitant une adresse écartés) ou de **même numéro** (chiffres et `+`,
    au moins 6 chiffres), regroupés par transitivité. La **fusion**
    garde la fiche choisie par l'utilisateur (par défaut la plus
    complète), complète ses champs vides par les autres fiches sans rien
    écraser, réunit adresses (la préférée reste celle de la fiche
    gardée) et téléphones (au chiffre près), met les notes distinctes
    bout à bout (ligne vide entre deux), garde le favori si l'une l'est,
    reporte les listes de diffusion des fiches absorbées et supprime
    celles-ci, en une transaction. Une fusion qui dépasserait les bornes
    d'une fiche (20 adresses, 20 téléphones, 10 000 caractères de notes)
    est refusée. « Rechercher les doublons… » dans « Plus… » de l'en-tête
    de la vue Contacts ouvre une fenêtre qui présente les groupes un par
    un (« Fusionner », « Passer ») ; un groupe passé n'est pas mémorisé
    (backlog). Suites de la revue de sécurité, **validées par le
    mainteneur le 2026-11-08, avant le code** : un groupe garde au plus
    20 fiches (les plus complètes ; groupe signalé « tronqué »), une
    recherche renvoie au plus 500 groupes, et l'écran ne reçoit que les
    champs affichés (pas les notes) ; la fusion relit les fiches dans sa
    transaction et refuse sans rien écrire si l'une a changé depuis la
    recherche (`Conflict`) ; avant de fusionner, la fenêtre montre le nom
    et l'adresse préférée que gardera la fiche, calculés par Rust pour
    les fiches cochées (aperçu qui signale aussi une fusion trop grosse).
    Conséquence vue sur les captures, validée **après coup** : « Plus… »
    est désormais toujours dans l'en-tête de la vue Contacts, et à
    1 280 px « Export… » y passe aussi en anglais (gardé tel quel).
    Vérification de l'interface, écart de méthode validé **après coup**
    par le mainteneur : les e2e ne capturent qu'en clair ; le sombre, le
    survol, le menu « Plus… » et les libellés à 1 280 px ont été vérifiés
    en montant seuls la fenêtre des doublons et l'en-tête de la vue
    Contacts (vrais composants, données factices) dans Chrome sans
    interface, et non dans `tauri dev` ;
  - photos de contact : **décisions du mainteneur du 2026-11-18, avant le
    code**. Une photo n'est reprise que d'un fichier vCard et seulement
    **intégrée** (`PHOTO` en base64 ou URI `data:`) ; une `PHOTO` donnée par
    adresse est ignorée, sans aucune requête réseau (point validé par
    l'utilisateur). PNG, JPEG ou WebP reconnus à leur signature, 1 Mio au
    plus, type annoncé cohérent ; dimensions bornées avant décodage
    (8 192 px de côté, 4 096² pixels). La photo est **décodée puis
    réencodée** en JPEG d'au plus 256 px (orientation EXIF appliquée,
    transparence sur fond blanc) : métadonnées et contenu piégé
    disparaissent ; seule la vignette est gardée, dans un magasin de
    fichiers par empreinte SHA-256 (`crates/adapters/blobs`,
    `contact-photos/`), référencée par `contacts.photo` (migration 27).
    Règles dans le domaine (`contact_photo`), réencodage derrière un port
    `PhotoCodec` dans `contacts-io` par la crate **`image`** (MIT ou
    Apache-2.0), réduite à ses décodeurs PNG, JPEG et WebP (dépendances
    `zune-jpeg`, `image-webp`, `png`, `moxcms`, `pxfm`, toutes sous
    licence permissive). Affichage par un protocole dédié **en lecture
    seule**, `contact-photo://localhost/<contact>` : la photo est relue par
    le carnet, jamais désignée par l'interface, servie seulement si c'est
    un JPEG et un type matriciel accepté, comme les images du rendu ; à
    défaut, l'initiale reste. L'import ne donne une photo qu'à une fiche
    créée, ou à un contact complété qui n'en a pas (jamais remplacée) ;
    modifier une fiche garde sa photo, la fusion celle de la fiche gardée,
    sinon celle d'une fiche absorbée. Suites de la revue de sécurité et de
    la relecture : un import réencode au plus 2 000 photos et décode au
    plus 500 Mpx en tout (en-tête lu d'abord), une panique du décodeur
    écarte la photo, pas l'import ; le protocole refuse une requête venue
    d'un document de message ; l'export n'écrit que des JPEG relus, dans
    un budget de 10 Mio de photos (au-delà, les contacts suivants sont
    exportés sans photo).
    **Export** (choix de l'agent, validé par le mainteneur le 2026-12-04) : les vCard 4.0 et 3.0
    écrivent la photo réencodée, intégrée (`data:image/jpeg;base64` en
    4.0, `ENCODING=b;TYPE=JPEG` en 3.0) ; CSV et LDIF ne l'écrivent pas.
    Synchronisation CardDAV (ADR-014) : une `PHOTO` reçue du serveur est
    ignorée, jamais stockée ni décodée ; la photo locale n'est pas envoyée
    (seules les propriétés gérées sont écrites, la `PHOTO` distante reste)
    et elle est gardée quand une fiche est mise à jour depuis le serveur
    (colonne écrite par l'import seul) ; la migration des photos est la 27.
    Les photos qu'aucun contact ne porte plus sont supprimées au
    démarrage, après une suppression ou une fusion, jamais pendant un
    import de l'instance, et seulement après dix minutes (import en cours
    d'une autre instance) ;
  - CardDAV reste au backlog.

## ADR-013 : connexion OAuth 2.0 (XOAUTH2)

- **Statut** : Acceptée (2026-11-11), validée par le mainteneur avant le
  code (ticket « Se connecter avec Microsoft »).
- **Contexte** : Outlook.com et Hotmail refusent le mot de passe en IMAP
  et SMTP, et Microsoft ne propose pas de mot de passe d'application aux
  comptes personnels. Google suivra (même mécanisme).
- **Options** :
  - bibliothèque `oauth2` ; flux écrit pour le projet sur les dépendances
    existantes ;
  - redirection : schéma d'URL propre à l'application ; boucle locale
    (RFC 8252) ;
  - stockage : jeton d'accès persistant ; jeton de rafraîchissement seul,
    dans le trousseau.
- **Décision** :
  - flux « code d'autorisation + PKCE » (RFC 7636) **écrit pour le
    projet** : règles (URL, formulaires, contrôle du retour, expiration,
    classement des erreurs, destination du jeton) dans le domaine
    (`oauth.rs`) ; adaptateur `crates/adapters/oauth` sur `reqwest` +
    `norelly-tls`, `sha2`, `getrandom` et `serde_json`, déjà au workspace :
    **aucune dépendance nouvelle** ;
  - navigateur du système (crate `open`, déjà utilisée), redirection
    `http://localhost:<port>/` (seule forme enregistrée chez Microsoft pour
    une application de bureau), port éphémère ;
  - retour du navigateur (2026-11-14, revue de sécurité) : `localhost` peut
    se résoudre en `127.0.0.1` ou en `::1` ; les deux sont écoutées au
    même port, pour qu'aucun autre programme n'occupe l'une d'elles et ne
    reçoive le code ou n'affiche une fausse page. Règle : écoute de
    `127.0.0.1` sur un port libre, puis de `::1` au même port ; port déjà
    pris sur `::1` (ou réservé : refus d'accès sous Windows) : nouveau port
    (5 essais) ; IPv6 absent (`::1` indisponible, `AddrNotAvailable`, ou
    famille d'adresses absente du système, `EAFNOSUPPORT`) : `127.0.0.1`
    seul ; toute autre erreur : échec de la connexion. Au plus 32
    connexions locales lues à la fois, une erreur d'acceptation est
    passagère. La redirection `http://127.0.0.1:<port>/`
    (RFC 8252 §8.3) n'est pas retenue : Microsoft ne l'accepte pas pour ce
    client. Chaque connexion locale est lue par sa propre tâche, requête
    entière bornée à 5 s : un client lent ne retarde ni n'annule l'attente ;
  - fermeture de la fenêtre d'ajout : l'attente du navigateur est annulée
    (signal du gestionnaire de jetons, futur abandonné : l'écoute est
    refermée, un onglet terminé plus tard ne livre plus rien) et la
    connexion gardée d'un essai échoué est oubliée ; l'écran n'annonce le
    navigateur que sur l'étape envoyée par Rust quand il l'ouvre vraiment ;
  - configuration par fournisseur, valeur du domaine : Microsoft
    (`consumers`, scopes `outlook.office.com` IMAP et SMTP,
    `offline_access`, identifiant client public de l'inscription
    Entra ID ; `openid email profile` à la connexion interactive, pour
    vérifier que le compte choisi est celui de l'adresse) ; Google ne sera qu'une configuration de plus ;
  - Google (2026-11-14) : adresses `gmail.com`, scope
    `https://mail.google.com/`, `openid email` à la connexion interactive,
    `access_type=offline` et `prompt=select_account consent` (sans quoi
    Google ne redonne pas de jeton de rafraîchissement), rafraîchissement
    sans scope ; le client « application de bureau » de Google exige son
    `client_secret` au point d'accès des jetons. Ni lui ni l'identifiant
    client ne sont écrits dans le dépôt (public) : la protection au push de
    GitHub les refuse, et un secret publié peut être révoqué par Google.
    Décision du mainteneur : ils sont fournis **à la compilation**
    (`NORELLY_GOOGLE_CLIENT_ID`, `NORELLY_GOOGLE_CLIENT_SECRET`, lus par
    `option_env!` dans le domaine, sans E/S), depuis les secrets de la CI
    pour les versions publiées (build refusé s'ils manquent). Ils restent
    non confidentiels (même valeur dans chaque copie, code protégé par
    PKCE). Sans eux (développement, tests), « Se connecter avec Google »
    n'est pas proposé et une adresse Gmail garde le mot de passe
    d'application (`OAuthProvider::offered_for`), et un compte Google déjà
    enregistré n'envoie plus rien à Google (refus définitif,
    `ProviderNotConfigured`) ; les e2e compilent avec des valeurs
    factices ; secrets rangés dans l'environnement `release` (jobs Linux et
    Windows) ;
  - identité Google : `iss`, `aud` et `email_verified` vérifiés ; scope de
    messagerie exigé parmi les scopes accordés (Google permet d'en
    décocher) ;
    fournisseur `google` accepté en base (migration 14) ;
  - jeton de rafraîchissement dans le trousseau, sous la clé IMAP du
    compte ; jeton d'accès en mémoire ; fournisseur enregistré sur le
    compte (migration 13) ;
  - un jeton n'est présenté qu'aux serveurs du fournisseur, en TLS ou
    STARTTLS (suite de la revue de sécurité) ;
  - le jeton est renouvelé avant chaque connexion par une enveloppe des
    connecteurs IMAP et SMTP (`FreshTokens`), posée au point d'assemblage :
    l'acteur de compte et l'envoi restent inchangés.
- **Conséquences** :
  - « Reconnexion nécessaire » quand le jeton de rafraîchissement est
    refusé : bouton « Se reconnecter » visible sur le compte ;
  - la page renvoyée au navigateur après la connexion est le seul texte
    affiché hors de l'interface, neutre et bilingue, sans donnée ;
  - un compte OAuth ne passe jamais par l'autodécouverte ni la saisie
    manuelle des serveurs ;
  - application Google non validée : avertissement de Google expliqué à
    l'écran avant le navigateur, et nombre d'utilisateurs limité par
    Google ; une connexion Google annulée à l'ajout (refus, abandon, délai)
    devient `GoogleSignInRefused`, qui oriente vers le mot de passe
    d'application, toujours proposé à côté.

## ADR-014 : synchronisation CardDAV du carnet (adaptateur `webdav`)

- **Statut** : Acceptée (2026-12-04). Décisions du mainteneur avant le
  code : mot de passe d'application en HTTP Basic sur TLS, gardé dans le
  trousseau (OAuth reporté) ; conflits tranchés par la dernière
  modification. Le reste (configuration du compte, choix du carnet,
  bornes), fixé par l'agent sur délégation du mainteneur pour
  l'utilisateur grand public, a été validé par le mainteneur le
  2026-12-04.
- **Contexte** : le carnet est local (ADR-012), calqué sur vCard pour
  qu'une synchronisation CardDAV s'ajoute sans reprise du schéma.
  L'utilisateur veut retrouver ses contacts sur ses autres appareils
  (Nextcloud, Fastmail, Synology, Baïkal, iCloud…), dans les deux sens.
- **Options** :
  - client : bibliothèque CardDAV ou WebDAV ; client écrit pour le projet
    sur les dépendances existantes ;
  - compte : lié à un compte mail ; indépendant ; plusieurs carnets
    distants ;
  - adresse : saisie de l'URL du carnet ; découverte (enregistrement SRV
    `_carddavs._tcp`, `/.well-known/carddav`, `current-user-principal`,
    `addressbook-home-set`) ;
  - suivi des changements : `sync-token` (RFC 6578) ; `getctag` ; ETag de
    chaque fiche ;
  - écriture d'une fiche modifiée : fiche réécrite ; fiche du serveur
    complétée.
- **Décision** :
  - adaptateur **`crates/adapters/webdav`** écrit pour le projet sur
    `reqwest`, `quick-xml`, `norelly-tls` et `getrandom`, **déjà au
    workspace : aucune dépendance nouvelle** ; il ne dépend que du domaine
    et de `tls` ;
  - **un seul compte CardDAV**, indépendant des comptes mail, relié au
    carnet unique : un serveur, un identifiant, un mot de passe
    d'application, **un** carnet distant. Pas de lien avec un compte mail
    (les serveurs et identifiants diffèrent souvent) ;
  - **adresse saisie, puis découverte** : l'utilisateur tape l'adresse de
    son serveur (nom de domaine seul accepté, HTTPS supposé) ou celle du
    carnet. Depuis la racine d'un serveur, `/.well-known/carddav` est
    essayé d'abord (RFC 6764), puis la racine ; sinon l'adresse saisie
    seule. La découverte suit `current-user-principal` puis
    `addressbook-home-set` et liste les carnets (`resourcetype`
    `addressbook`, `displayname`). Pas d'enregistrement SRV : il demande
    une résolution DNS dans cet adaptateur (le résolveur est dans
    `discovery`, qu'un adaptateur ne peut pas utiliser), pour un gain
    faible (les fournisseurs grand public publient `.well-known`) ;
  - **choix du carnet** : les carnets trouvés sont proposés dans une
    liste, le premier choisi d'office ; un seul carnet trouvé est choisi
    sans question. Le carnet relié doit être l'un de ceux que la dernière
    recherche a proposés pour ce serveur et cet identifiant (mémoire en
    Rust) : l'interface ne peut pas désigner une autre adresse ;
  - **sécurité du transport** : HTTPS seulement (adresse `http://`
    refusée), vérification des certificats de la plateforme **sans
    exception** (pas d'exception de certificat comme pour IMAP : un
    certificat refusé est expliqué, rien n'est envoyé), pas de cookies, ni
    `Referer`, User-Agent neutre ; identifiants absents de l'adresse
    (`https://user:pass@…` refusé). Le mot de passe ne part qu'à
    l'**origine** (hôte et port) de l'adresse saisie : toute adresse citée
    par le serveur (principal, dossier, carnet, fiche) est revalidée par le
    domaine et refusée hors de cette origine ; les redirections ne sont
    jamais suivies automatiquement, seulement pendant la découverte, sur
    la même origine, 3 au plus ;
  - **mot de passe** dans le trousseau (`SecretStore`, clé
    `carddav:password`), jamais en base, dans les journaux, les erreurs ni
    l'IPC au retour ; sans trousseau, le repli consenti du fichier
    (ADR-002) s'applique comme aux comptes mail ;
  - **suivi par ETag** : la liste du carnet (`PROPFIND`, profondeur 1,
    `getetag`) donne les fiches nouvelles ou changées, téléchargées par
    `addressbook-multiget` (20 par requête). `sync-token` et `getctag` ne
    sont pas utilisés : l'ETag est le seul mécanisme que tous les serveurs
    offrent, et la liste reste bornée ;
  - **écritures conditionnelles** : création `If-None-Match: *`,
    modification et suppression `If-Match` (partie opaque d'une ETag
    faible, `If-Match` comparant fortement) : une fiche changée sur le
    serveur entre la lecture et l'écriture n'est jamais écrasée, elle est
    revue à la synchronisation suivante. Une écriture refusée (carnet en
    lecture seule : 403, 405…) est comptée « laissée de côté » sans
    arrêter la synchronisation ; une fiche changée que le serveur ne
    renvoie pas (plus de 1 Mio) est remise à plus tard si elle est reliée,
    laissée de côté sinon ;
  - **fiche du serveur complétée** : une modification faite dans Norelly
    remplace, dans la vCard du serveur, les seules propriétés que le carnet
    connaît (`FN`, `N`, `NICKNAME`, `ORG`, `EMAIL`, `TEL`, `NOTE`, avec
    leur groupe Apple `itemN.`) et date la fiche (`REV`) ; le reste (photo,
    adresse postale, anniversaire, UID…) est gardé tel quel. Une fiche
    créée dans Norelly est écrite en vCard 3.0 (version que tout serveur
    CardDAV accepte), avec un UID aléatoire qui nomme sa ressource ;
  - **conflits** : modifiée d'un seul côté, l'autre suit (création,
    modification, suppression) ; modifiée des deux côtés, la modification
    la plus récente gagne : date d'écriture du contact ici (posée par la
    base à chaque écriture), `REV` de la fiche sur le serveur (absent :
    la modification vient d'être constatée ; future : ramenée à
    maintenant ; égalité : le serveur gagne). Un contact supprimé ici est
    daté ; une suppression sur le serveur ne l'est pas : un contact
    modifié ici depuis la dernière synchronisation est recréé sur le
    serveur. Règle pure dans le domaine, horloge en paramètre ;
  - **première synchronisation** : une fiche distante qui porte l'adresse
    d'un contact non relié lui est reliée (rien n'est écrit si elles sont
    égales, sinon la plus récente gagne) ; les autres contacts sont créés
    sur le serveur, les autres fiches dans Norelly ;
  - le **favori**, absent des vCard, reste propre au carnet ; les listes
    de diffusion ne sont pas synchronisées ;
  - une fiche distante que le carnet ne peut pas reprendre (sans adresse,
    adresse déjà portée par un autre contact, invalide) est **laissée de
    côté** et comptée, revue quand elle change ; elle n'est jamais
    supprimée du serveur ;
  - **garde-fous** (revue de sécurité, 2026-11-19) : pendant la
    découverte, le mot de passe ne part qu'une fois demandé par le serveur
    (401 Basic) ; une fiche n'est reprise ou écrite que sous le chemin du
    carnet ; adresses comparées en forme canonique ; aucune suppression
    dans le carnet si la liste du serveur n'est pas sûre (réponse omise,
    liste vide) ou si elle en emporterait plus de la moitié au-delà de 10
    (elles attendent, sans rien écrire) ; une fiche déplacée sur le serveur
    reste reliée à son contact ; au plus 64 Mio de fiches téléchargées par
    synchronisation, les suivantes à la fois suivante ;
  - **bornes** : 25 000 fiches (celles d'un import), liste de 16 Mio,
    fiche de 1 Mio, réponse de découverte de 1 Mio, 100 carnets,
    profondeur XML de 32, DTD refusée (aucune entité externe ni expansion
    d'entités), délais de 10 s à la connexion et 120 s par requête ;
  - **quand** : à l'ouverture de l'application (demandée par l'interface,
    qui relit alors la liste des contacts) et à la demande (« Synchroniser
    maintenant »), une synchronisation à la fois ; relier un autre carnet
    attend la fin d'une synchronisation en cours. Pas de synchronisation
    périodique pour l'instant.
- **Conséquences** :
  - une migration (24) : date de modification des contacts et de
    suppression d'un contact relié posées par déclencheurs, quel que soit
    le chemin d'écriture ; les fiches d'avant la migration, de date
    inconnue, valent 0 : à la première synchronisation, la fiche du
    serveur l'emporte sur elles ; compte, ressources connues (ETag, fiche locale
    et fiche distante à la dernière synchronisation), dernière
    synchronisation ;
  - un serveur dont le carnet est sur un autre hôte que l'adresse saisie
    (iCloud renvoie vers `pNN-contacts.icloud.com`) n'est pas suivi : la
    règle de même origine l'écarte. La règle qui permettra de l'accepter
    est tranchée par l'ADR-019 (hôtes autorisés déclarés fournisseur par
    fournisseur) ; elle n'est pas encore appliquée au carnet ;
  - Google Contacts exige OAuth : hors de ce lot ;
  - tests : suite de contrat du client jouée contre un faux client et
    contre l'adaptateur réel branché sur un faux serveur CardDAV en HTTPS
    (`test-support`, CA de test) ; pas de conteneur de serveur réel
    (Radicale, Baïkal, Xandikos sont sous GPL) ; l'e2e utilise un faux
    serveur CardDAV en Node.js sur le réseau interne, de certificat signé
    par une autorité de test limitée à son nom.

## ADR-015 : notifications natives par `notify-rust`, sans zbus

- **Statut** : Acceptée (2026-11-22). Dérogation validée par le
  mainteneur le 2026-11-22 : les notifications ne passent pas par le
  plugin officiel de Tauri (ADR-001).
- **Contexte** : les notifications des nouveaux messages passaient par
  `tauri-plugin-notification`. Sous Linux, ce plugin tire zbus 5, dont
  `zvariant`, `zbus_names` et `zvariant_derive` sont signalés non
  maintenus (RUSTSEC-2026-0370 à 0372). `cargo deny` refuse ces avis
  (ADR-009) : la vérification échouait.
- **Options** :
  - `tauri-plugin-notification`, avec les avis ignorés dans `deny.toml` ;
  - `tauri-plugin-notification` tel quel, ce qui bloque `cargo deny` tant
    qu'il tire zbus 5 ;
  - `notify-rust` sans zbus, sur la libdbus du système.
- **Décision** : **`notify-rust`** 4, sans ses fonctionnalités par défaut
  (`default-features = false`) et avec la seule fonctionnalité `d` :
  D-Bus par la libdbus du système (crate `dbus`), sans zbus ni libdbus
  embarquée. L'appel est fait en Rust seulement, par la commande
  `show_notification` (`app/src-tauri/src/settings.rs`). Aucune
  permission de plugin n'est accordée à l'interface : elle n'a droit
  qu'à cette commande de l'application, comme aux autres
  (`permissions/main-window.toml`).
- **Conséquences** :
  - Le texte est composé par l'interface, dans la langue de l'utilisateur
    (ADR-011), à partir de l'événement de nouveaux messages déjà filtré en
    Rust (contenu retiré si l'utilisateur masque l'expéditeur et le
    sujet). La commande revalide ce texte : caractères de contrôle et de
    mise en forme remplacés, longueur bornée (titre 120 caractères, texte
    300, avant échappement), puis `&`, `<` et `>` échappés dans le titre
    et le texte sous Linux, où le serveur de notifications freedesktop
    peut interpréter un balisage (liens, images). Aucun secret ni
    identifiant n'y figure. Un échec d'affichage (pas de service de
    notification) est seulement journalisé, sans le texte.
  - Risque restant accepté : certains serveurs de notifications rendent
    cliquable une adresse écrite en clair (par exemple dans un sujet). Rien
    n'est chargé sans clic, et le lien s'ouvre hors de Norelly.
  - Linux : dépendance à la libdbus du système, à l'exécution et à la
    compilation. Paquets `libdbus-1-3` (.deb) et `dbus-libs` (.rpm)
    déclarés dans `app/src-tauri/tauri.conf.json` ; `libdbus-1-dev` dans
    la CI (`ci.yml`, `nightly.yml`, `release.yml`), dans l'image de l'e2e
    (`app/e2e/Dockerfile`) et dans `premiers-pas.md`. La même libdbus sert déjà au trousseau
    (magasin Secret Service, choisi pour la même raison). Sa licence
    (AFL-2.1 ou GPL-2.0+, au choix) est prise sous AFL et la bibliothèque
    est liée dynamiquement : compatible avec l'ADR-009.
  - Windows : notification « toast » par WinRT (`tauri-winrt-notification`),
    sans D-Bus. Le nom passé par `appname` n'y sert pas et aucun
    identifiant d'application (`app_id`) n'est fixé : la notification est
    attribuée à l'identifiant par défaut de `notify-rust` (celui de
    Windows PowerShell), et non à Norelly. Effets : l'utilisateur voit
    « Windows PowerShell » comme origine, ce qui aide un autre programme
    à se faire passer pour Norelly ; couper les notifications de
    PowerShell coupe celles de Norelly, et inversement ; un clic sur la
    notification active l'application liée à cet identifiant (non
    vérifié sous Windows). Fixer l'identifiant de l'application
    (`io.github.gbourquet.Norelly`) suppose que l'installateur NSIS le
    pose sur le raccourci, et masquerait les notifications là où il n'est
    pas enregistré (lancement de développement) : correction à vérifier
    sur un Windows installé avant d'être faite.
  - L'application ne dépend plus d'aucune version de zbus : un retour de
    zbus 5 non maintenu, par une nouvelle dépendance, ferait de nouveau
    échouer `cargo deny`.
- **Alternatives écartées** :
  - exception RUSTSEC dans `deny.toml` : les crates concernés seraient
    livrés dans l'application, alors qu'un remplacement sans exception
    existe ;
  - plugin officiel `tauri-plugin-notification` : tire zbus 5 ; il
    exposerait en outre des permissions de plugin à l'interface, inutiles
    ici.
- **Réexamen** : revenir au plugin officiel quand zbus et ses crates
  (`zvariant`, `zbus_names`, `zvariant_derive`) seront de nouveau
  maintenus et acceptés par `cargo deny` sans exception. La même condition vaut pour
  `tauri-plugin-opener` (ADR-004).

## ADR-016 : messages Gmail présents dans plusieurs dossiers (`X-GM-MSGID`, fork d'imap-codec)

- **Statut** : Acceptée (2026-11-22). Décisions du mainteneur : fork
  d'`imap-types`/`imap-codec` en dépendance git figée par commit, seule
  source git admise par `deny.toml` ; ADR validé par avance, code dans la
  même livraison.
- **Contexte** : Gmail expose le même message dans « Tous les messages »
  et dans chaque dossier d'étiquette. La synchronisation traite chaque
  dossier séparément : le corps d'un même message est téléchargé autant
  de fois qu'il apparaît (premier tour d'un gros compte très long). Gmail
  attribue à chaque message un identifiant unique et stable,
  `X-GM-MSGID` (extension `X-GM-EXT-1`), le même dans tous les dossiers.
  `imap-types` 2.0.0-alpha.7 et `imap-codec` 2.0.0-alpha.9 (ADR-002)
  n'ont aucune variante pour `X-GM-MSGID`, ni générique : une réponse
  `FETCH` qui le contient n'est pas décodée.
- **Options** :
  - reconnaissance du même message : `X-GM-MSGID` ; Message-ID et taille ;
    ignorer « Tous les messages » ;
  - dépendance : attendre un correctif publié en amont ; fork en
    dépendance git ; copie vendue dans le dépôt ; extension maison hors
    du codec (réponse brute réanalysée).
- **Décision** :
  - **identifiant** : `X-GM-MSGID`, demandé avec les métadonnées
    **seulement** si le serveur annonce `X-GM-EXT-1` ; sans l'annonce,
    rien ne change (ni la commande, ni la lecture d'un `X-GM-MSGID` non
    sollicité). L'identifiant est enregistré par message (migration 29) ;
  - **réutilisation** (règle du domaine, `norelly_domain::gmail`) : avant
    de télécharger le corps d'un message, s'il porte un identifiant et
    que la session annonce `X-GM-EXT-1`, le corps et le texte cherchable
    d'un message **du même compte**, de **même identifiant** et de
    **même taille**, déjà téléchargé et hors copie provisoire d'une action
    en attente, sont recopiés au lieu d'être téléchargés. Les messages
    bruts sont rangés par empreinte de contenu et jamais supprimés message
    par message : deux messages qui partagent un même contenu stocké ne
    se gênent pas. Les drapeaux restent ceux de chaque dossier ;
  - **dépendance** : fork
    [`gbourquet/imap-codec`](https://github.com/gbourquet/imap-codec),
    branche `gmail-x-gm-msgid` partie exactement du tag
    `imap-codec/v2.0.0-alpha.9` (dont `imap-types` est identique au tag
    `imap-types/v2.0.0-alpha.7`), avec un seul commit : variantes
    `MessageDataItemName::XGmMsgId` et `MessageDataItem::XGmMsgId(u64)`,
    encodage et décodage (`X-GM-MSGID SP number64`), tests dans le style
    du projet, derrière une feature `ext_gmail` (rien ne change sans
    elle). Branché par `[patch.crates-io]` dans le `Cargo.toml` racine,
    `rev` = commit complet, ce qui l'applique aussi à la copie tirée par
    `imap-next` ; `norelly-imap` déclare `imap-codec` pour la seule
    feature `ext_gmail`. `deny.toml` n'admet que cette source git
    (`allow-git`), `unknown-git = "deny"` reste. Licence inchangée
    (`MIT OR Apache-2.0`, ADR-009).
- **Suivi de l'amont et retour à crates.io** : le correctif est proposable
  tel quel en amont (`duesee/imap-codec`). À chaque montée d'`imap-next`,
  `imap-codec` ou `imap-types` : rebaser la branche du fork sur le tag de
  la nouvelle version (nouvelle branche, nouveau commit figé). Dès qu'une
  version publiée contient `X-GM-MSGID` (quel qu'en soit le nom) :
  supprimer `[patch.crates-io]` et l'exception `allow-git`, adapter
  l'adaptateur IMAP, clore cette dérogation.
- **Risques** :
  - fork à maintenir à la main : les correctifs de sécurité de l'amont
    n'arrivent qu'au rebasage (avis surveillés par `cargo deny` sur le
    nom des crates, l'avis de l'amont reste visible) ;
  - dépôt git indisponible : compilation impossible sans cache local ;
    commit figé, donc pas de changement silencieux du code tiré ;
  - un serveur peut annoncer `X-GM-EXT-1` sans être Gmail, ou envoyer des
    identifiants faux : il ne peut alors qu'afficher, dans son propre
    compte, un corps qu'il a lui-même fourni ; la portée par compte et la
    taille identique exigée empêchent tout mélange entre comptes.
- **Alternatives écartées** :
  - ignorer « Tous les messages » : les messages archivés n'existent que
    là, ils disparaîtraient ;
  - réutiliser d'après Message-ID et taille : un expéditeur choisit son
    Message-ID, il pourrait faire afficher son contenu à la place d'un
    message légitime ;
  - attendre l'amont : délai inconnu (versions alpha) ;
  - copie vendue dans le dépôt : historique et provenance moins lisibles
    qu'un fork figé, et rien ne l'apparenterait à l'amont ;
  - réanalyse maison de la réponse brute : contourne le codec strict et
    fuzzé choisi par ADR-002.

## ADR-017 : site de présentation (Astro, dépôt séparé, VPS, domaine à nous)

- **Statut** : Acceptée (2026-11-22), choix du mainteneur.
- **Contexte** : Norelly n'a pas de site ; sa seule page publique est le
  dépôt GitHub. La vérification de l'application par Google, la
  candidature SignPath et la fiche winget demandent une page
  d'accueil et une politique de confidentialité publiées sur un domaine
  dont on prouve la propriété. Le site doit tenir la promesse du produit :
  aucun traceur, aucune statistique de visite, aucune ressource chargée
  chez un tiers.
- **Options** :
  - domaine : un domaine à nous ; `gbourquet.github.io` ;
  - hébergement : GitHub Pages ; Cloudflare Pages ; serveur du
    mainteneur ;
  - outil : Astro ; Zola ; HTML écrit à la main ;
  - emplacement : dossier `site/` de ce dépôt ; dépôt séparé.
- **Décision** :
  - **domaine** : **`norelly.fr`**, déjà acheté par le mainteneur chez
    Bookmyname (Scaleway) ; le mainteneur règle le DNS ;
  - **hébergement** : le VPS Hostinger du mainteneur, en HTTPS. Le site
    y est publié par un workflow GitHub Actions, en `rsync` sur SSH, avec
    une clé dédiée au déploiement, un utilisateur limité au dossier du
    site et l'empreinte du serveur figée (`known_hosts` en secret, jamais
    d'acceptation automatique d'une clé inconnue). Aucun mot de passe ;
  - **outil** : **Astro** (licence MIT), site entièrement statique, sans
    JavaScript obligatoire, en français et en anglais. La télémétrie
    d'Astro est coupée partout (`ASTRO_TELEMETRY_DISABLED=1` en local et
    en CI). L'optimisation d'images n'est pas utilisée : `sharp`, dépendance
    optionnelle d'Astro qui embarque `libvips` sous LGPL-3.0, n'est pas
    installé ;
  - **emplacement** : un **dépôt séparé**. Le guide
    (`docs/utilisateur/{fr,en}/`), la politique de confidentialité
    (`docs/politique-de-confidentialite.md`) et les captures (générées par
    `pnpm -C app e2e`) restent ici, seule source : la construction du site
    les lit au **tag de la dernière version publiée** de Norelly, sans
    jamais les recopier. Le site décrit ainsi toujours la version que l'on
    peut télécharger.
- **Conséquences** :
  - le dépôt du site applique les règles de dépendances d'ADR-009
    (licences contrôlées, `pnpm audit`) et fige ses actions GitHub par
    empreinte, comme ce dépôt ;
  - une correction du guide n'apparaît sur le site qu'à la version
    suivante de Norelly ;
  - la sécurité du site dépend de l'administration du VPS par le
    mainteneur (mises à jour, certificat TLS, en-têtes HTTP).
- **Alternatives écartées** :
  - `gbourquet.github.io` : domaine partagé, dont Google ne peut pas faire
    vérifier la propriété ; adresse liée à l'hébergeur ;
  - GitHub Pages ou Cloudflare Pages : le mainteneur dispose déjà d'un
    serveur ; Cloudflare ajoute un compte et un tiers ;
  - Zola : moins souple pour proposer la bonne version selon le système
    sur la page « Télécharger » ;
  - HTML écrit à la main : le guide devrait être recopié et maintenu deux
    fois ;
  - dossier `site/` de ce dépôt : choix du mainteneur de garder le site à
    part de l'application.

## ADR-018 : agenda (modèle iCalendar, fuseaux, récurrences)

- **Statut** : Acceptée (2026-11-30). Les grandes lignes sont des
  décisions du mainteneur du 2026-11-30 ; le choix des crates
  (`calcard-next`, `jiff`), les noms des ports et les bornes, proposés par
  l'agent, ont été validés par le mainteneur le même jour.
- **Contexte** : Norelly ne gère que le courrier et les contacts. L'agenda
  ajoute des événements, plusieurs agendas, des récurrences, des fuseaux
  et des rappels. Le modèle conditionne la synchronisation CalDAV, les
  invitations par mail et l'import, qui viendront ensuite : il doit les
  accueillir sans reprise du schéma, comme le carnet calqué sur vCard
  (ADR-012).
- **Options** :
  - dates dans le domaine : types de date civile propres au domaine ;
    crate de dates (`jiff`, `chrono`) dans le domaine, ce qui dérogerait
    à `check-domain-deps.sh` ;
  - iCalendar et RRULE : crates existantes ; analyseur et expansion
    écrits pour le projet ;
  - expansion des récurrences : dans le domaine (avec les calculs de
    calendrier et de fuseaux) ; dans un adaptateur derrière un port ;
  - stockage des séries : règle et exceptions, occurrences calculées à la
    lecture ; occurrences matérialisées en base ;
  - base des fuseaux : celle du système ; embarquée dans le binaire.
- **Décision** :
  - **Dates dans le domaine** (décision du mainteneur) : types de date
    civile propres au domaine, sans dépendance (date, heure, date et
    heure, instant en secondes UTC, identifiant de fuseau IANA validé par
    sa forme). Le domaine ne lit jamais l'horloge : l'instant courant est
    reçu en paramètre. La conversion heure locale ↔ instant passe par un
    **port de fuseaux** (`TimeZones`), qui rend pour une heure locale
    trois cas : unique, dans un trou (passage à l'heure d'été) ou en
    double (retour à l'heure d'hiver). La règle qui choisit reste dans le
    domaine, celle de RFC 5545 (§ 3.3.5) : une heure dans un trou est
    décalée de la durée du trou, une heure en double prend la première
    occurrence. Pas de dérogation à `check-domain-deps.sh`.
  - **Modèle calqué sur iCalendar** (RFC 5545, propriétés de RFC 7986) :
    un événement garde son `UID`, sa `SEQUENCE`, son début et sa fin (ou
    sa durée) en date seule (journée entière), en heure flottante ou en
    heure d'un fuseau, sa règle `RRULE`, ses `RDATE`, `EXDATE` et ses
    occurrences modifiées (`RECURRENCE-ID`), ses rappels (`VALARM`). Les
    propriétés et paramètres inconnus sont conservés tels quels et
    réécrits, pour un aller-retour fidèle avec un serveur CalDAV ou une
    invitation.
  - **Analyse, écriture et expansion par la crate `calcard-next`**
    (Apache-2.0 ou MIT), sans ses fonctionnalités par défaut (pas de
    JMAP ni de jeux de caractères anciens), version figée exactement
    (`=3.x.y`) et montée délibérément. Elle lit et écrit iCalendar en
    gardant les propriétés inconnues, résout les `VTIMEZONE`
    propriétaires (Outlook, Exchange) vers les fuseaux IANA, et développe
    les récurrences (`RRULE`, `RDATE`, `EXDATE`, `RECURRENCE-ID`) entre
    deux instants avec un nombre maximal d'occurrences
    (`expand_dates_between`).
  - **Fuseaux par la crate `jiff`** (MIT ou Unlicense), avec la base IANA
    **embarquée** dans le binaire (`tzdb-bundle-always`, décision du
    mainteneur) : même résultat sous Windows et Linux, base mise à jour
    avec les versions de Norelly. Même version majeure que celle de
    `calcard-next`, pour une seule copie de la base.
  - **Expansion dans l'adaptateur** : **dérogation à l'ADR-008 validée
    par le mainteneur le 2026-11-30**. Les occurrences d'une série sur
    une période sont calculées par un port (`RecurrenceExpander`) avec sa
    suite de contrat, jouée contre son faux et contre l'adaptateur. Le
    domaine garde les règles d'édition : validation d'un événement et
    d'une règle saisie, découpage d'une série (« celui-ci et les
    suivants »), exceptions (« cet événement »), choix des rappels.
  - **Expansion bornée**, contre une `RRULE` démesurée reçue d'un fichier
    ou d'un serveur : période demandée limitée (une vue mois ou une page
    du planning), nombre d'occurrences par série et par période limité ;
    une série qui dépasse la borne est tronquée et signalée, jamais
    calculée sans fin. Les valeurs exactes sont fixées par le banc du
    stockage.
  - **Récurrences stockées comme règle et exceptions** (décision du
    mainteneur) dans SQLite ; les occurrences sont calculées à la
    lecture. Le banc des lectures par période (milliers d'événements et
    de séries) dira s'il faut un jour matérialiser.
  - **Agendas** (décision du mainteneur) : chaque compte mail a un agenda
    principal créé d'office et peut en avoir d'autres ; un agenda « Sur
    cet ordinateur » existe hors compte (usage sans compte, abonnements).
    Chaque agenda a un nom, une couleur et un état affiché ou masqué.
  - **Architecture** :
    - domaine : un module `calendar` (types de date civile, événement et
      règle validés, découpage de série, exceptions, rappels dus) et les
      ports `TimeZones`, `RecurrenceExpander`, `CalendarCodec` (lecture
      et écriture iCalendar, pour l'import, les invitations et CalDAV),
      `CalendarStore` (écritures) et `CalendarQuery` (lecture d'écran
      par période, pagination par curseur pour le planning) ;
    - un nouvel adaptateur `crates/adapters/calendar`, seul à dépendre de
      `calcard-next` et de `jiff`, qui implémente `TimeZones`,
      `RecurrenceExpander` et `CalendarCodec` ;
    - `sqlite` : nouvelles tables (agendas, événements, exceptions,
      rappels), `CalendarStore` et `CalendarQuery` ; `CalendarQuery` rend
      les événements simples de la période et les séries qui la
      recoupent, dont le cas d'usage fait calculer les occurrences par
      `RecurrenceExpander` (un adaptateur n'en appelle jamais un autre) ;
    - cas d'usage dans `application`, commandes dans `app/src-tauri`,
      vues dans `app/src`.
  - **Navigation** (décision du mainteneur) : bascule Courrier / Agenda /
    Tâches dans la même fenêtre, par des boutons visibles.
  - **Rappels** (décision du mainteneur) : seulement quand Norelly tourne,
    par les notifications natives (ADR-015) ; les rappels manqués
    pendant que l'application était fermée sont présentés au démarrage,
    regroupés. Aucun processus résident ni tâche planifiée du système.
- **Conséquences** :
  - Nouvelles dépendances livrées : `calcard-next` (et `ahash`,
    `hashify`, `encodify`, `thiserror`) et `jiff` avec sa base de
    fuseaux (environ 200 Ko de données dans le binaire). `cargo deny` passe
    sans exception (vérifié le 2026-11-30).
  - `calcard-next` est le fork de `calcard` (Stalwart Labs), repris par un
    seul mainteneur après l'archivage du dépôt d'origine (2026-11) :
    risque de maintenance. Le code vient d'un serveur de production
    (Stalwart). Parade : version figée, cibles de fuzzing propres à
    Norelly (`fuzz/fuzz_targets/ical_parse.rs`,
    `fuzz/fuzz_targets/rrule_expand.rs`), suite de contrat des ports ;
    si le fork s'arrête, Norelly le reprend à son compte (licence
    permissive, précédent de l'ADR-016) ou remplace l'adaptateur sans
    toucher au domaine.
  - Les entrées iCalendar (fichier, invitation, serveur) sont hostiles :
    taille lue bornée avant l'analyse, nombre de composants et
    d'occurrences bornés, texte toujours affiché échappé. Le nouvel
    adaptateur est un fichier sensible (revue de sécurité). Le codec ne
    garde ni propriété à valeur unique en double ni composant imbriqué
    hors `VALARM` (et RFC 9073) dans un VEVENT, et ne lit ni n'écrit le
    lien vers le mail d'origine, propre au poste.
  - Coût du calcul des occurrences borné par série et par passage, par un
    budget déterministe : `calcard-next` parcourt les occurrences
    possibles de chaque période de la règle depuis le début de la série,
    cherche l'occurrence suivante jusqu'à cent mille périodes vides, et
    avance une règle plus fine que le jour pas à pas jusqu'à la
    prochaine heure admise. Le domaine refuse une règle de plus de 5 000
    occurrences possibles par période (`MAX_RULE_CANDIDATES_PER_PERIOD`,
    majorant tiré des parties `BYxxx`) ; l'adaptateur avance le début
    d'une série sans `COUNT` jusqu'à au plus `MAX_REBASE_LEAD_SECONDS`
    (et une période de la règle) avant la période. Le domaine majore le
    travail du calcul d'un objet sur une période (`expansion_cost`, en
    pas d'environ 5 ns en release : appel, périodes traversées selon la
    fréquence, occurrences possibles) ; ce majorant est infini pour une
    règle dont il ne borne pas l'écart entre deux occurrences (plus fine
    que le jour avec `BYMONTHDAY`, `BYYEARDAY` ou `BYSETPOS`, ou filtrée
    par l'heure, la minute, avec un intervalle qui ne divise pas la
    minute, l'heure). Un passage (vue, page du planning, page de
    recherche, passage du planificateur des rappels, revalidation d'une
    occurrence, comptage avant le découpage d'une série) calcule les
    objets les moins coûteux d'abord tant que la somme de leurs coûts
    tient dans `MAX_EXPANSION_COST` (20 millions de pas : au plus 0,1 s
    mesuré en release, règles hostiles de la revue seules ou cumulées
    comprises ; un agenda ordinaire de mille séries en coûte environ
    3 millions) ; les autres sont signalés en échec, sans calcul. Une
    série coûte donc au plus un passage, et un passage au plus son
    budget. Le calcul d'un passage se fait hors du runtime async
    (`spawn_blocking`). Une série comptée dense ou très ancienne peut
    ainsi être en échec : le budget est préféré à la conversion de
    `COUNT` en `UNTIL` (elle changerait la règle, donc l'aller-retour
    avec un serveur) et à un budget d'itérations dans `calcard-next`
    (il faudrait le reprendre à notre compte).
  - Le domaine reçoit les fuseaux par un port : les tests du domaine
    utilisent le faux de `test-support`, avec des fuseaux à changement
    d'heure écrits à la main.
  - Abonnements par lien (décision du mainteneur, 2026-12-03) : le lien
    d'un flux, qui porte souvent un jeton d'accès, est un secret rangé au
    trousseau (`SecretStore`, clé `calendar-feed-link:<lien>`, avec le
    repli fichier consenti de la dérogation du 2026-11-02 sous ADR-002),
    jamais dans SQLite ; la base n'en garde que l'origine et une empreinte
    SHA-256 unique (migration 36). L'identifiant du lien est propre à
    l'abonnement et jamais repris (`AUTOINCREMENT`), au contraire de celui
    d'un agenda : un abonnement ne lit jamais le lien d'un abonnement
    supprimé, et l'effacement des liens d'abonnements supprimés ne touche
    jamais celui d'un abonnement vivant. Un lien n'est tenu pour effacé
    que si le trousseau du système l'a effacé ; sinon il reste à effacer.
    L'empreinte est calculée par l'adaptateur SQLite (`sha2`, déjà dans le
    workspace) : le domaine ne dépend d'aucune crate de hachage et ne
    fournit que l'adresse mise en forme.
- **Alternatives écartées** :
  - `calcard` (Stalwart Labs) : dépôt archivé ; dépend de `chrono-tz`,
    déclaré non maintenu (RUSTSEC-2026-0555), que `cargo deny` refuse ;
  - `rrule`, `rrule2`, `recurrence` : dépendent de `chrono-tz`, même
    refus ;
  - `icalendar` : analyse et écriture seulement, son expansion passe par
    `rrule` ; il faudrait écrire l'expansion pour le projet ;
  - `kernoid-pim` : très récent, sans utilisateurs connus, et exige
    Rust 1.94 alors que le workspace annonce 1.90 ;
  - dates par une crate dans le domaine : dérogation à
    `check-domain-deps.sh` refusée par le mainteneur ;
  - base des fuseaux du système : absente ou différente sous Windows,
    résultats différents d'un poste à l'autre.

## ADR-019 : synchronisation de l'agenda par CalDAV (agenda en ligne d'un compte mail)

- **Statut** : Acceptée (2026-12-04), validée par le mainteneur avant le
  code, avec les deux points qu'elle laissait ouverts (mot de passe du
  courrier réutilisable, hôtes autorisés d'iCloud). Décisions du mainteneur du 2026-11-30 : agenda en ligne
  relié au compte mail et réglé depuis son menu (Google par sa connexion
  OAuth, Microsoft par Graph, les autres par une adresse CalDAV découverte
  et un mot de passe d'application) ; la dernière modification gagne ;
  tout l'historique est synchronisé, suivi par ETag et par `sync-token`
  quand le serveur le propose. Le reste (rattachement des agendas,
  découverte, invitations, fréquence, bornes), proposé par l'agent, a
  été validé par le mainteneur le 2026-12-04.
- **Contexte** : l'agenda est local (ADR-018) : chaque compte mail a un
  agenda principal et peut en avoir d'autres, un agenda « Sur cet
  ordinateur » existe hors compte. L'utilisateur veut retrouver ses
  rendez-vous sur son téléphone et sur le web (Google Agenda, Fastmail,
  iCloud, Nextcloud, Synology…), dans les deux sens. L'ADR-014 a posé un
  client WebDAV pour le carnet, mais avec **un seul** carnet distant et un
  compte CardDAV **indépendant** des comptes mail ; un agenda en ligne a
  d'autres besoins : plusieurs agendas par compte, agendas en lecture
  seule, invitations que le serveur peut envoyer lui-même (RFC 6638), et
  un utilisateur qui pense « mon agenda Gmail », pas « un serveur
  CalDAV ».
- **Options** :
  - rattachement : compte CalDAV indépendant (comme le carnet) ; agenda en
    ligne porté par le compte mail ;
  - transport : CalDAV partout ; CalDAV et Microsoft Graph ;
  - adresse : saisie par l'utilisateur ; découverte depuis l'adresse mail
    (`/.well-known/caldav`, enregistrement SRV `_caldavs._tcp`, table des
    fournisseurs) ;
  - suivi des changements : ETag seul (ADR-014) ; `sync-token`
    (RFC 6578) ; `getctag` ;
  - invitations : toujours par mail (iMIP, epic invitations) ; par le
    serveur (RFC 6638) quand il le propose.
- **Décision** :
  - **Agenda en ligne porté par le compte mail** (décision du
    mainteneur) : « Relier l'agenda en ligne » dans le menu « ⋯ » du
    compte. Réglages (type, adresse, identifiant) enregistrés sur le
    compte, secret au trousseau ; un compte relie **un** service d'agenda
    en ligne, qui peut offrir **plusieurs** agendas. C'est un **écart
    assumé à l'ADR-014** : le carnet reste un compte CardDAV indépendant,
    inchangé ici. Rattacher plus tard le carnet au compte mail de la même
    façon serait possible (mêmes réglages, même découverte), mais fera
    l'objet d'une décision à part.
  - **Trois façons de se relier, un seul modèle** :
    - **Google** : CalDAV (`apidata.googleusercontent.com`) avec la
      connexion OAuth du compte (ADR-013), scope
      `https://www.googleapis.com/auth/calendar` demandé en plus du scope
      de messagerie (autorisation incrémentale, nouveau consentement de
      l'utilisateur). Origine fixée dans la configuration du fournisseur,
      sans découverte ; jeton présenté à cette seule origine. Proposé
      seulement après la vérification de l'application par Google (scope
      sensible).
    - **Microsoft 365 et Outlook.com** : Microsoft Graph (pas de CalDAV),
      avec la connexion OAuth du compte. Le transport et la traduction
      Graph ↔ modèle iCalendar feront l'objet d'un complément à cet ADR
      avec leur ticket ; le rattachement, le suivi, les conflits et les
      garde-fous ci-dessous s'appliquent tels quels.
    - **Les autres** : CalDAV, HTTP Basic sur HTTPS, mot de passe
      d'application au trousseau (clé `caldav:<compte>:password`). Le
      formulaire propose « Utiliser le même mot de passe que pour le
      courrier » (coché d'office) : Rust recopie alors le secret IMAP,
      l'interface ne le voit jamais (validé par le mainteneur).
  - **Découverte depuis l'adresse mail** (autres fournisseurs) :
    l'utilisateur n'a rien à saisir dans le cas courant. Sont essayés dans
    l'ordre : enregistrement SRV `_caldavs._tcp.<domaine>` (par le port
    `SrvResolver` de l'autodécouverte, appelé par le cas d'usage : aucun
    adaptateur n'en appelle un autre), `https://<domaine>/.well-known/caldav`
    (RFC 6764), puis une table de fournisseurs connus dans le domaine
    (`fastmail.com` → `caldav.fastmail.com`, `icloud.com`, `me.com`,
    `mac.com` → `caldav.icloud.com`…). Sans résultat, l'adresse du
    serveur est demandée, comme pour le carnet. La découverte suit
    `current-user-principal`, `calendar-home-set` et liste les agendas
    (`resourcetype` `calendar`, `displayname`, couleur Apple
    `calendar-color`, `supported-calendar-component-set`,
    `current-user-privilege-set`). Identifiant proposé : l'adresse mail.
  - **Choix des agendas** : la liste des agendas du serveur est présentée
    avec des cases, **toutes cochées** ; les agendas qui n'acceptent pas
    d'événements (`VTODO` seuls : tâches, epic Tâches) ne sont pas
    proposés. L'agenda par défaut du serveur
    (`schedule-default-calendar-URL`, sinon le premier) est relié à
    l'agenda **principal** du compte ; chaque autre agenda coché devient
    un agenda du compte (nom et couleur du serveur, modifiables ici sans
    les renvoyer). Les autres agendas locaux du compte restent locaux. Un
    agenda sans droit d'écriture (`write-content` absent) est en
    **lecture seule** dans Norelly, comme un abonnement. Un agenda relié
    est l'un de ceux que la dernière découverte a proposés pour ce compte
    (mémoire en Rust), jamais une adresse fournie par l'interface.
    **Listes de tâches** (complément du 2026-12-04, décision du
    mainteneur) : les collections qui acceptent les `VTODO` sont
    proposées, dans le même écran et avec des cases, comme **listes de
    tâches** du compte. Les points suivants sont des **propositions de
    l'agent, à valider par le mainteneur** :
    1. une collection n'est une liste de tâches que si son
       `supported-calendar-component-set` cite `VTODO` ; ensemble absent :
       agenda seulement ;
    2. une collection mixte (`VEVENT` et `VTODO`) est proposée deux fois,
       comme agenda et comme liste de tâches ; chaque lien ne reprend que
       sa part et laisse l'autre de côté sans y toucher (rien n'est
       supprimé) ;
    3. les listes sont toutes cochées, chacune reliée à une **nouvelle**
       liste de tâches locale (nom du serveur, suivi d'un numéro s'il est
       pris) ; « Mes tâches » reste locale ; on peut ne choisir que des
       listes ;
    4. les listes n'appartiennent à aucun compte : délier l'agenda en
       ligne, supprimer le compte ou supprimer ici une liste reliée oublie
       le lien et garde les listes et leurs tâches ici (sauf la liste
       supprimée), sans rien supprimer sur le serveur ;
    5. une liste sans droit d'écriture est en lecture seule ici, comme un
       agenda en lecture seule : ses tâches ne se créent, ne se modifient,
       ne se cochent ni ne se suppriment (refus du stockage, interface en
       consultation), seule la synchronisation les écrit ; la liste
       elle-même se renomme et se supprime ici ;
    6. si les listes choisies ne peuvent pas être reliées, toute la
       liaison est défaite (mot de passe compris) ;
    7. deux versions d'une tâche qui ne diffèrent que par `DTSTAMP`,
       `LAST-MODIFIED` ou le lien vers un mail (propre au poste, jamais
       envoyé ni repris du serveur) sont égales.
  - **Délier** l'agenda en ligne garde les événements ici (les agendas
    redeviennent locaux au compte) et ne supprime rien sur le serveur ;
    supprimer le compte supprime ses agendas locaux (ADR-018), rien sur le
    serveur. Le secret est effacé du trousseau dans les deux cas.
  - **Transport** : extension de l'adaptateur **`crates/adapters/webdav`**
    (client CalDAV à côté du client CardDAV, XML et HTTP communs),
    **aucune dépendance nouvelle**. Même politique qu'ADR-014 : HTTPS
    seulement, vérification de la plateforme sans exception, ni cookies ni
    `Referer`, User-Agent neutre, identifiants jamais dans l'adresse,
    secret envoyé seulement à l'**origine** de l'adresse découverte et
    après un 401 (Basic) ; toute adresse citée par le serveur revalidée
    par le domaine ; redirections suivies en découverte seulement, même
    origine, 3 au plus ; DTD refusée.
  - **Origine d'iCloud** (validée par le mainteneur ; question laissée
    ouverte par l'ADR-014) : iCloud renvoie les agendas sur
    `pNN-caldav.icloud.com`. La table des fournisseurs du domaine déclare,
    pour un fournisseur, les hôtes autorisés à recevoir le secret (pour
    iCloud : `caldav.icloud.com` et `p<chiffres>-caldav.icloud.com`) ;
    aucune autre exception, jamais une règle générale de « même
    domaine ».
  - **Suivi des changements** : par agenda, `sync-collection` (RFC 6578)
    quand le serveur l'annonce (`supported-report-set`), avec son jeton ;
    jeton refusé (`valid-sync-token`) : retour à la liste complète. Sinon
    `getctag` (extension répandue) pour savoir sans liste qu'un agenda n'a
    pas changé, puis la liste `PROPFIND` (profondeur 1, `getetag`) comme
    le carnet. Les objets nouveaux ou changés sont lus par
    `calendar-multiget` (20 par requête). L'unité est la **ressource**
    CalDAV : un objet d'agenda (événement seul, ou série et ses
    occurrences modifiées), qui correspond à `calendar_objects`.
  - **Tout l'historique** (décision du mainteneur) : aucune fenêtre de
    dates, ni à la première synchronisation ni ensuite.
  - **Écritures** conditionnelles comme le carnet : création
    `If-None-Match: *` (ressource nommée par l'`UID`, s'il a une forme
    sûre, sinon par un nom aléatoire), modification et suppression
    `If-Match`. Une écriture refusée (droits, 403, 412 en boucle) est
    comptée « laissée de côté » sans arrêter la synchronisation. L'objet
    est réécrit en entier depuis le modèle, qui garde déjà les propriétés
    et paramètres inconnus (ADR-018) ; `DTSTAMP` et `LAST-MODIFIED` sont
    mis à jour, `SEQUENCE` augmentée selon les règles d'iTIP déjà dans le
    domaine. Les marques propres au poste (lien vers le mail d'origine)
    ne partent jamais.
  - **Conflits : la dernière modification gagne** (décision du
    mainteneur), règle pure du domaine, horloge en paramètre, comme le
    carnet : date de modification locale (posée par la base à chaque
    écriture d'un objet) contre `LAST-MODIFIED` de l'objet du serveur (le
    plus récent de ses composants ; absent : modification constatée
    maintenant ; dans le futur : ramené à maintenant ; égalité : le
    serveur gagne). Un objet supprimé ici est daté ; une suppression sur
    le serveur ne l'est pas : un objet modifié ici depuis la dernière
    synchronisation est recréé sur le serveur.
  - **Rapprochement par `UID`** : un objet du serveur dont l'`UID` existe
    déjà, non relié, dans l'agenda local correspondant lui est relié
    (rien n'est écrit s'ils sont égaux, sinon la plus récente gagne). Vaut
    pour la première synchronisation (agenda principal déjà rempli) comme
    pour une invitation reçue par mail que le serveur a aussi placée dans
    l'agenda : pas de doublon.
  - **Invitations** (RFC 6638) : tant que le serveur n'envoie pas les
    invitations pour Norelly, Norelly garde l'envoi par mail (iMIP, déjà
    livré) et écrit `SCHEDULE-AGENT=CLIENT` sur l'organisateur et les
    participants des réunions qu'il enregistre sur le serveur, pour que
    celui-ci n'envoie rien de son côté (pas de double invitation). La
    tranche « invitations envoyées par le serveur » passera, pour un
    agenda dont le serveur annonce `calendar-auto-schedule`, à l'envoi
    par le serveur, sans iMIP. Google ne suit pas toujours
    `SCHEDULE-AGENT` : son comportement est vérifié sur un vrai compte
    avant d'ouvrir Google (tranche Google).
  - **Boîte de réception d'agenda** (complément du 2026-12-04, décision
    du mainteneur) : seuls les messages effectivement appliqués à
    l'agenda sont supprimés du serveur ; les autres (refusés, illisibles,
    sans effet) y restent pour les autres clients de l'utilisateur et sont
    sautés, par adresse et ETag retenues en mémoire, tant qu'ils ne
    changent pas.
  - **Contenu** : seuls les objets `VEVENT` sont repris ; un objet du
    serveur que l'agenda ne peut pas reprendre (`VTODO`, `VJOURNAL`,
    invalide, trop gros, refusé par les bornes de l'ADR-018) est
    **laissé de côté**, compté, revu quand il change, jamais supprimé du
    serveur.
    Les `VTODO` (complément du 2026-12-04, décision du mainteneur) sont
    repris dans les deux sens dans les listes de tâches reliées, par le
    même moteur (plan, ETag, rapprochement par `UID`, la dernière
    modification gagne d'après le `LAST-MODIFIED` du `VTODO`,
    garde-fous, bornes, propriétés inconnues gardées). Dans une liste,
    une ressource n'est reprise que si elle porte une seule tâche, sans
    événement ni méthode ; le reste est laissé de côté comme ci-dessus.
    Égalité de deux versions d'une tâche : proposition 7 de « Choix des
    agendas ».
  - **Garde-fous** (repris de l'ADR-014) : aucune suppression locale si
    la liste du serveur n'est pas sûre (réponse omise, liste vide) ou si
    elle en emporterait plus de la moitié au-delà de 10 ; un objet n'est
    repris ou écrit que sous le chemin de son agenda ; au plus 64 Mio
    téléchargés par passage, la suite au passage suivant.
  - **Bornes** : 25 000 objets par agenda, 100 agendas par compte, liste
    de 16 Mio, objet de 1 Mio, réponse de découverte de 1 Mio, profondeur
    XML de 32, délais de 10 s à la connexion et 120 s par requête.
  - **Quand** : au démarrage, puis toutes les 15 minutes tant que
    Norelly tourne, quelques secondes après une modification locale
    (regroupées), et à la demande (« Synchroniser maintenant » dans le
    menu du compte et dans l'agenda) ; une synchronisation à la fois par
    compte. Les rappels restent ceux de l'ADR-018 (seulement quand Norelly
    tourne).
  - **Architecture** :
    - domaine : un module `calendar::remote` (réglages validés, table des
      fournisseurs et hôtes autorisés, adresses citées revalidées,
      rapprochement et décision de synchronisation : à partir de l'état
      local, de l'état du serveur et de l'état à la dernière
      synchronisation, la liste des actions ; garde-fous ; bornes) ; port
      `CalDavClient` (découverte, liste ou `sync-collection`, lecture
      groupée, écritures conditionnelles), texte iCalendar brut, décodé
      par `CalendarCodec` dans le cas d'usage ; port de stockage du suivi
      (`CalendarSyncStore`) ;
    - `webdav` : `CalDavClient` ; `sqlite` : `CalendarSyncStore` ;
      `test-support` : faux client, suite de contrat jouée contre lui et
      contre l'adaptateur branché sur un faux serveur CalDAV en HTTPS ;
    - `application` : cas d'usage `SyncAccountCalendars` (un par compte,
      hors de l'acteur IMAP du compte), relier, délier ; commandes et
      menu du compte dans `app`.
- **Conséquences** :
  - une migration : réglages de l'agenda en ligne d'un compte (type,
    adresse, identifiant ; jamais le secret), agendas distants reliés
    (adresse, droit d'écriture, jeton de synchronisation, `getctag`),
    ressources connues (adresse, ETag, état à la dernière
    synchronisation), date de modification des objets et date de
    suppression d'un objet relié posées par déclencheurs, comme le
    carnet ; les objets d'avant la migration valent 0 : à la première
    synchronisation, la version du serveur l'emporte ;
  - nouveaux fichiers sensibles (revue de sécurité) : client CalDAV de
    `webdav`, `calendar::remote` du domaine, migration ;
  - tests : pas de serveur réel en conteneur (Radicale, Baïkal, Xandikos
    sont sous GPL, comme pour l'ADR-014) ; faux serveur CalDAV dans
    `test-support` pour les tests Rust et faux serveur Node.js pour l'e2e,
    certificats d'une autorité de test ; le comportement de Google,
    Fastmail et iCloud est vérifié à la main par le mainteneur avant la
    livraison de chaque fournisseur ;
  - Google demande la vérification de l'application (scope sensible) et
    l'activation de l'API CalDAV dans le projet Google Cloud de Norelly ;
  - l'ADR-014 garde son compte CardDAV indépendant : deux modèles de
    rattachement coexistent jusqu'à une décision sur le carnet.
- **Alternatives écartées** :
  - compte CalDAV indépendant (comme le carnet) : demande à l'utilisateur
    une adresse de serveur et un identifiant qu'il ne connaît pas, et ne
    sait pas utiliser la connexion Google ou Microsoft déjà faite ;
  - Microsoft par CalDAV : Outlook.com et Microsoft 365 ne le proposent
    pas ;
  - bibliothèque CalDAV : aucune en Rust à licence permissive et
    maintenue qui suive la politique de transport de l'ADR-014 ; le
    client WebDAV du carnet en fait déjà l'essentiel ;
  - synchronisation d'une fenêtre de dates : contraire à la décision du
    mainteneur, et une série commencée avant la fenêtre serait mal
    reprise ;
  - invitations toujours par le serveur : tous ne le proposent pas, et
    les invitations par mail sont déjà livrées.
- **Complément (2026-12-04, décisions du mainteneur après la revue de
  sécurité)** : l'hôte qui reçoit le secret pendant la découverte.
  - **Ordre de découverte** : la table des fournisseurs connus passe
    **avant** l'enregistrement SRV ; viennent ensuite la cible SRV
    (adresse bien connue, puis racine), puis l'adresse bien connue et la
    racine du serveur saisi (ou proposé). Aucun enregistrement SRV n'est
    cherché quand le serveur saisi est celui d'un fournisseur connu
    (`srv_lookup_wanted`) : le serveur proposé par le formulaire n'est
    jamais détourné par un DNS non authentifié. Un refus `401` ou `403`
    d'une adresse essayée avec le secret arrête la découverte, même reçu
    avant tout envoi du secret (`403` direct, ou `401` sans défi Basic,
    le secret ne partant qu'après un défi `401` Basic) : le secret ne
    part pas vers un second hôte. Seul ce refus l'arrête : une adresse
    absente (`404`), une erreur du serveur (`5xx`) ou une réponse sans
    agenda laissent essayer l'adresse suivante, qui reste soumise à
    `requires_host_confirmation`. Un hôte à confirmer, sondé sans
    identifiants, qui refuse ainsi (`403`, ou `401` sans défi Basic)
    n'a rien reçu ni demandé en Basic : l'adresse suivante est essayée.
    Remplace l'ordre « SRV, adresse bien connue,
    fournisseurs » de la décision ci-dessus.
  - **Hôte à confirmer** (un seul mécanisme, règle pure du domaine
    `requires_host_confirmation`) : le secret ne part sans question que
    vers un hôte sûr. Une cible SRV qui n'est ni l'origine saisie (même
    hôte et même port) ni un hôte du fournisseur connu du domaine n'est
    retenue qu'après une
    confirmation explicite, même dans le domaine de l'adresse mail (qui
    peut héberger les sous-domaines de ses utilisateurs) et même avec un
    mot de passe d'application saisi, le DNS n'étant pas authentifié ;
    quand le mot de passe du courrier est réutilisé, il n'est envoyé sans
    question qu'au serveur et aux hôtes autorisés du fournisseur connu du
    domaine (pas à l'hébergeur web du domaine, ni à une cible SRV du
    domaine). Ailleurs, la découverte sonde l'adresse **sans
    identifiants** (port `CalDavClient::probe`) ; si elle répond comme un
    serveur d'agenda (défi `401` Basic ou réponse `207`), la découverte
    s'arrête sur l'état « confirmation requise (hôte) » **avant tout
    envoi du secret**, et l'interface montre cet hôte avec deux boutons
    (« Envoyer le mot de passe à ce serveur », « Ne pas envoyer »).
    L'hôte confirmé est celui que Rust a gardé dans la découverte en
    cours : les commandes de confirmation et de refus reçoivent l'hôte
    montré et l'identifiant opaque de l'étape qui l'a montré, seulement
    pour les comparer à ceux-ci (refus sans rien envoyer ni retirer s'ils
    diffèrent : rejeu, réponse hors séquence ou d'une recherche
    précédente), jamais comme adresse.
    « Ne pas envoyer » écarte cette origine pour toute la découverte et
    continue avec l'adresse suivante (commande
    `skip_online_calendar_host`) ; la découverte n'échoue que s'il ne
    reste rien. Une seule étape à la fois par compte, et une étape lente
    d'une découverte remplacée ou oubliée n'est jamais remise par-dessus
    (numéro de découverte) ; son exploration s'arrête avant la requête
    suivante, et la liaison n'oublie que la découverte qu'elle relie.
    Sans confirmation, aucune requête
    authentifiée vers cet hôte. Un mot de passe d'application saisi part
    sans question vers le serveur saisi (ou proposé) et vers une cible
    SRV de même origine (hôte et port) que lui.
  - **Compte OAuth** : « même mot de passe que le courrier » est refusé
    par le cas d'usage (code `online_calendar_mail_password_oauth`) et la
    case n'est pas proposée : la clé du courrier d'un compte OAuth garde
    son jeton de rafraîchissement, qui ne part jamais vers un serveur
    d'agenda.
  - **Échéance** : la découverte en cours (mot de passe compris) est
    gardée en mémoire 10 minutes au plus après sa dernière étape
    (`DISCOVERY_TTL_SECONDS`, horloge reçue en paramètre), purgée pour
    tous les comptes à chaque découverte et à chaque réveil du
    planificateur de synchronisation (une fenêtre restée ouverte ne garde
    pas le secret au-delà : sans fermeture de la fenêtre ni nouvelle
    découverte, le secret d'une découverte échue reste en mémoire jusqu'au
    réveil suivant du planificateur, soit environ 10 + 5 minutes,
    davantage si une synchronisation longue retarde ce réveil), et oubliée
    dès la fermeture de la fenêtre (commande
    `forget_online_calendar_search`) ou quand plus aucune adresse ne
    reste à essayer.
  - **Lectures trop longues** : au plus `MAX_READ_TIMEOUTS_PER_SYNC`
    objets du serveur abandonnés faute de temps par synchronisation d'un
    compte (une lecture abandonnée ne s'interrompt pas) ; au-delà, les
    objets restants sont remis au passage suivant, jamais supprimés.
