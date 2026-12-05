# Agenda : vues jour, semaine, mois et planning

[← Fonctionnalités](README.md)

## But

Voir ses rendez-vous à côté de son courrier, dans la même fenêtre : la
semaine en cours d'un coup d'œil, une seule journée en détail, le mois
entier, ou la liste des prochains rendez-vous ; passer
d'une période à l'autre et revenir à aujourd'hui ; sauter à une date
précise. Les heures sont celles de l'endroit où l'on se trouve, et
l'agenda se lit sans connaître aucun raccourci.

L'agenda reste **sur l'ordinateur**. On y range ses rendez-vous dans
plusieurs agendas (travail, famille, sport…), chacun de sa couleur, qu'on
crée, renomme, colore, masque ou supprime à la souris depuis la liste des
agendas. On y crée, lit, modifie et supprime ses événements, y compris
ceux qui se répètent : une seule date, celle-ci et les suivantes, ou
toutes, comme dans Gmail ou Outlook.

## Comportement attendu

### Passer du courrier à l'agenda

- En haut du panneau de gauche, deux boutons côte à côte, **Courrier** et
  **Agenda**, montrent ce qui est affiché et permettent de passer de l'un
  à l'autre.
- **Agenda** ouvre la **semaine en cours**. L'agenda occupe toute la
  largeur à droite du panneau de gauche ; le panneau de gauche montre un
  mini-calendrier et la liste des agendas.
- **Courrier** revient aux dossiers, là où on les avait laissés.
- Les mêmes gestes existent dans la palette de commandes (« Ouvrir
  l'agenda », « Ouvrir le courrier ») et en raccourcis (voir l'aide des
  raccourcis).
- Pendant que l'agenda est affiché, les actions du courrier (archiver,
  supprimer, répondre…) ne visent rien.

### Agendas créés d'office

- Un agenda **« Sur cet ordinateur »** existe toujours, même sans compte.
- Chaque compte de messagerie a son propre agenda principal (« Agenda »),
  créé dès l'ajout du compte. Supprimer le compte supprime ses agendas.
- Les noms de ces agendas sont écrits dans la langue de l'interface au
  moment de leur création.
- Chaque agenda a sa couleur ; ses événements s'affichent de cette
  couleur.

### Gérer ses agendas

- La liste **Agendas**, dans le panneau de gauche sous le mini-calendrier,
  range les agendas par propriétaire : **Sur cet ordinateur** d'abord,
  puis chaque compte sous son adresse ; l'agenda principal en tête de son
  groupe.
- Chaque agenda a une **case à sa couleur** : cochée, ses événements sont
  affichés ; décochée, ils disparaissent de la grille aussitôt (l'agenda et
  ses événements restent enregistrés). Le choix est gardé d'une fois sur
  l'autre.
- Un bouton **Nouvel agenda**, sous la liste, ouvre une fenêtre : le nom,
  le propriétaire (**Sur cet ordinateur** ou l'un des comptes) et la
  couleur, à choisir parmi une palette lisible en thème clair comme en
  thème sombre. Le nouvel agenda est affiché. La même action existe dans
  la palette de commandes.
- Chaque agenda a un menu **⋯** : **Renommer…** et **Changer la
  couleur…** ouvrent la même fenêtre, sans le choix du propriétaire ;
  **Exporter…** enregistre l'agenda dans un fichier (voir « Exporter un
  agenda, envoyer un événement ») ; **Supprimer…** demande confirmation
  en disant combien d'événements disparaîtront avec l'agenda (« Cet
  agenda ne contient aucun événement. », « Ses 12 événements seront
  supprimés eux aussi. »).
- Un agenda **principal** (celui de cet ordinateur, celui de chaque
  compte) se renomme et se colore, mais ne se supprime pas : son menu ne
  propose pas **Supprimer…**.
- Un propriétaire n'a pas deux agendas du même nom, majuscules comprises
  (« Sport » et « sport » sont le même nom) : la fenêtre le dit et reste
  ouverte. Deux propriétaires différents peuvent avoir chacun un agenda
  du même nom.
- Un nom ne peut pas être vide ; il est enregistré sans les espaces du
  début et de la fin.

### Importer un agenda

- **Importer un agenda…**, dans **Plus…** sous la liste des agendas (et
  la même action dans la palette de commandes), ouvre le sélecteur de fichiers du
  système : on y choisit un fichier d'agenda exporté de Google Agenda,
  d'Outlook, d'Apple Calendrier, de Thunderbird ou de tout autre logiciel
  qui écrit des fichiers `.ics`.
- Avant d'importer, une fenêtre montre le nom du fichier et le nombre
  d'événements qu'il contient, propose l'agenda où importer (le premier
  de la liste d'abord) ou **Un nouvel agenda…** (nom proposé : celui du
  fichier ; propriétaire et couleur au choix), puis dit ce que l'import va
  faire dans l'agenda choisi : combien d'événements seront **ajoutés**,
  **mis à jour**, **laissés de côté** parce qu'ils y sont déjà, et
  combien sont illisibles. Les chiffres changent avec l'agenda choisi.
- Un événement est reconnu par l'identifiant que lui donne son logiciel :
  réimporter le même fichier n'ajoute rien. Un événement modifié depuis
  (dans son logiciel d'origine) est mis à jour ; un fichier plus ancien
  que l'agenda ne revient jamais sur une modification plus récente, faite
  dans Norelly ou ailleurs. Une série et ses occurrences déplacées sont
  comparées une à une.
- Quand l'import modifierait des événements de l'agenda choisi, la
  fenêtre en nomme quelques-uns.
- Un fichier qui contient aussi des tâches (Thunderbird, Apple Rappels,
  Nextcloud Tâches…) les importe en même temps : la fenêtre dit combien
  de tâches il contient, propose la liste où les mettre (**Mes tâches**
  d'abord) et dit combien seront ajoutées, mises à jour ou laissées de
  côté dans cette liste, avec les mêmes règles que les événements (même
  tâche reconnue, fichier plus ancien sans effet). Un fichier qui ne
  contient que des tâches s'importe de la même façon, sans agenda à
  choisir ; aucun agenda n'est alors créé. Les tâches sont décrites dans
  [taches.md](taches.md).
- Un événement reçu par invitation n'est jamais modifié par un import :
  seuls les messages de son organisateur le mettent à jour. Il est
  compté parmi les événements laissés de côté.
- Les fuseaux horaires du fichier sont respectés, y compris les noms de
  fuseaux propres à Outlook (« Romance Standard Time » devient l'heure
  de Paris).
- Si tout est déjà dans l'agenda (et la liste) choisis, la fenêtre le
  dit et ne propose pas d'importer. Après l'import, un message dit
  combien d'événements, et de tâches, ont été ajoutés et mis à jour.
- Rien n'est importé à moitié : si l'import échoue, l'agenda est laissé
  tel qu'il était (et un nouvel agenda créé pour l'import est retiré) ;
  la fenêtre garde l'aperçu pour réessayer.
- Un fichier trop gros, qui contient trop d'événements, qui n'est pas un
  agenda, ou qui est une réponse ou une annulation d'invitation (elle se
  traite depuis le mail qui la porte) est refusé avec un message qui dit
  pourquoi.

### Ajouter un fichier d'agenda reçu par mail

- Un billet de train, une réservation ou un programme de conférence
  arrive souvent avec un fichier d'agenda joint (`.ics`) qui n'est pas
  une invitation : personne n'attend de réponse.
- Dans la liste des pièces jointes du message, ce fichier montre un court
  aperçu (le titre et le début de l'événement, ou « N événements ») et un
  bouton **Ajouter à l'agenda**, à côté d'**Ouvrir** et
  **Enregistrer…**.
- Le bouton ouvre la même fenêtre que l'import d'un agenda : choix de
  l'agenda (ou d'un nouvel agenda, nommé d'après le fichier), puis ce qui
  sera ajouté, mis à jour ou laissé de côté. Ajouter deux fois le même
  billet ne crée pas de doublon. Aucune réponse n'est envoyée.
- Un fichier reçu par mail est écrit par son expéditeur : il ne peut pas
  changer n'importe quoi dans l'agenda.
  - Il ne modifie jamais un rendez-vous avec organisateur ou
    participants déjà dans l'agenda (réunion de l'utilisateur, événement
    reçu par invitation, programme organisé par un tiers), ni un
    rendez-vous de l'agenda que le fichier dirait organisé ou avec
    participants : ils sont laissés de côté. Il ne met à jour qu'un
    rendez-vous personnel, comme un billet ou une réservation.
  - Ses rappels ne sont jamais repris : un événement ajouté n'en a
    aucun, un événement mis à jour garde ceux que l'utilisateur avait
    mis.
  - S'il modifierait des événements déjà dans un agenda, la fenêtre
    propose d'abord un nouvel agenda ; en choisissant cet agenda,
    l'utilisateur voit le nom des événements qui seraient modifiés.
  - Les tâches qu'il contient avec ses événements sont proposées dans la
    même fenêtre, pour la liste choisie ; seules les tâches nouvelles
    sont ajoutées, sans leurs rappels : une tâche déjà dans la liste
    n'est jamais modifiée par un fichier reçu (laissée de côté). Il ne
    range rien sous une tâche de l'utilisateur, ni rien de l'utilisateur
    sous une tâche à lui : une sous-tâche reste sous sa tâche principale
    seulement si celle-ci est ajoutée du même fichier, sinon elle arrive
    au premier niveau ; une tâche nouvelle que la liste attend déjà comme
    tâche principale d'une de ses sous-tâches est laissée de côté. Un
    fichier joint qui ne contient que des tâches ne propose pas d'ajout :
    il s'importe depuis l'agenda après l'avoir enregistré.
- Seuls les premiers fichiers d'agenda d'un message proposent un ajout ;
  les suivants restent des pièces jointes ordinaires. Un fichier lu une
  fois n'est pas relu à chaque ouverture du message.
- Une vraie invitation (demande, réponse, annulation) garde sa carte en
  tête du message et ses boutons de réponse ; sa pièce jointe ne propose
  pas d'ajout. Un fichier illisible ou démesuré reste une pièce jointe
  ordinaire ; un fichier pas encore téléchargé ne propose l'ajout
  qu'une fois téléchargé.

### S'abonner à un agenda publié

Jours fériés, vacances scolaires, matchs, agenda d'un club : beaucoup de
sites publient leur agenda sous forme de lien (`webcal://…` ou
`https://…`).

- Un bouton **S'abonner à un agenda…**, sous la liste des agendas (et la
  même action dans la palette de commandes), ouvre une fenêtre : le lien,
  un nom facultatif (sans nom, celui du site est repris) et la couleur.
  Un lien `webcal://` est lu comme son équivalent sécurisé ; un lien qui
  ne l'est pas (`http://`), ou qui porte un identifiant et un mot de
  passe, est refusé.
- Le lien est lu tout de suite : s'il ne mène pas à un agenda (site
  injoignable, page introuvable, accès refusé, contenu qui n'est pas un
  agenda ou trop volumineux), la fenêtre explique pourquoi, reste ouverte
  et rien n'est créé. On ne s'abonne pas deux fois au même lien.
- L'agenda abonné se range **Sur cet ordinateur** avec sa couleur. Une
  icône le signale : lecture seule, mis à jour automatiquement, et le nom
  du site qui le publie ; le lien lui-même n'est jamais affiché (il
  contient souvent un code d'accès privé). Il est gardé dans le trousseau
  du système, comme les mots de passe des comptes, et en est effacé quand
  on se désabonne ou qu'on supprime l'agenda. Si le trousseau ne répond
  pas, l'abonnement n'est pas créé ; si le lien n'y est plus, les mises à
  jour s'arrêtent et une icône d'alerte invite à se réabonner.
- Les rappels que le site aurait mis dans ses événements ne sont pas
  repris : un agenda abonné ne déclenche jamais de notification.
- Il se met à jour tout seul, plusieurs fois par jour pendant que
  Norelly est ouvert, et dès le lancement si sa dernière mise à jour est
  ancienne ; une mise à jour qui échoue est réessayée plus tôt. Un
  événement retiré par le site disparaît, un nouvel événement apparaît.
  Si le site n'a rien changé, rien n'est retéléchargé.
- Une mise à jour qui échoue garde la dernière version reçue : les
  événements restent affichés, et une icône d'alerte en dit la cause.
- Son menu **⋯** propose **Rafraîchir** (mise à jour immédiate),
  **Renommer…**, **Changer la couleur…** et **Se désabonner…**, qui
  demande confirmation puis retire l'agenda et ses événements (on peut se
  réabonner plus tard avec le même lien). Sa case l'affiche ou le masque
  comme les autres agendas.
- Ses événements se lisent mais ne se modifient pas : leur fiche
  l'explique et ne propose ni de les modifier, ni de les supprimer, ni de
  les déplacer à la souris ; un nouvel événement ne peut pas y être
  rangé (il n'est pas proposé dans la liste des agendas).

### Agenda en ligne d'un compte

Beaucoup de fournisseurs de messagerie offrent aussi un agenda en ligne,
celui que montrent le téléphone et le site du fournisseur. Norelly peut
le tenir à jour avec l'agenda du compte, dans les deux sens.

- Le menu **⋯** d'un compte propose **Agenda en ligne…**. La fenêtre
  propose l'adresse du serveur, déduite de l'adresse du compte, et
  l'identifiant du compte ; les deux se modifient. La case **Utiliser le
  même mot de passe que pour le courrier** est cochée : le mot de passe
  n'est pas redemandé ni montré. Décochée, un mot de passe se saisit ;
  il est gardé dans le trousseau du système, jamais ailleurs. Un compte
  connecté par son fournisseur (sans mot de passe de courrier) n'a pas
  cette case : un mot de passe d'application se saisit toujours.
- **Rechercher les agendas** trouve les agendas du compte sur le serveur
  (nom du serveur seul, ou l'adresse complète donnée par le
  fournisseur) et les liste, tous cochés : couleur et nom du serveur,
  l'agenda principal et ceux en lecture seule signalés. Les listes de
  tâches du compte sont proposées à part, sous les agendas, toutes
  cochées aussi (fiche Tâches, « Listes de tâches en ligne ») ; on peut
  ne relier que des listes. Un refus (mot de passe, serveur
  injoignable, certificat non valable, aucun agenda) est expliqué ;
  rien n'est relié.
- Les serveurs connus des grands fournisseurs sont essayés d'abord, puis
  le serveur annoncé par le domaine, puis le serveur saisi (ou proposé).
  Le serveur proposé pour un grand fournisseur n'est jamais remplacé par
  un serveur annoncé. Un serveur qui refuse l'accès (mot de passe
  refusé ou accès interdit, même avant de demander le mot de passe)
  arrête la recherche : le mot de passe n'est pas essayé ailleurs. Un serveur qui pourrait ne pas
  être celui du fournisseur ne reçoit pas le mot de passe sans
  question : un serveur annoncé par le domaine qui n'est ni le serveur
  saisi ni un serveur connu du fournisseur, ou, quand le mot de passe du
  courrier est repris, tout serveur qui n'est pas un serveur connu du
  fournisseur. La fenêtre montre alors le nom du serveur qui demande le
  mot de passe, avec deux boutons : **Envoyer le mot de passe à ce
  serveur** poursuit la recherche avec lui, **Ne pas envoyer** l'écarte
  sans rien lui envoyer et la recherche continue avec l'adresse suivante
  (ce serveur n'est plus contacté pendant cette recherche). S'il ne reste
  aucune adresse, l'échec est expliqué et l'adresse du serveur peut être
  corrigée.
- La recherche n'est gardée que quelques minutes, et oubliée, mot de
  passe compris, dès que la fenêtre se ferme : il faut alors la refaire
  pour relier les agendas.
- **Relier** : l'agenda principal du serveur devient l'agenda du compte
  dans Norelly ; chaque autre agenda coché devient un agenda du compte,
  avec son nom et sa couleur. Une première synchronisation suit aussitôt :
  les événements du serveur arrivent, ceux de l'agenda du compte partent
  sur le serveur. Quand le serveur envoie lui-même les invitations, il
  ne le fait jamais pour les réunions déjà présentes avant de relier :
  leurs participants ne reçoivent pas une seconde invitation. Chaque
  liste de tâches cochée devient une nouvelle liste de tâches ici.
- Un agenda que le serveur ne laisse pas modifier est en lecture seule
  ici aussi, comme un agenda abonné : un cadenas le signale dans la liste,
  ses événements s'ouvrent en consultation (la fiche explique pourquoi),
  et il n'est proposé ni pour un nouvel événement, ni pour déplacer un
  événement, ni pour un import. Les événements qu'il contenait déjà ici
  y restent, sans être envoyés ; ceux du serveur continuent d'arriver.
- La synchronisation se fait toute seule : au lancement, régulièrement
  pendant que Norelly est ouvert, et quelques secondes après une
  modification (plusieurs modifications rapprochées partent ensemble) ;
  seul le compte de l'agenda modifié est alors synchronisé.
  **Synchroniser maintenant**, dans la fenêtre et dans **Plus…** sous
  la liste des agendas, la lance tout de suite. Une seule synchronisation à la fois
  par compte.
- Un événement du serveur illisible ou trop long à lire est laissé de
  côté, sans bloquer les autres ; il est relu quand il change. Il en va
  de même d'un événement que le serveur range avec une tâche dans le
  même élément : il n'est ni repris, ni modifié, ni supprimé sur le
  serveur, pour ne pas faire disparaître la tâche. Si l'événement était
  déjà là, il est gardé ici tel quel, et ses modifications ou sa
  suppression faites ici ne partent pas sur le serveur tant que la
  tâche y est rangée avec lui. Pour s'en assurer, même pour un événement
  relié par une version précédente de Norelly, l'élément du serveur est
  relu avant chaque modification ou suppression envoyée.
- Un événement modifié des deux côtés garde la modification la plus
  récente ; rien ne disparaît sans qu'un des deux côtés l'ait supprimé.
- Un événement d'ici que Norelly ne parvient plus à relire (données
  abîmées sur cet ordinateur) n'est pas pris pour un événement
  supprimé : il n'est ni supprimé ni réécrit sur le serveur, et rien
  n'est repris par-dessus ; il attend, revu à chaque synchronisation.
  Sans connexion, les modifications faites ici attendent la prochaine
  synchronisation.
- La fenêtre montre ensuite le serveur, le nombre d'agendas et de
  listes de tâches reliés (ceux en lecture seule signalés), la
  dernière synchronisation (événements reçus et envoyés) ou la cause de
  son échec.
- **Délier** garde les agendas, les événements, les listes de tâches
  et leurs tâches ici, ne supprime rien
  sur le serveur et oublie le mot de passe. Supprimer le compte délie
  aussi son agenda en ligne.

### Semaine et jour

- La barre du haut porte, de gauche à droite : **Aujourd'hui**, la
  période précédente et la période suivante (flèches, dont l'infobulle
  dit « Semaine précédente », « Jour suivant », « Mois suivant »…), le
  titre de la période affichée, puis le choix de l'affichage **Jour**,
  **Semaine**, **Mois** ou **Planning** (celui en cours est mis en
  évidence).
- L'affichage choisi est **retenu** : l'agenda rouvre dans le même
  affichage, y compris au lancement suivant. La première fois, c'est la
  semaine.
- **Semaine** affiche sept jours ; la semaine commence le jour habituel de
  la langue de l'interface (le lundi en français, le dimanche en anglais).
- **Jour** affiche la journée de la période affichée ; dans la semaine en
  cours, c'est aujourd'hui.
- Le titre donne la période en toutes lettres : la journée (« mardi
  1er décembre 2026 ») ou les bornes de la semaine.
- Les dates en toutes lettres suivent l'usage de la langue : en français,
  le premier du mois s'écrit « 1er » (« 1er décembre ») ; en anglais,
  « December 1 ».
- Les heures s'écrivent dans le format de la langue : sur 24 heures en
  français, sur 12 heures en anglais.

### Mois

- **Mois** affiche le mois en six semaines complètes ; les jours des mois
  voisins sont grisés et aujourd'hui est repéré. Le titre donne le mois et
  l'année ; les flèches passent au mois précédent ou suivant.
- Chaque jour montre ses événements : les journées entières et les
  événements de 24 heures ou plus en barres de leur couleur qui
  s'étendent sur leurs jours, les autres avec leur heure de début et leur
  titre, dans l'ordre de la journée.
- Quand un jour ne peut pas tout montrer, sa dernière ligne indique
  **« +N autres »** ; un clic dessus ouvre ce jour dans l'affichage
  **Jour**. Le nombre de lignes suit la taille de la fenêtre.
- Un clic sur le numéro d'un jour ouvre ce jour dans l'affichage **Jour** ;
  un clic sur un événement ouvre sa **fiche**.

### Tâches dans l'agenda

- Les tâches à échéance paraissent dans tous les affichages, à côté des
  événements mais distinctes : bordure en pointillés, icône de liste et
  case à cocher.
  - **Jour** et **Semaine** : une tâche sans heure dans le bandeau des
    journées entières, sous les événements ; une tâche avec heure à son
    heure, dans la colonne de son jour.
  - **Mois** : dans son jour, avec son heure s'il y en a une.
  - **Planning** : à son jour, à sa place dans l'ordre de la journée,
    précédée de « Échéance » et de son heure.
- La case coche ou décoche la tâche ; un clic sur son titre ouvre la
  fenêtre de la tâche.
- Le bouton **Tâches** de la barre masque ou affiche les tâches ; il est
  enfoncé quand elles sont affichées. Le choix est retenu, y compris au
  lancement suivant.

### Planning

- **Planning** liste les prochains événements **jour par jour**, à partir
  d'aujourd'hui : pour chaque jour, sa date (« mardi 1er décembre »,
  aujourd'hui mis en évidence ; l'année n'est écrite que pour un jour
  d'une autre année que l'année en cours, « vendredi 1er janvier 2027 »),
  puis ses événements dans l'ordre, avec leurs heures (ou « Journée entière », ou les jours
  couverts), la couleur de leur agenda, leur titre et leur lieu. Seuls
  les jours qui ont des événements sont listés.
- Un événement déjà commencé (un congé en cours) figure au premier jour
  de la liste.
- Un clic sur un événement ouvre sa **fiche**.
- La suite se charge d'elle-même en faisant défiler la liste, ou par le
  bouton **Afficher la suite** en bas.
- Le titre dit d'où part la liste (« À partir du 1er décembre 2026 ») ; les
  flèches la font partir une semaine plus tôt ou plus tard, un clic dans
  le mini-calendrier la fait partir du jour choisi, **Aujourd'hui** la
  ramène à aujourd'hui.
- Sans aucun événement à venir, la liste le dit. Quand plus rien n'est
  prévu dans l'année qui suit le dernier événement listé, la liste
  s'arrête et le dit.

### Aujourd'hui et l'heure actuelle

- Le jour d'aujourd'hui est repéré dans l'en-tête des jours (date sur fond
  de couleur) et dans le mini-calendrier.
- Une ligne rouge marque l'heure actuelle dans la colonne d'aujourd'hui ;
  elle avance d'elle-même. À l'ouverture, la grille montre l'heure
  actuelle (ou le début de la matinée pour un autre jour).
- **Aujourd'hui** ramène à la période qui contient aujourd'hui, dans
  l'affichage en cours.

### Événements

- Un événement s'affiche à sa place dans la grille des heures, de la
  hauteur de sa durée, avec son titre, ses heures et son lieu. Un
  événement très court garde une hauteur lisible.
- Les événements **sur la journée entière**, et ceux qui durent 24 heures
  ou plus, sont dans un bandeau en haut, au-dessus des heures, en barres
  qui s'étendent sur leurs jours. Une barre qui commence avant la période
  affichée ou continue après est coupée net de ce côté.
- Un événement qui passe minuit (sans durer 24 heures) apparaît dans
  chacun de ses jours.
- Quand des événements **se chevauchent**, ils se partagent la largeur du
  jour, côte à côte, sans se masquer ; un événement s'étend sur les
  colonnes restées libres pendant toute sa durée. Des événements qui se
  suivent sans se chevaucher gardent toute la largeur.
- Un événement sans titre s'affiche « (Sans titre) ». Le texte d'un
  événement est toujours affiché tel quel, jamais interprété.
- Les heures sont celles du **fuseau horaire de l'ordinateur** : un
  rendez-vous fixé à 9 h 30 à Paris s'affiche à 3 h 30 sur un ordinateur
  réglé sur New York. Une journée entière reste la même date partout.
- Un événement répété apparaît à chacune de ses dates de la période.
- Si un événement ne peut pas être affiché (fuseau horaire inconnu,
  répétition illisible), un bandeau l'indique au-dessus de la grille, avec
  leur nombre. Si un événement se répète trop souvent sur la période,
  seules ses premières dates sont affichées et un bandeau le signale.

### Créer un événement

- Un bouton **Nouvel événement**, en haut du panneau de gauche (à la
  place de « Nouveau message »), est toujours visible quand l'agenda est
  affiché. Il ouvre le dialogue complet, sur aujourd'hui à l'heure pleine
  qui suit (ou le premier jour affiché, le matin), pour une heure. Le même
  geste existe dans la palette de commandes et en raccourci ; depuis le
  courrier, il ouvre d'abord l'agenda.
- Au survol de la grille, le créneau sous la souris est repéré (« + »
  et l'heure). Un **clic sur un créneau libre** propose une **création
  rapide** : le jour et l'heure choisis (à la demi-heure), pour une heure,
  et seulement le titre à saisir. **Entrée** ou **Enregistrer**
  l'enregistre ; **Plus d'options** ouvre le dialogue complet en gardant
  ce qui a été saisi.
- Un clic dans le bandeau des journées entières, hors d'un événement,
  propose de même un événement sur la journée entière de ce jour.
- Le nouvel événement va dans le premier agenda affiché ; le dialogue
  permet d'en choisir un autre.

### Créer un événement depuis un mail

- **Créer un événement** se trouve dans le menu **Plus…** du mail ouvert
  et dans le menu du clic droit sur une conversation de la liste (et dans
  la palette de commandes). Il vise le dernier message de la
  conversation.
- L'agenda s'ouvre sur le dialogue d'un nouvel événement, prérempli :
  - le **titre** reprend le sujet du mail, sans ses « Re : », « Fwd : »,
    « TR : » et semblables ;
  - la **description** cite le début du texte du mail (texte brut, coupé
    proprement entre deux mots s'il est long), précédé de l'expéditeur et
    de la date du mail ;
  - la date est aujourd'hui, à l'heure pleine qui suit, pour une heure :
    aucune date n'est lue dans le texte du mail ; on la règle dans le
    dialogue.
- Tout reste modifiable avant d'enregistrer ; **Annuler** ne crée rien.
- L'événement garde un lien vers le mail d'où il vient : sa fiche propose
  **Ouvrir le mail d'origine**, qui revient au courrier, sur le dossier
  du mail, et l'ouvre. Le lien suit le mail s'il est rangé dans un autre
  dossier. Si le mail a été supprimé, la fiche l'indique à la place du
  lien, sans erreur.
- Ce lien ne sert qu'à Norelly sur cet ordinateur : il ne quitte jamais
  l'ordinateur quand un événement est partagé.
- Si le mail n'est pas encore disponible sur l'ordinateur (pas encore
  téléchargé), un message l'explique et rien ne s'ouvre.

### Le dialogue d'un événement

- Il règle : le **titre** ; l'**agenda** (un agenda de compte est suivi
  de l'adresse du compte) ; **journée entière** ou non ; le **début** et
  la **fin** (date, et heure sauf journée entière) ; le **fuseau horaire**
  (celui de l'ordinateur par défaut), et au besoin un autre fuseau pour la
  fin (un vol, par exemple) ; le **lieu** ; le **lien de visio** ; la
  **description** ; la **disponibilité**, **occupé** (par défaut) ou
  **libre** ; la **répétition** ; les **rappels**.
- Changer le début déplace la fin d'autant : la durée est gardée.
- Une journée entière va du premier au dernier jour choisis, compris.
- Un titre vide est accepté (« (Sans titre) » s'affiche).
- **Enregistrer** ferme le dialogue et la grille montre aussitôt
  l'événement. Si quelque chose est refusé (fin avant le début, fuseau
  inconnu, lien de visio qui n'est pas une adresse web, texte trop long),
  un message l'explique dans le dialogue, sans rien perdre de la saisie.
- Le lien de visio doit être une adresse web (`https://…` ou `http://…`).

### Répéter un événement

- La liste **Répéter** propose : **Ne se répète pas** (par défaut),
  **Chaque jour**, **Chaque semaine le** jour du début, **Chaque mois le**
  jour du début, **Chaque année le** jour du début, et **Personnalisée…**.
- **Personnalisée** règle l'intervalle (tous les N jours, semaines, mois
  ou années), les jours de la semaine pour une répétition hebdomadaire,
  et la fin : **jamais**, **le** jour choisi (compris) ou **après** N
  fois.
- Une répétition reçue d'une autre application que ces choix ne savent
  pas dire (« le deuxième mardi du mois », par exemple) s'affiche
  correctement et le dialogue la résume en lecture seule : elle est
  gardée telle quelle à l'enregistrement, sauf si l'on en choisit une
  autre dans la liste.
- Une répétition refusée (fin avant le début, intervalle ou nombre de
  fois hors limites) est expliquée dans le dialogue, sans rien perdre de
  la saisie.

### Rappels

- Un événement peut avoir plusieurs rappels (jusqu'à dix) : au début,
  quelques minutes, heures ou jours avant ; pour une journée entière, le
  jour même, la veille ou quelques jours avant, à 9 h. Dans le dialogue,
  **Ajouter un rappel** en ajoute un, une liste le règle, une croix le
  retire.
- Un nouvel événement reçoit le **rappel par défaut** choisi dans les
  paramètres (10 minutes avant, au départ ; « Aucun rappel » possible).
  Une journée entière n'en reçoit pas d'office.
- La fiche d'un événement liste ses rappels.
- À l'heure dite, si Norelly est ouvert, une **notification** du système
  affiche le titre de l'événement et son heure, rien d'autre, et le
  panneau des **rappels** s'ouvre. Plusieurs rappels en même temps ne
  donnent qu'une notification au-delà de trois.
- Dans le panneau, chaque rappel propose **Reporter** (5, 10 ou
  15 minutes, une heure, un jour) et **Ignorer** ; **Tout ignorer** les
  ignore tous ; un clic sur le titre ouvre l'événement. Un rappel reporté
  revient à la fin du report.
- Norelly ne tourne pas en arrière-plan : les rappels passés pendant qu'il
  était fermé sont présentés **ensemble**, au lancement, dans le panneau
  des **rappels manqués**, sans notification. Seuls ceux de la dernière
  semaine sont présentés ; au-delà de cinquante, les plus anciens sont
  seulement comptés.
- Le bouton **Rappels** de la barre de l'agenda ouvre le panneau à tout
  moment ; il indique combien de rappels attendent.
- Les événements d'un agenda masqué ne sonnent pas. Un événement
  supprimé n'a plus de rappel.
- Les rappels des tâches passent par le même panneau, avec l'échéance de
  la tâche ; un clic sur le titre ouvre la tâche.
- Un rappel venu d'un autre agenda (fichier, invitation) est gardé : les
  rappels qui affichent un message sont modifiables, les autres (courriel,
  son) restent tels quels.

### Ouvrir, modifier, supprimer un événement

- Un clic sur un événement, dans tous les affichages (jour, semaine,
  mois, planning), ouvre sa **fiche** ; pour un événement répété, celle de
  l'occurrence cliquée. La fiche donne le titre, le jour et les heures (le
  fuseau est indiqué s'il diffère de celui de l'ordinateur), agenda, lieu,
  disponibilité, description.
- Le texte de l'événement (titre, lieu, description) est toujours affiché
  tel quel, jamais interprété ; la description garde ses retours à la
  ligne.
- Un lien de visio s'ouvre dans le navigateur par **Rejoindre la visio** ;
  l'adresse est affichée à côté. Une page de l'événement, s'il en a une,
  s'ouvre de même. Un lien qui n'est pas une adresse web sûre n'est pas
  ouvert.
- **Modifier** ouvre le dialogue avec les valeurs de l'événement. Changer
  d'agenda y déplace l'événement.
- **Supprimer** demande confirmation (« Supprimer cet événement ? ») avant
  de supprimer ; **Annuler** laisse l'événement en place.
- Un **événement répété** s'ouvre à la date cliquée ; sa fiche dit sa
  répétition en clair (« Chaque semaine le mardi, 10 fois »).
- Pour une date d'un événement répété, **Enregistrer** et **Supprimer**
  demandent d'abord : **Cet événement**, **Cet événement et les
  suivants** ou **Tous les événements** ; **Annuler** ne change rien et
  laisse le dialogue ouvert.
  - **Cet événement** : seule cette date change (ou disparaît), les
    autres restent comme elles étaient.
  - **Cet événement et les suivants** : la répétition s'arrête juste
    avant cette date et une nouvelle répétition commence à cette date,
    avec les changements ; une répétition limitée à N fois garde le même
    nombre total de fois. Depuis la première date, cela revient à « Tous
    les événements ».
  - **Tous les événements** : toute la répétition change ; un changement
    de jour ou d'heure s'applique à toutes les dates. Les dates modifiées
    une à une gardent leurs changements tant que le début de la
    répétition ne bouge pas.
  - Si l'on a changé la répétition ou l'agenda, « Cet événement » n'est
    pas proposé, et la fenêtre dit pourquoi : ce changement concerne
    toute la série.
- Une date d'une répétition reçue seule, sans le reste de la série (une
  invitation à une seule date, par exemple), s'ouvre en lecture seule :
  la fiche l'explique, sans proposer **Modifier** ni **Supprimer**.
- Un événement disparu entre-temps : la fiche n'affiche qu'un message
  d'erreur.

### Exporter un agenda, envoyer un événement

- **Exporter…**, dans le menu **⋯** d'un agenda, enregistre tout
  l'agenda, affiché ou masqué, dans un fichier `.ics` que Google
  Agenda, Outlook et Apple Calendrier savent importer. La fenêtre
  d'enregistrement du système propose le nom de l'agenda ; l'utilisateur
  choisit le dossier. Annuler n'écrit rien.
- Le fichier garde tout ce que l'agenda sait de chaque événement :
  heures et fuseau horaire, répétition et dates modifiées, rappels,
  organisateur et participants, et ce qu'un autre agenda y avait mis et
  que Norelly n'affiche pas. Importé de nouveau dans Norelly, il redonne
  les mêmes événements. Le nom de l'agenda est repris par les agendas
  qui le lisent.
- Ce qui reste propre à cet ordinateur ne sort jamais : le lien d'un
  événement vers le mail d'où il a été créé n'est pas écrit.
- Une fois le fichier écrit, un message sous la liste des agendas dit son
  nom et le nombre d'événements enregistrés. Un fichier déjà présent
  n'est remplacé qu'une fois le nouveau entièrement écrit : en cas
  d'échec, l'ancien reste intact.
- Un agenda vide n'est pas exporté, et un agenda trop grand pour être
  relu ensuite (plus de dix mille événements, ou un fichier de plus de
  10 Mo) non plus : un message l'explique, sans rien demander.
- **Envoyer par mail**, dans la fiche d'un événement, ouvre un nouveau
  message prêt à compléter : l'événement entier (avec sa répétition) en
  pièce jointe `.ics`, son titre en sujet, sans destinataire. Le message
  part du compte de l'agenda ; pour un agenda « Sur cet ordinateur », du
  compte affiché dans le courrier, sinon du premier compte. Sans aucun
  compte, le bouton n'est pas proposé. Le destinataire peut ajouter
  l'événement à son propre agenda.

### Déplacer ou changer la durée à la souris

- Dans les affichages **Jour** et **Semaine**, un événement se **glisse**
  à la souris : il se déplace à une autre heure, ou à un autre jour de la
  semaine, en gardant sa durée. Pendant le glisser, un aperçu montre la
  nouvelle place et les nouvelles heures ; l'événement d'origine reste
  pâli à sa place.
- Le **bord bas** d'un événement se tire pour changer l'heure de fin ; un
  petit trait apparaît sur ce bord au survol et le curseur change. Le
  début ne bouge pas ; l'événement dure au moins un quart d'heure et ne
  finit jamais avant de commencer.
- Le placement se fait **au quart d'heure près**. Un événement peut être
  poussé au-delà de minuit : il continue le lendemain.
- Une journée entière (ou un long événement) se glisse dans le bandeau du
  haut, **par jour**.
- **Relâcher** enregistre ; **Échap**, avant de relâcher, annule et
  l'événement reprend sa place. Un simple clic, sans bouger, ouvre la
  fiche comme d'habitude.
- Pour une date d'un **événement répété**, la même question que dans le
  dialogue est posée (**Cet événement**, **Cet événement et les
  suivants**, **Tous les événements**) ; **Annuler** remet l'événement en
  place.
- Une date reçue seule, en lecture seule, ne se déplace pas : un message
  le dit.
- Si l'enregistrement est refusé, l'événement reprend sa place et un
  message l'explique au-dessus de la grille.
- Le glisser n'est qu'un raccourci : les mêmes changements se font dans
  le dialogue, par **Modifier** (jour, heure de début, heure de fin).
- La vue **Mois** ne permet pas de glisser : un événement s'y déplace par
  son dialogue.

### Rechercher un événement

- Un champ **Rechercher un événement**, toujours visible à droite de la
  barre de l'agenda, cherche dans le **titre**, le **lieu** et la
  **description** des événements, passés comme à venir. Le même geste
  existe en raccourci (« / » quand l'agenda est affiché) et dans la
  palette de commandes.
- La recherche part d'elle-même après une courte pause de frappe, ou tout
  de suite par **Entrée**. Le début d'un mot suffit (« dent » trouve
  « Dentiste ») ; accents et majuscules sont indifférents ; plusieurs
  mots doivent tous se trouver dans un même événement ; des mots entre
  guillemets se cherchent à la suite.
- Les résultats s'affichent à la place de la vue : d'abord ceux **à
  venir** (un événement en cours compris), du plus proche au plus
  lointain, puis ceux **passés**, du plus récent au plus ancien. Chacun
  montre sa date (et son heure), la couleur de son agenda, son titre, son
  lieu et le nom de son agenda. La suite se charge en faisant défiler la
  liste, ou par **Afficher la suite**.
- Un événement **répété** n'apparaît qu'une fois : à sa prochaine date,
  ou à sa dernière s'il est terminé.
- Seuls les agendas affichés sont fouillés.
- Un clic sur un résultat ferme la recherche et ouvre son jour dans
  l'affichage **Jour**.
- **Échap**, la croix du champ, ou un champ vidé ferment la recherche :
  la vue revient telle qu'elle était. Sans résultat, la liste le dit.
- Le texte cherché n'est jamais interprété : une recherche ne peut pas
  échouer à cause d'un caractère particulier. Une recherche démesurée
  (trop longue, trop de mots) est refusée avec un message.

### Mini-calendrier

- Le mini-calendrier, dans le panneau de gauche, montre un mois entier :
  aujourd'hui y est repéré, et les jours affichés à droite sont surlignés.
- Ses flèches changent de mois sans changer la période affichée.
- Un clic sur un jour affiche la période qui le contient, dans l'affichage
  en cours (la semaine de ce jour, ce jour, son mois, ou le planning à
  partir de ce jour).

### Importer un ancien fichier d'agenda (.vcs)

Les anciens exports (vieil Outlook, téléphones Nokia, Sony Ericsson…)
utilisent encore l'ancien format vCalendar, en fichiers `.vcs`.

- Un fichier `.vcs` se choisit et s'importe comme un fichier `.ics`,
  avec le même aperçu (ajoutés, mis à jour, déjà présents) et le même
  choix de l'agenda de destination.
- Titres, lieux et descriptions gardent leurs accents, quel que soit
  l'encodage du fichier.
- Les heures tiennent compte du décalage horaire déclaré par le fichier
  (heure d'été comprise) ; un fichier qui n'en déclare pas est lu à
  l'heure de l'ordinateur.
- Les événements d'une journée entière (anniversaires, congés) restent
  des journées entières.
- Les répétitions (chaque jour, certains jours de la semaine, un jour du
  mois, le premier lundi du mois, chaque année…) sont reprises, avec
  leur nombre d'occurrences ou leur date de fin ; un événement dont la
  répétition n'a pas d'équivalent n'est pas importé, et l'aperçu le
  compte parmi les événements écartés, plutôt que de le répéter à
  d'autres dates.
- Le rappel d'un événement devient un rappel avant son début.
- Les événements sans identifiant (fréquent sur les téléphones) en
  reçoivent un, déduit de leur contenu : réimporter le même fichier ne
  crée pas de doublons.
- Les tâches du fichier ne sont pas importées ; les participants et les
  pièces jointes non plus.
- Seul l'import est possible : l'agenda s'exporte au format `.ics`.

### Erreurs

- Si l'agenda ne peut pas être lu, un message l'explique au-dessus de la
  grille ; il disparaît dès qu'une lecture réussit.

## Cas limites

- Sans aucun compte, l'agenda s'ouvre avec l'agenda « Sur cet
  ordinateur », et un nouvel agenda ne peut être rattaché qu'à cet
  ordinateur.
- Un compte supprimé pendant qu'on crée un agenda pour lui : la création
  est refusée et la fenêtre l'explique.
- Une période change pendant une lecture lente : seule la dernière
  période demandée s'affiche.
- Le passage à l'heure d'été ou d'hiver ne décale pas les jours : une
  journée commence toujours à minuit, heure de l'ordinateur.
- Au tout premier lancement, aucun rappel n'est présenté comme manqué.
- L'ordinateur sort de veille : les rappels passés pendant la veille
  sonnent dans la minute.
- Un rappel ignoré ailleurs (autre fenêtre) puis reporté : un message
  l'explique, la liste se met à jour.
- Un agenda modifié pendant un import (par une autre fenêtre) : l'aperçu
  est recalculé au moment d'importer ; si l'agenda change sans cesse,
  l'import est abandonné sans rien écrire et la fenêtre l'explique.
- Un fichier importé ne crée jamais de lien vers un mail ni de réponse à
  une invitation : ces marques restent propres à cet ordinateur, et un
  événement mis à jour garde les siennes.
- Un site qui redirige son agenda vers une autre adresse sécurisée est
  suivi ; une redirection vers une adresse non sécurisée, ou des
  redirections sans fin, font échouer la mise à jour.
- Un agenda publié qui contient deux fois le même événement n'en garde
  qu'un.
- Hors connexion, la mise à jour échoue et sera réessayée ; les
  événements déjà reçus restent.

## Hors périmètre (pour l'instant)

- Rappels quand Norelly est fermé ; inviter des personnes (les
  correspondants d'un mail ne deviennent pas
  encore des participants de l'événement créé depuis ce mail) ; lire une
  date dans le texte d'un mail ; chercher un événement par ses
  participants.
- Déplacer un agenda d'un propriétaire à un autre ; changer l'ordre des
  agendas.
- S'abonner à un agenda publié qui demande un identifiant et un mot
  de passe.
