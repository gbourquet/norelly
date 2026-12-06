# Modèle de données et protocoles personnalisés

[← Documentation technique](README.md)

## Emplacements

Dossier de données de l'application (`app_data_dir` de Tauri, identifiant
`io.github.gbourquet.Norelly`) :

| Chemin | Contenu |
|---|---|
| `norelly.sqlite3` (+ `-wal`, `-shm`) | Base SQLite unique, tous comptes (ADR-003) |
| `accounts/<compte>/…` | Messages bruts `.eml.zst` par empreinte de contenu (`BlobStore`) et données locales du compte |
| `contact-photos/<aa>/<empreinte>.jpg` | Photos de contact réencodées (JPEG d'au plus 256 px, 1 Mio au plus), nommées par l'empreinte SHA-256 de leur contenu, revérifiée à la lecture (`ContactPhotoStore`, `FsContactPhotoStore`) ; communes à tous les comptes comme le carnet ; écriture atomique (une photo déjà présente est réhorodatée) ; ménage (au démarrage, après une suppression ou une fusion) des photos qu'aucun contact ne porte plus et enregistrées depuis au moins `PHOTO_SWEEP_MIN_AGE` (10 min : celles d'un import en cours, même d'une autre instance, sont épargnées), sans suivre de lien |
| `norelly.log` (+ `norelly.log.1`) | Journaux de l'application (niveau INFO au plus), 2 Mio par fichier, une seule archive, droits 0600 (`app/src-tauri/src/logs.rs`) ; aucun secret ni contenu de message, mais serveurs, noms de dossiers et parfois adresses |
| `mots-de-passe.json` | Seulement en dérogation (aucun trousseau, consentement) : secrets en clair, droits 0600, écriture atomique |

Dossier de cache : `pieces-jointes/` (pièces ouvertes, dossier privé).
Aucun secret n'est en base : les mots de passe sont dans le trousseau du
système.

## Base SQLite

- `rusqlite` avec SQLite embarqué, mode **WAL**, **un seul rédacteur** et un
  pool de **4 lecteurs** (`crates/adapters/sqlite/src/lib.rs`).
- Migrations : `rusqlite_migration`, fichiers
  `crates/adapters/sqlite/migrations/NNNN_nom.sql`, listés dans
  `migrations()`. **Une migration publiée n'est jamais modifiée** : on en
  ajoute une. Seule dérogation (ADR-003, validée par le mainteneur) :
  l'étape Rust de la migration 18, corrigée pour ne plus bloquer
  l'ouverture sur une clé d'adresse en collision ; son fichier SQL est
  inchangé.
- Test `upgrade_from_every_previous_version_keeps_data` : montée de version
  depuis chaque version précédente, données conservées.
- Requêtes : **paramètres liés uniquement** ; une constante interpolée porte
  le commentaire `sql-const` (`scripts/check-sql.sh`).
- `integrity_problems` (commande `integrity-check`) vérifie aussi l'index de
  recherche.

### Migrations

| Version | Fichier | Ajoute |
|---|---|---|
| 1 | `0001_accounts.sql` | `accounts` (adresse, nom, serveurs), `certificate_exceptions` (hôte, empreinte) |
| 2 | `0002_mail.sql` | `mailboxes` (rôle, état de synchronisation : UIDVALIDITY, HIGHESTMODSEQ, UIDNEXT), `messages` (UID, drapeaux, métadonnées, index `(dossier, date DESC)`), `message_parts` |
| 3 | `0003_conversations.sql` | `conversations`, `conversation_links` (identifiants connus), `conversation_mailboxes` (agrégats par dossier, index par dossier et par rôle pour la boîte unifiée), déclencheurs ; `remote_image_senders` (expéditeurs autorisés), `settings` |
| 4 | `0004_actions.sql` | `messages.hidden` (application optimiste), `pending_ops` (file durable), `action_settings` (dossier d'archives de repli) ; agrégats ignorant les messages masqués ou `\Deleted` |
| 5 | `0005_placeholder_copies.sql` | `messages.pending_op` : copies provisoires des messages déplacés (UID synthétique en haut de l'espace, ignorées par la synchronisation) |
| 6 | `0006_compose.sql` | `drafts` (document JSON revalidé, révision, copie distante), `draft_remote_trash`, `outbox` (`raw` sans Bcc, `sent_copy` avec Bcc, état) |
| 7 | `0007_search.sql` | `message_texts` (sujet, expéditeur, destinataires, texte) et index FTS5 à contenu externe `message_search` (`unicode61 remove_diacritics 2`, préfixes 2 et 3), tenus par déclencheurs ; indexation des messages existants |
| 8 | `0008_remote_copy_mailbox.sql` | boîte enregistrée avec chaque copie distante de brouillon |
| 9 | `0009_folder_counts.sql` | index couvrant `(mailbox_id, hidden, flags)` pour les compteurs de l'arbre |
| 10 | `0010_scheduled_send.sql` | envoi différé : échéance et contenu du brouillon dans `outbox` |
| 11 | `0011_contacts.sql` | carnet d'adresses unique (ADR-012) : `contacts` (champs vCard, favori, `sort_key` et `search_text` calculés par le domaine, index de tri), `contact_emails` (`address_key` unique dans le carnet, une seule préférée par contact), `contact_phones` ; cascade à la suppression d'un contact |
| 12 | `0012_contact_lists.sql` | listes de diffusion du carnet (ADR-012) : `contact_lists` (`name_key`, nom en minuscules calculé par le domaine, unique et ordonnant la liste ; celle d'une liste illisible dont le nom est repris est remplacée par une clé libre commençant par un caractère de contrôle (`\u{1}<id>`), jamais celle d'un nom, le reste de la ligne intact (la clé se recalcule depuis le nom) ; libération définitive, y compris pour une liste écartée par une règle plus stricte d'une autre version, journalisée par l'identifiant seul ; `bcc`), `contact_list_members` (contacts dans l'ordre de la liste, chacun une fois) ; cascade à la suppression d'une liste ou d'un contact |
| 13 | `0013_oauth_accounts.sql` | `accounts.oauth_provider` (`microsoft`, ou `NULL` pour un compte à mot de passe) : compte connecté par OAuth ; le jeton de rafraîchissement reste dans le trousseau, sous la clé IMAP du compte |
| 14 | `0014_oauth_google.sql` | `accounts.oauth_provider` accepte aussi `google` : la colonne est remplacée par une colonne de même nom à la nouvelle contrainte `CHECK` (ajout, recopie, `DROP COLUMN`, `RENAME COLUMN`), sans reconstruire `accounts` ni toucher à ses dépendances en cascade |
| 15 | `0015_outbox_interruptions.sql` | `outbox.failure` accepte aussi `encryption_interrupted` (connexion coupée ou bloquée avant le chiffrement, à plusieurs reprises) et `authentication_interrupted` (connexion coupée pendant l'authentification) : une contrainte de table cite la colonne, la table `outbox` est donc reconstruite (copie des lignes, numérotation `sqlite_sequence` conservée, index `outbox_by_account` recréé) ; aucune table ne la référence |
| 16 | `0016_outbox_unresponsive.sql` | `outbox.failure` accepte aussi `unresponsive` (serveur joint puis muet, ou connexion coupée, une fois le chiffrement en place) et `microsoft_smtp_disabled` (refus `535 5.7.139`) : table `outbox` reconstruite comme en version 15 (lignes, numérotation et index conservés) |
| 17 | `0017_oauth_subject.sql` | `accounts.oauth_subject` : identifiant stable du compte chez son fournisseur OAuth (`oid` de Microsoft), qui le reconnaît aux reconnexions même si son adresse principale change ; `NULL` pour un compte à mot de passe ou Google, ou un compte Microsoft qui n'en a pas encore (enregistré à sa première reconnexion réussie, jamais remplacé ensuite) ; `CHECK` : compte Microsoft seulement, 1 à 128 caractères ASCII visibles, comme le domaine ; ce n'est pas un secret |
| 18 | `0018_contacts_invisible.sql` | schéma inchangé ; étape Rust jouée dans la même transaction (`M::up_with_hook`, `clean_invisible_contacts`) : les caractères invisibles désormais refusés à la saisie sont retirés des textes des fiches existantes selon la règle du domaine (`clean_invisible`), qui sinon deviendraient illisibles (séparateur de ligne remplacé par une espace, ou un saut de ligne dans les notes) ; champ vidé : `NULL`, téléphone sans numéro supprimé ; une adresse qui en contient est supprimée, jamais transformée (ce serait une autre boîte ; les clés `address_key` restantes sont inchangées), la première restante devient préférée ; fiche sans adresse restante supprimée (et retirée de ses listes) ; `sort_key` et `search_text` recalculés ; une fiche invalide pour une autre raison, ou illisible (type ou encodage d'une colonne), est laissée telle quelle sans bloquer l'ouverture ; de même, comme en version 19, pour une fiche dont une adresse gardée n'a pas pour clé `address_key` stockée celle que calcule le domaine (clé modifiée à la main : sa réécriture pourrait heurter l'unicité des clés ; étape corrigée après publication, par dérogation, fichier SQL inchangé) ; journal : nombres de fiches réécrites, supprimées, illisibles et invalides seulement ; écritures en paramètres liés |
| 19 | `0019_contact_names.sql` | schéma inchangé ; étape Rust jouée dans la même transaction (`M::up_with_hook`, `drop_names_imitating_address`), sur le modèle de la version 18 : le nom affiché, le prénom, le nom ou le surnom d'une fiche qui imite une adresse, désormais refusé à la saisie, est retiré selon la règle du domaine (`clean_names_imitating_address`) ; `sort_key` et `search_text` recalculés ; une fiche qui contient aussi des caractères invisibles (laissée telle quelle en version 18, car validée avec ce nom) en est nettoyée du même coup, selon `clean_invisible` ; une fiche invalide pour une autre raison, illisible (type ou encodage d'une colonne, fiche marquée illisible à la relecture) ou dont une clé `address_key` stockée n'est pas celle de son adresse (sa réécriture heurterait l'unicité des clés), est laissée telle quelle sans bloquer l'ouverture ; journal : nombres seulement ; écritures en paramètres liés |
| 20 | `0020_sender_auth.sql` | `messages.sender_auth` (`pass`, `fail` ou `unknown`, `CHECK`) : verdict du domaine (`SenderAuth`) sur l'expéditeur, tiré à la réception de l'en-tête `Authentication-Results` posé par le serveur du compte ; recopié avec les copies provisoires d'un déplacement ; les messages déjà enregistrés valent `unknown` (sans pastille ni avertissement), sans rattrapage depuis les corps stockés |
| 21 | `0021_labels.sql` | étiquettes : `labels` (mot-clé par compte, couleur locale `#rrggbb` en minuscules par `CHECK`, `hidden` pour une étiquette supprimée de la liste sans être retirée des messages), `label_rewrites` (réécritures en attente d'un mot-clé sur tous les messages du serveur : renommage, ou retrait si `to_keyword` est `NULL` ; essais comptés), `mailboxes.permanent_flags` (`PERMANENTFLAGS` du dernier `SELECT` en écriture : `NULL` inconnu, `*` tout mot-clé, `=` suivi des mots-clés permis) ; `pending_ops` reconstruite pour les opérations de mot-clé (`flag = 'keyword'` et colonne `keyword`, exigée par `CHECK`), lignes, index et numérotation `sqlite_sequence` conservés (les copies provisoires désignent leur opération par son identifiant) |
| 22 | `0022_contact_dismissals.sql` | `contact_duplicate_dismissals` : paires de contacts passées dans la recherche des doublons (`low_id < high_id` par `CHECK`, clé primaire sur la paire), `batch` numéro du groupe passé (un appel de `dismiss`), `rowid` de la plus ancienne à la plus récente ; oubliées quand une fiche disparaît (clés étrangères `ON DELETE CASCADE`) ou change (déclencheur `contact_duplicate_dismissals_forget` sur `UPDATE` de `contacts`, que toute écriture d'une fiche réécrit : modification, import, fusion) ; une paire retenue de nouveau est réinsérée (`INSERT OR REPLACE`, la plus récente) ; au-delà de `MAX_DISMISSED_PAIRS` (10 000), les plus anciens groupes sont supprimés, chacun en entier (jamais un groupe en partie), dans la même transaction ; paire d'une fiche inconnue ignorée ; écritures en paramètres liés |
| 23 | `0023_contact_full_name_search.sql` | schéma inchangé ; étape Rust jouée dans la même transaction (`M::up_with_hook`, `index_full_names`) : `search_text` recalculé par le domaine pour y ajouter le nom complet composé « prénom nom » (« alice mar » trouve Alice Martin), sans quoi les fiches enregistrées seraient tenues pour corrompues à la relecture ; seule cette colonne est réécrite, et seulement pour une fiche dont `sort_key` et `search_text` stockés sont ceux que calculait le domaine avant (ou déjà ceux d'aujourd'hui), pour la fiche relue ou telle qu'enregistrée avec un nom imitant une adresse (`ContactDraft::full_name_reindex`) ; une fiche illisible (type ou encodage d'une colonne), invalide, aux clés de tri ou de recherche retouchées, ou dont une clé `address_key` stockée n'est pas celle de son adresse, est laissée telle quelle, ni réparée ni masquée (toujours écartée à la relecture), sans bloquer l'ouverture ; parcours des fiches par lots commun aux étapes 18, 19 et 23 (`for_each_stored_contact`) ; journal : nombres seulement ; écritures en paramètres liés |
| 24 | `0024_carddav.sql` | synchronisation CardDAV (ADR-014) : `contacts.modified_at`, date de la dernière écriture d'une fiche posée par déclencheurs (création, et modification de ses champs : toute écriture réécrit la ligne de `contacts`), fiches existantes de date inconnue (0 : elles ne l'emportent pas sur une fiche d'un serveur à la première synchronisation) ; `carddav_account` (compte unique : serveur, identifiant, carnet ; jamais le mot de passe), `carddav_links` (ressources du carnet distant : ETag, contact relié, date de suppression de son contact posée par déclencheur avant suppression puis `ON DELETE SET NULL`, fiche locale et fiche distante à la dernière synchronisation ; un contact n'est relié qu'à une ressource), `carddav_sync` (dernière synchronisation : date, bilan ou code d'échec) |
| 25 | `0025_contact_details.sql` | titre et anniversaire des fiches (`contacts.title`, `contacts.birthday` sous la forme du domaine `Birthday::iso` : `1985-04-12`, ou `--04-12` sans année), `contact_postal_addresses` (adresses postales `ADR` dans l'ordre de la fiche : rue sur plusieurs lignes, ville, région, code postal, pays, étiquette ; élément vide `NULL`) et `contact_websites` (sites `URL` dans l'ordre de la fiche, adresse `http` ou `https` telle que l'accepte `website_url`) ; cascade à la suppression d'un contact ; le titre entre dans `search_text`, inchangé pour les fiches d'avant (sans titre) : aucune réécriture ; ces colonnes et tables sont lues et écrites à part (`details`, `write_all`), jamais par les étapes Rust des versions 18, 19 et 23, jouées avant qu'elles n'existent |
| 26 | `0026_contact_list_names_nfc.sql` | schéma inchangé ; étape Rust jouée dans la même transaction (`M::up_with_hook`, `normalize_list_names`) : le nom des listes de diffusion est mis en NFC par le port `TextNormalizer` (reçu par `Database::open`, choisi dans `state.rs`), `name_key` recalculé (minuscules du nom en NFC) ; deux listes devenues homonymes ne sont pas fusionnées, la plus récente (identifiant le plus grand) reçoit le suffixe « (2) », ou « (3) »… si ce nom est pris, sans jamais prendre le nom d'une autre liste ni la clé d'une ligne écartée, nom raccourci au besoin pour rester dans la borne (`renormalized_list_names`, domaine) ; une liste écartée à la lecture (nom refusé par le domaine, clé qui n'est pas celle de son nom, colonne d'un autre type) est laissée telle quelle et sa clé réservée ; les lignes réécrites passent par une clé provisoire libre (`\u{2}<id>`, qu'aucun nom accepté ne peut donner, trouvée en au plus autant d'essais que de lignes : l'ouverture n'échoue jamais faute de clé) pour tenir l'unicité de `name_key` à chaque instant ; écritures en paramètres liés |
| 27 | `0027_contact_photos.sql` | `contacts.photo` : empreinte SHA-256 (64 chiffres hexadécimaux) de la photo réencodée dans le magasin des photos, `NULL` sans photo ; plusieurs contacts peuvent porter la même photo ; index partiel `contacts_by_photo` (ménage) ; écrite par l'import seul (`ContactBook::import`, dans sa transaction), gardée par la modification ; la fusion garde celle de la fiche gardée, sinon prend celle de la première fiche absorbée (`merged_photo`) ; lue à part des autres colonnes (les étapes Rust des migrations 18 à 23 relisent les fiches avant qu'elle n'existe) ; une valeur qui n'est pas une empreinte valide est lue comme une absence de photo, jamais comme un chemin ; écritures en paramètres liés |
| 28 | `0028_carddav_book_full.sql` | `carddav_sync.book_full` : nombre de nouvelles fiches du serveur qu'un carnet plein (`MAX_CONTACTS`) n'a pas pu recevoir à la dernière synchronisation, compté aussi dans `skipped` ; 0 pour les bilans antérieurs |
| 29 | `0029_gmail_message_id.sql` | `messages.gmail_msgid` : identifiant Gmail `X-GM-MSGID` (ADR-016), entier non signé de 64 bits rangé sous le même motif binaire en entier signé, `NULL` si le serveur n'annonce pas `X-GM-EXT-1` et pour les messages antérieurs ; index partiel `messages_by_gmail_msgid` (identifiant, taille, état du corps) ; sert à `MailStore::reuse_body` : corps (`body_state`, `body_blob`, `message_parts`) et texte cherchable (`message_texts.body`) recopiés depuis un message du même compte, même identifiant, même taille, déjà pourvu et hors copie provisoire, la règle du domaine (`BodyReuse::accepts`) décidant sur les candidats présélectionnés ; écritures en paramètres liés |
| 30 | `0030_agenda.sql` | agenda (ADR-018) : `calendars` (compte propriétaire, `NULL` pour « Sur cet ordinateur », cascade à la suppression du compte ; nom, couleur `#rrggbb`, affiché, principal ; index unique partiel `calendars_one_primary` : un principal au plus par propriétaire) ; `calendar_objects` (un objet par `UID` et par agenda, cascade à la suppression de l'agenda ; plage possible des occurrences `span_start`, `span_end` en secondes Unix, `NULL` sans fin, et `long_span` pour une plage sans fin ou de plus de deux semaines ; index `calendar_objects_by_period (long_span, span_start)` : une plage courte se cherche par un intervalle étroit de son début, les longues sont parcourues à part) ; `calendar_events` (événements d'un objet, position 0 pour l'événement principal, 1, 2… pour les occurrences modifiées ; `data` : l'événement en JSON, `extra` : propriétés inconnues réécrites telles quelles) ; séries gardées comme règle et exceptions ; écritures en paramètres liés |
| 31 | `0031_agenda_search.sql` | recherche dans l'agenda (ADR-003, ADR-018) : `calendar_texts` (un texte par événement de `calendar_events` : titre, lieu, description lus dans son JSON, vides si le JSON est illisible ; unique par objet et position) et `calendar_search`, index FTS5 à contenu externe sur cette table (`unicode61 remove_diacritics 2`, préfixes de 2 et 3 lettres, comme `message_search`) ; tenus à jour par des déclencheurs sur `calendar_events` et `calendar_texts`, dans la transaction de chaque écriture, suppressions en cascade comprises ; événements existants indexés à la montée de version |
| 32 | `0032_rappels.sql` | rappels de l'agenda (ADR-018) : `calendar_reminders` (rappels dus pas encore acquittés, un par occurrence : agenda, `UID`, début de l'occurrence en secondes Unix ; échéance `fire_at`, fin du report `snoozed_until`, `NULL` sans report ; cascade à la suppression de l'agenda ; index `calendar_reminders_by_fire_at` pour l'oubli des plus anciens) ; `calendar_reminder_mark` (une ligne : instant du dernier passage du planificateur, d'où sont cherchés au lancement les rappels manqués) ; les rappels d'un événement eux-mêmes sont dans son JSON (`calendar_events.data`) |
| 33 | `0033_invitations.sql` | invitations reçues par mail (iMIP, RFC 6047) : `message_invitations` (une par message, clé `message_id`, cascade à la suppression du message ; méthode iTIP `method`, `UID` de l'événement, texte iCalendar d'origine `icalendar` borné par le domaine à `MAX_INVITATION_BYTES`, relu par le traducteur à chaque usage ; `applied` à 1 une fois son effet sur l'agenda décidé, remis à 0 si l'invitation du message est remplacée) ; enregistrée à la synchronisation du corps (`InvitationStore::record_invitation`), recopiée avec un corps Gmail réutilisé (`reuse_body`) ; index partiel `message_invitations_unapplied` (invitations à appliquer, dans l'ordre des messages) et `message_invitations_by_uid` (messages d'un même événement) ; le JSON des événements (`calendar_events.data`) gagne, sans migration, `status`, `organizer`, `attendees` (adresse, nom, rôle, réponse, attente de réponse, paramètres inconnus) et `invitation` (marque d'invitation reçue, adresse de l'utilisateur parmi les participants, puis, sans migration non plus, `counter` : dernier autre horaire proposé à l'organisateur, début, fin et refus éventuel) ; écritures en paramètres liés |
| 34 | `0034_propositions_horaire.sql` | suite donnée par l'organisateur à une proposition d'horaire reçue (iTIP `COUNTER`, RFC 5546) : `counter_decisions` (une par message, clé `message_id`, cascade à la suppression du message ; `decision` `accepted` ou `declined`, contrainte `CHECK`) ; écrite à l'acceptation ou au refus (`CounterDecisionStore::record_counter_decision`), relue pour l'état de la carte ; le JSON des événements gagne, sans migration, `comment` (premier `COMMENT` de l'événement) ; écritures en paramètres liés |
| 35 | `0035_reponses_invitations.sql` | réponse de l'utilisateur à une invitation reçue (iTIP `REPLY`, RFC 5546) : `invitation_responses` (une par message, clé `message_id`, cascade à la suppression du message ; `response` `accepted`, `tentative` ou `declined`, contrainte `CHECK` ; `comment` envoyé avec la réponse, vide sans message de réponse, revalidé par le domaine à la relecture : ligne illisible écartée) ; écrite à chaque réponse (`InvitationResponseStore::record_invitation_response`), relue pour la carte : une invitation refusée quitte l'agenda, sa réponse reste montrée ; écritures en paramètres liés |
| 36 | `0036_abonnements.sql` | abonnements aux agendas publiés par lien : `calendar_subscriptions` (une par agenda : `calendar_id` unique, cascade à la suppression de l'agenda ; `id` : identifiant du lien au trousseau, clé `calendar-feed-link:<id>`, `AUTOINCREMENT` donc jamais repris, même quand SQLite reprend l'identifiant d'un agenda supprimé : un nouvel abonnement ne lit jamais le lien d'un ancien ; `origin` : `https://hôte[:port]`, pour l'affichage, relue par le domaine (`FeedOrigin::parse`) : ligne illisible écartée et signalée par son seul identifiant ; `fingerprint` : SHA-256 hexadécimal de l'adresse mise en forme, index unique `calendar_subscriptions_fingerprint` : un lien ne s'abonne qu'une fois, même par deux demandes simultanées ; `etag` et `last_modified` : validateurs du dernier flux reçu ; `last_attempt` et `last_success` en secondes Unix ; `failure` : code de la cause du dernier échec, `NULL` après un succès). L'adresse complète du flux (souvent un jeton) n'entre jamais dans la base : elle est au trousseau. `calendar_feed_links_to_forget` (`link_id`) : liens des abonnements supprimés qui restent à effacer du trousseau, remplie par le déclencheur `calendar_subscriptions_link_to_forget` à toute suppression d'un abonnement (désabonnement, suppression de l'agenda, cascade, abonnement raté), vidée par l'application seulement une fois le lien effacé du trousseau du système (en tâche de fond après une suppression, au démarrage). L'agenda abonné est un agenda « Sur cet ordinateur » ordinaire de `calendars`, en lecture seule : `create_object`, `replace_object` et `delete_object` le refusent (`ReadOnlyCalendar`), seul `replace_feed` remplace tout son contenu dans une transaction (objets précédents supprimés, index de recherche tenu par les déclencheurs) ; écritures en paramètres liés |
| 37 | `0037_agenda_en_ligne.sql` | agenda en ligne d'un compte, synchronisé par CalDAV (ADR-019) : `calendar_objects.revision` et `modified_at` (révision et date, en secondes Unix, de la dernière écriture d'un objet, posées par déclencheur quel que soit le chemin d'écriture ; 0 pour les objets d'avant la migration : à la première synchronisation, la version du serveur l'emporte) ; `caldav_accounts` (un par compte au plus, supprimé avec lui : service, adresse du serveur trouvée par la découverte, identifiant, dernière synchronisation : date, bilan `pulled`/`pushed`/`skipped` ou code d'échec ; le mot de passe est au trousseau, clé `caldav:<compte>:password`, jamais ici) ; `caldav_calendars` (agenda local relié à une collection du serveur, oublié avec l'agenda ou le compte : adresse, droit d'écriture — 0 : lecture seule ici, refusée par `create_object`, `replace_object` et `delete_object` —, `sync-collection` annoncé, jeton et étiquette `getctag` de la dernière synchronisation achevée) ; `caldav_resources` (ressources connues d'un agenda du serveur, par adresse : ETag, UID, objet local relié, révision synchronisée, date de suppression ici retenue par déclencheur avant suppression). Écritures conditionnelles à la révision attendue (`pull`, `remove_pulled`), en paramètres liés |
| 38 | `0038_envoi_par_le_serveur.sql` | invitations envoyées par le serveur de l'agenda en ligne (RFC 6638, ADR-019) : `caldav_scheduling` (une ligne par compte relié, `account_id` clé et cascade depuis `caldav_accounts` : oubliée quand le compte est délié ou supprimé ; `auto_schedule` 0 ou 1 : le serveur annonce `calendar-auto-schedule` ; `inbox`, `outbox` : boîtes de réception et d'envoi d'agenda, revalidées par le domaine à la lecture et à l'usage ; `addresses` : adresses mail du compte sur le serveur, une par ligne, revalidées à la lecture). Relue à chaque synchronisation ; une ligne illisible vaut un envoi par mail ; écritures en paramètres liés |
| 39 | `0039_date_de_liaison.sql` | date de liaison d'un agenda en ligne (ADR-019) : `caldav_calendars.linked_at` (secondes Unix, `unixepoch()` à l'insertion de la liaison, comme `calendar_objects.modified_at` ; 0 pour les agendas reliés avant la migration). Quand le serveur envoie les invitations, seule une réunion modifiée ici après cette date part sans `SCHEDULE-AGENT=CLIENT` : une réunion déjà là à la liaison n'est jamais renvoyée par le serveur |
| 40 | `0040_taches.sql` | tâches (VTODO) : `task_lists` (nom, une seule liste par défaut, « Mes tâches », créée d'office et jamais supprimée) ; `tasks` (liste, `UID` unique dans la liste, `done` pour lire à part les tâches à faire et les tâches faites, tâche en JSON revalidée par le domaine, propriétés inconnues réécrites telles quelles ; identifiant `AUTOINCREMENT`, croissant dans l'ordre d'ajout, curseur des pages) |
| 41 | `0041_taches_filtres.sql` | filtres et tris des tâches : `tasks.priority_rank` (1 à 9, 10 sans priorité), `due_local` (échéance en date seule ou à une heure flottante, heure murale), `due_at` (échéance à une heure UTC ou d'un fuseau, secondes Unix), calculés par le domaine à chaque écriture ; « aujourd'hui », « en retard » et l'ordre (échéance, priorité) en paramètres liés, curseur (clé de tri, identifiant) ; priorité et avancement reçus gardés dans le JSON |
| 42 | `0042_taches_agenda_rappels.sql` | tâches dans l'agenda et leurs rappels : `tasks.due_day` (jour de l'échéance tel qu'écrit, en jours depuis 1970, indexé ; rempli d'après le JSON des tâches déjà là) pour lire les tâches d'une période ; `task_reminders` (rappels dus des tâches pas encore acquittés, un par tâche et échéance, report ; supprimés avec leur tâche), à côté de `calendar_reminders`, avec le même dernier passage (`calendar_reminder_mark`) |
| 43 | `0043_sous_taches.sql` | sous-tâches : `tasks.parent_uid` (`UID` de la tâche parente, `RELATED-TO;RELTYPE=PARENT`, dans la même liste ; `NULL` sans parente), source de la parente relue avec la tâche et des liens d'une liste (`task_links`) dont le domaine tire le plan : un seul niveau affiché, niveaux plus profonds à plat, boucles rompues et parente absente au premier niveau, à l'affichage seulement ; suppression d'une tâche et de ses sous-tâches en une requête (`json_each`, paramètre lié) |
| 44 | `0044_taches_en_ligne.sql` | listes de tâches d'un agenda en ligne (ADR-019, complément du 2026-12-04) : `tasks.revision` et `tasks.modified_at` (révision et date de la dernière écriture, posées par déclencheur quel que soit le chemin ; 0 pour les tâches d'avant la migration) ; `caldav_task_lists` (liste locale reliée à une collection du serveur : adresse, droit d'écriture, `sync-collection`, jeton et `getctag` ; oubliée avec la liste ou l'agenda en ligne du compte, la liste et ses tâches restant ici) ; `caldav_task_resources` (ressources connues, comme `caldav_resources` : reliée à une tâche, supprimée ici et datée par déclencheur, ou laissée de côté) |

Le schéma courant complet est la somme de ces fichiers ; ils sont commentés
en tête et à chaque table.

### Invariants tenus par la base

- Conversations : le rattachement est décidé en Rust (domaine) à
  l'insertion ; les agrégats par dossier sont tenus par des **déclencheurs**,
  quel que soit le chemin d'écriture (synchronisation, cascade).
- Index de recherche : mis à jour **dans la même transaction** que
  l'écriture du message (déclencheurs) ; les messages ne sont jamais
  remplacés par `INSERT OR REPLACE`.
- Suppression d'un compte : cascade sur toutes ses données.
- Compte qui pointe vers une autre boîte aux lettres (hôte ou utilisateur
  IMAP changé, `Account::mailbox_changed`) : `MailboxSwitch::switch_mailbox`
  enregistre les nouveaux serveurs et, dans **la même transaction**,
  supprime ses boîtes (messages, textes cherchables et invitations en
  cascade), conversations, opérations et réécritures d'étiquettes en
  attente (`MailStore::forget_account_mail`), et efface les copies
  distantes des brouillons (contenu gardé) et la corbeille des copies
  (`DraftStore::forget_remote_copies`). Étiquettes (nom, couleur), boîte
  d'envoi et fichiers du compte restent : les pièces jointes des
  brouillons y sont, et les messages bruts de l'ancienne boîte restent
  comme ceux d'un message supprimé (fichiers adressés par leur contenu).
  Les UID de l'ancienne boîte ne s'appliquent ainsi jamais à la nouvelle,
  même à UIDVALIDITY égale.
- Opération en attente (`PendingOpStore::record_all`) : enregistrée
  seulement si son message existe encore à cet UID, dans cette boîte du
  compte et sous cette UIDVALIDITY (sinon ignorée) : une action lue avant
  l'oubli d'une boîte ou une resynchronisation ne vise jamais un autre
  message.
- Tâche répétée : sa règle (`RRULE`, appliquée à l'échéance) est gardée
  dans le JSON de la tâche, sous la forme de celle d'un événement, sans
  colonne. Cochée, la tâche avancée (même ligne) et l'occurrence faite
  (nouvelle ligne) s'écrivent dans une seule transaction
  (`advance_task`), colonnes de tri et de filtre comprises.
- Dossier renommé ou déplacé sur le serveur (`MailStore::rename_mailboxes`) :
  dans **une seule transaction**, la ligne de `mailboxes` et celles de ses
  sous-dossiers changent de `name` (identifiant, état de synchronisation et
  messages gardés ; nouveaux noms calculés par `MailboxName::relocated`),
  une ligne périmée qui portait déjà un des nouveaux noms est supprimée
  avec ses messages (les opérations en attente qui la visaient sont
  abandonnées, effet local inversé), et les noms des opérations en attente
  du compte (`pending_ops.mailbox`, `target`) suivent ; une ligne de
  `pending_ops` illisible est laissée telle quelle. Les boîtes renommées passent d'abord par un nom provisoire
  (caractère nul, impossible pour une vraie boîte) : aucun conflit
  d'unicité `(account_id, name)` pendant l'opération. La synchronisation
  suivante vérifie l'UIDVALIDITY au lieu de tout télécharger à nouveau.
- Écritures du rejeu sur `pending_ops` (`complete`, `revert`, `claim`, et
  la fusion de `record_all`) : filtrées par identifiant **et** par compte.
- Nom affiché d'un compte (`accounts.display_name`) : relu par
  `DisplayName::from_stored`, avec les mêmes règles qu'à la saisie sauf le
  refus des noms qui imitent une adresse. Un compte enregistré avant ce
  refus avec un nom contenant « @ », « < » ou « > » s'ouvre donc tel
  quel, sans migration ni réécriture ; ce nom reste écarté à l'envoi
  (`Recipient::new`), comme avant.
- Noms d'une fiche contact : relus par `ContactDraft::from_stored`, avec
  les mêmes règles qu'à la saisie, sauf qu'un nom qui imite une adresse est
  retiré au lieu d'être refusé. La migration 19 a retiré ces noms des
  fiches enregistrées ; la relecture tolérante garde lisibles les fiches
  qu'une règle élargie plus tard viendrait à viser. Pour une telle fiche,
  `sort_key` et `search_text` stockés doivent être ceux que le domaine
  calcule pour la fiche relue, ou pour la fiche telle qu'enregistrée, avec
  ce nom (`ContactDraft::keys_as_stored`) ; d'autres valeurs la rendent
  invalide (écartée seule), même avec un tel nom. Le curseur de la liste
  reprend après la clé de tri **stockée** de la dernière fiche, celle de
  l'ordre SQL : une fiche rangée sous son nom enregistré ne fait ni sauter
  ni répéter de fiches.
- Carnet d'adresses : une adresse (à la casse près) n'appartient qu'à un
  contact (`contact_emails.address_key UNIQUE`) ; ordre et filtre de la
  liste comparent `sort_key` et `search_text` octet par octet, sans le
  `lower()` de SQLite (ASCII seul) : SQLite et le faux en mémoire trient
  et filtrent à l'identique. Le carnet n'appartient à aucun compte : la
  suppression d'un compte n'y touche pas.
- Fiches relues : chaque fiche est revalidée par le domaine
  (`ContactDraft::new`, `ContactId::new`) ; clé d'adresse, `sort_key` et
  `search_text` stockées doivent être celles que calcule le domaine, et
  une valeur d'un type inattendu rend la fiche invalide elle aussi.
  Changer le calcul de `sort_key` ou de `search_text` exige donc une
  migration qui les recalcule. Un identifiant de contact tient sur
  32 bits (`MAX_CONTACT_ID`, ceux de l'interface) : la séquence épuisée,
  la création est refusée (transaction annulée), jamais un identifiant
  réattribué. Une fiche invalide est écartée de la liste, des fiches
  cherchées par adresse (noms du courrier, suggestions), de l'export et
  de la recherche des doublons, et journalisée une fois par processus
  (son identifiant seul). La pagination la dépasse (la reprise d'un lot
  relit la clé de tri en SQL, dans une transaction) : les pages restent
  pleines, mais une page lit au plus dix lots de lignes, au-delà la liste
  s'arrête. Lue seule (`get`) ou à la fusion, elle reste une erreur.
  Aucune migration : rien n'est réécrit, la fiche redevient visible si
  elle est réparée.
- Synchronisation CardDAV : la date de modification d'une fiche
  (`contacts.modified_at`) et la date de suppression d'un contact relié
  (`carddav_links.deleted_at`) sont posées par des **déclencheurs**, quel
  que soit le chemin d'écriture (saisie, import, fusion, synchronisation) :
  elles départagent un conflit (la dernière modification gagne). Changer le
  compte pour un autre carnet ou un autre serveur oublie les ressources
  connues et la dernière synchronisation ; retirer le compte les oublie
  aussi, contacts gardés.
- Agenda (ADR-018, `crates/adapters/sqlite/src/calendar.rs`) : un agenda
  principal au plus par propriétaire (index unique partiel
  `calendars_one_primary`), qui ne se supprime pas ; supprimer un agenda
  supprime ses objets, supprimer un compte ses agendas (cascade). Un objet
  est unique par `UID` dans son agenda. Les séries sont gardées comme
  règle et exceptions, jamais en occurrences : la lecture par période rend
  les objets dont la plage possible (`CalendarObject::span` du domaine,
  écrite dans `span_start`, `span_end`) recoupe la période, et le cas
  d'usage en calcule les occurrences (`RecurrenceExpander`). La plage est
  calculée sans les fuseaux (heures murales lues en UTC, élargies de
  trois jours de chaque côté) : changer son calcul, ou la borne des plages
  longues (`long_span`, deux semaines), exige une migration qui recalcule
  les colonnes. Les événements sont stockés en JSON (dates en nombres de
  jours ou de secondes) et relus par `Event::from_stored` : mêmes règles
  qu'à la saisie, sans consulter les fuseaux, pour qu'un fuseau retiré de
  la base ne rende pas l'événement illisible (son développement le
  signale). Le JSON d'un événement n'est analysé qu'en deçà d'environ
  3 Mo (`MAX_EVENT_DATA_BYTES` : le double du plus gros JSON que
  permettent les bornes du domaine, calculé champ par champ) ; au-delà,
  la colonne n'est même pas lue (`octet_length` en paramètre lié dans
  les requêtes de lecture) et l'objet est illisible. Un agenda ou un objet illisible est écarté de la lecture et
  journalisé une fois (son identifiant seul) ; il se remplace et se
  supprime normalement. Le lien d'un événement vers son mail d'origine
  (clé `mail` du JSON, absente sinon : sans migration) est le compte et le
  `Message-ID`, qui survivent au déplacement du mail et à la
  resynchronisation ; il se résout à l'ouverture
  (`MessageLocator::find_message` : exemplaire visible le premier remis
  par le serveur, `original_copy`, hors corbeille d'abord à date de
  remise égale), par un parcours des messages du compte (pas d'index sur
  `messages.message_id`, acceptable pour un clic). L'horodatage d'une
  version reçue (`DTSTAMP`, clé `stamp` du JSON en secondes Unix, absente
  sinon : sans migration) ordonne, avec `SEQUENCE`, les versions
  successives d'une invitation ; son texte d'origine reste parmi les
  propriétés inconnues, d'où il est réécrit.
- Recherche dans l'agenda (`crates/adapters/sqlite/src/calendar/search.rs`,
  port `CalendarSearchIndex`) : un texte par événement (principal ou
  occurrence modifiée) dans `calendar_texts`, indexé par `calendar_search`
  (FTS5) ; les déclencheurs le tiennent à jour quel que soit le chemin
  d'écriture. Chaque terme analysé par le domaine (`EventQuery`) devient
  une chaîne FTS5 entre guillemets, en préfixe sauf phrase ou mot d'une
  lettre ; l'expression et toutes les valeurs passent en paramètres liés.
  Les objets trouvés des agendas affichés sont rangés d'après leur plage
  (non finie d'abord, par début ramené à maintenant, puis finie par fin
  décroissante) et bornés (`MAX_EVENT_SEARCH_MATCHES`) ; une recherche
  est interrompue au-delà de `SEARCH_BUDGET`. Les participants
  (`ATTENDEE`, gardés dans les propriétés inconnues) ne sont pas indexés.
- Rappels de l'agenda (ADR-018, `crates/adapters/sqlite/src/reminders.rs`) :
  les rappels d'un événement sont dans son JSON ; l'état des rappels dus
  (présentés, reportés) est une ligne par occurrence de
  `calendar_reminders`, remplacée par un rappel plus tardif de la même
  occurrence (report levé), supprimée à l'acquittement, avec son agenda,
  ou une semaine après son échéance. Les rappels dus et le dernier
  passage (`calendar_reminder_mark`) s'enregistrent dans une même
  transaction. Une ligne illisible est écartée de la lecture.
- Lecture d'une tâche (`crates/adapters/sqlite/src/tasks.rs`) : chaque
  colonne de texte n'est chargée qu'en deçà de sa borne, en paramètre lié
  (`octet_length`, sans lire le contenu) : JSON (`MAX_TASK_DATA_BYTES`),
  propriétés inconnues (`MAX_OPAQUE_PROPERTIES_BYTES`), `UID` et `UID` de
  la parente (`MAX_EVENT_UID_CHARS` caractères de quatre octets). Au-delà,
  la ligne est écartée comme une ligne illisible et journalisée une fois.
- Tâches dans l'agenda et leurs rappels
  (`crates/adapters/sqlite/src/tasks.rs`, `reminders.rs`) : `tasks.due_day`
  garde le jour de l'échéance tel qu'écrit (date, ou jour de l'heure
  murale), écrit avec la tâche ; une période de l'agenda lit par cet index
  les jours de la période élargis de deux jours de chaque côté (écart entre
  fuseaux), puis le domaine garde les tâches dont l'échéance tombe vraiment
  dans la période (`TaskQuery::tasks_due`, par jour d'échéance puis ordre
  d'ajout, au plus `MAX_AGENDA_TASKS`, troncature signalée et journalisée
  sans rien des tâches). Les rappels ne lisent que les tâches qui sonnent
  encore et ont au moins un rappel (ni faites, colonne `done`, ni
  annulées, tableau `reminders` non vide, JSON lu en deçà de sa borne et
  seulement s'il est valide, en paramètres liés), et toute la période,
  page par page au curseur (jour d'échéance, identifiant) : des tâches
  faites, sans rappel ou à rappel reçues en masse ne masquent pas celles
  de l'utilisateur. Les
  rappels d'une tâche sont dans son JSON ; leur état dû est une ligne de
  `task_reminders` (tâche, `UID`, échéance), aux mêmes règles que
  `calendar_reminders`, supprimée avec la tâche.

### Lectures d'écran (CQRS léger)

Les écritures passent par le domaine ; les lectures d'écran passent par des
ports de requête taillés pour l'écran, paginés par curseur
(`FolderTreeQuery`, `ConversationQuery`, `MessageListQuery`, `SearchIndex`,
`ContactQuery`, `ContactDirectory`, `CalendarSearchIndex`) ou par
période (`CalendarQuery`, `TaskQuery::tasks_due`),
implémentés en SQL dans `crates/adapters/sqlite/src/`.
Bancs : `crates/adapters/sqlite/benches/` (voir [tests](tests.md)).

## Stockage des messages bruts

`crates/adapters/blobs` : un fichier `.eml.zst` par message, classé par
compte et par empreinte de contenu ; écriture atomique (fichier temporaire
puis renommage). Les parties différées (pièces au-dessus du seuil) sont
téléchargées à la demande, avec leurs en-têtes MIME (`BODY.PEEK[n.MIME]`).

## Protocoles personnalisés

Déclarés dans `app/src-tauri/src/protocols.rs` ; utilisables par la seule
fenêtre principale ; réponses `no-store`, `nosniff`, `no-referrer`.

| Protocole | Adresse | Sert | Contrôles |
|---|---|---|---|
| `mailview://` | `mailview://localhost/<message>` | Document HTML assaini du message | CSP en en-tête : `default-src 'none'`, `script-src 'sha256-<agent>'`, `style-src 'unsafe-inline'`, `img-src mailpart: remote-img: data:`, `form-action`, `base-uri`, `connect-src`, `frame-src` à `'none'` |
| `mailpart://` | `mailpart://localhost/<message>/<partie>` | Image en ligne (`cid:`) | types d'image matriciels seulement ; CSP `default-src 'none'; sandbox` |
| `remote-img://` | `remote-img://localhost/<message>/<index>` | Image distante, via le proxy | index dans la liste du dernier rendu ; expéditeur autorisé revérifié ; adresses publiques seulement (DNS filtré, IP littérales et redirections vérifiées) ; sans cookies ni `Referer`, User-Agent neutre ; taille et types bornés |
| `contact-photo://` | `contact-photo://localhost/<contact>` | Photo d'un contact du carnet, en lecture seule (fiche du contact, `img-src` de la fenêtre principale) | identifiant de contact strict (chiffres, `ContactId`) ; photo relue par le carnet, jamais désignée par l'interface ; empreinte revérifiée par le magasin ; servie seulement si c'est un JPEG (signature) et un type matriciel accepté (`accepted_type`, comme `mailpart://`) ; CSP `default-src 'none'; sandbox` ; `GET` seulement |

Forme des adresses selon la plateforme (ADR-004) : `scheme://localhost/…`
sous Linux (WebKitGTK), `http://scheme.localhost/…` sous Windows
(WebView2) ; la CSP du document et celle de la fenêtre principale
(`frame-src`, et `img-src` pour `contact-photo:`) couvrent les deux.

Le cadre est `<iframe sandbox="allow-scripts">` **sans** `allow-same-origin`
(origine opaque) : le message n'a accès ni à l'IPC ni au DOM de
l'application. Le seul script est l'agent
(`crates/adapters/render/src/agent.js`), dont l'empreinte SHA-256 est
calculée par `build.rs` et vérifiée par un test.

## Contrat IPC

Voir [architecture](architecture.md#contrat-ipc). Les types sont dans
`app/src-tauri/src/ipc.rs` ; les bindings générés dans
`app/src/lib/ipc/bindings.ts`.
