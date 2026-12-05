# Gérer vos agendas

[← Retour au sommaire](README.md)

Cette page explique comment organiser vos agendas : les afficher, en
créer, les importer, les exporter, les retrouver sur vos autres appareils
et les partager. Pour consulter et ajouter vos rendez-vous, voir
[Consulter votre agenda](calendar.md).

Sous le mini-calendrier, la liste **Agendas** montre vos agendas et leur
couleur : chaque rendez-vous prend la couleur de son agenda. Ils sont
rangés par endroit : **Sur cet ordinateur** d'abord, puis chacune de vos
adresses.

- **Sur cet ordinateur** existe toujours, même sans adresse électronique.
- Chacune de vos adresses a aussi son agenda, créé quand vous l'ajoutez.

## Afficher ou masquer un agenda

Chaque agenda a une **case à sa couleur**. Décochez-la : ses rendez-vous
disparaissent de l'affichage, sans être effacés. Cochez-la de nouveau
pour les revoir.

## Créer un agenda

1. Cliquez sur **Nouvel agenda**, sous la liste.
2. Donnez-lui un nom (par exemple « Sport » ou « Famille »).
3. Dans **Rattaché à**, choisissez **Sur cet ordinateur** ou l'une de vos
   adresses.
4. Choisissez une couleur, puis cliquez sur **Créer l'agenda**.

![Créer un agenda : nom, rattachement, couleur](captures/calendar-new.png)

Deux agendas du même endroit ne peuvent pas porter le même nom.

## Importer un agenda

Vous quittez Gmail, Outlook, Apple Calendrier ou Thunderbird ? Exportez
votre agenda depuis ce logiciel (un fichier `.ics`), puis :

1. Sous la liste des agendas, cliquez sur **Plus…**, puis sur
   **Importer un agenda…**.
2. Choisissez le fichier.
3. Dans **Importer dans**, choisissez l'un de vos agendas, ou **Un nouvel
   agenda…** (donnez-lui un nom et une couleur).
4. Vérifiez ce que l'import va faire : rendez-vous ajoutés, mis à jour,
   ou déjà présents et laissés de côté. Cliquez sur **Importer**.

Vous pouvez importer le même fichier plusieurs fois : les rendez-vous déjà
présents ne sont pas ajoutés en double, et une version plus récente
remplace l'ancienne.

Si le fichier contient aussi des tâches, la même fenêtre les propose :
choisissez dans **Mettre les tâches dans** la liste qui les recevra
(**Mes tâches** est proposée d'abord). Un fichier qui ne contient que des
tâches s'importe de la même façon, sans agenda à choisir.

## Ajouter un billet ou un programme reçu par mail

Un billet de train, une réservation ou un programme arrive souvent avec un
fichier d'agenda joint (`.ics`). Dans la liste des pièces jointes du
message, ce fichier montre le rendez-vous (ou le nombre de rendez-vous)
et un bouton **Ajouter à l'agenda** :

1. Cliquez sur **Ajouter à l'agenda**.
2. Choisissez l'agenda, ou **Un nouvel agenda…**.
3. Cliquez sur **Importer**.

Aucune réponse n'est envoyée. Ajouter deux fois le même fichier ne crée
pas de doublon.

Si le fichier changerait des rendez-vous déjà dans un agenda, la fenêtre
propose d'abord **Un nouvel agenda…** ; choisissez cet agenda pour voir
quels rendez-vous seraient changés. Un fichier reçu par mail ne met à
jour qu'un rendez-vous personnel (billet, réservation) : il ne change
jamais un rendez-vous qui a un organisateur ou des participants (une
réunion que vous organisez, une invitation reçue, un programme), et ne
vous impose pas ses rappels.

## Renommer, changer la couleur, supprimer

Cliquez sur le bouton **⋯** à droite d'un agenda :

- **Renommer…** ou **Changer la couleur…** ouvrent la fenêtre de
  l'agenda ; cliquez sur **Enregistrer**.
- **Supprimer…** vous demande de confirmer, en disant combien de
  rendez-vous seront effacés avec l'agenda. Cette suppression est
  définitive.

L'agenda principal de cet ordinateur et celui de chaque adresse ne
peuvent pas être supprimés : vous pouvez seulement les renommer, changer
leur couleur ou les masquer.

## Exporter un agenda

Pour garder une copie de vos rendez-vous, ou les retrouver dans un autre
agenda (Google, Outlook, Apple…) :

1. Cliquez sur le bouton **⋯** à droite de l'agenda, puis sur
   **Exporter…**.
2. Choisissez où enregistrer le fichier (il porte le nom de l'agenda et
   se termine par `.ics`), puis cliquez sur **Enregistrer**.

Tous les rendez-vous de l'agenda sont enregistrés, même s'il est masqué,
avec leurs répétitions, leurs rappels et leurs participants. Un message
sous la liste des agendas dit où le fichier a été enregistré. Un agenda
vide n'est pas exporté.

## S'abonner à un agenda publié

Jours fériés, vacances scolaires, matchs, agenda d'un club : beaucoup de
sites publient leur agenda sous forme de lien, qui commence souvent par
`webcal://`.

1. Copiez le lien de l'agenda sur le site.
2. Sous la liste des agendas, cliquez sur **S'abonner à un agenda…**.
3. Collez le lien dans **Lien de l'agenda**. Donnez un nom si vous le
   souhaitez (sinon, celui du site est repris) et choisissez une couleur.
4. Cliquez sur **S'abonner**.

L'agenda apparaît sous **Sur cet ordinateur**, avec une petite icône :
il est en **lecture seule** et se met à jour tout seul pendant que
Norelly est ouvert. Ses rendez-vous s'affichent comme les autres, mais
ne se modifient pas.

Si le lien ne mène pas à un agenda, la fenêtre explique pourquoi (site
injoignable, lien expiré, page qui n'est pas un agenda…) et rien n'est
créé.

Dans le menu **⋯** de l'agenda abonné :

- **Rafraîchir** le met à jour tout de suite ;
- **Renommer…** et **Changer la couleur…** fonctionnent comme pour vos
  autres agendas ;
- **Se désabonner…** le retire avec ses rendez-vous, après confirmation.
  Vous pourrez vous réabonner plus tard avec le même lien.

Si une mise à jour échoue (connexion coupée, site en panne), une icône
d'alerte le signale à côté de l'agenda : la dernière version reçue reste
affichée et Norelly réessaie un peu plus tard.

Le lien contient souvent un code d'accès privé : Norelly le garde dans le
trousseau du système, comme les mots de passe de vos comptes, et ne
l'affiche jamais. Si l'icône d'alerte indique que le lien est introuvable
dans le trousseau, désabonnez-vous puis abonnez-vous de nouveau avec le
même lien. Les rappels prévus par le site ne sont pas repris : un agenda
abonné ne vous envoie pas de notification.

## Retrouver l'agenda de votre compte sur vos autres appareils

Si votre fournisseur de messagerie offre un agenda en ligne (celui de
votre téléphone ou de son site), Norelly peut le tenir à jour avec
l'agenda de votre compte, dans les deux sens.

1. Dans la liste des comptes, cliquez sur **⋯** à côté du compte, puis
   sur **Agenda en ligne…**.
2. L'adresse du serveur et l'identifiant sont déjà remplis. Changez
   l'adresse si votre fournisseur en donne une autre. Laissez cochée
   **Utiliser le même mot de passe que pour le courrier**, ou décochez-la
   pour saisir un mot de passe d'application. Si votre compte se
   connecte par votre fournisseur (Google, Microsoft…), cette case
   n'apparaît pas : saisissez un mot de passe d'application.
3. Cliquez sur **Rechercher les agendas** : vos agendas en ligne
   s'affichent, tous cochés, et dessous vos listes de tâches en ligne,
   cochées aussi. Décochez ceux que vous ne voulez pas.
4. Cliquez sur **Relier**.

Avant d'envoyer votre mot de passe à un serveur qui n'est pas un serveur
connu de votre fournisseur, Norelly vous montre son nom et attend votre
accord. Cliquez sur **Envoyer le mot de passe à ce serveur** si vous le
reconnaissez (celui indiqué par votre fournisseur ou votre entreprise),
sinon sur **Ne pas envoyer** : rien ne lui est envoyé, et Norelly essaie
l'adresse suivante. Si aucune ne convient, saisissez l'adresse donnée par
votre fournisseur et recherchez de nouveau.

Si vous fermez la fenêtre ou attendez plusieurs minutes avant de cliquer
sur **Relier**, recherchez de nouveau les agendas.

L'agenda principal du serveur devient l'agenda du compte ; les autres
apparaissent sous le compte. Ceux marqués **lecture seule** ne se
modifient que sur le serveur : un cadenas les signale dans la liste, leurs
rendez-vous s'ouvrent en consultation, et ils ne sont pas proposés pour
un nouveau rendez-vous ni pour un import. Chaque liste de tâches cochée
devient une nouvelle liste dans **Tâches** (voir [Noter vos
tâches](tasks.md)).

Norelly synchronise ensuite tout seul : au lancement, toutes les quinze
minutes et quelques secondes après chaque modification. Pour le faire
tout de suite, cliquez sur **Plus…** sous la liste des agendas, puis sur
**Synchroniser maintenant**. Si un rendez-vous a été modifié des deux côtés, la modification
la plus récente l'emporte. Sans connexion, vos modifications attendent la
prochaine synchronisation.

Pour arrêter, rouvrez **Agenda en ligne…** et cliquez sur **Délier** :
vos rendez-vous et vos tâches restent dans Norelly, rien n'est supprimé
sur le serveur et le mot de passe est oublié.

## Partager un agenda

Vous pouvez partager un agenda en ligne (l'agenda d'un compte relié à
son agenda en ligne, chez Fastmail, iCloud, Nextcloud…) avec une autre
personne, pour qu'elle le consulte ou le modifie.

1. Dans la liste des agendas, ouvrez le menu **⋯** de l'agenda.
2. Cliquez sur **Partager…**.
3. Saisissez l'adresse mail de la personne et choisissez **Peut
   consulter** ou **Peut modifier**.
4. Cliquez sur **Inviter**.

Le serveur de l'agenda prévient la personne. La fenêtre liste toutes les
personnes qui ont accès, avec leur droit et leur réponse (en attente,
acceptée, refusée). Pour retirer un accès, cliquez sur **Retirer** en
face de la personne. Pour changer son droit, invitez-la de nouveau avec
l'autre droit.

Si **Partager…** n'apparaît pas, le menu en donne la raison à sa place :
l'agenda n'est pas en ligne, il vous a été partagé par quelqu'un d'autre
(seul son propriétaire peut le partager), son serveur ne permet pas le
partage, ou le serveur ne répond pas pour le moment. Si le serveur
refuse quand même l'invitation, un message l'explique : souvent, l'agenda
vous a été partagé et seul son propriétaire peut le partager.

## Un agenda partagé avec vous

Quand quelqu'un vous partage un agenda, l'invitation apparaît sous la
liste des agendas, dans **Invitations à un agenda**, avec le nom et
l'adresse mail de la personne qui vous invite (un nom qui ressemble à une
adresse n'est pas affiché : vérifiez l'adresse). Cliquez sur
**Accepter** pour l'ajouter à vos agendas, ou sur **Refuser**.

Une fois accepté, l'agenda apparaît sous le compte, et ses rendez-vous
arrivent à la synchronisation suivante. S'il vous est partagé en lecture
seule, vous pouvez le consulter mais pas le modifier.

## Importer un ancien fichier d'agenda (.vcs)

Un vieil Outlook ou un ancien téléphone exporte parfois l'agenda dans un
fichier `.vcs`. Norelly l'importe comme un fichier `.ics` : choisissez-le
de la même façon, vérifiez l'aperçu, puis choisissez l'agenda qui le
recevra.

- Les journées entières, les répétitions et les rappels sont repris.
- Les tâches, les participants et les pièces jointes ne sont pas
  importés.
- Un rendez-vous dont la répétition n'a pas d'équivalent dans Norelly
  n'est pas importé ; l'aperçu indique combien sont écartés.
- Importer deux fois le même fichier ne crée pas de doublons.
