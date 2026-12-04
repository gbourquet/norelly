# Agenda : partager un agenda en ligne

[← Fonctionnalités](README.md)

## But

Partager l'agenda de la famille, d'une équipe ou d'une association :
inviter une personne par son adresse mail à consulter un agenda, ou à le
modifier ; voir qui y a accès et retirer un accès ; accepter les agendas
que d'autres partagent avec soi, qui s'ajoutent alors à ses agendas.

Le partage passe par le serveur de l'agenda en ligne du compte (Fastmail,
iCloud, Nextcloud…) : c'est lui qui prévient la personne invitée et lui
donne accès, sur tous ses appareils.

## Comportement attendu

### Partager un agenda

- Le menu **⋯** d'un agenda en ligne (agenda d'un compte relié à son
  agenda en ligne) propose **Partager…** quand son serveur le permet.
- Quand le partage n'est pas possible, l'action n'est pas proposée : à sa
  place, le menu explique pourquoi, en une phrase :
  - agenda qui n'est pas en ligne (sur cet ordinateur, agenda d'un compte
    non relié, agenda abonné par lien) ;
  - agenda partagé avec l'utilisateur par quelqu'un d'autre (même quand
    le serveur ne le marque pas comme partagé, mais en donne un autre
    propriétaire), ou en lecture seule : seul son propriétaire peut le
    partager ;
  - serveur qui ne permet pas de partager un agenda ;
  - serveur injoignable pour le moment (l'action revient quand il répond).
- **Partager…** ouvre la fenêtre **Partager « nom de l'agenda »** :
  - l'**adresse mail** de la personne à inviter ;
  - le droit : **Peut consulter** (lecture seule) ou **Peut modifier** ;
  - **Inviter** : le serveur enregistre l'invitation et prévient la
    personne ; elle apparaît aussitôt dans la liste.
- La fenêtre liste les **personnes qui ont accès**, relues sur le serveur
  à l'ouverture : nom (ou adresse), droit, et où en est l'invitation (en
  attente de réponse, acceptée, refusée, adresse inconnue du serveur).
  Un nom qui imite une adresse mail n'est pas affiché ; un nom qui
  contient un nom de domaine ne l'est qu'à côté de l'adresse qui le
  dément. Un nom sans rien de lisible (seulement des blancs, des signes
  invisibles ou des accents isolés) n'est pas affiché : l'adresse le
  remplace.
- **Retirer** en face d'une personne lui retire l'accès ; elle disparaît
  de la liste. Son infobulle nomme la personne et son adresse quand
  elle est connue.
- Inviter de nouveau une personne déjà dans la liste change son droit.

### Agendas partagés avec moi

- Les invitations reçues apparaissent sous la liste des agendas, dans
  **Invitations à un agenda** : qui invite (son nom et son adresse mail
  quand le serveur la donne), le nom de l'agenda, le droit proposé, et
  deux boutons **Accepter** et **Refuser**.
- Un nom d'invitant qui imite une adresse mail, ou qui n'a rien de
  lisible, n'est pas affiché : seule l'adresse l'est. Un nom qui contient
  un nom de domaine n'est affiché qu'à côté de l'adresse qui le dément.
  Un nom d'agenda, dans l'invitation, qui imite une adresse mail n'est
  pas affiché : l'invitation montre à sa place le nom formé d'après
  l'invitant.
- **Accepter** ajoute l'agenda aux agendas du compte, sous son nom et sa
  couleur ; ses événements arrivent au passage de synchronisation suivant
  (lancé aussitôt). Un agenda sans nom prend celui de l'invitant, suivi de
  son adresse ; trop long, le nom est raccourci et l'adresse gardée
  entière tant qu'elle tient. Une adresse trop longue pour le nom de
  l'agenda n'en garde que le domaine (« …@domaine »), jamais un morceau
  de la partie avant « @ », qui se lirait comme une autre adresse ; un
  domaine encore trop long perd ses premières parties entières.
  L'invitation montre déjà ce nom. Partagé en lecture seule, il se consulte sans se
  modifier, comme un agenda abonné.
- **Refuser** fait disparaître l'invitation ; rien n'est ajouté.
- Les invitations sont relues à l'ouverture de l'agenda.

## Règles

- Seul un agenda en ligne qui appartient à l'utilisateur se partage ; un
  agenda partagé avec lui ne se repartage pas.
- L'adresse invitée est vérifiée avant tout envoi ; inviter l'adresse du
  compte lui-même est refusé.
- La liste des personnes, l'invitation à accepter ou la personne à
  retirer sont toujours relues sur le serveur au moment de l'action :
  Norelly n'agit que sur ce que le serveur montre.
- Un agenda partagé reçu n'est accepté que s'il est sur le même serveur
  que l'agenda en ligne du compte ; une invitation qui désigne une autre
  adresse est ignorée. Le mot de passe n'est jamais envoyé ailleurs.
- Ce que le partage ne fait pas : publier un agenda par lien public,
  partager un agenda sur cet ordinateur, choisir le droit d'une personne
  autrement qu'en l'invitant de nouveau.

## Cas limites

- Un agenda partagé avec un grand nombre de personnes : la liste en
  montre au plus cent ; au-delà, une nouvelle invitation est refusée.
- Au plus cinquante invitations reçues sont présentées à la fois.
- Un serveur qui accepte l'invitation sans désigner l'agenda ajouté :
  l'agenda est relié s'il n'y a pas d'ambiguïté (un seul agenda nouveau),
  sinon un message invite à relier de nouveau l'agenda en ligne du compte
  pour le choisir.
- Serveur injoignable, identifiants refusés, mot de passe absent du
  trousseau : la fenêtre explique la cause, rien n'est changé.
- Serveur qui refuse l'invitation alors qu'il laisse lire le partage
  (agenda partagé avec l'utilisateur sans le dire) : la fenêtre explique
  que seul le propriétaire peut le partager, sans mettre en cause le mot
  de passe.

## Messages affichés

- « Partage impossible : cet agenda n'est pas en ligne. »
- « Agenda partagé avec vous : seul son propriétaire peut le partager. »
- « Le serveur de cet agenda ne permet pas de le partager. »
- « Partage indisponible pour le moment : le serveur ne répond pas. »
- « C'est l'adresse de ce compte : invitez une autre personne. »
- « Trop de personnes ont déjà accès à cet agenda. »
- « Le serveur refuse de partager cet agenda. S'il vous a été partagé,
  seul son propriétaire peut le partager. »
- « Bob (bob@example.com) vous invite à « Famille » »
- « « Famille » a été ajouté à vos agendas. Ses événements arrivent à la
  prochaine synchronisation. »

## Raccourcis

Aucun : partager, retirer un accès, accepter ou refuser une invitation se
font à la souris, depuis le menu **⋯** de l'agenda et la liste des
agendas.
