# Agenda : disponibilités et proposition de créneaux

[← Fonctionnalités](README.md)

## But

Pour organiser une réunion, il faut trouver un moment où tout le monde
est libre. Comme Gmail ou Outlook, Norelly montre, en invitant des
participants, quand chacun est occupé (si son serveur d'agenda le
permet) et propose des créneaux libres ; un clic sur un créneau règle
l'horaire de la réunion.

On peut aussi envoyer par mail la liste des moments où l'on est
disponible, à quelqu'un qui n'utilise pas le même agenda. Norelly n'a pas
de serveur : il ne propose pas de page de prise de rendez-vous en ligne.

## Comportement attendu

### Trouver un créneau en invitant des participants

- Dans la fenêtre d'un rendez-vous, dès le premier participant, un bouton
  **Trouver un créneau** apparaît sous les participants.
- Un clic montre les **disponibilités du jour de la réunion**, de 8 h à
  19 h : une ligne pour soi (**Vous**), puis une ligne par participant.
  Les moments occupés sont grisés ; l'horaire actuel de la réunion est
  encadré. Survoler un moment occupé en donne les heures.
- Sous ce bandeau, **Créneaux libres proposés** : des moments où tous
  ceux dont on connaît les disponibilités sont libres, sur la semaine qui
  commence le jour de la réunion, pendant les heures de travail
  habituelles (du lundi au vendredi, de 9 h à 18 h), de la durée de la
  réunion. Chaque créneau commence à l'heure ou à la demie, jamais dans
  le passé ; les créneaux sont répartis sur les moments libres plutôt
  que serrés les uns contre les autres.
- Un clic sur un créneau règle le début et la fin de la réunion ; le
  bandeau suit. Changer les participants, la date, l'heure ou le compte
  qui envoie les invitations met les disponibilités à jour ;
  **Actualiser les disponibilités** les relit à la demande.
- Rien n'est envoyé aux participants avant l'enregistrement de la
  réunion.

### D'où viennent les disponibilités

- **Les siennes** viennent de l'agenda sur cet ordinateur (agendas
  affichés), y compris chaque date des rendez-vous répétés. Un rendez-vous
  marqué **libre**, annulé, ou une invitation refusée n'occupent pas.
  En modifiant une réunion, son propre horaire ne compte pas comme
  occupé.
- **Celles des participants** sont demandées au serveur d'agenda en ligne
  du compte qui envoie les invitations, s'il est relié et s'il les donne.
  Le serveur ne répond que pour les personnes qu'il connaît (souvent
  celles de la même entreprise ou du même fournisseur) : pour les autres,
  la ligne indique **inconnues**, et seules les disponibilités connues
  comptent pour les créneaux proposés.
- Quand les disponibilités des participants ne peuvent pas être
  demandées, Norelly propose les créneaux d'après les siennes seulement et
  dit pourquoi :
  - l'agenda en ligne du compte n'est pas relié ;
  - le serveur d'agenda du compte ne donne pas les disponibilités ;
  - le serveur n'a pas répondu (réseau absent, mot de passe refusé).
- Seuls les moments occupés sont demandés et montrés : jamais le titre ni
  le détail des rendez-vous des participants.

### Envoyer ses disponibilités par mail

- **Envoyer mes disponibilités…**, dans **Plus…** sous la liste des
  agendas (et dans la palette de commandes), ouvre un nouveau message du compte affiché (le
  premier compte sinon) : sujet **Mes disponibilités**, puis, jour par
  jour, les moments libres de la semaine qui commence aujourd'hui,
  pendant les heures de travail, et le fuseau horaire des heures.
- Le texte est un texte ordinaire, lisible par tous : on le complète ou
  le raccourcit, on choisit les destinataires, puis on l'envoie comme
  n'importe quel message.
- Sans compte mail, Norelly explique qu'il faut d'abord en ajouter un.

## Cas limites

- Une partie de l'agenda illisible (rendez-vous répété impossible à
  calculer) : un avis invite à vérifier le créneau choisi.
- Une journée entière ou une saisie incomplète : les créneaux proposés
  durent une heure.
- Aucun moment libre pour tous dans la semaine : la fenêtre le dit ; on
  peut changer la date de la réunion pour chercher plus loin.
- Une réponse du serveur illisible ou démesurée pour un participant : ses
  disponibilités sont tenues pour inconnues, jamais pour libres.

## Hors périmètre (pour l'instant)

- Régler ses heures de travail.
- Disponibilités des participants par un autre moyen que le serveur
  d'agenda du compte (Microsoft 365, carnet partagé).
- Page de prise de rendez-vous en ligne.
