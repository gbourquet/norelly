# Tâches : noter, cocher et ranger ses tâches

[← Fonctionnalités](README.md)

## But

Noter les choses à faire au même endroit que son courrier et son agenda :
une liste de tâches simple, qu'on remplit en tapant un titre, qu'on coche
quand c'est fait, et qu'on range dans plusieurs listes (courses, travail,
association). Une tâche peut porter des notes, une échéance et des
rappels, et se répéter (sortir les poubelles chaque mardi, payer le
loyer chaque mois) ; une tâche à échéance paraît aussi dans l'agenda.

Les tâches restent sur cet ordinateur.

## Comportement attendu

### Ouvrir les tâches

- Le bouton **Tâches**, en haut du panneau de gauche à côté de
  **Courrier** et **Agenda**, affiche les tâches à la place du courrier.
  Le bouton de la vue affichée est enfoncé.
- À la première ouverture, la liste **Mes tâches** existe déjà : elle est
  créée d'office, avec son nom dans la langue de l'interface.
- Le panneau de gauche montre les listes de tâches, **Mes tâches**
  d'abord, chacune avec son nombre de tâches à faire. Un clic sur une
  liste l'affiche à droite.

### Ajouter et cocher

- En haut de la liste affichée, le champ **Ajouter une tâche** : taper un
  titre puis **Entrée**, ou cliquer **Ajouter**. La tâche s'ajoute en bas
  de la liste. Un titre vide n'ajoute rien.
- Chaque tâche a une case : la cocher marque la tâche comme faite, qui
  quitte la liste des tâches à faire.
- Sous la liste, **Afficher les tâches faites (n)** déplie les tâches
  faites, barrées ; **Masquer les tâches faites** les replie. Décocher une
  tâche faite la remet à faire, à sa place dans l'ordre d'ajout.
- Sans tâche faite, ce bouton n'apparaît pas : quand la dernière tâche
  faite est décochée ou supprimée, la section se replie, et la prochaine
  tâche cochée y attend, repliée.
- Les tâches s'affichent dans l'ordre où elles ont été ajoutées. Une
  longue liste se lit par morceaux : **Afficher plus** montre la suite.

### Sous-tâches

- Une grosse tâche se découpe en étapes : le bouton **Sous-tâche**, sur
  la ligne de chaque tâche à côté de **Modifier**, ouvre un champ sous la
  tâche ; taper un titre puis **Entrée** (ou **Ajouter**) ajoute l'étape
  sous la tâche. **Fermer** referme le champ. Une tâche sans sous-tâche
  tient sur une seule ligne. Une liste en lecture seule n'a pas ce
  bouton.
- Les sous-tâches s'affichent en retrait sous leur tâche, chacune avec
  sa case, **Modifier** et **Supprimer**. On les coche une à une.
- Une tâche qui a des sous-tâches montre son avancement : « 2 sur 5 »
  (sous-tâches faites sur leur nombre).
- Cocher une tâche dont des sous-tâches sont encore à faire demande
  confirmation : **Cocher aussi les sous-tâches**, **Cocher seulement la
  tâche** ou **Annuler**. La tâche et toutes ses sous-tâches sont
  cochées d'un coup, quel que soit leur nombre : si l'enregistrement
  échoue, aucune n'est cochée. Une tâche répétée est cochée sans question
  (voir **Tâche répétée**).
- Supprimer une tâche qui a des sous-tâches demande confirmation et dit
  combien de sous-tâches partent avec elle.
- Un seul niveau de sous-tâches est affiché : une sous-tâche ajoutée à
  une sous-tâche rejoint la tâche du dessus.

### Ouvrir, modifier, supprimer une tâche

- Chaque tâche a deux boutons visibles : **Modifier** et **Supprimer**.
  Un clic sur le titre ouvre aussi la tâche.
- **Modifier** ouvre la fenêtre **Tâche** :
  - **Titre** (obligatoire) ;
  - **Notes**, sur plusieurs lignes ;
  - **Échéance (facultatif)** : un jour ; **Heure (facultatif)** : une
    heure ce jour-là. Sans heure, l'échéance est la journée.
    **Retirer l'échéance** l'efface.
  - **Répéter**, le même choix que pour un événement de l'agenda : **Ne
    se répète pas**, chaque jour, chaque semaine le jour de l'échéance,
    chaque mois, chaque année, ou **Personnalisée…** (toutes les N
    périodes, jours de la semaine, fin jamais, à une date ou après un
    nombre de fois). La répétition part de l'échéance : sans échéance, le
    champ est grisé et la fenêtre invite à en choisir une.
  - **Rappels**, une fois l'échéance choisie : comme pour un événement,
    **Ajouter un rappel** en ajoute un (jusqu'à dix), une liste le règle
    (« À l'échéance », « 15 minutes avant », « 1 jour avant » ; pour une
    échéance sans heure, « Le jour même à 9:00 », « La veille à 9:00 »…),
    une croix le retire. Sans échéance, la fenêtre invite à en choisir
    une.
  - **Enregistrer** garde les changements ; **Annuler** les abandonne.
- Sous le titre d'une tâche, son échéance (« Échéance : 3 juin 2025 à
  18:00 »), sa répétition (« Se répète : Chaque semaine le mardi ») et le
  début de ses notes, suivi de « … » quand elles sont plus longues ; la
  fenêtre **Tâche** les montre en entier. Une liste aux notes très
  nombreuses ou très longues reste rapide à afficher.
- **Supprimer** supprime aussitôt une tâche sans sous-tâche ; avec des
  sous-tâches, il demande confirmation (voir **Sous-tâches**).

### Priorité et « en cours »

- La fenêtre **Tâche** propose une **Priorité** : **Aucune**, **Haute**,
  **Normale** ou **Basse**, et une case **En cours** pour une tâche
  commencée mais pas finie.
- Dans la liste, une tâche prioritaire porte une étiquette « Haute »,
  « Normale » ou « Basse » ; une tâche commencée, l'étiquette « En
  cours ».
- Cocher une tâche en cours la marque faite ; décocher **En cours** la
  remet simplement à faire.

### Filtrer et trier

- Au-dessus de la liste, deux menus toujours visibles :
  - **Afficher** : **À faire** (par défaut), **Aujourd'hui** (échéance ce
    jour), **En retard** (échéance passée, pas encore faite),
    **Terminées**, **Toutes** ;
  - **Trier par** : **Ordre d'ajout** (par défaut), **Échéance** (la plus
    proche d'abord, les tâches sans échéance à la fin) ou **Priorité**
    (haute d'abord ; à priorité égale, l'échéance la plus proche).
- « Aujourd'hui » et « En retard » se jugent selon l'heure et le fuseau
  de l'ordinateur : une tâche due aujourd'hui sans heure n'est en retard
  qu'à partir de demain.
- Avec **À faire**, les tâches faites restent dépliables sous la liste ;
  avec **Terminées** ou **Toutes**, elles sont dans la liste, barrées.
- Le filtre et le tri valent pour la liste affichée ; changer de liste
  les garde.

### Dans l'agenda

- Une tâche à échéance paraît dans l'agenda, dans les affichages **Jour**,
  **Semaine**, **Mois** et **Planning**, à son jour, et à son heure si
  l'échéance en a une. Elle se distingue d'un événement : bordure en
  pointillés, icône de liste, case à cocher. Elle n'est jamais recopiée
  en événement.
- Dans les affichages **Jour** et **Semaine**, une tâche à heure fixe et
  un événement à la même heure se partagent la largeur du jour, côte à
  côte, comme deux événements qui se chevauchent : aucun des deux titres
  n'est masqué.
- Sa case la coche ou la décoche depuis l'agenda ; une tâche faite y
  reste, barrée. Un clic sur son titre ouvre la fenêtre **Tâche**.
- Le bouton **Tâches** de la barre de l'agenda masque ou affiche les
  tâches ; il est enfoncé quand elles sont affichées. Le choix est retenu
  d'un lancement à l'autre.

### Rappels

- À l'heure d'un rappel, si Norelly est ouvert, une notification affiche
  le titre de la tâche et son échéance (« Échéance : mercredi 2 décembre
  à 10:00 »), et le panneau des **rappels** s'ouvre, comme pour un
  événement : **Reporter**, **Ignorer**, **Tout ignorer**. Un clic sur le
  titre ouvre la tâche.
- Les rappels manqués pendant que Norelly était fermé sont présentés au
  lancement, avec ceux des événements.
- Une tâche faite ou annulée ne sonne plus ; une tâche supprimée n'a plus
  de rappel. Une tâche dont l'échéance change sonne à la nouvelle.
- Une tâche sonne quel que soit le nombre d'autres tâches reçues ou
  importées à échéance proche, avec ou sans rappel.

### Tâche répétée

- Cocher une tâche répétée la marque faite pour cette fois : elle reste
  dans les tâches à faire, à l'échéance suivante (le mardi suivant, le
  mois suivant). La fois cochée rejoint les tâches faites, à sa date.
- Les sous-tâches d'une tâche répétée servent de liste de contrôle à
  chaque fois : on les coche une à une, elles restent cochées tant que
  la tâche n'est pas cochée ; cocher la tâche la fait passer à
  l'échéance suivante et remet toutes ses sous-tâches à faire. La
  question « Cocher aussi les sous-tâches » n'est pas posée. La fois
  cochée, dans les tâches faites, n'a pas de sous-tâches : elles restent
  avec la tâche répétée.
- Après la dernière fois prévue (date de fin atteinte, nombre de fois
  épuisé), la tâche cochée est faite pour de bon, sans suite ; ses
  sous-tâches restent telles quelles.
- Pour arrêter la répétition, ouvrir la tâche et choisir **Ne se répète
  pas**.

### Ranger dans des listes

- **Nouvelle liste**, sous les listes, demande un nom puis crée la liste
  et l'affiche.
- Le menu **⋯** d'une liste propose **Renommer la liste…** et
  **Supprimer la liste…**. **Mes tâches** se renomme mais ne se supprime
  pas : son menu ne propose pas la suppression.
- Supprimer une liste demande confirmation et dit combien de tâches
  partent avec elle.

### Créer une tâche depuis un mail

- **Créer une tâche** se trouve dans le menu **Plus…** du mail ouvert et
  dans le menu du clic droit sur une conversation de la liste (et dans la
  palette de commandes). Il vise le dernier message de la conversation.
- Les tâches s'affichent, avec la fenêtre **Nouvelle tâche** préremplie :
  - le **titre** reprend le sujet du mail, sans ses « Re : », « Fwd : »,
    « TR : » et semblables ;
  - les **notes** citent l'expéditeur et la date du mail, puis le début
    de son texte (texte brut, coupé proprement entre deux mots s'il est
    long) ;
  - aucune échéance : rien n'est deviné dans le texte du mail.
- Tout reste modifiable avant d'enregistrer ; **Enregistrer** ajoute la
  tâche à la liste affichée, **Annuler** ne crée rien.
- La tâche garde un lien vers le mail d'où elle vient : sa fenêtre
  propose **Ouvrir le mail d'origine**, qui revient au courrier, sur le
  dossier du mail, et l'ouvre. Le lien suit le mail s'il est rangé dans
  un autre dossier. Si le mail a été supprimé, la fenêtre l'indique à la
  place du lien, sans erreur.
- Ce lien ne sert qu'à Norelly sur cet ordinateur : il ne quitte jamais
  l'ordinateur, ni à l'export ni à la synchronisation des tâches.
- Si le mail n'est pas encore disponible sur l'ordinateur, la commande
  l'explique et ne crée rien.

### Importer et exporter des tâches

- Les tâches d'un autre logiciel (Thunderbird, Apple Rappels, Nextcloud
  Tâches…) s'importent depuis l'agenda : **Importer un agenda…** accepte
  un fichier `.ics` qui contient des tâches, avec ou sans événements.
  Avant d'importer, la fenêtre dit combien de tâches le fichier contient,
  propose la liste où les mettre (**Mes tâches** d'abord) et dit combien
  seront ajoutées, mises à jour ou laissées de côté dans cette liste (le
  détail est dans [agenda.md](agenda.md), « Importer un agenda »).
- Une tâche est reconnue par l'identifiant que lui donne son logiciel :
  réimporter le même fichier n'ajoute rien. Un fichier plus ancien ne
  revient jamais sur une tâche modifiée depuis, dans Norelly ou
  ailleurs. Une tâche créée depuis un mail garde son lien vers ce mail
  quand un import la met à jour.
- Le menu **⋯** d'une liste propose **Exporter…** : la liste entière,
  tâches faites comprises, est enregistrée dans un fichier `.ics` à
  l'endroit choisi (nom proposé : celui de la liste), que les autres
  logiciels savent importer. Ce que Norelly n'affiche pas est réécrit tel
  quel ; le lien vers un mail d'origine, propre à cet ordinateur, n'est
  jamais écrit. Une liste vide ne s'exporte pas.

### Listes de tâches en ligne

- Quand l'agenda en ligne d'un compte est relié (fiche Agenda, « Agenda
  en ligne d'un compte »), ses listes de tâches sont proposées dans la
  même fenêtre, à côté des agendas, toutes cochées. Chaque liste cochée
  devient une nouvelle liste ici, avec le nom du serveur (suivi d'un
  numéro si ce nom est déjà pris) ; **Mes tâches** reste une liste de
  l'ordinateur.
- Les tâches se tiennent à jour dans les deux sens, comme les
  événements : une tâche ajoutée, modifiée, cochée ou supprimée ici part
  sur le serveur quelques secondes après ; celles du serveur arrivent à
  chaque synchronisation. Une tâche modifiée des deux côtés garde la
  modification la plus récente.
- Une tâche d'ici que Norelly ne parvient plus à relire (données
  abîmées sur cet ordinateur) n'est pas prise pour une tâche supprimée :
  elle n'est ni supprimée ni réécrite sur le serveur, et rien n'est
  repris par-dessus ; elle attend, revue à chaque synchronisation.
- Une tâche que le serveur range avec un événement dans le même élément
  est laissée de côté : elle n'est ni reprise, ni modifiée, ni supprimée
  sur le serveur, pour ne pas faire disparaître l'événement. Si elle
  était déjà là, elle est gardée ici telle quelle, et ses modifications
  ou sa suppression faites ici ne partent pas sur le serveur tant que
  l'événement y est rangé avec elle.
- Une liste que le serveur ne laisse pas modifier est en lecture seule
  ici : un cadenas la signale dans le panneau, ses tâches se consultent
  sans champ d'ajout, sans case à cocher active, sans **Modifier** ni
  **Supprimer**, et une note l'explique. La liste elle-même se renomme
  et se supprime ici.
- Le lien vers le mail d'où une tâche a été créée reste sur cet
  ordinateur : il n'est jamais envoyé au serveur.
- Délier l'agenda en ligne, supprimer le compte ou supprimer une liste
  reliée garde les listes et leurs tâches ici (sauf la liste supprimée)
  et ne supprime rien sur le serveur.

## Règles

- Une seule liste par défaut, **Mes tâches**, toujours présente.
- Deux listes ne peuvent pas porter le même nom (sans tenir compte des
  majuscules).
- Le titre d'une tâche est obligatoire ; les blancs autour sont retirés.
- Une échéance avec heure est une heure de l'endroit où se trouve
  l'utilisateur ; une échéance sans heure est un jour, le même partout.
- Une tâche modifiée garde son état (à faire, en cours ou faite).
- Une tâche reçue d'un autre agenda garde sa priorité exacte (de 1 à 9) :
  1 à 4 s'affichent « Haute », 5 « Normale », 6 à 9 « Basse ». Elle
  n'est réécrite que si l'utilisateur choisit un autre niveau.
- Son avancement (pourcentage) est gardé et réécrit tel quel.
- Une sous-tâche reste dans la liste de sa tâche. Une tâche faite reste
  affichée avec ses sous-tâches, faites ou non ; une sous-tâche faite
  reste sous sa tâche, cochée, au lieu de passer dans les tâches faites.
- Supprimer une tâche supprime toutes ses sous-tâches, y compris les
  étapes plus profondes reçues d'un autre logiciel.
- Une tâche répétée a toujours une échéance : la répétition se compte à
  partir d'elle. Retirer l'échéance d'une tâche répétée est refusé.
- La répétition d'une tâche reçue d'un autre agenda est gardée telle
  quelle quand elle part de l'échéance ; une répétition que le choix ne
  sait pas dire s'affiche résumée et n'est pas réécrite.
- Les tâches s'échangent avec les autres agendas au format standard
  (iCalendar) : une tâche reçue garde ce que Norelly ne sait pas encore
  afficher, qui est réécrit tel quel. Ses rappels qui affichent un
  message, rapportés à l'échéance ou à un instant fixé, se règlent dans
  Norelly ; les autres (rapportés au début de la tâche, courriel, son)
  restent tels quels.
- Les rappels d'une tâche se rapportent à son échéance : une tâche sans
  échéance n'en a pas.

## Cas limites

- Nom de liste vide, ou déjà pris : la fenêtre l'explique, rien n'est
  créé ni renommé.
- Titre vide dans la fenêtre **Tâche** : **Enregistrer** reste grisé ;
  date impossible : la fenêtre l'explique, rien n'est changé.
- Répétition impossible (date de fin illisible, intervalle nul) : la
  fenêtre l'explique, rien n'est changé.
- Échéance suivante introuvable dans un délai raisonnable (plusieurs
  années) : la série est tenue pour finie, la tâche cochée est faite.
- Tâche supprimée entre-temps : l'action est refusée avec un message.
- Sous-tâches reçues d'un autre logiciel sur plusieurs niveaux : elles
  sont gardées telles quelles et affichées à plat sous la tâche du
  premier niveau.
- Tâche aux très nombreuses sous-tâches (plusieurs centaines, reçues
  d'un fichier ou d'un serveur) : seules les premières s'affichent sous
  elle, suivies de « + 250 autres sous-tâches », pour que la liste
  s'ouvre sans attendre ; l'avancement, la case et la suppression
  comptent toutes les sous-tâches. De même, quand plusieurs tâches d'une
  liste en ont beaucoup, seules les sous-tâches des premières tâches
  affichées sont détaillées ; les suivantes montrent leur avancement et
  « + n autres sous-tâches ».
- Sous-tâche dont la tâche du dessus n'est pas dans la liste (supprimée,
  pas encore reçue) : elle s'affiche comme une tâche ordinaire.
- Tâches reçues qui se désignent l'une l'autre comme tâche du dessus
  (fichier ou serveur incohérent) : la première ajoutée s'affiche comme
  une tâche ordinaire, les autres sous elle ; rien n'est perdu.
- Lien vers une tâche du dessus illisible, ou vers la tâche elle-même :
  il est ignoré, la tâche est gardée.
- Aucune tâche ne correspond au filtre : « Aucune tâche ici. » ; les
  autres tâches de la liste ne sont pas perdues.
- Tâche d'une liste en lecture seule écrite malgré tout (raccourci,
  autre fenêtre) : l'action est refusée avec un message.

## Messages affichés

- « Rien à faire. Tapez un titre ci-dessus pour ajouter une tâche. »
- « Aucune tâche ici. » (filtre autre que **À faire**)
- « Une liste de tâches porte déjà ce nom. »
- « La liste de tâches par défaut ne peut pas être supprimée. »
- « Liste en lecture seule sur le serveur : ses tâches se consultent
  ici, elles se modifient sur le serveur. »
- « Cette liste de tâches est en lecture seule sur le serveur : ses
  tâches ne peuvent pas être modifiées ici. »
- « Supprimer la liste « Courses » ? » — « Ses tâches (3) seront
  supprimées aussi. »
- « Valeur refusée : échéance de la tâche. »
- « Le mail d'origine n'est plus disponible (supprimé ou déplacé hors de
  Norelly). »
- « Marquer « Déménager » comme faite ? » — « 2 de ses sous-tâches sont
  encore à faire. »
- « Supprimer « Déménager » ? » — « Ses 3 sous-tâches seront supprimées
  elles aussi. »
- « Liste « Courses » exportée dans « Courses.ics » (3 tâche(s)). »
- « Cette liste n'a aucune tâche à exporter. »
- « Valeur refusée : répétition de la tâche. »
- « Choisissez une échéance pour répéter la tâche : elle repart de
  l'échéance chaque fois qu'elle est cochée. »

## Raccourcis

| Action | Touche |
|---|---|
| Ouvrir les tâches | `Ctrl+3` |
| Nouvelle liste de tâches | palette de commandes |
| Créer une tâche (depuis le mail ouvert ou visé) | palette de commandes |
| Afficher ou masquer les tâches dans l'agenda | palette de commandes (bouton **Tâches** de l'agenda) |
| Ajouter la tâche tapée | `Entrée` dans le champ **Ajouter une tâche** |
| Ajouter la sous-tâche tapée | `Entrée` dans le champ de la sous-tâche |
