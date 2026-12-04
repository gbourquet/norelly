# Agenda : invitations par mail

[← Fonctionnalités](README.md)

## But

Recevoir une invitation à une réunion (envoyée depuis Gmail, Outlook,
Teams, Zoom ou tout autre agenda) et la comprendre d'un coup d'œil, sans
ouvrir de pièce jointe : de quoi il s'agit, quand, où, qui l'organise et
qui est invité. Comme dans Gmail ou Outlook, l'invitation apparaît aussitôt
dans l'agenda, en attente de réponse, pour qu'on ne prévoie rien d'autre
au même moment sans le savoir.

Une invitation peut être falsifiée : un message peut prétendre venir d'un
organisateur sans l'être. Norelly le signale clairement.

## Comportement attendu

### La carte de l'invitation

- Un message qui porte une invitation montre, **en tête du message**, au
  dessus du texte, une carte « Invitation » :
  - le **titre** de la réunion (« Sans titre » s'il n'y en a pas) ;
  - la **date et l'heure**, dans le fuseau horaire de l'ordinateur, écrites
    en toutes lettres dans la langue de l'interface ; « journée entière »
    pour un événement sans heure ; la mention **Se répète** pour une
    réunion répétée (la carte montre alors la première date) ; la mention
    **Provisoire** si l'organisateur ne l'a pas encore confirmée ;
  - le **lieu**, s'il est donné ;
  - l'**organisateur**, par son nom et son adresse ;
  - les **participants**, chacun avec sa réponse (« pas encore répondu »,
    « accepte », « refuse », « peut-être », « délègue ») ; l'utilisateur en
    premier, marqué « (vous) » ; au-delà de huit participants, « et N
    autres » ;
  - la réponse de l'utilisateur, s'il figure parmi les participants ;
  - l'état dans l'agenda : « Ajoutée à votre agenda, en attente de votre
    réponse », ou « Dans votre agenda » une fois qu'il a répondu.
- L'invitation est reconnue qu'elle soit jointe au message comme une
  pièce jointe ou présentée comme une autre version du texte. Un simple
  fichier d'agenda joint, qui n'est pas une invitation (billet,
  programme), n'a pas de carte : il propose **Ajouter à l'agenda** dans
  la liste des pièces jointes (voir la fiche de l'agenda).
- Une annulation, une réponse ou une proposition d'un autre horaire est
  présentée sur la même carte, avec un titre qui le dit (« Événement
  annulé », « Réponse à une invitation », « Proposition d'un autre
  horaire »).
- Tout le texte de l'invitation est affiché tel quel, jamais interprété ;
  un texte démesuré est raccourci.
- Chaque bouton de la carte (répondre, proposer un autre horaire, ajouter
  à l'agenda ou en retirer, accepter ou refuser une proposition) se
  retrouve dans le menu « Plus… » du message et a son raccourci clavier,
  rappelé dans son infobulle. Ils ne sont proposés que quand la carte du
  message ouvert offre le bouton, et font exactement la même chose.

### Conflit avec l'agenda

- Si un autre événement des agendas affichés occupe le même créneau, la
  carte le signale : « En même temps que « … » », avec sa date et ses
  heures.
- Ne comptent pas : un événement marqué « libre », un événement annulé,
  une invitation que l'utilisateur a refusée, et l'invitation elle-même.

### Expéditeur qui n'est pas l'organisateur

- Si le message n'a pas été envoyé par l'organisateur annoncé (invitation
  transférée, envoyée au nom de quelqu'un d'autre, ou usurpation), un
  avertissement bien visible ouvre la carte : « Attention : cette
  invitation n'a pas été envoyée par son organisateur (…). Vérifiez
  qu'elle est authentique avant d'y répondre. »
- Si le serveur du compte a constaté que l'expéditeur du message est
  falsifié, l'avertissement le dit : « l'expéditeur de ce message est
  falsifié. Cette invitation n'est probablement pas authentique. »
- La comparaison ne tient pas compte des majuscules dans les adresses.

### L'invitation dans l'agenda

- Dès que le message est reçu, l'invitation entre dans l'**agenda
  principal du compte** qui l'a reçue, sans geste de l'utilisateur.
- Sauf si elle est douteuse : une invitation qui n'a pas été envoyée par
  son organisateur, ou dont l'expéditeur est falsifié, n'entre pas
  d'elle-même dans l'agenda ; pas plus qu'une invitation rangée dans les
  indésirables, la corbeille ou les messages envoyés. Sa carte dit
  « Cet événement n'est pas dans votre agenda » et propose le bouton
  **Ajouter à l'agenda**. Un inconnu ne peut ainsi pas remplir l'agenda
  (et ses rappels) d'un simple envoi.
- Les rappels prévus par l'organisateur ne sont pas repris : l'utilisateur
  ajoute les siens, qui sont gardés quand la réunion est mise à jour.
- Tant que l'utilisateur n'a pas répondu, elle est affichée **hachurée**
  dans la semaine, le jour, le mois et le planning, et les lecteurs
  d'écran l'annoncent « (invitation en attente de réponse) ».
- Sa fiche permet de rouvrir le message d'origine.
- Si l'agenda affiché est ouvert quand l'invitation arrive, il se met à
  jour.
- Une invitation déjà dans un agenda du compte n'y est pas ajoutée une
  seconde fois (plusieurs messages de la même invitation, ou le même
  message dans plusieurs dossiers).

### Organiser une réunion

- Dans la fenêtre d'un rendez-vous, le champ **Participants** permet
  d'inviter des personnes : on tape un nom ou une adresse, Norelly
  propose les contacts du carnet et les adresses déjà utilisées ; une
  adresse invalide est refusée.
- Dès le premier participant, la fenêtre montre **Envoyer les invitations
  depuis** : le compte mail qui organise la réunion et envoie les
  invitations. Par défaut, c'est le compte de l'agenda choisi ; pour un
  agenda « Sur cet ordinateur », le premier compte. Une réunion déjà
  organisée garde son compte.
- À l'enregistrement, chaque participant reçoit une invitation par mail,
  envoyée comme un mail ordinaire (nouvel essai si le réseau manque,
  copie dans les messages envoyés). Gmail, Outlook et l'agenda d'Apple la
  présentent comme une invitation, avec des boutons pour répondre ; les
  autres messageries montrent un texte lisible (titre, date et heure avec
  le fuseau, lieu, lien de visio, description) et le fichier d'agenda
  joint.
- L'invitation est écrite dans la langue de l'interface. Ses rappels
  restent personnels : ils ne sont pas envoyés.
- En modifiant la réunion sans prévenir les participants, un participant
  ajouté reçoit à son tour l'invitation ; les autres ne reçoivent rien.
- **Trouver un créneau** montre quand chacun est occupé et propose des
  créneaux libres (voir [disponibilites.md](disponibilites.md)).
- Sans compte mail, on ne peut pas inviter : la fenêtre le dit.
- Une réunion reçue d'un autre organisateur montre ses participants en
  lecture seule, avec la mention de son organisateur.
### Mises à jour et annulations

Quand l'organisateur déplace, modifie ou annule une réunion, il envoie un
nouveau message ; l'agenda suit, comme dans Gmail ou Outlook.

- **Mise à jour.** Si la réunion est déjà dans l'agenda (reçue, acceptée
  ou importée), elle y est mise à jour dès réception du message, sans
  geste de l'utilisateur. Sa carte porte la mention **Mise à jour** et
  liste ce qui a changé, avec la valeur précédente : « Horaire modifié
  (avant : …) », « Lieu modifié (avant : …) », « Titre modifié »,
  « Répétition modifiée », « Description modifiée », « Lien de visio
  modifié » ; puis « Votre agenda est à jour ».
- Après un changement important (horaire, en général), l'organisateur
  attend une nouvelle réponse : la réunion redevient « en attente de
  réponse ». Après un changement mineur, la réponse déjà donnée est
  gardée. Les rappels choisis par l'utilisateur sont gardés.
- Si l'utilisateur avait retiré la réunion de son agenda, une mise à jour
  ne l'y remet pas d'office : la carte dit « Cet événement n'est pas dans
  votre agenda » et propose le bouton **Ajouter à l'agenda**.
- **Annulation.** La réunion reste dans l'agenda, marquée annulée (elle
  n'occupe plus le créneau : elle ne crée plus de conflit). La carte dit
  « Marqué annulé dans votre agenda » et propose le bouton **Retirer de
  l'agenda**, qui la supprime.
- **Une seule occurrence.** Pour une réunion répétée, une mise à jour ou
  une annulation peut ne concerner qu'une date : seule cette date change,
  ou est retirée, le reste de la série est gardé.
- **Ordre des messages.** Un message plus ancien que la version déjà dans
  l'agenda (reçu en retard, ou rouvert plus tard) ne la remplace jamais :
  sa carte dit « Une version plus récente de cet événement est déjà dans
  votre agenda » et ne propose rien.
- **Seul l'organisateur.** Une mise à jour ou une annulation n'est
  appliquée que si elle vient de l'organisateur de la réunion déjà dans
  l'agenda. Sinon (autre expéditeur, expéditeur falsifié, autre
  organisateur annoncé), la carte montre ce qui changerait mais dit « Ces
  changements n'ont pas été appliqués à votre agenda : ce message ne vient
  pas de l'organisateur de l'événement », et ne propose pas de retirer la
  réunion.
- **Ses propres réunions.** Un message ne modifie ni n'annule jamais une
  réunion que l'utilisateur organise, même s'il semble venir de lui (la
  copie d'une invitation qu'il a envoyée, ou un message qui se fait passer
  pour lui) : seul l'utilisateur change ses réunions. La carte d'un tel
  message ne propose ni de l'ajouter ni de la retirer de l'agenda.
- Si l'agenda a changé entre l'affichage de la carte et le clic sur un
  bouton, l'action est refusée avec un message, et la carte est à jour à
  la prochaine ouverture.

### Proposition d'un autre horaire reçue (organisateur)

Quand un participant d'une réunion que l'on organise propose un autre
horaire, on peut l'accepter ou la refuser sans réécrire l'invitation.

- Le message de la proposition montre la carte « Proposition d'un autre
  horaire » : qui la fait, l'**horaire proposé**, l'**horaire actuel** de
  la réunion, et le mot du participant s'il en a écrit un (affiché tel
  quel).
- Deux boutons, visibles sur la carte : **Accepter la proposition** et
  **Refuser**.
  - Accepter déplace la réunion dans l'agenda à l'horaire proposé et
    envoie la mise à jour à **tous les participants**, qui doivent
    répondre de nouveau.
  - Refuser laisse la réunion à son horaire et prévient le participant
    qui a proposé.
- Chaque message envoyé contient aussi un texte lisible qui dit ce qui
  change : un participant dont l'agenda ignore les propositions (Gmail,
  par exemple) comprend quand même.
- Une fois la proposition acceptée ou refusée, la carte le dit
  (« Proposition acceptée », « Proposition refusée ») et ne propose plus
  les boutons : une proposition ne se traite qu'une fois.
- Si la réunion a été modifiée depuis la proposition, la carte l'indique
  et ne propose pas de l'accepter : la proposition visait l'ancienne
  version.
- Seul un **participant de la réunion** peut proposer : une proposition
  envoyée par quelqu'un d'autre, ou dont l'expéditeur est falsifié, est
  signalée comme douteuse et n'offre aucun bouton.
- Seul l'organisateur traite les propositions : une proposition sur une
  réunion organisée par quelqu'un d'autre, ou absente de l'agenda, est
  seulement affichée.

### Suivre les réponses, prévenir les participants

- Quand un participant répond à une réunion que l'utilisateur organise
  (il accepte, répond peut-être, refuse), sa réponse est reportée dans la
  réunion dès que le message arrive, sans geste de l'utilisateur.
- La fiche de la réunion montre le décompte des réponses (« Réponses :
  2 oui, 1 peut-être, 1 non, 1 sans réponse ») et la réponse de chaque
  participant (« Bob : a accepté »).
- Seul un participant déjà invité peut répondre, et seulement pour
  lui-même : une réponse envoyée par quelqu'un d'autre, ou dont
  l'expéditeur est falsifié d'après le serveur du compte, est ignorée.
  Une réponse n'ajoute jamais de participant.
- Une réponse à toute une réunion répétée vaut pour toutes ses dates ;
  une réponse à une seule date ne vaut que pour cette date si elle a été
  modifiée à part.
- En enregistrant une modification d'une réunion qu'il organise, ou en
  la supprimant, l'utilisateur voit la question **« Prévenir les
  participants ? »** avec trois boutons : **Annuler** (rien ne change),
  **Enregistrer sans prévenir** (ou **Supprimer sans prévenir**) et
  **Enregistrer et prévenir** (ou **Supprimer et prévenir**). Pour une
  suppression, cette question tient lieu de confirmation.
- Prévenir envoie, depuis le compte qui organise la réunion :
  - après une modification, la réunion à jour à tous ses participants
    (leur agenda la met à jour) ; un participant retiré reçoit
    l'annulation ;
  - si la modification change l'horaire (jour, heure de début ou de fin,
    journée entière, répétition, ou date d'une seule occurrence), chaque
    participant doit répondre de nouveau : sa réponse repasse « sans
    réponse » dans la réunion et dans le décompte de la fiche, comme
    après avoir accepté une proposition d'un autre horaire ; un
    changement mineur (titre, lieu, description, lien) garde les
    réponses déjà données ; pour une date et les suivantes, seule la
    nouvelle suite de dates redemande une réponse si son horaire change ;
  - après la suppression, l'annulation de la réunion ; pour une seule
    date d'une réunion répétée, l'annulation de cette date seulement ;
    pour une date et les suivantes, la réunion écourtée.
- Ces messages sont écrits dans la langue de l'interface (« Mise à
  jour : … », « Annulé : … ») et partent comme les invitations.

### Répondre : Accepter, Peut-être, Refuser

- La carte d'une invitation à laquelle l'utilisateur est convié montre
  trois boutons : **Accepter**, **Peut-être**, **Refuser**, chacun avec
  une infobulle qui dit son effet sur l'agenda.
- Un clic enregistre la réponse et l'envoie à l'organisateur, depuis le
  compte qui a reçu l'invitation. Le message de réponse est compris par
  Gmail, Outlook et les autres agendas : la réponse de l'utilisateur
  s'affiche chez l'organisateur.
- Un **commentaire pour l'organisateur**, facultatif, part avec la
  réponse.
- **Prévenir l'organisateur**, coché d'office : décoché, la réponse est
  enregistrée sans envoyer de message. La carte dit à qui la réponse sera
  envoyée (« La réponse sera envoyée à … »). Pour une invitation douteuse
  (envoyée par quelqu'un d'autre que son organisateur, ou d'un
  expéditeur falsifié), la case est décochée d'office : l'organisateur
  n'est prévenu que si l'utilisateur le décide.
- Acceptée ou « peut-être », l'invitation reste dans l'agenda et n'est
  plus hachurée. **Refusée, elle est retirée de l'agenda** : elle
  n'apparaît plus dans les vues, le planning ni la recherche, ne
  déclenche plus de rappel et ne compte plus dans les conflits.
- La réponse choisie reste mise en évidence sur la carte du message,
  même après un refus, avec l'état dans l'agenda (« Dans votre agenda »,
  « Refusée : elle n'apparaît plus dans votre agenda ») et le commentaire
  envoyé. On peut **changer d'avis** : un autre bouton change la
  réponse, qui part à l'organisateur ; accepter ou répondre « peut-être »
  après un refus remet l'événement dans l'agenda, tel que l'invitation du
  message le décrit.
- Une mise à jour reçue pour une réunion refusée ne la remet pas d'office
  dans l'agenda : comme pour une réunion retirée, la carte propose de
  l'ajouter, et on peut aussi y répondre.
- Une version plus récente de l'invitation qui n'a pas été appliquée à
  l'agenda (elle ne vient pas de l'organisateur de l'événement) ne montre
  pas de boutons de réponse : la carte explique qu'il faut répondre depuis
  le message de l'organisateur. Sinon, la réponse porterait sur
  l'événement de l'agenda, pas sur l'horaire montré.
- Une invitation que l'utilisateur organise lui-même, une annulation, une
  réponse ou une invitation où il ne figure pas parmi les participants
  (par exemple reçue par une liste de diffusion) ne montrent pas de
  boutons.
- Si l'invitation n'est pas encore dans l'agenda, l'accepter ou répondre
  « peut-être » l'y ajoute ; la refuser ne l'y ajoute pas.
- Un titre très long est raccourci dans le sujet du message de réponse
  (comme dans celui des invitations et des propositions) : la réponse
  part quand même.

### Proposer un autre horaire

- Plutôt que de refuser une réunion qui tombe mal, l'utilisateur peut
  proposer un autre horaire à l'organisateur, comme dans Gmail ou
  Outlook : bouton **Proposer un autre horaire** sur la carte d'une
  invitation de son agenda, quand quelqu'un d'autre l'organise et
  qu'elle n'est pas annulée.
- Une fenêtre rappelle l'horaire prévu et propose de choisir un autre
  jour, d'autres heures, ou une journée entière, avec un **commentaire
  facultatif** (« je suis pris le matin »). « Envoyer la proposition »
  l'envoie ; « Annuler » ou Échap ferme sans rien envoyer.
- Un horaire identique à celui prévu, ou une fin avant le début, est
  refusé avec un message clair, sans rien envoyer.
- La proposition part à l'organisateur seul, depuis le compte qui a reçu
  l'invitation, par la file d'envoi (elle part dès que possible, même
  après une coupure). Les autres participants ne la reçoivent pas.
- Le message se lit dans n'importe quelle messagerie : son texte dit
  l'horaire proposé, l'horaire prévu et le commentaire, pour un
  organisateur dont l'agenda ne sait pas traiter les propositions (Google
  Agenda, par exemple).
- La proposition ne change pas l'agenda de l'utilisateur : la réunion y
  reste à l'horaire de l'organisateur tant qu'il ne l'a pas déplacée.
- La carte rappelle la dernière proposition envoyée : « Vous avez proposé
  un autre horaire : … ». Une nouvelle proposition remplace la précédente.
- Si l'organisateur **refuse la proposition**, la carte le dit :
  « L'organisateur a refusé votre proposition (…) ». Ce refus n'est pris
  en compte que s'il vient de l'organisateur de la réunion (même
  vérification de l'expéditeur que pour l'invitation) et qu'il porte sur
  la version de la réunion connue de l'agenda.

### Agenda en ligne qui envoie lui-même les invitations

Certains agendas en ligne (Fastmail, iCloud, Nextcloud…) envoient
eux-mêmes les invitations des réunions qu'on y enregistre. Pour un agenda
relié à un tel service, chaque invitation, mise à jour, annulation ou
réponse ne part **qu'une seule fois** : par le service en ligne, et non
plus par mail depuis Norelly.

- Norelly le reconnaît seul, à chaque synchronisation de l'agenda en
  ligne, et seulement pour l'adresse du compte que le service connaît.
  Sinon (agenda sur cet ordinateur, service qui ne le fait pas, autre
  adresse), les messages partent par mail, comme ailleurs.
- Dans le dialogue d'une réunion, dès qu'il y a des participants, la note
  sous le compte dit qui enverra les invitations : « Votre agenda en
  ligne enverra l'invitation à chaque nouveau participant à
  l'enregistrement » au lieu de l'envoi par mail.
- Organiser, modifier, déplacer ou supprimer la réunion, accepter
  l'horaire proposé par un participant : la réunion est enregistrée, le
  service prévient les participants.
- Répondre à une invitation rangée dans cet agenda : la réponse est
  enregistrée dans l'agenda et le service la transmet à l'organisateur.
- Proposer un autre horaire, et refuser une proposition, passent toujours
  par mail : les services en ligne ne les transmettent pas.
- Les invitations et réponses que le service reçoit pour l'utilisateur
  sont traitées comme celles reçues par mail (même vérification de
  l'organisateur, même entrée « en attente » dans l'agenda). Seules
  celles qui ont changé l'agenda sont retirées de sa boîte de réception
  d'agenda ; les autres (organisateur douteux, message illisible, déjà
  connu) y restent pour les autres appareils de l'utilisateur, et Norelly
  ne les relit que si elles changent. Une invitation reçue à la fois par
  mail et par le service n'apparaît qu'une fois.

## Cas limites

- Un message sans date lisible (fuseau inconnu, répétition refusée) montre
  la carte avec « Date illisible », sans conflit.
- Le nom d'un organisateur, d'un participant ou de qui propose un autre
  horaire n'est pas affiché s'il imite une adresse mail ou contient un nom
  de domaine : son adresse réelle s'affiche à sa place, sur la carte comme
  dans l'agenda. Les caractères invisibles qui pourraient maquiller un nom
  sont retirés ; ceux qu'exigent certaines écritures et les émojis
  composés sont gardés. Un nom qui, une fois nettoyé, n'a plus rien de
  lisible (seulement des blancs, des signes invisibles ou des accents
  isolés) n'est pas affiché non plus : l'adresse le remplace.
- Une invitation trop volumineuse, illisible ou qui décrit plusieurs
  réunions à la fois est traitée comme un mail ordinaire.
- Un compte sans agenda principal garde ses invitations en attente : elles
  entrent dans l'agenda dès qu'il existe.
- Un afflux d'invitations (par exemple à la première synchronisation d'un
  compte, ou un envoi massif malveillant) entre dans l'agenda par petits
  groupes, au fil des synchronisations suivantes : la réception du
  courrier n'est jamais ralentie par le traitement des invitations.
- Un message transféré qui contient une invitation n'est pas une
  invitation : seul le message reçu directement compte.
- Une réunion répétée dont une seule date est déplacée : la carte compare
  cette date à la série et montre son horaire d'origine.
- Une annulation qui ne précise pas la date de la réunion est traitée
  comme un mail ordinaire.

## Hors périmètre (pour l'instant)

- Ranger ou marquer lues les réponses des participants une fois
  reportées dans la réunion.
- Traiter une proposition sur une réunion qui se répète (elle est
  seulement affichée).
- Inviter depuis une seule date d'un rendez-vous répété.
- Répondre sans prévenir l'organisateur, pour une invitation rangée dans
  un agenda en ligne qui envoie lui-même les réponses : le service la lui
  transmet.
