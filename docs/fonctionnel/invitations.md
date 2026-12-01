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
  fichier d'agenda joint, qui n'est pas une invitation, reste une pièce
  jointe ordinaire.
- Une annulation, une réponse ou une proposition d'un autre horaire est
  présentée sur la même carte, avec un titre qui le dit (« Événement
  annulé », « Réponse à une invitation », « Proposition d'un autre
  horaire »).
- Tout le texte de l'invitation est affiché tel quel, jamais interprété ;
  un texte démesuré est raccourci.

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
- En modifiant la réunion, un participant ajouté reçoit à son tour
  l'invitation ; les autres ne reçoivent rien de plus pour l'instant.
- Sans compte mail, on ne peut pas inviter : la fenêtre le dit.
- Une réunion reçue d'un autre organisateur montre ses participants en
  lecture seule, avec la mention de son organisateur.

## Cas limites

- Un message sans date lisible (fuseau inconnu, répétition refusée) montre
  la carte avec « Date illisible », sans conflit.
- Une invitation trop volumineuse, illisible ou qui décrit plusieurs
  réunions à la fois est traitée comme un mail ordinaire.
- Un compte sans agenda principal garde ses invitations en attente : elles
  entrent dans l'agenda dès qu'il existe.
- Un message transféré qui contient une invitation n'est pas une
  invitation : seul le message reçu directement compte.

## Hors périmètre (pour l'instant)

- Répondre (accepter, peut-être, refuser) ; une invitation refusée
  disparaît alors de l'agenda.
- Appliquer une mise à jour ou une annulation reçue.
- Proposer un autre horaire, ou traiter une proposition reçue.
- Suivre les réponses des participants ; envoyer une modification ou
  une annulation aux participants déjà invités, ou à celui qu'on retire.
- Inviter depuis une seule date d'un rendez-vous répété.
