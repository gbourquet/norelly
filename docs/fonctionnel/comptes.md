# Comptes : ajout, configuration, retrait

[← Fonctionnalités](README.md)

## But

Ajouter une adresse électronique avec le moins de saisie possible (adresse
et mot de passe), sans jamais affaiblir la sécurité de la connexion pour y
parvenir ; retirer un compte proprement.

## Comportement attendu

### Ajout

Depuis « Ajouter un compte », toujours visible en bas du panneau de
navigation, ou depuis l'accueil quand il n'y a aucun compte.

1. L'utilisateur saisit l'**adresse**, le **mot de passe** et,
   facultativement, un **nom affiché**, puis **Continuer**.
2. Norelly cherche les serveurs (progression affichée, source par source).
3. Si les serveurs de réception (IMAP) et d'envoi (SMTP) sont trouvés par
   une source sûre, Norelly **teste la connexion** (chiffrement,
   identifiants) aux deux serveurs, puis enregistre le compte : le mot de
   passe va dans le trousseau du système. La synchronisation démarre
   aussitôt.
4. Sinon, ou en cas d'échec, l'écran de **saisie manuelle** s'affiche,
   prérempli avec ce qui a été trouvé : serveur, port, sécurité (TLS,
   STARTTLS, aucune) et utilisateur, pour la réception et pour l'envoi.
5. Le test peut s'arrêter sur un écran de décision :
   - **certificat non reconnu** : raison, serveur, empreinte du
     certificat ; si le certificat ne mentionne pas non plus le nom du
     serveur, c'est dit en plus de la raison ; « Faire confiance à ce
     serveur » si le problème le permet ;
   - **connexion non chiffrée** : consentement explicite pour ce serveur et
     ce port ;
   - **aucun trousseau** sur le système (certaines installations Linux) :
     consentement pour un fichier de mots de passe non chiffré ;
   - **serveur situé hors du domaine** de l'adresse : case à cocher de
     confirmation.

### Se connecter avec Microsoft

Pour une adresse Outlook.com, Hotmail, Live ou MSN, le formulaire ne
demande pas de mot de passe : il propose **Se connecter avec Microsoft**.

1. Le navigateur du système s'ouvre sur la page de Microsoft ; l'utilisateur
   s'y connecte et accepte l'accès de Norelly. Pendant cette attente, la
   fenêtre d'ajout propose **Annuler** et peut être fermée : l'attente
   s'arrête, et une connexion terminée plus tard dans un vieil onglet
   n'ajoute plus rien. Une fois la connexion faite, le navigateur affiche
   une page aux couleurs de Norelly, en thème clair ou sombre selon le
   système, qui invite à fermer la page et à revenir dans l'application.
2. De retour dans Norelly, la réception et l'envoi sont testés, puis le
   compte est enregistré et la synchronisation démarre.
3. Quand le serveur refuse l'accès, à la réception comme à l'envoi,
   Norelly renouvelle d'abord l'autorisation sans rien demander. Si elle a
   cessé de fonctionner (mot de passe Microsoft changé, accès retiré), le
   compte affiche « Reconnexion nécessaire » et un bouton
   **Se reconnecter**, visible à côté du compte et présent dans son menu
   « ⋯ ». La réception reprend après la reconnexion.

### Se connecter avec Google

Pour une adresse Gmail (`gmail.com`), le formulaire propose **Se connecter
avec Google**, sur le même parcours que Microsoft, sans mot de passe.

1. Avant d'ouvrir le navigateur, l'écran explique l'avertissement que
   Google affiche tant qu'il n'a pas validé Norelly (« Google n'a pas
   validé cette application ») et le chemin pour le passer : « Paramètres
   avancés », puis « Accéder à Norelly (non sécurisé) ». L'explication est
   rappelée pendant l'attente du navigateur.
2. L'utilisateur se connecte chez Google et accepte l'accès de Norelly ; la
   réception et l'envoi sont testés, puis le compte est enregistré.
3. Le **mot de passe d'application** reste possible : le bouton **Utiliser
   un mot de passe d'application** affiche le champ du mot de passe, et
   **Se connecter avec Google plutôt** y revient.
4. La reconnexion d'un compte Google se fait comme pour Microsoft
   (« Se reconnecter »).

### Changer le mot de passe

Pour un compte ajouté avec un mot de passe (pas pour un compte connecté
avec Microsoft ou Google, qui se reconnecte par « Se reconnecter »).

1. Depuis le menu « ⋯ » du compte (entrée « Changer le mot de passe »), la
   commande « Changer le mot de passe du compte sélectionné… », ou le bouton
   « Changer le mot de passe » affiché sous un compte dont Google refuse le
   mot de passe d'application.
2. L'utilisateur saisit le nouveau mot de passe, puis « Enregistrer ».
3. Le nouveau mot de passe est essayé sur la réception, puis sur l'envoi.
   S'il est accepté par les deux, il remplace l'ancien dans le trousseau ;
   la synchronisation et l'envoi reprennent aussitôt avec lui, et
   « Mot de passe changé. La synchronisation reprend. » s'affiche.
4. S'il est refusé, rien ne change : la raison s'affiche dans la fenêtre,
   comme à l'ajout, et l'utilisateur peut réessayer.

### Modifier les serveurs

Pour un compte ajouté avec un mot de passe (faute de saisie à l'ajout,
serveurs changés par le fournisseur). Un compte connecté avec Microsoft ou
Google n'a pas cette entrée : ses serveurs sont ceux du fournisseur.

1. Depuis le menu « ⋯ » du compte (entrée « Paramètres du serveur… ») ou la
   commande « Modifier les serveurs du compte sélectionné… ».
2. La fenêtre « Paramètres du serveur » montre les serveurs de réception et
   d'envoi du compte (serveur, port, sécurité, utilisateur), modifiables
   comme à l'ajout ; l'adresse et le mot de passe ne changent pas.
3. « Enregistrer » : un nouveau serveur qui n'est ni un serveur actuel du
   compte, ni dans le domaine de l'adresse, doit d'abord être confirmé :
   « Serveur à confirmer » explique que le mot de passe du compte va lui
   être envoyé ; la case « Je confirme que {host} est un serveur de mon
   fournisseur » débloque « Confirmer et enregistrer », « Modifier les
   paramètres » ramène au formulaire. Rien n'est envoyé avant.
4. Les nouveaux serveurs sont essayés avec le mot de passe du compte, la
   réception puis l'envoi ; la synchronisation est suspendue pendant
   l'essai. Un certificat non reconnu sur un nouveau serveur, ou un serveur
   non chiffré, donnent les mêmes avertissements qu'à l'ajout, avec le
   même choix explicite ; un serveur non chiffré déjà accepté et gardé tel
   quel ne redemande rien. Un certificat non reconnu sur un serveur que le
   compte utilise déjà est refusé par sécurité, sans possibilité de lui
   faire confiance (comme au changement de mot de passe).
5. S'ils sont acceptés, ils remplacent les anciens ; la synchronisation et
   l'envoi reprennent aussitôt avec eux, et « Serveurs enregistrés. La
   synchronisation reprend. » s'affiche. Si le serveur ou l'utilisateur de
   réception a changé (autre boîte aux lettres), les messages déjà
   téléchargés et les actions pas encore transmises sont oubliés, puis la
   boîte est téléchargée à nouveau ; les brouillons (pièces jointes
   comprises), la boîte d'envoi et les étiquettes restent. Les copies des
   brouillons déjà déposées sur l'ancien serveur y restent. Une invitation
   retrouvée dans la nouvelle boîte est traitée comme une nouvelle
   invitation. Un simple changement de port ou de sécurité garde tout.
6. S'ils sont refusés, rien ne change : la raison s'affiche dans la
   fenêtre, comme à l'ajout, et l'utilisateur peut corriger et réessayer.

### Compte Google dont le mot de passe d'application ne marche plus

Google annule les mots de passe d'application quand le mot de passe du
compte change. Pour un compte déjà ajouté dont les serveurs de réception et
d'envoi sont tous deux ceux de Google :

1. La raison de l'icône « Hors ligne » devient « mot de passe d'application
   Google nécessaire ».
2. Sous le compte, un encadré dit « Google demande un nouveau mot de passe
   d'application. », avec le bouton « Changer le mot de passe ».
3. La fenêtre de changement montre d'emblée les trois étapes de création
   d'un mot de passe d'application, avec le bouton qui ouvre la page de
   Google ; la dernière étape invite à coller le code dans le champ
   « Nouveau mot de passe ».
4. L'encadré disparaît dès que le compte se reconnecte.

Mêmes garde-fous qu'à l'ajout : un serveur qui n'est pas celui de Google,
une connexion non chiffrée ou un certificat accepté malgré l'alerte
donnent le message habituel « identifiants refusés », sans cette aide.

### Retrait

Depuis le menu « ⋯ » du compte (panneau de gauche, entrée « Supprimer ce
compte… ») ou la commande « Supprimer le compte sélectionné… », après
confirmation : le compte cesse
de se synchroniser, son mot de passe est effacé du trousseau, ses données
locales (messages, actions et envois en attente, brouillons, certificats
acceptés) sont supprimées. **Rien n'est supprimé sur le serveur.**

## Règles

- **Adresse** : vérifiée strictement. Les caractères accentués sont admis
  avant l'arobase ; les adresses entre guillemets et les adresses IP à la
  place du domaine sont refusées.
- **Recherche des serveurs**, dans l'ordre, jusqu'à trouver la réception et
  l'envoi :
  1. configuration publiée par le fournisseur (en HTTPS) ;
  2. base de configurations de Mozilla (en HTTPS ; seul le domaine de
     l'adresse est transmis) ;
  3. annonces DNS du domaine ;
  4. essai des noms usuels (`imap.`, `smtp.`, `mail.`, le domaine lui-même)
     sur les ports usuels ;
  5. à défaut, saisie manuelle.
- **Sécurité préférée** : TLS dès la connexion, puis STARTTLS, puis aucune.
- Aucune configuration n'est lue sans chiffrement. Un serveur annoncé hors
  du domaine de l'adresse demande une confirmation.
- **Certificat** : accepté s'il est reconnu par le système, ou si
  l'utilisateur lui a fait confiance (serveur et empreinte précis). Sinon,
  la connexion est refusée et la raison affichée. Une empreinte différente
  de celle acceptée est signalée comme un changement.
- **Connexion non chiffrée** : refusée sans consentement explicite, serveur
  par serveur. Si le serveur annonce STARTTLS, ou si l'utilisateur l'a
  choisi, le chiffrement est obligatoire : jamais de repli en clair.
- **Identifiants** : envoyés uniquement sur une connexion chiffrée, sauf
  consentement explicite à une connexion non chiffrée.
- **Mot de passe** : il est conservé dans le trousseau du système (Windows :
  Gestionnaire d'identification ; Linux : GNOME Keyring, KWallet…), jamais
  dans les données de l'application, ni affiché, ni écrit dans les
  journaux.
- **Sans trousseau** : les mots de passe peuvent être gardés dans un fichier
  non chiffré, lisible par le seul utilisateur, et seulement après son
  consentement. Le trousseau reste prioritaire. L'écran d'ajout ne
  sollicite pas le trousseau à son ouverture (aucune demande de
  déverrouillage ne surgit) : il n'est interrogé qu'à l'enregistrement du
  compte, et c'est alors, s'il ne répond pas, que le fichier est proposé.
  L'écran n'annonce que des garanties vraies : la mention « conservé dans
  le trousseau du système, jamais dans les fichiers de Norelly sans votre
  accord » n'apparaît que si le trousseau a répondu au démarrage ; si le
  fichier a déjà été accepté et qu'aucun trousseau ne répond, l'écran dit
  que le mot de passe (ou l'autorisation de connexion d'un compte
  Microsoft ou Google) sera conservé dans ce fichier, sans chiffrement.
  Dans le doute (trousseau revenu depuis l'accord), rien n'est annoncé.

## Cas limites

- Adresse déjà enregistrée : refus.
- Nom affiché qui ressemble à une adresse (il contient « @ », « < »,
  « > », un caractère qui leur ressemble, ou un « @ » écrit en toutes
  lettres comme « (at) » ou « arobase ») : refusé dès la saisie, avec
  un message sous le champ ; la recherche des serveurs ne démarre pas
  tant qu'il n'est pas corrigé. Un tel nom serait de toute façon retiré
  des messages envoyés, qui partiraient sans nom.
- Compte enregistré avant ce refus avec un tel nom : il s'ouvre et
  fonctionne comme avant ; son nom reste affiché dans Norelly, mais ses
  messages partent avec l'adresse seule.
- Serveurs trouvés en partie (réception sans envoi, par exemple) : saisie
  manuelle préremplie.
- Certificat non acceptable (révoqué, signature invalide) : pas de bouton
  de confiance.
- Changement d'empreinte d'un serveur déjà accepté : avertissement renforcé
  et case « J'ai vérifié auprès de l'administrateur » obligatoire.
- Annulation pendant le test : retour à la saisie.
- Gmail passe par « Se connecter avec Google » ou par un mot de passe
  d'application, jamais par le mot de passe habituel. Outlook.com et
  Hotmail ne passent que par « Se connecter avec Microsoft ». Une adresse
  d'entreprise ou d'école gérée par Google ne se reconnaît pas à son nom :
  elle passe par le mot de passe.
- Connexion chez Google refusée, abandonnée ou restée sans réponse dans le
  navigateur, à l'ajout d'un compte : Google peut bloquer les nouveaux
  comptes tant qu'il n'a pas validé Norelly (nombre d'utilisateurs limité),
  sans toujours le dire à Norelly. L'écran revient au formulaire, l'explique
  et bascule sur le mot de passe d'application, avec ses étapes ; rien
  n'est enregistré.
- Accès aux messages décoché dans la page de Google : le compte ne pourrait
  ni recevoir ni envoyer. Il n'est pas ajouté (ni reconnecté), et l'écran
  demande de recommencer en cochant toutes les autorisations.
- Compte choisi chez Google dont l'adresse n'est pas vérifiée par Google,
  ou connexion qui n'a pas été faite pour Norelly : refusée, comme un autre
  compte.
- Version de Norelly qui ne peut pas se connecter à Google (version non
  officielle) : « Se connecter avec Google » n'est pas proposé, une adresse
  Gmail passe par le mot de passe d'application. Un compte Google déjà
  enregistré n'envoie plus rien à Google : il affiche que cette version ne
  peut pas se connecter à ce fournisseur, sans nouveaux essais ni
  reconnexion.
- Adresse modifiée juste avant « Se connecter avec … » : Norelly se
  connecte chez le fournisseur de l'adresse finale, vérifié avant d'ouvrir
  le navigateur.
- Connexion chez Microsoft refusée ou abandonnée dans le navigateur : retour
  au formulaire, avec une explication ; rien n'est enregistré.
- Compte choisi dans la page de Microsoft différent de l'adresse saisie
  (erreur de compte, ou retour de connexion substitué par un autre
  programme) : refusé, à l'ajout comme à la reconnexion. Rien n'est
  enregistré, l'autorisation précédente d'un compte reconnecté reste en
  place, et l'écran demande de choisir le compte de l'adresse.
- Compte Microsoft dont l'adresse principale a changé chez Microsoft :
  Norelly le reconnaît quand même à la reconnexion, car il retient le
  compte choisi à son ajout, pas seulement son adresse. Un autre compte
  qui annonce la même adresse est refusé. Un compte ajouté avec une
  version précédente de Norelly est reconnu à son adresse à sa première
  reconnexion, puis retenu de la même façon.
- Connexion chez Microsoft qui n'a pas été faite pour Norelly, ou qui
  concerne un compte professionnel ou scolaire plutôt qu'un compte
  personnel : refusée, rien n'est enregistré.
- Compte supprimé pendant que sa reconnexion attend dans le navigateur :
  la suppression n'attend pas le navigateur. Une connexion terminée
  ensuite n'enregistre rien et ne relance pas le compte supprimé.
- Autorisation de rester connecté refusée dans la page de Microsoft : le
  compte cesserait de fonctionner au bout d'une heure. Il n'est pas
  ajouté (ni reconnecté), et l'écran demande d'accepter toutes les
  autorisations demandées.
- Envoi désactivé par Microsoft sur la boîte, alors que la réception
  fonctionne : le compte n'est pas ajouté et l'écran l'explique. Aucun
  réglage d'un compte personnel ne réactive cet envoi : l'écran propose
  d'envoyer depuis le site outlook.com ou de contacter le support de
  Microsoft, sans promettre de réglage.
- Connexion Microsoft acceptée mais boîte inaccessible en réception (refus
  parfois passager chez Microsoft) : Norelly réessaie plusieurs fois ; si
  le refus persiste, il demande de vérifier que l'accès IMAP est activé
  dans Outlook.com, sans parler de mot de passe.
- Réseau instable, ou serveur joint mais qui ne répond pas ou coupe la
  connexion : Norelly réessaie seul, sur une nouvelle connexion, avant
  d'annoncer un échec. Un serveur qui se tait pendant la connexion (par
  exemple juste après l'authentification) est vite abandonné au profit
  d'un nouvel essai, et la vérification de chaque serveur (réception,
  envoi) reste courte : la fenêtre d'ajout ne semble jamais bloquée. Un
  mot de passe refusé lentement par le serveur est bien annoncé comme
  refusé, sans être renvoyé. Un refus du serveur (identifiants,
  sécurité) ne se réessaie pas.
- Seuls les échecs survenus avant l'envoi des identifiants (connexion,
  chiffrement, présentation du serveur) sont réessayés. Un serveur qui
  coupe la connexion ou se tait juste après avoir reçu les identifiants
  (certains répondent ainsi à un mot de passe faux) n'en reçoit pas
  d'autres : l'écran invite à les vérifier avant de réessayer, car certains
  serveurs bloquent le compte après plusieurs essais.
- Connexion coupée avant d'être chiffrée : rien n'est parti. Norelly
  réessaie ; si la coupure persiste, l'écran invite à vérifier le port et
  le chiffrement, et signale que le réseau utilisé (Wi-Fi public, réseau
  d'entreprise) peut en être la cause : un réseau qui intercepte les
  connexions produit exactement ce symptôme.
- Liaison très lente (satellite, mobile avec pertes) : la synchronisation
  et l'envoi laissent au serveur plus de temps qu'à la vérification de
  l'ajout, qui préfère réessayer vite.
- Échec de la connexion après le passage chez Microsoft (serveur muet,
  réseau instable) : un nouvel essai pour la même adresse, dans les dix
  minutes, réutilise cette connexion sans rouvrir le navigateur. Elle n'est
  gardée qu'en mémoire, jamais enregistrée, et ne sert qu'une fois ; elle
  est oubliée dès que l'utilisateur ferme la fenêtre d'ajout ou annule.
  L'écran n'annonce le navigateur que lorsqu'il s'ouvre vraiment.
- Retour de la connexion : seul Norelly peut le recevoir, quelle que soit
  la façon dont le navigateur joint l'ordinateur lui-même ; un autre
  programme de l'ordinateur ne peut ni le capter ni bloquer l'attente.
- Compte Microsoft : réception vérifiée, mais serveur d'envoi de Microsoft
  qui ne répond pas ou coupe la connexion une fois chiffrée : le compte
  est ajouté quand même, et un message dit que l'envoi n'a pas pu être
  vérifié ; il le sera au premier message. Un refus, une protection, ou
  une connexion coupée ou bloquée avant d'être chiffrée (ce que
  provoquerait un réseau hostile) empêchent toujours l'ajout. Pour un compte ajouté avec un mot de passe, l'envoi doit être
  vérifié : un port ou un chiffrement faux fait lui aussi taire le serveur.
- Serveur qui ne répond pas : le message ne met en cause ni le nom ni le
  port, il invite à vérifier la connexion à Internet puis à réessayer.
- L'autorisation Microsoft n'est jamais envoyée à un autre serveur que ceux
  de Microsoft, ni sur une connexion non chiffrée. De même, l'autorisation
  Google ne part que vers les serveurs de Gmail.
- Trousseau du système verrouillé ou indisponible au moment de renouveler
  l'autorisation Microsoft : le compte indique un problème de trousseau, et
  non des identifiants refusés ; rien n'est envoyé au serveur, et Norelly
  réessaie plus tard. Un compte lent chez Microsoft ou dont le trousseau
  tarde à répondre ne retarde pas les autres comptes.
- Microsoft injoignable, trop lent ou en panne au moment de renouveler
  l'autorisation : le compte indique que la connexion au fournisseur est
  impossible, et non des identifiants refusés ; Norelly réessaie plus tard,
  et le renouvellement ne dure jamais plus d'une demi-minute.
- Compte supprimé : toutes ses autorisations sont effacées, celles du
  trousseau comme celles gardées en mémoire ; elles ne servent plus et ne
  sont plus enregistrées. Si la suppression échoue, le compte reste et
  peut être reconnecté.
- Trousseau qui refuse d'enregistrer l'autorisation renouvelée : le compte
  continue de fonctionner tant que Norelly est ouvert, et l'enregistrement
  est retenté au renouvellement suivant.
- Ordinateur sorti de veille : une autorisation expirée pendant la veille
  est renouvelée avant la connexion suivante ; une autorisation refusée par
  le serveur est renouvelée une fois avant d'annoncer un échec.
- Compte Google refusé (compte dont les serveurs de réception et d'envoi
  sont tous deux ceux de Google, pour une adresse Gmail comme pour une
  adresse d'entreprise) : Norelly explique
  comment créer un mot de passe d'application, en trois étapes, avec un
  bouton qui ouvre la page de Google. Le champ du mot de passe est vidé
  pour accueillir le nouveau code ; l'adresse, le nom et les serveurs
  saisis sont gardés. Un refus d'une autre nature (méthode de connexion
  impossible) n'affiche pas cette aide. L'aide disparaît dès qu'un des
  serveurs est modifié.
- Adresse Gmail dont l'un des serveurs saisis à la main n'est pas celui de
  Google, connexion non chiffrée, ou certificat accepté malgré l'alerte :
  un refus affiche le message habituel « identifiants refusés », sans
  l'aide au mot de passe d'application. Ce mot de passe, qui contourne la
  validation en deux étapes, partirait vers les deux serveurs : il n'est
  conseillé que si les deux sont ceux de Google, joints de façon sûre.
- Serveur limité à d'anciennes versions de TLS (1.0, 1.1) : connexion
  refusée par sécurité.
- Changement de mot de passe que le trousseau refuse d'enregistrer : le
  compte garde son ancien mot de passe, pour la réception comme pour
  l'envoi, et l'erreur du trousseau s'affiche.
- Suppression du compte demandée pendant un changement de mot de passe :
  elle attend la fin de l'essai, puis efface le compte et son mot de
  passe ; aucun mot de passe ne survit au compte.
- Mot de passe démesuré (bien au-delà de ce qu'un gestionnaire de mots de
  passe produit) : refusé avant tout envoi, à l'ajout comme au changement.
- Compte ajouté quand aucun trousseau ne répondait, trousseau revenu
  depuis : le nouveau mot de passe va au trousseau et l'ancien est retiré
  du fichier.
- Changement de mot de passe d'un compte qui ne se synchronisait plus :
  la synchronisation repart dès que le nouveau mot de passe est accepté,
  sans redémarrer Norelly.

## Messages affichés

| Situation | Texte |
|---|---|
| Recherche des serveurs | Recherche des paramètres de {address}… |
| Test de connexion | Test de la connexion à {imap} et {smtp}… |
| Serveurs trouvés en partie | Les serveurs n'ont pas tous été trouvés automatiquement : vérifiez ou complétez les paramètres. |
| Serveur hors du domaine | Serveur trouvé par le DNS en dehors du domaine de votre adresse : {hosts}. … |
| Certificat refusé | Certificat non reconnu, avec la raison : autorité inconnue, expiré, pas encore valide, nom différent, révoqué, signature invalide, illisible, autre ; un certificat autosigné, cas courant d'un serveur personnel, est toujours présenté comme « autorité inconnue » ; s'il ne correspond pas non plus au nom du serveur : « Ce certificat ne mentionne pas non plus le nom du serveur. » |
| Nom affiché refusé | Le nom affiché ne peut pas contenir « @ », « < », « > », un caractère qui leur ressemble, ni « @ » écrit en toutes lettres (« (at) », « arobase ») : il serait pris pour une adresse. Saisissez un nom, par exemple « Alice Martin ». |
| Certificat changé | ce serveur présente un certificat différent de celui que vous aviez accepté. … |
| Connexion non chiffrée | La connexion à {host}:{port} ne serait pas chiffrée : … |
| Aucun trousseau | Aucun trousseau du système … ne répond. … fichier non chiffré … |
| Identifiants refusés | {prefix}identifiants refusés. … (un mot de passe d'application est parfois nécessaire). |
| Compte Google refusé (serveurs de Google seulement) | {prefix}identifiants refusés : un compte Google demande un mot de passe d'application. Puis « Créer un mot de passe d'application Google » : validation en deux étapes, création du mot de passe (« Ouvrir la page Google »), collage à la place du mot de passe habituel. |
| Serveur injoignable | {prefix}serveur injoignable. Vérifiez le nom et le port. |
| Serveur qui ne répond pas | {prefix}le serveur ne répond pas. Vérifiez votre connexion à Internet, puis réessayez. |
| Connexion coupée avant le chiffrement | {prefix}la connexion a été coupée avant d'être chiffrée. Vérifiez le port et la sécurité ; si cela se répète, le réseau utilisé peut en être la cause (Wi-Fi public, réseau d'entreprise) : réessayez depuis un autre réseau. |
| Connexion coupée pendant la vérification des identifiants | {prefix}le serveur a coupé la connexion pendant la vérification de vos identifiants, sans les refuser clairement. Vérifiez-les avant de réessayer : certains serveurs bloquent le compte après plusieurs essais. |
| Adresse Microsoft | Outlook.com et Hotmail n'acceptent pas de mot de passe ici : connectez-vous chez Microsoft dans votre navigateur. Norelly ne voit jamais votre mot de passe. |
| Attente du navigateur | Connectez-vous dans la fenêtre de votre navigateur, puis revenez ici. |
| Nouvel essai sans navigateur | Connexion à votre messagerie Microsoft… (Google : « Connexion à votre messagerie Gmail… ».) |
| Adresse Gmail | Connectez-vous chez Google dans votre navigateur : Norelly ne voit jamais votre mot de passe. Google affichera d'abord « Google n'a pas validé cette application » : cliquez sur « Paramètres avancés », puis sur « Accéder à Norelly (non sécurisé) ». Norelly n'a simplement pas encore été examinée par Google. |
| Attente du navigateur (Google) | Connectez-vous dans la fenêtre de votre navigateur, puis revenez ici. Si Google affiche « Google n'a pas validé cette application », cliquez sur « Paramètres avancés », puis sur « Accéder à Norelly (non sécurisé) ». |
| Connexion Google refusée ou abandonnée | La connexion avec Google n'a pas abouti. Si Google indique que Norelly a atteint son nombre maximal d'utilisateurs (100, tant que Google n'a pas validé l'application), ou si vous préférez ne pas passer par cette page, utilisez un mot de passe d'application : les étapes sont ci-dessous. |
| Envoi non vérifié à l'ajout | Compte ajouté. L'envoi n'a pas pu être vérifié, le serveur ne répondait pas : Norelly réessaiera à votre premier message. |
| Connexion annulée | La connexion a été annulée dans le navigateur. |
| Autre compte choisi | Le compte choisi dans le navigateur n'est pas celui de cette adresse. Réessayez en choisissant le compte de {address}. (Reconnexion : « autre compte choisi dans le navigateur ».) |
| Boîte inaccessible (Microsoft) | {prefix}votre compte Microsoft est bien connecté, mais Outlook.com refuse l'accès à la boîte. Vérifiez que l'accès IMAP est activé dans Outlook.com (Paramètres, Courrier, Transfert et IMAP), puis réessayez dans quelques minutes. |
| Fournisseur injoignable | Connexion au fournisseur impossible. Vérifiez votre connexion à Internet, puis réessayez. (Compte déjà ajouté : « connexion au fournisseur impossible ».) |
| Rester connecté refusé | Norelly n'a pas reçu l'autorisation de rester connecté à votre compte. Réessayez en acceptant toutes les autorisations demandées dans la page de connexion. (Reconnexion : « autorisation de rester connecté refusée ».) |
| Accès aux messages refusé | Norelly n'a pas reçu l'autorisation d'accéder à vos messages. Réessayez en cochant toutes les autorisations demandées dans la page de connexion. (Compte déjà ajouté : « accès aux messages refusé ».) |
| Fournisseur absent de cette version | Cette version de Norelly ne peut pas se connecter à ce fournisseur. Installez la version publiée de Norelly ou, pour Gmail, utilisez un mot de passe d'application. (Compte déjà ajouté : « connexion à ce fournisseur indisponible dans cette version ».) |
| Envoi désactivé (Microsoft) | {prefix}Microsoft n'autorise pas l'envoi depuis les applications pour ce compte. Envoyez depuis outlook.com, ou contactez le support Microsoft. |
| Changer le mot de passe | Saisissez le nouveau mot de passe de {address}. Norelly l'essaie avant de remplacer l'ancien. Champ « Nouveau mot de passe », bouton « Enregistrer » ; pendant l'essai : « Vérification du nouveau mot de passe… » ; champ vide : « Saisissez le nouveau mot de passe. » |
| Mot de passe changé | Mot de passe changé. La synchronisation reprend. |
| Paramètres du serveur | Fenêtre « Paramètres du serveur » : Serveurs de réception et d'envoi de {address}. Norelly les essaie avec le mot de passe du compte avant de remplacer les anciens. Bouton « Enregistrer » ; pendant l'essai : « Vérification des serveurs… » |
| Serveurs enregistrés | Serveurs enregistrés. La synchronisation reprend. |
| Nouveau serveur hors du domaine de l'adresse | « Serveur à confirmer » : {host} n'est pas un serveur du domaine de votre adresse. Norelly va lui envoyer le mot de passe de {address}. Continuez seulement si ce serveur est indiqué dans l'aide de votre fournisseur, jamais sur la seule foi d'un courriel ou d'un appel. Case « Je confirme que {host} est un serveur de mon fournisseur », boutons « Modifier les paramètres » et « Confirmer et enregistrer ». |
| Certificat refusé sur un serveur déjà utilisé par le compte | {prefix}connexion refusée par sécurité. |
| Mot de passe d'application révoqué (compte existant, serveurs de Google seulement) | Sous le compte : « Google demande un nouveau mot de passe d'application. » et bouton « Changer le mot de passe » (infobulle « Changer le mot de passe de {address} ») ; raison de l'icône « Hors ligne » : « mot de passe d'application Google nécessaire ». Dans la fenêtre : les trois étapes, la dernière étant « Copiez le code de 16 lettres affiché par Google et collez-le ci-dessous, dans le champ « Nouveau mot de passe ». » |
| Certificat refusé au changement de mot de passe | {prefix}connexion refusée par sécurité. (Un certificat ne s'accepte qu'à l'ajout du compte.) |
| Reconnexion nécessaire | Bouton « Se reconnecter » à côté du compte ; infobulle « Reconnexion nécessaire : {address} » ; « Compte reconnecté. » après succès. |
| Refus de sécurité | {prefix}connexion refusée par sécurité. |
| Compte existant | Un compte existe déjà pour cette adresse. |
| Retrait | … son mot de passe est effacé du trousseau et ses données locales sont supprimées. Les messages restent sur le serveur. |

`{prefix}` vaut « Serveur de réception (IMAP) : » ou « Serveur d'envoi
(SMTP) : ».

## Raccourcis

| Commande | Raccourci |
|---|---|
| Ajouter un compte… | palette |
| Changer le mot de passe du compte sélectionné… | palette |
| Modifier les serveurs du compte sélectionné… | palette |
| Supprimer le compte sélectionné… | palette |
