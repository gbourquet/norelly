//! Contrat IPC (ADR-005) : types échangés avec l'interface, exportés en
//! TypeScript par `tauri-specta`.
//!
//! Le domaine ne dépend pas de `specta` : ces types sont des vues, et toute
//! donnée reçue de l'interface est revalidée par les constructeurs du
//! domaine avant usage. Le mot de passe n'apparaît que dans
//! [`AddAccountInput`], dont le `Debug` le masque.

use std::fmt;

use norelly_application::accounts::{AddAccountOutcome, OAuthSignInStep};
use norelly_application::test_connection::TestConnectionOutcome;
use norelly_domain::account::{Account, ServerSettings};
use norelly_domain::auth::AuthError;
use norelly_domain::connection::{ConnectionError, FailureCategory};
use norelly_domain::credentials::SecretDestination;
use norelly_domain::discovery::{
    AuthenticationAdvice, DiscoveredServer, Discovery, DiscoverySource,
};
use norelly_domain::endpoint::{Protocol, Security};
use norelly_domain::oauth::{OAuthProvider, TokenError};
use norelly_domain::security::CertificateIssue;
use serde::{Deserialize, Serialize};
use specta::Type;

/// Code stable d'une erreur IPC (ADR-011) : l'interface le traduit ; Rust
/// n'envoie aucun texte destiné à l'utilisateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCodeDto {
    /// Donnée reçue de l'interface refusée par le domaine (`field`).
    InvalidInput,
    /// Nom d'affichage d'un compte qui imite une adresse (« @ », « < »,
    /// « > » ou un caractère qui leur ressemble).
    DisplayNameLooksLikeAddress,
    /// Élément introuvable (`field` : message, partie, certificat…).
    NotFound,
    /// Expéditeur sans adresse valide : autorisation impossible.
    NoValidSender,
    /// Téléchargement depuis le serveur impossible (hors ligne…).
    DownloadFailed,
    /// Stockage local (base, fichiers).
    Storage,
    /// Trousseau du système.
    SecretStore,
    /// Lien refusé (schéma autre que http, https, mailto).
    LinkRefused,
    /// Pièce jointe exécutable : à enregistrer plutôt qu'ouvrir.
    ExecutableAttachment,
    /// Écriture d'un fichier impossible.
    WriteFailed,
    /// Ouverture par le système impossible.
    OpenFailed,
    /// Action impossible : aucun dossier Corbeille sur le compte.
    NoTrash,
    /// Action impossible : aucun dossier d'archives (ni repli choisi).
    NoArchive,
    /// Le message est déjà dans le dossier visé.
    SameFolder,
    /// Dossier de destination non sélectionnable.
    FolderNotSelectable,
    /// Trop de messages visés par une action.
    TooManyMessages,
    /// Trop d'opérations en attente sur le compte (serveur injoignable
    /// depuis longtemps) : action refusée.
    PendingQueueFull,
    /// Message sans destinataire.
    NoRecipient,
    /// Trop de destinataires.
    TooManyRecipients,
    /// Sujet invalide (caractère de contrôle, trop long).
    InvalidSubject,
    /// Corps trop volumineux.
    BodyTooLarge,
    /// Pièces jointes trop volumineuses.
    AttachmentsTooLarge,
    /// Plus de pièces jointes que la limite.
    TooManyAttachments,
    /// Envoi différé à plus d'un an.
    ScheduleTooFar,
    /// Envoi non annulable ou non relançable dans son état.
    OutboxBusy,
    /// Nom de dossier vide.
    FolderNameEmpty,
    /// Nom de dossier trop long.
    FolderNameTooLong,
    /// Nom de dossier avec un caractère interdit (`*`, `%`, caractère
    /// invisible).
    FolderNameInvalid,
    /// Nom de dossier interprété par certains serveurs : commence par `~`
    /// ou `#`, segment `.` ou `..`, ou accolade finale (prise pour
    /// l'annonce d'un littéral IMAP).
    FolderNameReserved,
    /// Dossier à déplacer dont le nom, venu du serveur, serait interprété
    /// par certains serveurs : le renommer d'abord.
    FolderReservedName,
    /// Nom de dossier avec le séparateur de hiérarchie du serveur
    /// (`detail` : le séparateur).
    FolderNameDelimiter,
    /// Un dossier de ce nom existe déjà.
    FolderExists,
    /// Le serveur n'accepte pas de sous-dossiers.
    NoSubfolders,
    /// Création du dossier impossible : refus du serveur ou serveur
    /// injoignable (`detail` : réponse brute du serveur).
    FolderCreateFailed,
    /// Boîte de réception ou dossier spécial : ni renommable ni
    /// supprimable.
    FolderProtected,
    /// Dossier à vider de ses sous-dossiers avant de le supprimer.
    FolderHasSubfolders,
    /// Dossier qui contient un dossier spécial : ni renommable ni
    /// déplaçable (le dossier spécial le suivrait).
    FolderContainsSpecial,
    /// Dossier déplacé dans lui-même ou dans un de ses sous-dossiers.
    FolderIntoItself,
    /// Renommage du dossier impossible : refus du serveur ou serveur
    /// injoignable (`detail` : réponse brute du serveur).
    FolderRenameFailed,
    /// Déplacement du dossier impossible : refus du serveur ou serveur
    /// injoignable (`detail` : réponse brute du serveur).
    FolderMoveFailed,
    /// Suppression du dossier impossible : refus du serveur ou serveur
    /// injoignable (`detail` : réponse brute du serveur).
    FolderDeleteFailed,
    /// Création, renommage, déplacement ou suppression d'un dossier déjà
    /// envoyés au serveur sans réponse à temps (délai dépassé, connexion
    /// perdue) : la modification a pu aboutir, la liste des dossiers est
    /// relue (`detail` : cause brute, si connue).
    FolderOutcomeUnknown,
    /// Téléchargement ou installation d'une mise à jour impossible
    /// (`detail` : erreur brute).
    UpdateFailed,
    /// Fiche contact sans adresse électronique.
    ContactNoAddress,
    /// Champ d'une fiche contact refusé (`field` ; `detail` : l'adresse
    /// saisie quand c'est une adresse).
    ContactInvalid,
    /// Champ d'une fiche contact trop long (`field`).
    ContactTooLong,
    /// Nom d'une fiche contact (`field` : nom affiché, prénom, nom ou
    /// surnom) qui imite une adresse (« @ », « < », « > » ou un caractère
    /// qui leur ressemble).
    ContactNameLooksLikeAddress,
    /// Même adresse deux fois dans la fiche (`detail` : l'adresse).
    ContactRepeatedAddress,
    /// Adresse déjà portée par un autre contact du carnet (`detail` :
    /// l'adresse).
    ContactDuplicateAddress,
    /// Contact introuvable (supprimé entre-temps).
    ContactNotFound,
    /// Trop de contacts visés en une fois (suppression, ajout à une
    /// liste, export d'une sélection) : au plus `MAX_CONTACT_SELECTION`.
    ContactSelectionTooMany,
    /// Liste de diffusion sans nom.
    ContactListNoName,
    /// Champ d'une liste refusé (`field`).
    ContactListInvalid,
    /// Champ d'une liste trop long (`field`).
    ContactListTooLong,
    /// Nom déjà porté par une autre liste (`detail` : le nom saisi).
    ContactListDuplicateName,
    /// Trop de membres dans la liste.
    ContactListTooManyMembers,
    /// Liste sans membre : rien à écrire.
    ContactListEmpty,
    /// Liste introuvable (supprimée entre-temps).
    ContactListNotFound,
    /// Carnet plein : la fiche ou l'import le porterait au-delà de
    /// `MAX_CONTACTS` fiches ; rien n'est écrit.
    ContactBookFull,
    /// Fichier de contacts trop gros pour être importé.
    ContactImportTooLarge,
    /// Trop de fiches dans le fichier de contacts.
    ContactImportTooManyCards,
    /// Fichier de contacts d'un format inconnu (ni vCard, ni CSV reconnu,
    /// ni LDIF).
    ContactImportUnknownFormat,
    /// Lecture du fichier de contacts impossible (`detail` : erreur brute
    /// du système).
    ContactImportReadFailed,
    /// Aperçu d'import périmé (remplacé par un autre, ou déjà importé).
    ContactImportExpired,
    /// Carnet modifié pendant l'import, à chaque tentative : rien n'a été
    /// importé.
    ContactImportConflict,
    /// Aucun contact à exporter (carnet vide, sélection supprimée).
    ContactExportEmpty,
    /// Export trop gros pour être réimporté (trop de contacts, ou fichier
    /// trop lourd) : exporter une sélection.
    ContactExportTooLarge,
    /// Carnet modifié pendant l'écriture de l'export (une fiche ne tient
    /// plus dans les colonnes repérées) : fichier abandonné, réessayer.
    ContactExportChanged,
    /// Carnet trop grand pour y chercher les doublons.
    ContactDuplicatesTooMany,
    /// Fusion refusée : la fiche obtenue dépasserait les bornes d'une
    /// fiche (adresses, téléphones ou notes).
    ContactMergeTooLarge,
    /// Fusion refusée : une fiche a changé depuis la recherche des
    /// doublons (rien n'a été écrit).
    ContactMergeConflict,
    /// Le dossier refuse de garder cette étiquette (`PERMANENTFLAGS`).
    LabelRefused,
    /// Nom d'étiquette vide ou avec un caractère interdit.
    LabelNameInvalid,
    /// Nom d'étiquette trop long.
    LabelNameTooLong,
    /// Une étiquette porte déjà ce nom.
    LabelExists,
    /// Trop d'étiquettes sur le compte.
    LabelTooMany,
    /// Nom réservé à un usage technique (indésirable, transféré…).
    LabelNameReserved,
    /// Trop de renommages d'étiquettes attendent encore le serveur.
    LabelRewritesPending,
    /// Serveur CardDAV : identifiant ou mot de passe refusé.
    CardDavUnauthorized,
    /// Serveur CardDAV injoignable (`detail` : erreur brute).
    CardDavUnreachable,
    /// Certificat du serveur CardDAV refusé (`detail` : raison brute).
    CardDavCertificate,
    /// Aucun carnet d'adresses à cette adresse (ou carnet disparu).
    CardDavNoAddressBook,
    /// Carnet distant trop grand (fiches, taille des réponses).
    CardDavTooLarge,
    /// Réponse refusée du serveur CardDAV (`detail` : erreur brute).
    CardDavServerError,
    /// Aucun carnet distant relié.
    CardDavNotConfigured,
    /// Une synchronisation du carnet est déjà en cours.
    CardDavSyncBusy,
    /// Le propriétaire a déjà un agenda de ce nom.
    CalendarExists,
    /// Un agenda principal ne se supprime pas.
    CalendarPrimary,
    /// Fichier d'agenda trop gros pour être importé.
    CalendarImportTooLarge,
    /// Trop d'événements dans le fichier d'agenda.
    CalendarImportTooManyEvents,
    /// Fichier qui n'est pas un agenda (iCalendar) lisible.
    CalendarImportUnknownFormat,
    /// Lecture du fichier d'agenda impossible (`detail` : erreur brute du
    /// système).
    CalendarImportReadFailed,
    /// Aperçu d'import d'agenda périmé (remplacé par un autre, ou déjà
    /// importé).
    CalendarImportExpired,
    /// Aucun événement lisible dans le fichier.
    CalendarImportNoEvents,
    /// Le fichier est une réponse ou une annulation d'invitation, pas un
    /// agenda : il se traite depuis le mail qui le porte.
    CalendarImportNotAnAgenda,
    /// Agenda modifié pendant l'import, à chaque tentative : rien n'a été
    /// importé.
    CalendarImportConflict,
    /// La fin d'un événement est avant son début.
    EventEndBeforeStart,
    /// Occurrence modifiée reçue sans sa série : lecture seule.
    EventSeriesReadOnly,
    /// Une occurrence seule ne change pas d'agenda.
    EventOccurrenceMove,
    /// Réunion organisée par quelqu'un d'autre (ou par un autre compte) :
    /// ses participants ne se modifient pas ici.
    EventNotOrganizer,
    /// L'action proposée sur la carte d'une invitation ne l'est plus
    /// (l'agenda a changé depuis l'affichage de la carte).
    InvitationActionUnavailable,
    /// Le compte n'a pas d'agenda principal.
    CalendarNoPrimary,
    /// Aucun événement à exporter dans cet agenda.
    CalendarExportEmpty,
    /// Agenda trop gros pour un fichier qui se réimporte.
    CalendarExportTooLarge,
    /// Agenda abonné par lien : ses événements ne se créent, ne se
    /// modifient et ne se suppriment pas ici.
    CalendarReadOnly,
    /// Un agenda est déjà abonné à ce lien.
    CalendarAlreadySubscribed,
    /// Agenda publié injoignable : réseau, délai dépassé, redirection
    /// refusée (`detail` : erreur brute).
    CalendarFeedUnreachable,
    /// Certificat du serveur de l'agenda publié refusé (`detail` : raison
    /// brute).
    CalendarFeedCertificate,
    /// Aucun agenda (ou plus) à ce lien.
    CalendarFeedNotFound,
    /// Le serveur refuse l'accès à l'agenda publié (lien privé, expiré).
    CalendarFeedRefused,
    /// Erreur du serveur de l'agenda publié (`detail` : code HTTP).
    CalendarFeedServerError,
    /// Le lien ne mène pas à un agenda lisible : contenu qui n'est pas un
    /// agenda, trop gros, trop d'événements.
    CalendarFeedInvalid,
    /// Proposition d'horaire déjà acceptée ou refusée, dépassée par une
    /// modification de la réunion, ou sur une réunion qui se répète.
    CounterNotPending,
    /// Agenda en ligne : identifiant ou mot de passe refusé par le serveur.
    OnlineCalendarUnauthorized,
    /// Serveur de l'agenda en ligne injoignable (`detail` : erreur brute).
    OnlineCalendarUnreachable,
    /// Certificat du serveur de l'agenda en ligne refusé (`detail` : raison
    /// brute).
    OnlineCalendarCertificate,
    /// Aucun agenda trouvé à cette adresse (ou agenda disparu).
    OnlineCalendarNotFound,
    /// Agenda en ligne trop grand (objets, taille des réponses).
    OnlineCalendarTooLarge,
    /// Réponse refusée du serveur de l'agenda en ligne (`detail` : erreur
    /// brute).
    OnlineCalendarServerError,
    /// Le compte n'a pas d'agenda en ligne relié.
    OnlineCalendarNotLinked,
    /// Le compte a déjà un agenda en ligne relié.
    OnlineCalendarAlreadyLinked,
    /// Choix d'agendas sans recherche récente : la recherche est à refaire.
    OnlineCalendarSearchExpired,
    /// « Même mot de passe que pour le courrier » : le compte n'en a pas
    /// (connexion par le fournisseur) ou le trousseau ne le rend pas.
    OnlineCalendarMailPasswordUnavailable,
    /// « Même mot de passe que pour le courrier » pour un compte connecté
    /// par son fournisseur : il n'a pas de mot de passe de courrier, un
    /// mot de passe d'application est à saisir.
    OnlineCalendarMailPasswordOauth,

    /// Partage : l'agenda n'est pas un agenda en ligne.
    CalendarShareNotOnline,
    /// Partage : agenda partagé avec l'utilisateur ou en lecture seule.
    CalendarShareNotOwner,
    /// Partage : le serveur de l'agenda ne le permet pas.
    CalendarShareNotSupported,
    /// Partage : inviter l'adresse du compte lui-même.
    CalendarShareOwnAddress,
    /// Partage : trop de personnes ont déjà accès à l'agenda.
    CalendarShareTooMany,
    /// Partage : personne ou invitation que le serveur ne liste plus.
    CalendarShareUnknown,
    /// Partage : mot de passe de l'agenda en ligne absent du trousseau.
    CalendarShareNoPassword,
    /// Partage : identifiants refusés par le serveur.
    CalendarShareRefused,
    /// Partage : changement refusé par le serveur alors que les
    /// identifiants sont bons (souvent un agenda partagé avec
    /// l'utilisateur, que seul son propriétaire peut partager).
    CalendarShareForbidden,
    /// Partage : serveur injoignable ou trop lent (`detail` : cause brute).
    CalendarShareUnreachable,
    /// Partage : certificat du serveur refusé (`detail` : cause brute).
    CalendarShareCertificate,
    /// Partage : réponse du serveur en erreur ou illisible.
    CalendarShareServerError,
    /// Une liste de tâches porte déjà ce nom.
    TaskListExists,
    /// La liste de tâches par défaut ne se supprime pas.
    TaskListDefault,
    /// Aucune tâche à exporter dans cette liste.
    TaskListExportEmpty,
    /// Liste trop grosse pour un fichier qui se réimporte.
    TaskListExportTooLarge,
    /// Liste de tâches reliée à une liste du serveur en lecture seule :
    /// ses tâches ne s'écrivent pas ici.
    TaskListReadOnly,
    /// Erreur interne (journalisée).
    Internal,
}

/// Champ ou objet concerné par une erreur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FieldDto {
    Address,
    DisplayName,
    Host,
    Port,
    Username,
    /// Serveurs IMAP et SMTP fournis ensemble ou pas du tout.
    Servers,
    Account,
    Message,
    Part,
    Mailbox,
    Role,
    Cursor,
    Conversation,
    Folder,
    Certificate,
    Draft,
    Attachment,
    Outbox,
    /// Requête de recherche (trop longue, trop de clauses) ou fuseau.
    Query,
    /// Paramètres hors bornes.
    Settings,
    /// Mise à jour de l'application.
    Update,
    /// Contact du carnet (identifiant, sélection).
    Contact,
    /// Adresse électronique d'un contact.
    ContactEmail,
    /// Téléphone d'un contact.
    ContactPhone,
    GivenName,
    FamilyName,
    Nickname,
    Organization,
    Notes,
    /// Titre ou fonction d'un contact.
    Title,
    /// Anniversaire d'un contact.
    Birthday,
    /// Adresse postale d'un contact.
    PostalAddress,
    /// Site web d'un contact.
    Website,
    /// Liste de diffusion (identifiant).
    ContactList,
    /// Nom d'une liste de diffusion.
    ListName,
    /// Description d'une liste de diffusion.
    ListDescription,
    /// Étiquette (mot-clé).
    Label,
    /// Nom d'une étiquette.
    LabelName,
    /// Couleur d'une étiquette.
    LabelColor,
    /// Mot de passe (vide, trop long).
    Password,
    /// Adresse d'un serveur CardDAV.
    CardDavServer,
    /// Carnet distant choisi (pas proposé par la recherche).
    CardDavBook,
    /// Adresse du serveur de l'agenda en ligne.
    OnlineCalendarServer,
    /// Agendas en ligne choisis (aucun, ou pas proposés par la recherche).
    OnlineCalendarChoice,
    /// Agenda (identifiant).
    Calendar,
    /// Nom d'un agenda.
    CalendarName,
    /// Couleur d'un agenda.
    CalendarColor,
    /// Lien d'un agenda publié (abonnement).
    CalendarFeedUrl,
    /// Période de l'agenda demandée (dates, durée).
    Period,
    /// Fuseau horaire de l'utilisateur.
    TimeZone,
    /// Événement de l'agenda (UID).
    Event,
    /// Titre d'un événement.
    EventTitle,
    /// Début et fin d'un événement.
    EventTimes,
    /// Lieu d'un événement.
    EventLocation,
    /// Description d'un événement.
    EventDescription,
    /// Lien de visioconférence d'un événement.
    EventLink,
    /// Répétition d'un événement.
    EventRepeat,
    /// Rappels d'un événement.
    EventReminders,
    /// Rappel dû désigné (occurrence, durée du report).
    Reminder,
    /// Commentaire d'une réponse à une invitation.
    InvitationComment,
    /// Liste de tâches (identifiant).
    TaskList,
    /// Nom d'une liste de tâches.
    TaskListName,
    /// Tâche (identifiant).
    Task,
    /// Titre d'une tâche.
    TaskTitle,
    /// Notes d'une tâche.
    TaskNotes,
    /// Échéance d'une tâche.
    TaskDue,
    /// Rappels d'une tâche.
    TaskReminders,
    /// Répétition d'une tâche.
    TaskRepeat,
}

/// Erreur renvoyée à l'interface : un code, le champ concerné, et un détail
/// technique brut facultatif (réponse d'un serveur, erreur du système),
/// affiché tel quel et jamais traduit. Sans secret.
#[derive(Debug, Clone, Serialize, Type)]
pub struct IpcError {
    pub code: ErrorCodeDto,
    pub field: Option<FieldDto>,
    pub detail: Option<String>,
}

impl IpcError {
    #[must_use]
    pub fn new(code: ErrorCodeDto) -> Self {
        Self {
            code,
            field: None,
            detail: None,
        }
    }

    /// Donnée refusée par le domaine.
    #[must_use]
    pub fn invalid(field: FieldDto) -> Self {
        Self {
            field: Some(field),
            ..Self::new(ErrorCodeDto::InvalidInput)
        }
    }

    #[must_use]
    pub fn not_found(field: FieldDto) -> Self {
        Self {
            field: Some(field),
            ..Self::new(ErrorCodeDto::NotFound)
        }
    }

    /// Ajoute un détail technique brut (borné, nettoyé comme un texte de
    /// serveur).
    #[must_use]
    pub fn with_detail(mut self, detail: impl fmt::Display) -> Self {
        self.detail = Some(norelly_domain::connection::server_text(
            detail.to_string().as_bytes(),
        ));
        self
    }

    /// Erreur de stockage local : journalisée, sans détail transmis.
    pub fn storage(error: impl fmt::Display) -> Self {
        tracing::warn!(%error, "stockage local");
        Self::new(ErrorCodeDto::Storage)
    }

    /// Erreur interne : journalisée, sans détail transmis.
    pub fn internal(error: impl fmt::Display) -> Self {
        tracing::warn!(%error, "erreur interne");
        Self::new(ErrorCodeDto::Internal)
    }
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.code)?;
        if let Some(field) = self.field {
            write!(f, " ({field:?})")?;
        }
        if let Some(detail) = &self.detail {
            write!(f, " : {detail}")?;
        }
        Ok(())
    }
}

impl From<norelly_application::actions::ActionFailure> for IpcError {
    fn from(e: norelly_application::actions::ActionFailure) -> Self {
        use norelly_application::actions::ActionFailure;
        use norelly_domain::actions::ActionError;
        match e {
            ActionFailure::Store(e) => Self::storage(e),
            ActionFailure::Invalid(e) => match e {
                ActionError::NoTrash => Self::new(ErrorCodeDto::NoTrash),
                ActionError::NoArchive => Self::new(ErrorCodeDto::NoArchive),
                ActionError::SameFolder => Self::new(ErrorCodeDto::SameFolder),
                ActionError::NotSelectable => Self::new(ErrorCodeDto::FolderNotSelectable),
                ActionError::TooManyTargets => Self::new(ErrorCodeDto::TooManyMessages),
                ActionError::UnknownFolder => Self::invalid(FieldDto::Mailbox),
                ActionError::QueueFull => Self::new(ErrorCodeDto::PendingQueueFull),
                ActionError::KeywordRefused => Self::new(ErrorCodeDto::LabelRefused),
                ActionError::ReservedKeyword => Self::invalid(FieldDto::Label),
            },
        }
    }
}

impl From<norelly_domain::labels::LabelError> for IpcError {
    fn from(e: norelly_domain::labels::LabelError) -> Self {
        use norelly_domain::labels::LabelError;
        let name = |code| Self {
            field: Some(FieldDto::LabelName),
            ..Self::new(code)
        };
        match e {
            LabelError::Empty | LabelError::InvalidChar => name(ErrorCodeDto::LabelNameInvalid),
            LabelError::TooLong => name(ErrorCodeDto::LabelNameTooLong),
            LabelError::AlreadyExists | LabelError::Unchanged => name(ErrorCodeDto::LabelExists),
            LabelError::Unknown => Self::not_found(FieldDto::Label),
            LabelError::TooMany => Self::new(ErrorCodeDto::LabelTooMany),
            LabelError::Reserved => name(ErrorCodeDto::LabelNameReserved),
            LabelError::RewritesPending => Self::new(ErrorCodeDto::LabelRewritesPending),
        }
    }
}

impl From<norelly_application::labels::LabelFailure> for IpcError {
    fn from(e: norelly_application::labels::LabelFailure) -> Self {
        use norelly_application::labels::LabelFailure;
        match e {
            LabelFailure::Invalid(e) => e.into(),
            LabelFailure::Store(e) => Self::storage(e),
        }
    }
}

impl From<norelly_application::reading::ReadError> for IpcError {
    fn from(e: norelly_application::reading::ReadError) -> Self {
        use norelly_application::reading::ReadError;
        match e {
            ReadError::Store(e) => Self::storage(e),
            ReadError::NotFound => Self::not_found(FieldDto::Message),
            ReadError::PartNotFound => Self::not_found(FieldDto::Part),
            ReadError::NoValidSender => Self::new(ErrorCodeDto::NoValidSender),
            ReadError::Download(detail) => {
                Self::new(ErrorCodeDto::DownloadFailed).with_detail(detail)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ProtocolDto {
    Imap,
    Smtp,
}

impl From<Protocol> for ProtocolDto {
    fn from(p: Protocol) -> Self {
        match p {
            Protocol::Imap => Self::Imap,
            Protocol::Smtp => Self::Smtp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum SecurityDto {
    Tls,
    Starttls,
    Plain,
}

impl From<Security> for SecurityDto {
    fn from(s: Security) -> Self {
        match s {
            Security::Tls => Self::Tls,
            Security::StartTls => Self::Starttls,
            Security::Plain => Self::Plain,
        }
    }
}

impl From<SecurityDto> for Security {
    fn from(s: SecurityDto) -> Self {
        match s {
            SecurityDto::Tls => Self::Tls,
            SecurityDto::Starttls => Self::StartTls,
            SecurityDto::Plain => Self::Plain,
        }
    }
}

/// Serveur (affichage et saisie).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ServerDto {
    pub host: String,
    pub port: u16,
    pub security: SecurityDto,
    pub username: String,
}

impl From<&ServerSettings> for ServerDto {
    fn from(s: &ServerSettings) -> Self {
        Self {
            host: s.endpoint.host().to_string(),
            port: s.endpoint.port(),
            security: s.endpoint.security().into(),
            username: s.username.to_string(),
        }
    }
}

/// Compte enregistré.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AccountDto {
    pub id: u32,
    pub address: String,
    pub display_name: String,
    pub imap: ServerDto,
    pub smtp: ServerDto,
    /// Fournisseur d'un compte connecté par OAuth.
    pub oauth_provider: Option<OAuthProviderDto>,
}

/// Fournisseur OAuth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OAuthProviderDto {
    Microsoft,
    Google,
}

impl From<OAuthProvider> for OAuthProviderDto {
    fn from(p: OAuthProvider) -> Self {
        match p {
            OAuthProvider::Microsoft => Self::Microsoft,
            OAuthProvider::Google => Self::Google,
        }
    }
}

/// Étape d'un ajout par « Se connecter avec … ».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OAuthSignInStepDto {
    /// Le navigateur du système s'ouvre : l'écran annonce son attente.
    BrowserOpened,
    /// Connexion obtenue : test des serveurs du fournisseur.
    SignedIn,
}

impl From<OAuthSignInStep> for OAuthSignInStepDto {
    fn from(step: OAuthSignInStep) -> Self {
        match step {
            OAuthSignInStep::BrowserOpened => Self::BrowserOpened,
            OAuthSignInStep::SignedIn => Self::SignedIn,
        }
    }
}

/// Ajout d'un compte par « Se connecter avec … », chez le fournisseur que
/// le domaine déduit de l'adresse.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct AddOAuthAccountInput {
    pub address: String,
    pub display_name: Option<String>,
}

impl TryFrom<&Account> for AccountDto {
    type Error = IpcError;
    fn try_from(a: &Account) -> Result<Self, IpcError> {
        Ok(Self {
            id: u32::try_from(a.id().get()).map_err(IpcError::internal)?,
            address: a.address().to_string(),
            display_name: a.display_name().to_string(),
            imap: a.imap().into(),
            smtp: a.smtp().into(),
            oauth_provider: a.oauth_provider().map(Into::into),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverySourceDto {
    ProviderAutoconfig,
    MozillaIspdb,
    DnsSrv,
    Probe,
    Manual,
}

impl From<DiscoverySource> for DiscoverySourceDto {
    fn from(s: DiscoverySource) -> Self {
        match s {
            DiscoverySource::ProviderAutoconfig => Self::ProviderAutoconfig,
            DiscoverySource::MozillaIspdb => Self::MozillaIspdb,
            DiscoverySource::DnsSrv => Self::DnsSrv,
            DiscoverySource::Probe => Self::Probe,
            DiscoverySource::Manual => Self::Manual,
        }
    }
}

/// Serveur découvert.
#[derive(Debug, Clone, Serialize, Type)]
pub struct DiscoveredServerDto {
    pub server: ServerDto,
    pub source: DiscoverySourceDto,
    /// Serveur hors du domaine de l'adresse, trouvé par DNS : à confirmer.
    pub requires_confirmation: bool,
}

/// Résultat de la découverte (éventuellement partiel).
#[derive(Debug, Clone, Serialize, Type)]
pub struct DiscoveryDto {
    pub imap: Option<DiscoveredServerDto>,
    pub smtp: Option<DiscoveredServerDto>,
}

fn discovered(
    found: Option<&DiscoveredServer>,
    discovery: &Discovery,
) -> Option<DiscoveredServerDto> {
    let found = found?;
    let username = found.candidate.username.resolve(discovery.address()).ok()?;
    let endpoint = &found.candidate.endpoint;
    Some(DiscoveredServerDto {
        server: ServerDto {
            host: endpoint.host().to_string(),
            port: endpoint.port(),
            security: endpoint.security().into(),
            username: username.to_string(),
        },
        source: found.source.into(),
        requires_confirmation: found.requires_confirmation,
    })
}

impl From<&Discovery> for DiscoveryDto {
    fn from(d: &Discovery) -> Self {
        Self {
            imap: discovered(d.imap(), d),
            smtp: discovered(d.smtp(), d),
        }
    }
}

/// Point de connexion (consentement au clair, exception de certificat).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EndpointDto {
    pub host: String,
    pub port: u16,
}

/// Demande d'ajout de compte.
#[derive(Clone, Deserialize, Type)]
pub struct AddAccountInput {
    pub address: String,
    pub display_name: Option<String>,
    pub password: String,
    /// Serveurs choisis ; absents : découverte automatique.
    pub imap: Option<ServerDto>,
    pub smtp: Option<ServerDto>,
    /// Serveurs en clair acceptés explicitement par l'utilisateur.
    pub plaintext_consents: Vec<EndpointDto>,
    /// Hôtes signalés par la découverte (DNS hors domaine) que
    /// l'utilisateur a confirmés explicitement.
    pub confirmed_hosts: Vec<String>,
}

impl fmt::Debug for AddAccountInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AddAccountInput")
            .field("address", &self.address)
            .field("display_name", &self.display_name)
            .field("password", &"***")
            .field("imap", &self.imap)
            .field("smtp", &self.smtp)
            .field("plaintext_consents", &self.plaintext_consents)
            .field("confirmed_hosts", &self.confirmed_hosts)
            .finish()
    }
}

/// Nouveaux serveurs d'un compte à mot de passe.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct ChangeServersInput {
    pub account: u32,
    pub imap: ServerDto,
    pub smtp: ServerDto,
    /// Serveurs en clair acceptés explicitement par l'utilisateur.
    pub plaintext_consents: Vec<EndpointDto>,
    /// Nouveaux hôtes hors du domaine de l'adresse que l'utilisateur a
    /// confirmés explicitement (réponse `confirmation_required`).
    pub confirmed_hosts: Vec<String>,
}

/// Code stable du problème de certificat (pour l'interface).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CertificateIssueDto {
    UnknownIssuer,
    Expired,
    NotYetValid,
    HostnameMismatch,
    Revoked,
    InvalidSignature,
    Malformed,
    Other,
}

impl From<&CertificateIssue> for CertificateIssueDto {
    fn from(i: &CertificateIssue) -> Self {
        match i {
            CertificateIssue::UnknownIssuer => Self::UnknownIssuer,
            CertificateIssue::Expired => Self::Expired,
            CertificateIssue::NotYetValid => Self::NotYetValid,
            CertificateIssue::HostnameMismatch => Self::HostnameMismatch,
            CertificateIssue::Revoked => Self::Revoked,
            CertificateIssue::InvalidSignature => Self::InvalidSignature,
            CertificateIssue::Malformed => Self::Malformed,
            CertificateIssue::Other(_) => Self::Other,
        }
    }
}

/// Certificat refusé, présenté à l'utilisateur.
#[derive(Debug, Clone, Serialize, Type)]
pub struct CertificateProblemDto {
    pub protocol: ProtocolDto,
    pub host: String,
    /// Empreinte SHA-256 (`AB:CD:…`).
    pub fingerprint: String,
    pub issue: CertificateIssueDto,
    /// L'empreinte diffère d'une exception enregistrée (attaque possible).
    pub fingerprint_changed: bool,
    /// Le certificat ne correspond pas non plus au nom du serveur, en plus
    /// de `issue`.
    pub name_mismatch: bool,
    /// Une exception est possible (pas pour un certificat révoqué).
    pub can_trust: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FailureKindDto {
    /// Serveur introuvable ou qui refuse la connexion.
    Network,
    /// Serveur joint, puis muet ou qui coupe la connexion.
    Unresponsive,
    /// Connexion coupée avant la mise en place du chiffrement : port ou
    /// chiffrement faux, ou réseau qui intercepte la connexion.
    ClosedBeforeEncryption,
    Authentication,
    /// Connexion coupée, ou serveur muet, après l'envoi des identifiants :
    /// identifiants peut-être faux ; rien n'est renvoyé automatiquement.
    AuthenticationInterrupted,
    /// Identifiants refusés sur un compte Google : il faut un mot de passe
    /// d'application.
    GoogleAppPassword,
    /// Compte Microsoft dont l'envoi (SMTP) est désactivé sur la boîte.
    MicrosoftSmtpDisabled,
    /// Compte Microsoft dont la boîte reste inaccessible en IMAP malgré un
    /// jeton accepté.
    MicrosoftImapUnavailable,
    /// Compte OAuth : le jeton ne peut plus être rafraîchi, il faut se
    /// reconnecter chez le fournisseur.
    ReauthRequired,
    /// Connexion chez le fournisseur abandonnée ou refusée par
    /// l'utilisateur.
    OauthCancelled,
    /// Connexion Google abandonnée ou refusée à l'ajout d'un compte (Google
    /// peut bloquer les nouveaux comptes d'une application non validée) : le
    /// mot de passe d'application reste possible.
    OauthGoogleRefused,
    /// Le compte choisi dans le navigateur n'est pas celui de l'adresse.
    OauthWrongAccount,
    /// Accès hors ligne refusé dans la page du fournisseur : aucun jeton de
    /// rafraîchissement délivré.
    OauthOfflineAccess,
    /// Accès aux messages décoché dans la page du fournisseur.
    OauthMailAccess,
    /// Fournisseur dont cette version n'a pas les identifiants client.
    OauthNotConfigured,
    /// Connexion chez le fournisseur impossible (réseau, réponse invalide).
    Oauth,
    Security,
    Protocol,
    /// Paramètres refusés par le domaine.
    InvalidInput,
    /// Trousseau du système.
    SecretStore,
    /// Stockage local.
    Storage,
    Internal,
}

/// Catégorie et détail technique brut (texte du serveur ou du système)
/// d'un échec de connexion.
#[must_use]
pub fn connection_failure_of(e: &ConnectionError) -> (FailureKindDto, Option<String>) {
    if matches!(
        e,
        ConnectionError::Authentication(AuthError::ReauthRequired)
    ) {
        return (FailureKindDto::ReauthRequired, None);
    }
    if let ConnectionError::Authentication(AuthError::SecretStoreUnavailable { message }) = e {
        return (FailureKindDto::SecretStore, Some(message.clone()));
    }
    if let ConnectionError::Authentication(AuthError::ProviderNotConfigured) = e {
        return (FailureKindDto::OauthNotConfigured, None);
    }
    if let ConnectionError::Authentication(AuthError::ProviderUnavailable { message }) = e {
        return (FailureKindDto::Oauth, Some(message.clone()));
    }
    let kind = match e.category() {
        FailureCategory::Network => network_kind(e),
        FailureCategory::Authentication => match e {
            ConnectionError::Authentication(a) => auth_kind(a),
            _ => FailureKindDto::Authentication,
        },
        FailureCategory::Certificate | FailureCategory::Security => FailureKindDto::Security,
        FailureCategory::Protocol => FailureKindDto::Protocol,
    };
    (kind, connection_detail(e))
}

/// Serveur muet ou introuvable : le nom et le port ne sont en cause que
/// dans le second cas.
fn network_kind(e: &ConnectionError) -> FailureKindDto {
    if matches!(e, ConnectionError::ClosedBeforeEncryption) {
        FailureKindDto::ClosedBeforeEncryption
    } else if e.is_unresponsive() {
        FailureKindDto::Unresponsive
    } else {
        FailureKindDto::Network
    }
}

/// Refus des identifiants, ou coupure pendant leur vérification.
fn auth_kind(e: &AuthError) -> FailureKindDto {
    if matches!(e, AuthError::Interrupted) {
        FailureKindDto::AuthenticationInterrupted
    } else {
        FailureKindDto::Authentication
    }
}

fn connection_detail(e: &ConnectionError) -> Option<String> {
    match e {
        ConnectionError::Network(s)
        | ConnectionError::Tls(s)
        | ConnectionError::StartTlsRejected(s)
        | ConnectionError::Protocol(s)
        | ConnectionError::Rejected(s) => Some(s.clone()),
        ConnectionError::Authentication(a) => auth_detail(a),
        ConnectionError::Timeout(_)
        | ConnectionError::Closed
        | ConnectionError::ClosedBeforeEncryption
        | ConnectionError::Certificate(_)
        | ConnectionError::StartTlsUnavailable
        | ConnectionError::PlaintextInjection
        | ConnectionError::PlaintextRefused(_) => None,
    }
}

fn auth_detail(a: &AuthError) -> Option<String> {
    match a {
        AuthError::Rejected { message } => Some(message.clone()),
        AuthError::NoSupportedMechanism { offered } => Some(offered.join(", ")),
        AuthError::TokenDestinationRefused { host } => Some(host.clone()),
        AuthError::SecretStoreUnavailable { message } => Some(message.clone()),
        AuthError::ProviderUnavailable { message } => Some(message.clone()),
        AuthError::Unsupported(_)
        | AuthError::ProviderNotConfigured
        | AuthError::ReauthRequired
        | AuthError::LoginDisabled
        | AuthError::Interrupted
        | AuthError::UnexpectedChallenge { .. } => None,
    }
}

/// Où l'écran d'ajout annonce que les mots de passe seront conservés
/// ([`SecretDestination`]). Décidé par Rust : l'interface n'annonce la
/// garantie du trousseau que sur cette réponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SecretsBackendDto {
    /// Trousseau du système (Gestionnaire d'identification, Secret
    /// Service…) ; s'il ne répond pas à l'enregistrement, le fichier non
    /// chiffré est proposé avec consentement.
    SystemKeyring,
    /// Fichier non chiffré déjà accepté, lisible par le seul utilisateur,
    /// aucun trousseau ouvert.
    File,
    /// Rien à annoncer : rangement inconnu sans lire le trousseau.
    Undecided,
}

impl From<SecretDestination> for SecretsBackendDto {
    fn from(destination: SecretDestination) -> Self {
        match destination {
            SecretDestination::SystemKeyring => Self::SystemKeyring,
            SecretDestination::File => Self::File,
            SecretDestination::Undecided => Self::Undecided,
        }
    }
}

/// Résultat d'un ajout de compte.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AddAccountResultDto {
    Added {
        account: AccountDto,
        /// Envoi non vérifié à l'ajout (serveur d'envoi muet) : il le sera
        /// au premier message.
        send_unchecked: bool,
    },
    AlreadyExists,
    NeedsReview {
        discovery: DiscoveryDto,
    },
    PlaintextConsentRequired {
        endpoint: EndpointDto,
    },
    /// Aucun trousseau du système ne répond : l'utilisateur doit accepter
    /// que le mot de passe soit enregistré dans un fichier non chiffré
    /// (`path`) avant toute connexion.
    SecretStorageConsentRequired {
        path: String,
    },
    /// Serveur trouvé par le DNS hors du domaine de l'adresse, non confirmé :
    /// aucune connexion n'a été tentée.
    ConfirmationRequired {
        host: String,
    },
    Certificate {
        problem: CertificateProblemDto,
    },
    /// Échec : catégorie, et détail technique brut éventuel (réponse du
    /// serveur), jamais traduit.
    Failed {
        protocol: Option<ProtocolDto>,
        failure: FailureKindDto,
        detail: Option<String>,
    },
}

fn failed(
    protocol: Option<Protocol>,
    failure: FailureKindDto,
    detail: Option<String>,
) -> AddAccountResultDto {
    AddAccountResultDto::Failed {
        protocol: protocol.map(Into::into),
        failure,
        detail: detail.map(|d| norelly_domain::connection::server_text(d.as_bytes())),
    }
}

/// Échec interne : journalisé, sans détail transmis.
fn failed_internal(failure: FailureKindDto, error: impl fmt::Display) -> AddAccountResultDto {
    tracing::warn!(%error, ?failure, "ajout de compte");
    failed(None, failure, None)
}

impl AddAccountResultDto {
    pub fn from_outcome(outcome: &AddAccountOutcome) -> Self {
        match outcome {
            AddAccountOutcome::Added(account) | AddAccountOutcome::AddedSendUnchecked(account) => {
                match AccountDto::try_from(account) {
                    Ok(account) => Self::Added {
                        account,
                        send_unchecked: matches!(outcome, AddAccountOutcome::AddedSendUnchecked(_)),
                    },
                    Err(e) => failed_internal(FailureKindDto::Internal, e),
                }
            }
            AddAccountOutcome::AlreadyExists => Self::AlreadyExists,
            AddAccountOutcome::NeedsReview(d) => Self::NeedsReview {
                discovery: d.into(),
            },
            AddAccountOutcome::PlaintextConsentRequired(e) => Self::PlaintextConsentRequired {
                endpoint: EndpointDto {
                    host: e.host().to_string(),
                    port: e.port(),
                },
            },
            AddAccountOutcome::ConnectionFailed {
                protocol,
                outcome,
                advice,
            } => connection_failure(*protocol, outcome, *advice),
            AddAccountOutcome::Invalid(m) => failed_internal(FailureKindDto::InvalidInput, m),
            AddAccountOutcome::SecretStoreFailed(m) => {
                failed_internal(FailureKindDto::SecretStore, m)
            }
            AddAccountOutcome::StorageFailed(m) => failed_internal(FailureKindDto::Storage, m),
            AddAccountOutcome::OAuthFailed(e) => oauth_failure(e),
        }
    }
}

/// Échec de la connexion chez le fournisseur OAuth.
pub fn oauth_failure(e: &TokenError) -> AddAccountResultDto {
    match e {
        TokenError::Cancelled(_) => failed(None, FailureKindDto::OauthCancelled, None),
        TokenError::GoogleSignInRefused => failed(None, FailureKindDto::OauthGoogleRefused, None),
        TokenError::ReauthRequired => failed(None, FailureKindDto::ReauthRequired, None),
        TokenError::WrongAccount => failed(None, FailureKindDto::OauthWrongAccount, None),
        TokenError::OfflineAccessRefused => failed(None, FailureKindDto::OauthOfflineAccess, None),
        TokenError::MailAccessRefused => failed(None, FailureKindDto::OauthMailAccess, None),
        TokenError::ProviderNotConfigured => failed(None, FailureKindDto::OauthNotConfigured, None),
        TokenError::Network(d) | TokenError::Protocol(d) => {
            failed(None, FailureKindDto::Oauth, Some(d.clone()))
        }
    }
}

impl FailureKindDto {
    /// Catégorie d'un refus d'authentification accompagné d'un conseil du
    /// domaine.
    #[must_use]
    pub fn advised(advice: AuthenticationAdvice) -> Self {
        match advice {
            AuthenticationAdvice::GoogleAppPassword => Self::GoogleAppPassword,
            AuthenticationAdvice::MicrosoftSmtpDisabled => Self::MicrosoftSmtpDisabled,
            AuthenticationAdvice::MicrosoftImapUnavailable => Self::MicrosoftImapUnavailable,
        }
    }
}

fn connection_failure(
    protocol: Protocol,
    outcome: &TestConnectionOutcome,
    advice: Option<AuthenticationAdvice>,
) -> AddAccountResultDto {
    let p = Some(protocol);
    match outcome {
        TestConnectionOutcome::Certificate(r) => AddAccountResultDto::Certificate {
            problem: CertificateProblemDto {
                protocol: protocol.into(),
                host: r.host.to_string(),
                fingerprint: r.fingerprint.to_string(),
                issue: (&r.issue).into(),
                fingerprint_changed: r.fingerprint_changed,
                name_mismatch: r.name_mismatch,
                can_trust: r.can_be_excepted(),
            },
        },
        TestConnectionOutcome::Authentication(e) => {
            let kind = advice.map_or(auth_kind(e), FailureKindDto::advised);
            failed(p, kind, auth_detail(e))
        }
        TestConnectionOutcome::Network(e) => failed(p, network_kind(e), connection_detail(e)),
        TestConnectionOutcome::Security(e) => {
            failed(p, FailureKindDto::Security, connection_detail(e))
        }
        TestConnectionOutcome::Protocol(e) => {
            failed(p, FailureKindDto::Protocol, connection_detail(e))
        }
        TestConnectionOutcome::Internal(m) => failed_internal(FailureKindDto::Internal, m),
        TestConnectionOutcome::Success { .. } => {
            failed_internal(FailureKindDto::Internal, "succès inattendu")
        }
    }
}

// ---------------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------------

/// Identifiant local exposé à l'interface (entier positif de 32 bits).
pub fn id32(raw: i64) -> Result<u32, IpcError> {
    u32::try_from(raw).map_err(|_| IpcError::internal("identifiant hors limites"))
}

/// Date (secondes Unix) exposée à l'interface : entier de 32 bits non
/// signé (jusqu'en 2106) ; une date hors de ces bornes est ramenée à la
/// borne la plus proche.
#[must_use]
pub fn date_dto(seconds: i64) -> u32 {
    u32::try_from(seconds.max(0)).unwrap_or(u32::MAX)
}

/// Date reçue de l'interface (curseur).
#[must_use]
pub fn date_from_dto(raw: u32) -> i64 {
    i64::from(raw)
}

/// Recherche de mises à jour (ADR-006).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UpdateStatusDto {
    /// Canal qui se met à jour lui-même (installateur NSIS, aussi
    /// distribué par winget) ; ailleurs, la question n'est pas posée
    /// (.deb, .rpm).
    pub supported: bool,
    /// Version annoncée par le manifeste (revalidée) ; la signature de
    /// l'installateur est vérifiée au téléchargement.
    pub available: Option<String>,
}

/// Mise à jour trouvée par la recherche périodique.
#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateEventDto {
    Available { version: String },
}

/// Événement de synchronisation relayé à l'interface.
#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncEventDto {
    FolderChanged {
        account: u32,
        mailbox: u32,
    },
    FoldersChanged {
        account: u32,
    },
    Online {
        account: u32,
    },
    /// Nouveaux messages non lus dans la boîte de réception : nombre et,
    /// sauf option de confidentialité, le plus récent (texte composé par
    /// l'interface, ADR-011).
    NewMail {
        account: u32,
        count: u32,
        from: Option<CorrespondentDto>,
        subject: Option<String>,
    },
    /// Synchronisation complète en cours : `done` dossiers traités sur
    /// `total` (terminée quand `done == total`).
    SyncProgress {
        account: u32,
        done: u32,
        total: u32,
    },
    /// Connexion perdue : catégorie et détail technique brut éventuel.
    Offline {
        account: u32,
        failure: FailureKindDto,
        detail: Option<String>,
    },
    /// L'agenda du compte a changé (invitations reçues ajoutées) : la vue
    /// de l'agenda se relit.
    CalendarChanged {
        account: u32,
    },
}

/// Événement de la rédaction relayé à l'interface.
#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ComposeEventDto {
    /// File d'envoi ou brouillons d'un compte modifiés.
    OutboxChanged { account: u32 },
    /// Fichiers déposés sur la fenêtre : à joindre par
    /// `attach_dropped(token)` (les chemins restent côté Rust).
    FilesDropped { token: u32, count: u32 },
}

/// Destinataire (adresse revalidée par le domaine en entrée).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RecipientDto {
    pub name: String,
    pub address: String,
}

/// Destinataire proposé pendant la saisie : contact du carnet ou adresse
/// déjà utilisée dans le courrier. Le nom est déjà écarté s'il imite une
/// adresse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RecipientSuggestionDto {
    /// Nom à afficher ; vide : l'adresse seule.
    pub name: String,
    pub address: String,
    /// Contact du carnet qui porte l'adresse ; absent : adresse collectée.
    pub contact: Option<u32>,
}

/// Pièce jointe d'un brouillon (contenu déjà stocké).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DraftAttachmentDto {
    /// Identifiant du contenu stocké (empreinte).
    pub blob: String,
    pub file_name: String,
    pub content_type: String,
    pub size: u32,
}

/// Brouillon enregistré, dans la liste des brouillons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct DraftSummaryDto {
    pub id: u32,
    pub subject: String,
    /// Adresses des destinataires (À).
    pub to: Vec<String>,
    pub updated_at: u32,
}

/// Brouillon du dossier « Brouillons » écrit par un autre client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RemoteDraftDto {
    pub message: u32,
    pub subject: String,
    pub date: u32,
}

/// Brouillons d'un compte : enregistrés par Norelly, et ceux du dossier
/// « Brouillons » qui n'en sont pas des copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct DraftsDto {
    pub local: Vec<DraftSummaryDto>,
    pub remote: Vec<RemoteDraftDto>,
}

/// Brouillon échangé avec l'éditeur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DraftDto {
    /// Absent : pas encore enregistré.
    pub id: Option<u32>,
    pub account: u32,
    pub to: Vec<RecipientDto>,
    pub cc: Vec<RecipientDto>,
    pub bcc: Vec<RecipientDto>,
    pub subject: String,
    /// HTML de l'éditeur (réassaini en Rust avant tout envoi).
    pub html: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<DraftAttachmentDto>,
}

/// Brouillon enregistré.
#[derive(Debug, Clone, Serialize, Type)]
pub struct SavedDraftDto {
    pub id: u32,
    pub revision: u32,
}

/// Nature d'une rédaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ComposeKindDto {
    New,
    Reply,
    ReplyAll,
    Forward,
    /// Reprendre tel quel un brouillon du dossier « Brouillons ».
    Resume,
}

/// Cause d'échec d'un envoi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SendFailureDto {
    Unreachable,
    Temporary,
    Rejected,
    Authentication,
    Security,
    Uncertain,
    TooManyAttempts,
    /// Connexion coupée ou bloquée à plusieurs reprises avant la mise en
    /// place du chiffrement : le réseau utilisé peut en être la cause.
    EncryptionInterrupted,
    /// Connexion coupée pendant la vérification des identifiants : ils ne
    /// sont pas renvoyés automatiquement.
    AuthenticationInterrupted,
    /// Serveur joint puis muet, ou connexion coupée, à plusieurs reprises.
    Unresponsive,
    /// Microsoft refuse l'envoi depuis les applications pour ce compte.
    MicrosoftSmtpDisabled,
}

/// État d'un message de la file d'envoi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OutboxStateDto {
    Queued { not_before: u32 },
    Sending,
    Sent,
    Failed { failure: SendFailureDto },
}

/// Message de la file d'envoi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct OutboxItemDto {
    pub id: u32,
    pub subject: String,
    pub recipients: Vec<String>,
    pub state: OutboxStateDto,
    pub attempts: u32,
    pub queued_at: u32,
}

/// Dossier d'un compte.
#[derive(Debug, Clone, Serialize, Type)]
pub struct FolderDto {
    pub id: u32,
    pub name: String,
    /// Dernier segment du nom.
    pub leaf: String,
    /// Profondeur du nom dans la hiérarchie du serveur (0 : premier
    /// niveau), d'après ses séparateurs.
    pub depth: u32,
    /// Retrait affiché dans l'arbre (0 : premier niveau), décidé par le
    /// domaine : un dossier spécial remonté en tête n'en a pas, un dossier
    /// dont le parent n'est pas listé est placé sous son ancêtre listé.
    pub indent: u32,
    /// Libellé affiché d'un dossier ordinaire : dernier segment, ou chemin
    /// depuis l'ancêtre listé quand le parent n'est pas listé.
    pub label: String,
    pub role: String,
    pub selectable: bool,
    pub total: u32,
    pub unread: u32,
    /// Le serveur refuse d'y garder des étiquettes (`PERMANENTFLAGS`) :
    /// « Étiqueter » y est désactivé, avec une explication.
    pub labels_refused: bool,
}

/// Portée d'une liste de conversations.
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScopeDto {
    Mailbox { id: u32 },
    Unified { role: String },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
pub struct ConversationCursorDto {
    pub date: u32,
    pub id: u32,
}

/// Authentification de l'expéditeur d'un message (verdict du domaine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SenderAuthDto {
    /// Attesté par le serveur du compte.
    Pass,
    /// Échec constaté par le serveur du compte : afficher « Expéditeur non
    /// vérifié ».
    Fail,
    /// Aucun verdict (destinataire, ou expéditeur sans en-tête de
    /// confiance) : rien à signaler.
    Unknown,
}

impl From<norelly_domain::sender_auth::SenderAuth> for SenderAuthDto {
    fn from(auth: norelly_domain::sender_auth::SenderAuth) -> Self {
        use norelly_domain::sender_auth::SenderAuth;
        match auth {
            SenderAuth::Pass => Self::Pass,
            SenderAuth::Fail => Self::Fail,
            SenderAuth::Unknown => Self::Unknown,
        }
    }
}

/// Correspondant affiché : nom retenu par le domaine (celui du carnet si
/// l'adresse y figure ; vide : afficher l'adresse) et contact du carnet.
#[derive(Debug, Clone, Serialize, Type)]
pub struct CorrespondentDto {
    pub name: String,
    pub address: String,
    /// Contact du carnet qui porte l'adresse.
    pub contact: Option<u32>,
    /// Afficher aussi l'adresse à côté du nom dans les listes (décision du
    /// domaine : le nom de l'en-tête contient un domaine).
    pub show_address: bool,
    /// Authentification de l'expéditeur ; `unknown` pour un destinataire.
    pub auth: SenderAuthDto,
    /// Afficher la pastille « Dans vos contacts » (décision du domaine :
    /// contact du carnet et expéditeur authentifié).
    pub contact_badge: bool,
}

impl From<&norelly_domain::mailbox::Correspondent> for CorrespondentDto {
    /// Sans le carnet : nom de l'en-tête, écarté s'il imite une adresse.
    fn from(c: &norelly_domain::mailbox::Correspondent) -> Self {
        let label = norelly_domain::sender::sender_label(c, None);
        Self {
            name: label.name,
            address: label.address,
            contact: None,
            show_address: label.show_address,
            auth: label.auth.into(),
            contact_badge: label.contact_badge,
        }
    }
}

impl CorrespondentDto {
    /// Correspondant nommé d'après le carnet (`names`). Une fiche
    /// d'identifiant hors des 32 bits de l'interface est ignorée : elle ne
    /// fait pas échouer la page du courrier.
    pub fn named(
        names: &norelly_domain::sender::SenderNames,
        c: &norelly_domain::mailbox::Correspondent,
    ) -> Self {
        Self::of_label(names.label(c))
    }

    /// Expéditeur `c` d'un message, nommé d'après le carnet (`names`) et
    /// authentifié selon `auth` : la pastille du carnet suit la décision
    /// du domaine.
    pub fn sender(
        names: &norelly_domain::sender::SenderNames,
        c: &norelly_domain::mailbox::Correspondent,
        auth: norelly_domain::sender_auth::SenderAuth,
    ) -> Self {
        Self::of_label(names.sender(c, auth))
    }

    fn of_label(label: norelly_domain::sender::SenderLabel) -> Self {
        Self {
            name: label.name,
            address: label.address,
            contact: label.contact.and_then(|id| id32(id.get()).ok()),
            show_address: label.show_address,
            auth: label.auth.into(),
            contact_badge: label.contact_badge,
        }
    }
}

/// Langue de l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LanguageDto {
    System,
    Fr,
    En,
}

/// Page du site de Norelly ouverte depuis le menu « Aide » ; l'adresse est
/// construite en Rust (`norelly_domain::site`), jamais fournie par
/// l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SitePageDto {
    Home,
    Guide,
}

/// Langue d'une page du site : celle de l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SiteLanguageDto {
    Fr,
    En,
}

/// Recherche de mises à jour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckDto {
    NotAsked,
    Enabled,
    Disabled,
}

/// Paramètres de l'application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SettingsDto {
    pub language: LanguageDto,
    pub update_check: UpdateCheckDto,
    pub notifications: bool,
    pub notification_privacy: bool,
    /// Octets.
    pub attachment_threshold: u32,
    /// Secondes avant qu'une conversation non lue restée ouverte soit
    /// marquée comme lue (0 : à l'ouverture ; `null` : jamais). Obligatoire
    /// à l'enregistrement : un champ absent est refusé, il ne vaut pas
    /// « jamais ».
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<u32>)]
    pub mark_seen_delay_secs: Option<u32>,
    /// Rappel proposé pour un nouvel événement, en minutes avant son
    /// début (`null` : aucun). Obligatoire à l'enregistrement.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<u32>)]
    pub default_reminder_minutes: Option<u32>,
}

/// Où chercher.
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SearchScopeDto {
    All,
    Account { id: u32 },
    Mailbox { id: u32 },
}

/// Morceau d'un texte surligné (à afficher comme du texte, jamais comme du
/// HTML).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SegmentDto {
    pub text: String,
    pub hit: bool,
}

/// Message trouvé par une recherche.
#[derive(Debug, Clone, Serialize, Type)]
pub struct SearchHitDto {
    pub message: u32,
    /// Conversation à ouvrir (absente : message pas encore rattaché).
    pub conversation: Option<u32>,
    pub account: u32,
    pub mailbox: u32,
    pub date: u32,
    pub from: Option<CorrespondentDto>,
    pub subject: Vec<SegmentDto>,
    pub snippet: Vec<SegmentDto>,
    pub unread: bool,
    pub flagged: bool,
    pub has_attachments: bool,
    /// Étiquettes à afficher (mots-clés ; voir [`LabelDto`]).
    pub labels: Vec<String>,
}

/// Une page de résultats.
#[derive(Debug, Clone, Serialize, Type)]
pub struct SearchPageDto {
    pub items: Vec<SearchHitDto>,
    /// Décalage de la page suivante.
    pub next: Option<u32>,
}

/// Ligne de la liste des conversations.
#[derive(Debug, Clone, Serialize, Type)]
pub struct ConversationDto {
    pub id: u32,
    pub account: u32,
    pub mailbox: u32,
    pub date: u32,
    pub subject: String,
    pub senders: Vec<CorrespondentDto>,
    pub messages: u32,
    pub unread: u32,
    pub flagged: bool,
    pub has_attachments: bool,
    /// Étiquettes à afficher (mots-clés des messages de la conversation
    /// dans le dossier, sans ceux de protocole ni ceux masqués).
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct ConversationPageDto {
    pub items: Vec<ConversationDto>,
    pub next: Option<ConversationCursorDto>,
}

/// Message d'une conversation.
#[derive(Debug, Clone, Serialize, Type)]
pub struct ConversationMessageDto {
    pub id: u32,
    pub account: u32,
    pub mailbox: u32,
    pub date: u32,
    pub from: Option<CorrespondentDto>,
    pub to: Vec<CorrespondentDto>,
    pub cc: Vec<CorrespondentDto>,
    pub subject: String,
    pub unread: bool,
    pub flagged: bool,
    pub has_attachments: bool,
    /// Plus grand identifiant parmi les exemplaires de ce message présents
    /// à la lecture : l'interface en garde le maximum comme repère de
    /// l'ouverture (`mark_opened_seen`).
    pub newest_copy: u32,
    /// Étiquettes à afficher (mots-clés).
    pub labels: Vec<String>,
}

/// Pièce jointe d'un message ouvert.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AttachmentDto {
    /// Chemin de partie (`1.2`), identifiant pour l'ouverture.
    pub part: String,
    /// Nom annoncé, ou dérivé du type ; `None` si la pièce n'en a pas
    /// (libellé traduit par l'interface, ADR-011).
    pub name: Option<String>,
    pub media_type: String,
    /// Taille en octets (bornée à 4 Gio).
    pub size: u32,
    /// Faux si elle reste à télécharger.
    pub available: bool,
    /// Faux pour un type exécutable : enregistrement seulement.
    pub can_open: bool,
    /// Fichier d'agenda (type iCalendar ou nom en `.ics`) : peut proposer
    /// un ajout à l'agenda (`calendar_attachment`).
    pub calendar: bool,
}

/// Avis sur un corps non affiché (texte localisé par l'interface).
#[derive(Debug, Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum BodyNoticeDto {
    TooComplex,
    TooLong,
    NotAvailable,
}

impl From<norelly_render::RenderNotice> for BodyNoticeDto {
    fn from(n: norelly_render::RenderNotice) -> Self {
        match n {
            norelly_render::RenderNotice::TooComplex => Self::TooComplex,
            norelly_render::RenderNotice::TooLong => Self::TooLong,
            norelly_render::RenderNotice::NotAvailable => Self::NotAvailable,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum BodyModeDto {
    Html,
    Text,
    Empty,
}

/// Message ouvert : métadonnées du rendu (le document lui-même est servi
/// par `mailview://`).
#[derive(Debug, Clone, Serialize, Type)]
pub struct MessageViewDto {
    pub id: u32,
    pub mode: BodyModeDto,
    pub notice: Option<BodyNoticeDto>,
    pub has_html: bool,
    pub blocked_images: u32,
    pub attachments: Vec<AttachmentDto>,
}

/// Action demandée par l'interface (revalidée par le domaine).
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionDto {
    MarkSeen {
        value: bool,
    },
    MarkFlagged {
        value: bool,
    },
    /// Étiquette `keyword` (mot-clé) posée ou retirée.
    SetLabel {
        keyword: String,
        value: bool,
    },
    Move {
        mailbox: u32,
    },
    Delete,
    Archive,
}

/// Résultat d'une action : opérations enregistrées (annulables) et
/// nombre de messages concernés.
#[derive(Debug, Clone, Serialize, Type)]
pub struct ActionResultDto {
    pub ops: Vec<u32>,
    pub messages: u32,
}

/// Nom affiché d'une étiquette.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LabelNameDto {
    /// Étiquette de Thunderbird (`$label1` à `$label5`) : nom donné par
    /// les catalogues (`label_builtin_N`).
    Builtin { number: u8 },
    /// Nom décodé.
    Named { name: String },
    /// Mot-clé illisible, à afficher tel quel (texte échappé).
    Raw { keyword: String },
}

/// Couleurs d'une pastille, `#rrggbb` validées par le domaine : fond
/// choisi, texte blanc ou noir pour le contraste.
#[derive(Debug, Clone, Serialize, Type)]
pub struct LabelColorDto {
    pub background: String,
    pub text: String,
}

/// Étiquette d'un compte.
#[derive(Debug, Clone, Serialize, Type)]
pub struct LabelDto {
    /// Mot-clé IMAP : identifiant de l'étiquette.
    pub keyword: String,
    pub name: LabelNameDto,
    /// Couleur locale (`None` : pastille neutre).
    pub color: Option<LabelColorDto>,
}

/// Étiquette proposée par le menu « Étiqueter… ».
#[derive(Debug, Clone, Serialize, Type)]
pub struct LabelChoiceDto {
    pub label: LabelDto,
    /// Tous les messages visés la portent.
    pub checked: bool,
    /// Le serveur accepte de la poser (ou elle est cochée).
    pub allowed: bool,
}

/// Menu « Étiqueter… » d'une sélection (décidé par le domaine).
#[derive(Debug, Clone, Serialize, Type)]
pub struct LabelMenuDto {
    pub choices: Vec<LabelChoiceDto>,
    /// Une nouvelle étiquette peut être créée et posée.
    pub can_create: bool,
    /// L'action a un effet possible ; sinon elle est désactivée (le
    /// serveur refuse les étiquettes).
    pub available: bool,
    /// Comptes des conversations (une nouvelle étiquette est créée sur
    /// chacun).
    pub accounts: Vec<u32>,
}

impl From<&norelly_domain::labels::Label> for LabelDto {
    fn from(label: &norelly_domain::labels::Label) -> Self {
        use norelly_domain::labels::LabelDisplay;
        Self {
            keyword: label.keyword.as_str().to_owned(),
            name: match &label.display {
                LabelDisplay::Builtin(number) => LabelNameDto::Builtin { number: *number },
                LabelDisplay::Named(name) => LabelNameDto::Named { name: name.clone() },
                LabelDisplay::Raw(keyword) => LabelNameDto::Raw {
                    keyword: keyword.clone(),
                },
            },
            color: label.color.map(|c| LabelColorDto {
                background: c.to_hex(),
                text: c.text().color().to_hex(),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct ReadingPreferencesDto {
    pub prefer_plain_text: bool,
}

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn errors_are_codes_without_user_text() {
        let json = |e: &IpcError| serde_json::to_value(e).unwrap_or_default();
        assert_eq!(
            json(&IpcError::invalid(FieldDto::Address)),
            serde_json::json!({ "code": "invalid_input", "field": "address", "detail": null })
        );
        // Détail brut nettoyé et borné comme un texte de serveur.
        let e = IpcError::new(ErrorCodeDto::OpenFailed).with_detail("a\u{202E}b\r\nc");
        assert_eq!(e.detail.as_deref(), Some("a b  c"));
        assert_eq!(
            json(&IpcError::storage("disque plein")),
            serde_json::json!({ "code": "storage", "field": null, "detail": null })
        );
    }

    /// Délai du marquage comme lu obligatoire à l'enregistrement : un appel
    /// qui l'omet est refusé, il ne vaut pas « jamais ».
    #[test]
    fn settings_require_the_mark_seen_delay() {
        let mut value = serde_json::json!({
            "language": "system",
            "update_check": "enabled",
            "notifications": true,
            "notification_privacy": false,
            "attachment_threshold": 2_097_152,
            "mark_seen_delay_secs": null,
            "default_reminder_minutes": null,
        });
        let never: Result<SettingsDto, _> = serde_json::from_value(value.clone());
        assert_eq!(
            never
                .ok()
                .map(|s| (s.mark_seen_delay_secs, s.default_reminder_minutes)),
            Some((None, None))
        );
        // Rappel par défaut omis : refusé, il ne vaut pas « aucun ».
        let mut without_reminder = value.clone();
        if let Some(map) = without_reminder.as_object_mut() {
            map.remove("default_reminder_minutes");
        }
        assert!(serde_json::from_value::<SettingsDto>(without_reminder).is_err());
        if let Some(map) = value.as_object_mut() {
            map.remove("mark_seen_delay_secs");
        }
        assert!(serde_json::from_value::<SettingsDto>(value).is_err());
    }

    #[test]
    fn action_errors_are_projected_to_their_own_codes() {
        use norelly_application::actions::ActionFailure;
        use norelly_domain::actions::ActionError;
        let code = |e: ActionError| IpcError::from(ActionFailure::Invalid(e)).code;
        assert_eq!(code(ActionError::NoTrash), ErrorCodeDto::NoTrash);
        assert_eq!(code(ActionError::NoArchive), ErrorCodeDto::NoArchive);
        assert_eq!(code(ActionError::SameFolder), ErrorCodeDto::SameFolder);
        assert_eq!(
            code(ActionError::NotSelectable),
            ErrorCodeDto::FolderNotSelectable
        );
        assert_eq!(
            code(ActionError::TooManyTargets),
            ErrorCodeDto::TooManyMessages
        );
        assert_eq!(code(ActionError::QueueFull), ErrorCodeDto::PendingQueueFull);
        let e = IpcError::from(ActionFailure::Invalid(ActionError::UnknownFolder));
        assert_eq!(
            (e.code, e.field),
            (ErrorCodeDto::InvalidInput, Some(FieldDto::Mailbox))
        );
        assert_eq!(
            IpcError::from(ActionFailure::Store(norelly_domain::ports::StoreError(
                "x".into()
            )))
            .code,
            ErrorCodeDto::Storage
        );
    }

    #[test]
    fn unreachable_oauth_provider_is_not_reported_as_rejected_credentials() {
        let (kind, detail) = connection_failure_of(&ConnectionError::Authentication(
            AuthError::ProviderUnavailable {
                message: "erreur réseau : HTTP 503".into(),
            },
        ));
        assert_eq!(kind, FailureKindDto::Oauth);
        assert_eq!(detail.as_deref(), Some("erreur réseau : HTTP 503"));
    }

    #[test]
    fn unconfigured_provider_has_its_own_failure_kind() {
        let (kind, detail) = connection_failure_of(&ConnectionError::Authentication(
            AuthError::ProviderNotConfigured,
        ));
        assert_eq!(kind, FailureKindDto::OauthNotConfigured);
        assert_eq!(detail, None);
        let json = serde_json::to_value(oauth_failure(&TokenError::ProviderNotConfigured))
            .unwrap_or_default();
        assert_eq!(json["failure"], "oauth_not_configured");
    }

    #[test]
    fn unreadable_keyring_is_reported_as_a_keyring_failure() {
        let (kind, detail) = connection_failure_of(&ConnectionError::Authentication(
            AuthError::SecretStoreUnavailable {
                message: "trousseau verrouillé".into(),
            },
        ));
        assert_eq!(kind, FailureKindDto::SecretStore);
        assert_eq!(detail.as_deref(), Some("trousseau verrouillé"));
    }

    #[test]
    fn connection_failures_keep_only_raw_server_text() {
        let (kind, detail) =
            connection_failure_of(&ConnectionError::Authentication(AuthError::Rejected {
                message: "NO [AUTHENTICATIONFAILED]".into(),
            }));
        assert_eq!(kind, FailureKindDto::Authentication);
        assert_eq!(detail.as_deref(), Some("NO [AUTHENTICATIONFAILED]"));
        let (kind, detail) = connection_failure_of(&ConnectionError::StartTlsUnavailable);
        assert_eq!(kind, FailureKindDto::Security);
        assert_eq!(detail, None);
        let (kind, _) = connection_failure_of(&ConnectionError::Tls("handshake".into()));
        assert_eq!(kind, FailureKindDto::Security);
    }

    #[test]
    fn certificate_problem_reports_wrong_name_besides_the_issue() {
        use norelly_application::accounts::AddAccountOutcome;
        use norelly_application::test_connection::TestConnectionOutcome;
        use norelly_domain::security::{CertificateFingerprint, CertificateRejection};
        let problem = |name_mismatch: bool| {
            let rejection = CertificateRejection {
                host: norelly_domain::endpoint::Host::parse("imap.example.com")
                    .unwrap_or_else(|_| panic!("hôte")),
                fingerprint: CertificateFingerprint::from_bytes([0xAA; 32]),
                issue: CertificateIssue::UnknownIssuer,
                fingerprint_changed: false,
                name_mismatch,
            };
            let outcome = AddAccountOutcome::ConnectionFailed {
                protocol: Protocol::Imap,
                outcome: TestConnectionOutcome::Certificate(rejection),
                advice: None,
            };
            serde_json::to_value(AddAccountResultDto::from_outcome(&outcome)).unwrap_or_default()
        };
        let both = problem(true);
        assert_eq!(both["kind"], "certificate", "{both}");
        assert_eq!(both["problem"]["issue"], "unknown_issuer", "{both}");
        assert_eq!(both["problem"]["name_mismatch"], true, "{both}");
        assert_eq!(problem(false)["problem"]["name_mismatch"], false);
    }

    #[test]
    fn account_added_without_send_check_says_so() {
        use norelly_application::accounts::AddAccountOutcome;
        let id = norelly_domain::account::AccountId::new(1).unwrap_or_else(|_| panic!("id"));
        let account =
            norelly_test_support::contracts::sample_account("alice@example.com", false).with_id(id);
        let json = |o: &AddAccountOutcome| {
            serde_json::to_value(AddAccountResultDto::from_outcome(o)).unwrap_or_default()
        };
        let unchecked = json(&AddAccountOutcome::AddedSendUnchecked(account.clone()));
        assert_eq!(unchecked["kind"], "added", "{unchecked}");
        assert_eq!(unchecked["send_unchecked"], true, "{unchecked}");
        assert_eq!(
            json(&AddAccountOutcome::Added(account))["send_unchecked"],
            false
        );
    }

    #[test]
    fn unresponsive_server_is_not_reported_as_unreachable() {
        use norelly_application::accounts::AddAccountOutcome;
        let silent = ConnectionError::Timeout(norelly_domain::connection::TimeoutStage::Response);
        assert_eq!(
            connection_failure_of(&silent).0,
            FailureKindDto::Unresponsive
        );
        assert_eq!(
            connection_failure_of(&ConnectionError::Network("nom inconnu".into())).0,
            FailureKindDto::Network
        );
        let outcome = AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Imap,
            outcome: TestConnectionOutcome::Network(ConnectionError::Closed),
            advice: None,
        };
        let json =
            serde_json::to_value(AddAccountResultDto::from_outcome(&outcome)).unwrap_or_default();
        assert_eq!(json["failure"], "unresponsive", "{json}");
    }

    #[test]
    fn cuts_before_encryption_and_during_authentication_have_their_own_kinds() {
        use norelly_application::accounts::AddAccountOutcome;
        assert_eq!(
            connection_failure_of(&ConnectionError::ClosedBeforeEncryption),
            (FailureKindDto::ClosedBeforeEncryption, None)
        );
        assert_eq!(
            connection_failure_of(&ConnectionError::Authentication(AuthError::Interrupted)),
            (FailureKindDto::AuthenticationInterrupted, None)
        );
        let json = |outcome: TestConnectionOutcome| {
            let o = AddAccountOutcome::ConnectionFailed {
                protocol: Protocol::Smtp,
                outcome,
                advice: None,
            };
            serde_json::to_value(AddAccountResultDto::from_outcome(&o)).unwrap_or_default()
        };
        assert_eq!(
            json(TestConnectionOutcome::Network(
                ConnectionError::ClosedBeforeEncryption
            ))["failure"],
            "closed_before_encryption"
        );
        assert_eq!(
            json(TestConnectionOutcome::Authentication(
                AuthError::Interrupted
            ))["failure"],
            "authentication_interrupted"
        );
    }

    #[test]
    fn google_rejection_has_its_own_failure_kind() {
        use norelly_application::accounts::AddAccountOutcome;
        use norelly_domain::discovery::AuthenticationAdvice;
        let rejected = |advice| AddAccountOutcome::ConnectionFailed {
            protocol: Protocol::Smtp,
            outcome: TestConnectionOutcome::Authentication(AuthError::Rejected {
                message: "535-5.7.8 Username and Password not accepted".into(),
            }),
            advice,
        };
        let json = |o: &AddAccountOutcome| {
            serde_json::to_value(AddAccountResultDto::from_outcome(o)).unwrap_or_default()
        };
        assert_eq!(
            json(&rejected(Some(AuthenticationAdvice::GoogleAppPassword))),
            serde_json::json!({
                "kind": "failed",
                "protocol": "smtp",
                "failure": "google_app_password",
                "detail": "535-5.7.8 Username and Password not accepted",
            })
        );
        assert_eq!(json(&rejected(None))["failure"], "authentication");
        assert_eq!(
            json(&rejected(Some(
                AuthenticationAdvice::MicrosoftImapUnavailable
            )))["failure"],
            "microsoft_imap_unavailable"
        );
    }

    #[test]
    fn sign_in_with_another_account_has_its_own_failure_kind() {
        let json =
            serde_json::to_value(oauth_failure(&TokenError::WrongAccount)).unwrap_or_default();
        assert_eq!(
            json,
            serde_json::json!({
                "kind": "failed",
                "protocol": null,
                "failure": "oauth_wrong_account",
                "detail": null,
            })
        );
    }

    #[test]
    fn refused_offline_access_has_its_own_failure_kind() {
        let json = serde_json::to_value(oauth_failure(&TokenError::OfflineAccessRefused))
            .unwrap_or_default();
        assert_eq!(json["failure"], "oauth_offline_access");
        assert_eq!(json["detail"], serde_json::Value::Null);
    }

    #[test]
    fn refused_google_sign_in_has_its_own_failure_kind() {
        let json = serde_json::to_value(oauth_failure(&TokenError::GoogleSignInRefused))
            .unwrap_or_default();
        assert_eq!(json["failure"], "oauth_google_refused");
        assert_eq!(json["detail"], serde_json::Value::Null);
    }

    #[test]
    fn refused_mail_access_has_its_own_failure_kind() {
        let json =
            serde_json::to_value(oauth_failure(&TokenError::MailAccessRefused)).unwrap_or_default();
        assert_eq!(json["failure"], "oauth_mail_access");
        assert_eq!(json["detail"], serde_json::Value::Null);
    }

    #[test]
    fn google_provider_is_named_google() {
        assert_eq!(
            serde_json::to_value(OAuthProviderDto::from(OAuthProvider::Google)).unwrap_or_default(),
            "google"
        );
    }
}

#[cfg(test)]
mod reading_tests {
    use super::*;

    #[test]
    fn dates_and_ids_are_bounded() {
        assert_eq!(date_dto(1_700_000_000), 1_700_000_000);
        assert_eq!(date_dto(-5), 0);
        assert_eq!(date_dto(i64::MAX), u32::MAX);
        assert_eq!(date_from_dto(1_700_000_000), 1_700_000_000);
        assert!(id32(-1).is_err());
        assert!(id32(i64::from(u32::MAX) + 1).is_err());
    }

    #[test]
    fn a_correspondent_without_the_book_hides_a_name_imitating_an_address() {
        use norelly_domain::mailbox::Correspondent;
        let dto = CorrespondentDto::from(&Correspondent::new(
            "service@banque.fr",
            "pirate@exemple.net",
        ));
        assert_eq!(
            (dto.name.as_str(), dto.address.as_str(), dto.contact),
            ("", "pirate@exemple.net", None)
        );
        let dto = CorrespondentDto::from(&Correspondent::new("Bob", "bob@example.com"));
        assert_eq!(dto.name, "Bob");
        assert!(!dto.show_address);
    }

    #[test]
    fn a_correspondent_named_with_a_textual_at_has_no_name_to_prefill() {
        // Le nom repris par « Ajouter au carnet » est celui de ce DTO.
        use norelly_domain::mailbox::Correspondent;
        use norelly_domain::sender::SenderNames;
        let header = Correspondent::new("support(at)banque.fr", "pirate@exemple.net");
        assert_eq!(CorrespondentDto::from(&header).name, "");
        assert_eq!(
            CorrespondentDto::named(&SenderNames::default(), &header).name,
            ""
        );
    }

    #[test]
    fn the_sender_carries_its_authentication_and_the_contact_badge() {
        use norelly_domain::contacts::{ContactDraft, ContactId, ContactInput, EmailInput};
        use norelly_domain::mailbox::Correspondent;
        use norelly_domain::sender::SenderNames;
        use norelly_domain::sender_auth::SenderAuth;
        let alice = ContactDraft::new(ContactInput {
            display_name: "Alice Martin".into(),
            emails: vec![EmailInput {
                address: "alice@example.com".into(),
                ..EmailInput::default()
            }],
            ..ContactInput::default()
        })
        .unwrap_or_else(|e| panic!("{e}"))
        .with_id(ContactId::new(7).unwrap_or_else(|| panic!("id")));
        let names = SenderNames::new(vec![alice]);
        let header = Correspondent::new("", "alice@example.com");
        let pass = CorrespondentDto::sender(&names, &header, SenderAuth::Pass);
        assert_eq!(
            (pass.auth, pass.contact_badge, pass.contact),
            (SenderAuthDto::Pass, true, Some(7))
        );
        let fail = CorrespondentDto::sender(&names, &header, SenderAuth::Fail);
        assert_eq!(
            (fail.auth, fail.contact_badge, fail.name.as_str()),
            (SenderAuthDto::Fail, false, "Alice Martin")
        );
        let unknown = CorrespondentDto::sender(&names, &header, SenderAuth::Unknown);
        assert_eq!(
            (unknown.auth, unknown.contact_badge),
            (SenderAuthDto::Unknown, false)
        );
        // Destinataire : aucun verdict, aucune pastille.
        let to = CorrespondentDto::named(&names, &header);
        assert_eq!((to.auth, to.contact_badge), (SenderAuthDto::Unknown, false));
        let json = serde_json::to_value(&fail).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(json["auth"], "fail");
    }

    #[test]
    fn a_correspondent_named_like_a_domain_shows_its_address_too() {
        use norelly_domain::mailbox::Correspondent;
        use norelly_domain::sender::SenderNames;
        let header = Correspondent::new("Banque.fr", "pirate@exemple.net");
        let dto = CorrespondentDto::named(&SenderNames::default(), &header);
        assert_eq!(
            (dto.name.as_str(), dto.address.as_str(), dto.show_address),
            ("Banque.fr", "pirate@exemple.net", true)
        );
        assert!(CorrespondentDto::from(&header).show_address);
    }
}

/// Genre d'une étiquette connue (règle du domaine) : l'interface affiche
/// sa traduction à la place du texte enregistré.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ContactLabelKindDto {
    Work,
    Home,
    Mobile,
    Fax,
    Pager,
    Main,
    Other,
}

impl From<norelly_domain::contact_labels::ContactLabelKind> for ContactLabelKindDto {
    fn from(kind: norelly_domain::contact_labels::ContactLabelKind) -> Self {
        use norelly_domain::contact_labels::ContactLabelKind as K;
        match kind {
            K::Work => Self::Work,
            K::Home => Self::Home,
            K::Mobile => Self::Mobile,
            K::Fax => Self::Fax,
            K::Pager => Self::Pager,
            K::Main => Self::Main,
            K::Other => Self::Other,
        }
    }
}

impl ContactLabelKindDto {
    /// Genre de l'étiquette `label`, s'il est connu.
    #[must_use]
    pub fn of(label: &str) -> Option<Self> {
        norelly_domain::contact_labels::ContactLabelKind::of(label).map(Self::from)
    }
}

/// Adresse d'une fiche contact (saisie, ou fiche relue).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactEmailDto {
    pub address: String,
    pub label: String,
    /// Genre de l'étiquette, sur une fiche relue ; ignoré en saisie.
    #[specta(optional)]
    pub label_kind: Option<ContactLabelKindDto>,
    pub preferred: bool,
}

/// Téléphone d'une fiche contact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactPhoneDto {
    pub number: String,
    pub label: String,
    /// Genre de l'étiquette, sur une fiche relue ; ignoré en saisie.
    #[specta(optional)]
    pub label_kind: Option<ContactLabelKindDto>,
}

/// Adresse postale d'une fiche contact. Élément vide : absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactPostalAddressDto {
    /// Rue, lignes séparées par `\n`.
    pub street: String,
    pub locality: String,
    pub region: String,
    pub postal_code: String,
    pub country: String,
    pub label: String,
    /// Genre de l'étiquette, sur une fiche relue ; ignoré en saisie.
    #[specta(optional)]
    pub label_kind: Option<ContactLabelKindDto>,
}

/// Site web d'une fiche contact : sur une fiche relue, adresse `http` ou
/// `https` acceptée par le domaine, ouverte par `open_external`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactWebsiteDto {
    pub url: String,
    pub label: String,
    /// Genre de l'étiquette, sur une fiche relue ; ignoré en saisie.
    #[specta(optional)]
    pub label_kind: Option<ContactLabelKindDto>,
}

/// Champs d'une fiche contact : saisie envoyée par l'interface (revalidée
/// par le domaine) ou fiche relue (formulaire pré-rempli). Champ vide :
/// absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactFieldsDto {
    pub display_name: String,
    pub given_name: String,
    pub family_name: String,
    pub nickname: String,
    pub organization: String,
    /// Titre ou fonction.
    pub title: String,
    pub notes: String,
    /// Anniversaire : `1985-04-12`, ou `--04-12` sans année ; vide :
    /// absent.
    pub birthday: String,
    pub emails: Vec<ContactEmailDto>,
    pub phones: Vec<ContactPhoneDto>,
    pub postal_addresses: Vec<ContactPostalAddressDto>,
    pub websites: Vec<ContactWebsiteDto>,
    pub favorite: bool,
}

/// Fiche contact enregistrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactDto {
    pub id: u32,
    /// Nom à afficher (règle du domaine).
    pub name: String,
    pub fields: ContactFieldsDto,
    /// Le contact a une photo, servie par `contact-photo://localhost/<id>`.
    pub photo: bool,
}

/// Ligne de la liste des contacts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactItemDto {
    pub id: u32,
    pub name: String,
    /// Adresse préférée.
    pub address: String,
    pub organization: Option<String>,
    pub favorite: bool,
}

/// Position dans la liste des contacts (rendue telle quelle).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactCursorDto {
    pub sort_key: String,
    pub id: u32,
}

/// Une page de contacts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactPageDto {
    pub items: Vec<ContactItemDto>,
    pub next: Option<ContactCursorDto>,
}

/// Champs d'une liste de diffusion : saisie envoyée par l'interface
/// (revalidée par le domaine) ou liste relue. Description vide : absente.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactListFieldsDto {
    pub name: String,
    pub description: String,
    /// Contacts membres, dans l'ordre de la liste.
    pub members: Vec<u32>,
    /// Membres envoyés en copie cachée.
    pub bcc: bool,
}

/// Liste de diffusion ouverte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactListDto {
    pub id: u32,
    pub fields: ContactListFieldsDto,
    /// Fiches des membres (nom, adresse préférée), dans l'ordre.
    pub members: Vec<ContactItemDto>,
}

/// Ligne de la liste des listes de diffusion (et suggestion de liste).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactListItemDto {
    pub id: u32,
    pub name: String,
    /// Nombre de membres.
    pub members: u32,
    pub bcc: bool,
}

/// Position dans la liste des listes (rendue telle quelle).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContactListCursorDto {
    pub sort_key: String,
    pub id: u32,
}

/// Une page de listes de diffusion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactListPageDto {
    pub items: Vec<ContactListItemDto>,
    pub next: Option<ContactListCursorDto>,
}

/// Champ de destinataires d'un message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RecipientFieldDto {
    To,
    Cc,
    Bcc,
}

/// Liste dépliée en destinataires (noms et adresses lus par le domaine).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ExpandedListDto {
    pub recipients: Vec<RecipientDto>,
    /// Champ où les ranger, décidé par le domaine : la copie cachée pour
    /// une liste « en Cci », quel que soit le champ de saisie.
    pub field: RecipientFieldDto,
}

/// Format reconnu d'un fichier de contacts importé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ContactImportFormatDto {
    Vcard,
    GoogleCsv,
    OutlookCsv,
    ThunderbirdCsv,
    Ldif,
}

/// Que faire d'une fiche déjà dans le carnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DuplicatePolicyDto {
    /// L'ignorer.
    Skip,
    /// Compléter le contact existant sans rien écraser.
    Complete,
}

/// Raison du rejet d'une fiche importée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ImportRejectReasonDto {
    /// Fiche illisible (encodage, champ démesuré).
    Unreadable,
    /// Liste de diffusion sans nom.
    ListNoName,
    /// Liste de diffusion de plus de membres qu'un envoi ne permet (seule,
    /// ou réunie à une liste du même nom du fichier).
    ListTooManyMembers,
    /// Liste de diffusion dont le nom imite une adresse.
    ListNameLooksLikeAddress,
    /// Fiche sans adresse électronique.
    NoAddress,
    /// Adresse électronique invalide.
    InvalidAddress,
    /// Champ trop long.
    TooLong,
    /// Champ avec un caractère interdit.
    InvalidField,
    /// Trop d'adresses ou de téléphones.
    TooManyValues,
}

/// Fiche rejetée par l'import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportRejectionDto {
    /// Rang de la fiche dans le fichier, à partir de 1.
    pub card: u32,
    /// Nom ou adresse de la fiche (texte du fichier, nettoyé et borné).
    pub hint: String,
    pub reason: ImportRejectReasonDto,
}

/// Bilan d'un import selon une politique de doublons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct ImportCountsDto {
    /// Contacts créés.
    pub create: u32,
    /// Contacts existants complétés.
    pub complete: u32,
    /// Fiches et listes en double laissées de côté.
    pub duplicates: u32,
    /// Listes créées.
    pub lists: u32,
    /// Membres de listes ni dans le fichier ni dans le carnet, laissés de
    /// côté.
    pub missing_members: u32,
}

/// Aperçu d'un import : à confirmer par `apply_contact_import(token, …)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactImportPreviewDto {
    pub token: u32,
    /// Nom du fichier choisi.
    pub file_name: String,
    pub format: ContactImportFormatDto,
    /// Fiches lues dans le fichier.
    pub cards: u32,
    /// Bilan si les doublons sont ignorés.
    pub skip: ImportCountsDto,
    /// Bilan si les contacts existants sont complétés.
    pub complete: ImportCountsDto,
    /// Fiches dont un nom imitant une adresse sera retiré.
    pub renamed: u32,
    /// Nombre total de fiches rejetées.
    pub rejected_total: u32,
    /// Les premières fiches rejetées (au plus 100).
    pub rejected: Vec<ImportRejectionDto>,
}

/// Bilan d'un import écrit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct ContactImportOutcomeDto {
    pub created: u32,
    pub completed: u32,
    pub lists_created: u32,
}

/// Contacts à exporter.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContactExportSelectionDto {
    /// Tout le carnet.
    All,
    /// Les contacts cochés.
    Contacts { ids: Vec<u32> },
}

/// Format d'un export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ContactExportFormatDto {
    Vcard4,
    Vcard3,
    GoogleCsv,
    Ldif,
}

/// Ce qui rapproche les contacts d'un groupe de doublons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateReasonDto {
    SameName,
    SamePhone,
    /// Adresses Gmail qui mènent à la même boîte (points et
    /// `googlemail.com` ignorés).
    SameGmailAddress,
}

/// Fiche d'un groupe de doublons : les seuls champs affichés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct DuplicateCardDto {
    pub id: u32,
    /// Nom à afficher (règle du domaine).
    pub name: String,
    pub emails: Vec<ContactEmailDto>,
    pub phones: Vec<String>,
    /// Vide : absente.
    pub organization: String,
}

/// Groupe de doublons : la fiche proposée à garder d'abord.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactDuplicateGroupDto {
    pub contacts: Vec<DuplicateCardDto>,
    pub reasons: Vec<DuplicateReasonDto>,
    /// Groupe plus grand que ce qu'une fusion peut réunir : seules les
    /// fiches les plus complètes sont présentées.
    pub truncated: bool,
    /// La première fiche est proposée d'office comme fiche gardée ; sinon
    /// l'utilisateur la choisit (groupe rapproché sans le nom).
    pub suggest_keep: bool,
}

/// Ce que garderait la fiche après une fusion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactMergePreviewDto {
    /// Nom affiché (règle du domaine).
    pub name: String,
    pub preferred_address: String,
}

/// Bilan d'un export écrit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContactExportOutcomeDto {
    /// Contacts écrits.
    pub exported: u32,
    /// Nom du fichier écrit.
    pub file_name: String,
}

/// Bilan de l'export d'un agenda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarExportOutcomeDto {
    /// Événements écrits (principaux et occurrences modifiées).
    pub events: u32,
    /// Nom du fichier écrit.
    pub file_name: String,
}

/// Carnet d'adresses proposé par un serveur CardDAV.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CardDavBookDto {
    /// Adresse du carnet, rendue telle quelle pour le relier.
    pub url: String,
    /// Nom donné par le serveur (nettoyé ; vide s'il n'en donne pas).
    pub name: String,
}

/// Compte CardDAV relié (sans mot de passe).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CardDavAccountDto {
    pub server: String,
    pub username: String,
    pub book_url: String,
    pub book_name: String,
}

/// Bilan d'une synchronisation du carnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct CardDavReportDto {
    /// Fiches créées, modifiées ou supprimées dans Norelly.
    pub pulled: u32,
    /// Fiches créées, modifiées ou supprimées sur le serveur.
    pub pushed: u32,
    /// Fiches laissées de côté (sans adresse, en double, ou remises à la
    /// prochaine fois).
    pub skipped: u32,
    /// Parmi `skipped`, les nouvelles fiches du serveur qu'un carnet plein
    /// n'a pas pu recevoir.
    pub book_full: u32,
}

/// Raison de l'échec de la dernière synchronisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CardDavFailureDto {
    Unauthorized,
    Network,
    Certificate,
    NotFound,
    TooLarge,
    Server,
    Storage,
    Keyring,
}

/// Dernière synchronisation du carnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct CardDavSyncDto {
    /// Date (secondes Unix).
    pub at: u32,
    /// Bilan, si elle a réussi.
    pub report: Option<CardDavReportDto>,
    /// Raison, si elle a échoué.
    pub failure: Option<CardDavFailureDto>,
}

/// État de la synchronisation CardDAV.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CardDavStatusDto {
    pub account: Option<CardDavAccountDto>,
    pub last_sync: Option<CardDavSyncDto>,
    /// Une synchronisation est en cours.
    pub syncing: bool,
}

// ---------------------------------------------------------------------------
// Agenda (ADR-018)
// ---------------------------------------------------------------------------

/// Propriétaire d'un agenda ; reçu de l'interface, le compte est
/// revalidé (il doit exister).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CalendarOwnerDto {
    /// « Sur cet ordinateur » : hors compte.
    ThisComputer,
    /// Un compte mail.
    Account { account: u32 },
}

/// Agenda de la liste des agendas.
#[derive(Debug, Clone, Serialize, Type)]
pub struct CalendarDto {
    pub id: u32,
    pub name: String,
    /// Couleur de l'agenda (validée par le domaine) et texte lisible
    /// dessus.
    pub color: LabelColorDto,
    /// Affiché (ses événements sont lus) ou masqué.
    pub visible: bool,
    /// Agenda principal de son propriétaire, créé d'office.
    pub primary: bool,
    pub owner: CalendarOwnerDto,
    /// Lecture seule, décidée en Rust : agenda abonné par lien, ou agenda
    /// en ligne sans droit d'écriture. Ni destination d'un événement créé,
    /// déplacé ou importé, ni modifiable ; ses événements s'ouvrent en
    /// consultation.
    pub read_only: bool,
    /// Abonnement d'un agenda publié par lien (lecture seule) ; absent
    /// pour un autre agenda.
    #[specta(optional)]
    pub subscription: Option<CalendarSubscriptionDto>,
}

/// Possibilité de partager un agenda : proposée, ou la raison qui
/// l'empêche (expliquée à la place de l'action).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSharingStateDto {
    Available,
    /// Agenda qui n'est pas en ligne.
    NotOnline,
    /// Agenda partagé avec l'utilisateur, ou en lecture seule.
    NotOwner,
    /// Serveur qui ne permet pas le partage.
    NotSupported,
    /// Serveur injoignable pour le moment.
    Unknown,
}

/// Possibilité de partager un agenda de la liste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarSharingDto {
    pub calendar_id: u32,
    pub state: CalendarSharingStateDto,
}

/// Droit donné à une personne invitée à un agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShareAccessDto {
    Read,
    ReadWrite,
}

/// Réponse d'une personne invitée à un agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShareStatusDto {
    Accepted,
    Pending,
    Declined,
    /// Adresse inconnue du serveur.
    Invalid,
}

/// Personne qui a accès à un agenda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ShareeDto {
    /// Désignation du serveur, renvoyée pour retirer le partage.
    pub id: String,
    /// Adresse mail, si la personne est désignée par elle.
    pub address: Option<String>,
    /// Nom donné par le serveur ; vide s'il n'en donne pas.
    pub name: String,
    pub access: ShareAccessDto,
    pub status: ShareStatusDto,
}

/// Personnes qui ont accès à un agenda, relues sur le serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarSharesDto {
    pub sharees: Vec<ShareeDto>,
    /// Personnes que le serveur liste mais qui ne sont pas présentées.
    pub omitted: u32,
}

/// Invitation reçue à un agenda partagé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ShareInvitationDto {
    /// Compte qui a reçu l'invitation.
    pub account_id: u32,
    /// Identifiant de l'invitation, renvoyé pour y répondre.
    pub uid: String,
    /// Nom de l'agenda ; vide s'il n'en a pas.
    pub calendar_name: String,
    /// Nom du propriétaire ; vide s'il n'en a pas.
    pub owner_name: String,
    pub owner_address: Option<String>,
    /// Nom que Rust donnera à l'agenda accepté si ni le serveur ni
    /// l'invitation ne le nomment (l'invitant, nom suivi de l'adresse,
    /// raccourci au besoin) ; à montrer à la place de `calendar_name` vide.
    pub fallback_name: String,
    pub access: ShareAccessDto,
}

/// Effet d'une réponse à une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShareReplyOutcomeDto {
    Declined,
    /// Agenda ajouté au compte (`calendar_id`).
    Linked,
    /// Acceptée ; l'agenda sera proposé en reliant de nouveau l'agenda en
    /// ligne du compte.
    AcceptedNotLinked,
}

/// Réponse à une invitation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ShareReplyDto {
    pub outcome: ShareReplyOutcomeDto,
    pub calendar_id: Option<u32>,
}

/// Cause du dernier échec du rafraîchissement d'un agenda abonné.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CalendarFeedFailureDto {
    Unreachable,
    Timeout,
    Certificate,
    NotFound,
    Unauthorized,
    Server,
    TooLarge,
    Redirect,
    NotIcalendar,
    TooManyEvents,
    /// Le lien n'est plus lisible dans le trousseau du système.
    LinkUnavailable,
}

/// Abonnement d'un agenda publié par lien. L'adresse complète du flux
/// n'est jamais renvoyée : elle porte souvent un jeton d'accès.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarSubscriptionDto {
    /// Hôte du flux (et son port s'il n'est pas 443).
    pub host: String,
    /// Dernier rafraîchissement réussi, heure UTC `AAAA-MM-JJTHH:MM:SS` ;
    /// absent avant le premier.
    pub last_success: Option<String>,
    /// Cause du dernier échec ; absente après un succès.
    pub failure: Option<CalendarFeedFailureDto>,
}

/// Agendas abonnés mis à jour en arrière-plan (rafraîchissement
/// périodique) : la liste des agendas et la période affichée sont à
/// relire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct CalendarSubscriptionEventDto {
    pub calendars: Vec<u32>,
}

/// Proposition pour relier l'agenda en ligne d'un compte : adresse du
/// serveur et identifiant déduits du compte, modifiables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct OnlineCalendarProposalDto {
    pub server: String,
    pub username: String,
    /// Le compte se connecte par son fournisseur (OAuth) : il n'a pas de
    /// mot de passe de courrier à reprendre.
    pub oauth: bool,
}

/// Agenda proposé par le serveur.
#[derive(Debug, Clone, Serialize, Type)]
pub struct OnlineCalendarChoiceDto {
    /// Adresse de l'agenda, rendue telle quelle pour le relier.
    pub url: String,
    /// Nom donné par le serveur (nettoyé ; vide s'il n'en donne pas).
    pub name: String,
    pub color: Option<LabelColorDto>,
    /// Modifiable ici ; sinon relié en lecture seule.
    pub writable: bool,
    /// Agenda par défaut du serveur, relié à l'agenda principal du compte.
    pub default: bool,
}

/// Étape de la recherche des agendas en ligne : agendas trouvés, ou hôte
/// qui demande le mot de passe et ne le recevra qu'une fois confirmé
/// (`confirm_online_calendar_host`).
#[derive(Debug, Clone, Serialize, Type)]
pub struct OnlineCalendarSearchDto {
    /// Hôte à confirmer avant de lui envoyer le mot de passe (nom, suivi du
    /// port s'il n'est pas 443) ; `calendars` est alors vide.
    pub confirm_host: Option<String>,
    /// Identifiant opaque de cette étape, à rendre avec la réponse de
    /// l'utilisateur (`confirm_online_calendar_host`,
    /// `skip_online_calendar_host`) : une réponse à une autre étape est
    /// refusée sans effet.
    pub confirm_step: Option<String>,
    pub calendars: Vec<OnlineCalendarChoiceDto>,
    /// Listes de tâches proposées (collections qui acceptent les tâches ;
    /// une collection mixte figure aussi dans `calendars`).
    pub task_lists: Vec<OnlineCalendarChoiceDto>,
}

/// Bilan d'une synchronisation de l'agenda en ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct OnlineCalendarReportDto {
    /// Événements créés, modifiés ou supprimés dans Norelly.
    pub pulled: u32,
    /// Événements créés, modifiés ou supprimés sur le serveur.
    pub pushed: u32,
    /// Événements laissés de côté ou remis à la prochaine fois.
    pub skipped: u32,
}

/// Raison de l'échec de la dernière synchronisation de l'agenda en ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OnlineCalendarFailureDto {
    Unauthorized,
    Network,
    Certificate,
    NotFound,
    TooLarge,
    Server,
    Storage,
    Keyring,
}

/// Dernière synchronisation de l'agenda en ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct OnlineCalendarSyncDto {
    /// Date (secondes Unix).
    pub at: u32,
    pub report: Option<OnlineCalendarReportDto>,
    pub failure: Option<OnlineCalendarFailureDto>,
}

/// Agenda en ligne relié d'un compte (sans mot de passe).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct OnlineCalendarLinkDto {
    pub server: String,
    pub username: String,
    /// Agendas reliés (identifiants des agendas de Norelly).
    pub calendars: Vec<u32>,
    /// Parmi eux, ceux en lecture seule.
    pub read_only: Vec<u32>,
    /// Listes de tâches reliées (identifiants des listes de Norelly).
    pub task_lists: Vec<u32>,
    /// Parmi elles, celles en lecture seule.
    pub read_only_task_lists: Vec<u32>,
}

/// État de l'agenda en ligne d'un compte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct OnlineCalendarStatusDto {
    pub account: u32,
    /// Absent : aucun agenda en ligne relié.
    pub link: Option<OnlineCalendarLinkDto>,
    pub last_sync: Option<OnlineCalendarSyncDto>,
    /// Une synchronisation, une liaison ou une déliaison est en cours.
    pub syncing: bool,
}

/// Agenda en ligne d'un compte synchronisé en arrière-plan : la liste des
/// agendas, la période affichée et l'état du compte sont à relire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct OnlineCalendarEventDto {
    pub account: u32,
}

/// Bilan d'un import d'agenda : objets (événements et séries) ajoutés,
/// mis à jour, ignorés (déjà présents, plus anciens, ou en double dans le
/// fichier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct CalendarImportCountsDto {
    pub added: u32,
    pub updated: u32,
    pub ignored: u32,
}

/// Bilan d'un import dans un agenda existant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarImportTargetDto {
    pub calendar: u32,
    pub counts: CalendarImportCountsDto,
    /// Titres (texte brut, à afficher échappé) de quelques objets de
    /// l'agenda que l'import modifierait, au plus
    /// `MAX_UPDATED_TITLES`.
    pub updated_titles: Vec<String>,
}

/// Aperçu d'un import d'agenda : à confirmer par
/// `apply_calendar_import(token, …)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarImportPreviewDto {
    pub token: u32,
    /// Nom du fichier (ou de la pièce jointe) importé.
    pub file_name: String,
    /// Objets lus (événements et séries).
    pub events: u32,
    /// Événements illisibles écartés à la lecture.
    pub invalid: u32,
    /// Bilan dans un nouvel agenda.
    pub new_calendar: CalendarImportCountsDto,
    /// Bilan dans chaque agenda existant, dans l'ordre de la liste.
    pub calendars: Vec<CalendarImportTargetDto>,
    /// Tâches du fichier ; absent s'il n'en porte aucune.
    pub tasks: Option<TaskImportPreviewDto>,
}

/// Bilan d'un import de tâches dans une liste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskImportTargetDto {
    pub list: u32,
    /// Nom de la liste (texte brut, affiché échappé).
    pub name: String,
    /// Liste par défaut (« Mes tâches »), proposée d'office.
    pub is_default: bool,
    pub counts: CalendarImportCountsDto,
}

/// Tâches d'un fichier importé : à confirmer avec ses événements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskImportPreviewDto {
    /// Tâches lues.
    pub tasks: u32,
    /// Tâches illisibles écartées à la lecture.
    pub invalid: u32,
    /// Bilan dans chaque liste, la liste par défaut d'abord.
    pub lists: Vec<TaskImportTargetDto>,
}

/// Agenda où importer ; revalidé par le domaine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CalendarImportDestinationDto {
    /// Un agenda existant.
    Existing { calendar: u32 },
    /// Un nouvel agenda : propriétaire, nom et couleur `#rrggbb`.
    New {
        owner: CalendarOwnerDto,
        name: String,
        color: String,
    },
}

/// Bilan d'un import d'agenda écrit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct CalendarImportOutcomeDto {
    /// Agenda de destination (créé s'il était nouveau) ; absent pour un
    /// fichier sans événement.
    pub calendar: Option<u32>,
    pub counts: CalendarImportCountsDto,
    /// Liste de destination des tâches et leur bilan ; absents pour un
    /// fichier sans tâche.
    pub task_list: Option<u32>,
    pub tasks: Option<CalendarImportCountsDto>,
}

/// Liste de tâches exportée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskListExportOutcomeDto {
    /// Tâches écrites.
    pub tasks: u32,
    /// Nom du fichier écrit.
    pub file_name: String,
}

/// Noms des agendas principaux, dans la langue de l'utilisateur
/// (ADR-011) ; revalidés par le domaine.
#[derive(Debug, Clone, Deserialize, Type)]
pub struct PrimaryCalendarNamesDto {
    /// « Sur cet ordinateur ».
    pub this_computer: String,
    /// Agenda principal d'un compte.
    pub account: String,
}

/// Date civile (sans fuseau), revalidée par le domaine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CivilDateDto {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// Début d'une occurrence dans sa série (`RECURRENCE-ID`), sous la forme
/// du début de la série : la clé d'une exception. Dates `AAAA-MM-JJ`,
/// heures `AAAA-MM-JJTHH:MM:SS`. Renvoyée telle quelle pour désigner
/// l'occurrence, et revalidée par le domaine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventTimeDto {
    /// Journée entière.
    Date { date: String },
    /// Heure flottante (même heure murale partout).
    Floating { local: String },
    /// Heure UTC.
    Utc { utc: String },
    /// Heure murale d'un fuseau IANA.
    Zoned { local: String, zone: String },
}

/// Occurrence d'un événement sur la période. Début et fin sont des
/// heures murales du fuseau demandé (`AAAA-MM-JJTHH:MM:SS`, fin exclue) ;
/// pour une journée entière, minuit du premier jour et minuit du
/// lendemain du dernier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarOccurrenceDto {
    pub calendar: u32,
    pub uid: String,
    /// `None` : événement qui ne se répète pas.
    pub recurrence_id: Option<EventTimeDto>,
    /// Texte brut, affiché échappé.
    pub title: String,
    pub location: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    /// D'autres occurrences de la série sur la période ont été écartées
    /// par la borne du domaine.
    pub truncated: bool,
    /// Invitation reçue à laquelle l'utilisateur n'a pas encore répondu :
    /// affichée « en attente » (hachurée).
    pub pending: bool,
}

/// Objet d'agenda impossible à développer (fuseau inconnu, série
/// refusée) : sans occurrence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarObjectRefDto {
    pub calendar: u32,
    pub uid: String,
    pub title: String,
}

/// Tâche à échéance placée dans l'agenda (jamais copiée en événement) :
/// la tâche et sa liste, son titre (texte brut, affiché échappé), son
/// échéance en heure murale du fuseau de l'utilisateur
/// (`AAAA-MM-JJTHH:MM:SS`, minuit pour une échéance en date seule, qui
/// paraît sur la journée) et si elle est faite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarTaskDto {
    pub id: u32,
    pub list: u32,
    pub title: String,
    pub due: String,
    pub all_day: bool,
    pub done: bool,
}

/// Méthode iTIP d'une invitation reçue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ItipMethodDto {
    Publish,
    Request,
    Reply,
    Add,
    Cancel,
    Refresh,
    Counter,
    DeclineCounter,
}

/// Réponse d'un participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PartStatDto {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
    Delegated,
}

/// Rôle d'un participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AttendeeRoleDto {
    Chair,
    Required,
    Optional,
    NonParticipant,
}

/// Statut d'un événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EventStatusDto {
    Tentative,
    Confirmed,
    Cancelled,
}

/// Confiance dans l'organisateur d'une invitation, décidée en Rust
/// d'après l'expéditeur authentifié du message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OrganizerCheckDto {
    /// L'expéditeur est l'organisateur, attesté par le serveur.
    Authenticated,
    /// L'expéditeur est l'organisateur, sans attestation.
    Unverified,
    /// L'expéditeur n'est pas l'organisateur annoncé : à signaler.
    Mismatch,
    /// Expéditeur falsifié selon le serveur : à signaler.
    Forged,
}

/// Organisateur ou participant d'une invitation (texte brut, affiché
/// échappé).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ParticipantDto {
    pub name: String,
    pub address: String,
    pub role: AttendeeRoleDto,
    pub partstat: PartStatDto,
    /// C'est l'utilisateur (adresse du compte).
    pub is_self: bool,
}

/// Événement de l'agenda en conflit avec une invitation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct InvitationConflictDto {
    pub calendar: u32,
    pub uid: String,
    pub title: String,
    /// Heures murales dans le fuseau de l'utilisateur.
    pub start: String,
    pub end: String,
}

/// Fichier d'agenda joint à un mail (billet, réservation, programme) :
/// ce qu'il propose d'ajouter à l'agenda. Textes bruts, affichés échappés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarAttachmentDto {
    /// Événements proposés (une série compte pour un).
    pub events: u32,
    /// L'événement, s'il n'y en a qu'un.
    pub event: Option<AttachedEventDto>,
}

/// Événement d'un fichier d'agenda joint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AttachedEventDto {
    pub title: String,
    pub location: String,
    /// Début : date (`AAAA-MM-JJ`) d'une journée entière, sinon heure
    /// murale dans le fuseau de l'utilisateur (`AAAA-MM-JJTHH:MM:SS`) ;
    /// `None` si elle n'a pu être calculée.
    pub start: Option<String>,
    pub all_day: bool,
    pub recurring: bool,
}

/// Carte d'une invitation reçue, en tête du message qui la porte. Textes
/// bruts, affichés échappés ; heures murales dans le fuseau de
/// l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct InvitationDto {
    pub method: ItipMethodDto,
    pub uid: String,
    pub title: String,
    pub location: String,
    /// Début et fin de la première occurrence ; `None` si elle n'a pu être
    /// calculée (fuseau inconnu, série refusée).
    pub start: Option<String>,
    pub end: Option<String>,
    pub all_day: bool,
    /// L'événement se répète.
    pub recurring: bool,
    pub status: Option<EventStatusDto>,
    pub organizer: Option<ParticipantDto>,
    pub attendees: Vec<ParticipantDto>,
    pub organizer_check: OrganizerCheckDto,
    /// Réponse de l'utilisateur ; `None` s'il ne figure pas parmi les
    /// participants.
    pub own: Option<PartStatDto>,
    /// L'événement dans l'agenda du compte, s'il y est.
    pub in_calendar: Option<CalendarEventRefDto>,
    /// Il y est en attente de réponse.
    pub pending: bool,
    pub conflicts: Vec<InvitationConflictDto>,
    /// L'utilisateur peut y répondre (Accepter, Peut-être, Refuser) :
    /// décidé en Rust (`respondable`).
    pub respondable: bool,
    /// Il pourrait y répondre, mais l'invitation est plus récente que
    /// l'agenda sans y avoir été appliquée : réponses indisponibles, la
    /// carte l'explique (décidé en Rust, `responses_withheld`).
    pub responses_withheld: bool,
    /// Adresse à qui partirait la réponse (l'organisateur de
    /// l'événement), montrée près des boutons de réponse.
    pub reply_to: Option<String>,
    /// « Prévenir l'organisateur » proposé coché : faux pour une
    /// invitation douteuse (décidé en Rust, `notify_by_default`).
    pub notify_by_default: bool,
    /// Commentaire envoyé avec la dernière réponse ; vide sans
    /// commentaire.
    pub response_comment: String,
    /// L'invitation au regard de l'agenda : version, changements, action
    /// proposée (décidés en Rust).
    pub review: InvitationReviewDto,
    /// Proposition d'un autre horaire reçue par l'organisateur (méthode
    /// `counter`, participant connu de la réunion) ; l'horaire proposé est
    /// `start`, `end`.
    pub counter: Option<CounterDto>,
    /// Dernier autre horaire proposé par l'utilisateur à l'organisateur.
    pub sent_counter: Option<SentCounterDto>,
}

/// L'invitation comparée à l'agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InvitationStandingDto {
    /// L'événement n'est pas dans l'agenda.
    Absent,
    /// L'agenda montre cette version.
    Current,
    /// Plus récente que l'agenda, pas appliquée (ne vient pas de
    /// l'organisateur connu de l'événement).
    NotApplied,
    /// L'agenda montre une version plus récente.
    Outdated,
}

/// Action proposée sur la carte d'une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InvitationProposalDto {
    Nothing,
    /// « Ajouter à l'agenda » (`add_invitation_to_calendar`).
    AddToCalendar,
    /// « Retirer de l'agenda » (`remove_cancelled_event`).
    RemoveFromCalendar,
}

/// Ce qui a changé depuis la version précédente d'une invitation, avec
/// la valeur précédente (texte brut, affiché échappé).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InvitationChangeDto {
    Title {
        previous: String,
    },
    /// Horaire précédent, heures murales dans le fuseau de l'utilisateur
    /// (`None` : illisible) ; fin absente pour une occurrence comparée à
    /// sa série.
    Time {
        previous_start: Option<String>,
        previous_end: Option<String>,
        all_day: bool,
    },
    Repeat,
    Location {
        previous: String,
    },
    Description,
    Conference {
        previous: String,
    },
}

/// Lecture d'une invitation au regard de l'agenda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct InvitationReviewDto {
    pub standing: InvitationStandingDto,
    pub proposal: InvitationProposalDto,
    /// Mise à jour d'une invitation dont une version précédente est
    /// connue.
    pub is_update: bool,
    pub changes: Vec<InvitationChangeDto>,
}

/// Où en est une proposition d'horaire reçue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CounterStateDto {
    /// À accepter ou à refuser.
    Pending,
    Accepted,
    Declined,
    /// La réunion a changé depuis la proposition.
    Outdated,
    /// Proposition sur une réunion qui se répète : affichée seulement.
    Unsupported,
}

/// Proposition d'un autre horaire, vérifiée en Rust (participant connu,
/// réunion organisée par le compte). Texte brut, affiché échappé ;
/// heures murales dans le fuseau de l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CounterDto {
    /// Le participant qui propose.
    pub proposer: ParticipantDto,
    /// L'expéditeur est attesté par le serveur du compte.
    pub authenticated: bool,
    /// Horaire actuel de la réunion ; `None` s'il n'a pu être calculé.
    pub current_start: Option<String>,
    pub current_end: Option<String>,
    /// Mot du participant ; vide s'il n'y en a pas.
    pub comment: String,
    pub state: CounterStateDto,
}

/// Réponse à une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InvitationResponseDto {
    Accept,
    /// Peut-être.
    Tentative,
    Decline,
}

/// Message de réponse à l'organisateur : sujet et texte écrits par
/// l'interface dans la langue de l'utilisateur (ADR-011), commentaire
/// facultatif saisi ; revalidés par le domaine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct InvitationReplyDto {
    pub subject: String,
    pub text: String,
    pub comment: String,
}

/// Autre horaire proposé par l'utilisateur, tel que le dialogue le
/// présente, et son refus éventuel par l'organisateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SentCounterDto {
    pub times: EventTimesDto,
    pub declined: bool,
}

/// Autre horaire proposé pour une invitation reçue : horaire saisi,
/// commentaire facultatif, sujet et texte lisible du message (écrits par
/// l'interface dans la langue de l'utilisateur), revalidés par le
/// domaine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct CounterProposalDto {
    pub times: EventTimesInputDto,
    pub comment: String,
    pub subject: String,
    pub text: String,
}

/// Occurrences d'une période des agendas affichés, par début, puis fin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarPeriodDto {
    pub occurrences: Vec<CalendarOccurrenceDto>,
    pub failed: Vec<CalendarObjectRefDto>,
}

/// Une page du planning : prochaines occurrences des agendas affichés,
/// dans l'ordre, et le curseur de la page suivante (`None` : planning
/// fini). Le curseur est rendu tel quel et revalidé par le domaine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarPlanningDto {
    pub occurrences: Vec<CalendarOccurrenceDto>,
    pub failed: Vec<CalendarObjectRefDto>,
    pub next: Option<String>,
}

/// Heure murale saisie (sans fuseau), revalidée par le domaine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CivilDateTimeDto {
    pub date: CivilDateDto,
    pub hour: u8,
    pub minute: u8,
}

/// Début et fin saisis d'un événement : jours compris d'une journée
/// entière, ou heures murales chacune dans son fuseau IANA.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventTimesInputDto {
    AllDay {
        first: CivilDateDto,
        last: CivilDateDto,
    },
    Timed {
        start: CivilDateTimeDto,
        start_zone: String,
        end: CivilDateTimeDto,
        end_zone: String,
    },
}

/// Début et fin d'un événement tels que le dialogue les présente : jours
/// compris (`AAAA-MM-JJ`) d'une journée entière, ou heures murales
/// (`AAAA-MM-JJTHH:MM:SS`) chacune dans son fuseau IANA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventTimesDto {
    AllDay {
        first: String,
        last: String,
    },
    Timed {
        start: String,
        start_zone: String,
        end: String,
        end_zone: String,
    },
}

/// Voie d'envoi des invitations d'une réunion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InvitationRouteDto {
    /// Par mail, depuis le compte qui organise.
    Mail,
    /// Par le serveur de l'agenda en ligne, à l'enregistrement.
    Server,
}

/// Disponibilité pendant un événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TransparencyDto {
    /// Occupé.
    Busy,
    /// Libre : n'occupe pas le créneau.
    Free,
}

/// Événement saisi dans le dialogue (ou la création rapide), revalidé par
/// le domaine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct EventDraftDto {
    pub title: String,
    pub times: EventTimesInputDto,
    pub location: String,
    pub description: String,
    /// Lien de visioconférence (`http` ou `https`), vide sinon.
    pub conference: String,
    pub transparency: TransparencyDto,
    /// Mail d'où l'événement est créé (pris à la création seulement).
    pub mail: Option<MailLinkDto>,
    pub repeat: RepeatInputDto,
    /// Rappels affichés ; remplacent ceux de l'événement modifié.
    pub reminders: Vec<ReminderDto>,
}

/// Lien d'un événement vers son mail d'origine : le compte et le
/// `Message-ID` (sans chevrons), revalidés par le domaine. Jamais une
/// adresse : il ne sert qu'à rouvrir le mail dans Norelly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MailLinkDto {
    pub account: u32,
    pub message_id: String,
}

/// Préremplissage du dialogue d'un événement créé depuis un mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct EventFromMailDto {
    /// Sujet sans ses préfixes de réponse ou de transfert.
    pub title: String,
    /// Début du texte cité, précédé de l'attribution reçue.
    pub description: String,
    /// Absent si le mail n'a pas de `Message-ID`.
    pub mail: Option<MailLinkDto>,
}

/// Préremplissage de la fiche d'une tâche créée depuis un mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskFromMailDto {
    /// Sujet sans ses préfixes de réponse ou de transfert.
    pub title: String,
    /// Attribution reçue (expéditeur, date), suivie du début du texte cité.
    pub notes: String,
    /// Absent si le mail n'a pas de `Message-ID`.
    pub mail: Option<MailLinkDto>,
}

/// Un événement, pour sa fiche et le dialogue. Textes bruts, affichés
/// échappés ; liens ouverts par `open_external`, qui les revalide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarEventDto {
    pub calendar: u32,
    pub uid: String,
    pub title: String,
    pub times: EventTimesDto,
    pub location: String,
    pub description: String,
    pub conference: String,
    /// Adresse de l'événement (`URL`), vide sinon.
    pub url: String,
    pub transparency: TransparencyDto,
    /// Mail d'où l'événement a été créé (lien « Ouvrir le mail
    /// d'origine »).
    pub mail: Option<MailLinkDto>,
    /// Rappels affichés de l'événement.
    pub reminders: Vec<ReminderDto>,
    /// Se modifie et se supprime (événement, série). Sinon (occurrence
    /// modifiée reçue sans sa série), lecture seule.
    pub editable: bool,
    /// Clé de l'occurrence présentée (lue par `get_calendar_occurrence`) ;
    /// `None` : l'événement, ou toute la série.
    pub occurrence: Option<EventTimeDto>,
    pub repeat: RepeatDto,
    /// Organisateur d'une réunion ; `None` : événement personnel.
    pub organizer: Option<RecipientDto>,
    /// Compte de l'utilisateur qui organise la réunion (adresse de
    /// l'organisateur) ; `None` : organisée par quelqu'un d'autre, ou
    /// événement personnel.
    pub organizer_account: Option<u32>,
    /// Participants d'une réunion, avec leur réponse.
    pub attendees: Vec<AttendeeDto>,
}

/// Réponse d'un participant à une invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AttendeeResponseDto {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
    Delegated,
}

/// Participant d'une réunion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AttendeeDto {
    /// Nom affiché ; vide : l'adresse seule.
    pub name: String,
    pub address: String,
    pub response: AttendeeResponseDto,
}

/// Réunion saisie dans le dialogue d'un événement : le compte qui
/// organise et envoie les invitations, les invités (revalidés par le
/// domaine), et l'invitation écrite par l'interface dans la langue de
/// l'utilisateur (ADR-011) : sujet et texte lisible par les clients qui
/// ne comprennent pas les invitations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MeetingDto {
    pub account: u32,
    /// Invités ; vide : l'événement n'est plus une réunion.
    pub attendees: Vec<RecipientDto>,
    pub subject: String,
    pub text: String,
}

/// Prévenir les participants d'une réunion modifiée ou supprimée par son
/// organisateur : sujets et textes lisibles des messages, écrits par
/// l'interface dans la langue de l'utilisateur (ADR-011), revalidés par
/// le domaine (`ItipMail::new`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AttendeeNoticeDto {
    /// Mise à jour (`REQUEST`).
    pub update_subject: String,
    pub update_text: String,
    /// Annulation (`CANCEL`).
    pub cancel_subject: String,
    pub cancel_text: String,
}

/// Événement désigné par son agenda et son `UID`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CalendarEventRefDto {
    pub calendar: u32,
    pub uid: String,
}

/// Fréquence d'une répétition simple.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RepeatFrequencyDto {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// Fréquence d'une règle personnalisée (`FREQ`), présentée au mieux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RuleFrequencyDto {
    Secondly,
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// Jour de la semaine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum WeekdayDto {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// Fin d'une répétition : jamais, à une date comprise (dans le fuseau du
/// début), après un nombre de fois.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepeatEndDto {
    Never,
    OnDate { date: CivilDateDto },
    After { count: u32 },
}

/// Répétition simple : toutes les `interval` périodes, les jours
/// `weekdays` d'une semaine (vide : le jour du début), jusqu'à `end`.
/// Revalidée par le domaine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SimpleRepeatDto {
    pub frequency: RepeatFrequencyDto,
    pub interval: u32,
    pub weekdays: Vec<WeekdayDto>,
    pub end: RepeatEndDto,
}

/// Répétition d'un événement lu : aucune, simple, ou personnalisée (règle
/// que le choix simple ne sait pas dire, présentée au mieux et gardée
/// telle quelle).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepeatDto {
    Never,
    Simple {
        repeat: SimpleRepeatDto,
    },
    Custom {
        /// `None` : des dates ajoutées seulement, sans règle.
        frequency: Option<RuleFrequencyDto>,
        interval: u32,
        end: RepeatEndDto,
    },
}

/// Répétition saisie : aucune, simple, ou celle de l'événement modifié
/// gardée telle quelle (aucune pour un nouvel événement).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepeatInputDto {
    Never,
    Simple { repeat: SimpleRepeatDto },
    Keep,
}

/// Portée d'une modification ou d'une suppression dans une série.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EditScopeDto {
    /// Cet événement.
    This,
    /// Celui-ci et les suivants.
    Following,
    /// Tous les événements.
    All,
}

/// Occurrence d'une série désignée par sa clé (`recurrence_id` d'une
/// occurrence lue), et la portée choisie.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct OccurrenceScopeDto {
    pub occurrence: EventTimeDto,
    pub scope: EditScopeDto,
}

/// Rappel d'un événement, revalidé par le domaine (au plus quatre
/// semaines avant ou après).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReminderDto {
    /// Décalage en secondes du début, ou de la fin si `from_end` :
    /// négatif avant, positif après.
    Relative { seconds: i32, from_end: bool },
    /// Instant fixé, heure UTC `AAAA-MM-JJTHH:MM:SS`.
    Absolute { utc: String },
}

/// Un rappel dû, à présenter : l'occurrence (agenda, `UID`, début) et
/// le titre de son événement (texte brut, affiché échappé) ; ou, pour une
/// tâche, la tâche (`task`, `calendar` valant alors 0), son `UID`, son
/// échéance et son titre. Un identifiant vaut 0 quand il ne s'applique
/// pas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReminderAlertDto {
    pub calendar: u32,
    /// Tâche dont l'échéance porte le rappel ; 0 pour un événement.
    pub task: u32,
    pub uid: String,
    /// Début de l'occurrence, heure UTC `AAAA-MM-JJTHH:MM:SS` : la clé du
    /// rappel, rendue telle quelle pour le reporter ou l'ignorer.
    pub occurrence: String,
    /// Début de l'occurrence, heure murale du fuseau de l'utilisateur
    /// (`AAAA-MM-JJTHH:MM:SS`).
    pub start: String,
    pub all_day: bool,
    pub title: String,
}

/// Rappels présentés, les plus récents d'abord, et ceux comptés sans
/// être listés (au-delà de la borne du domaine).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReminderListDto {
    pub reminders: Vec<ReminderAlertDto>,
    pub omitted: u32,
}

/// Une notification de rappels, décidée par le domaine : un rappel seul,
/// ou plusieurs regroupés (le premier et leur nombre). L'interface n'en
/// compose que le texte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReminderNotificationDto {
    Single { reminder: ReminderAlertDto },
    Group { first: ReminderAlertDto, count: u32 },
}

/// Rappels arrivés à échéance pendant que Norelly tourne (nouveaux, ou
/// fin d'un report) : les notifications à afficher, regroupées par le
/// domaine au-delà de quelques-unes ; l'interface les affiche et met sa
/// liste à jour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct ReminderEventDto {
    pub notifications: Vec<ReminderNotificationDto>,
}

/// Disponibilités demandées pour une réunion : jours examinés à partir de
/// `first` dans le fuseau `zone`, durée en minutes, compte qui organise,
/// participants, `UID` de la réunion modifiée. Tout est revalidé par le
/// domaine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct AvailabilityRequestDto {
    pub first: CivilDateDto,
    pub days: u32,
    pub zone: String,
    pub minutes: u32,
    pub account: Option<u32>,
    pub attendees: Vec<String>,
    pub exclude: Option<String>,
}

/// Période, en heures locales (`AAAA-MM-JJTHH:MM:SS`) du fuseau demandé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TimeSlotDto {
    pub start: String,
    pub end: String,
}

/// Disponibilités d'un participant : ses périodes occupées, ou `None`
/// quand elles sont inconnues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AttendeeAvailabilityDto {
    pub address: String,
    pub busy: Option<Vec<TimeSlotDto>>,
}

/// D'où viennent les disponibilités des participants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AvailabilitySourceDto {
    NoAttendee,
    NotLinked,
    NotSupported,
    Unavailable,
    Server,
}

/// Disponibilités d'une réunion et créneaux proposés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AvailabilityDto {
    pub own: Vec<TimeSlotDto>,
    pub own_incomplete: bool,
    pub attendees: Vec<AttendeeAvailabilityDto>,
    pub source: AvailabilitySourceDto,
    pub free: Vec<TimeSlotDto>,
    pub suggestions: Vec<TimeSlotDto>,
}

/// Liste de tâches, avec ses nombres de tâches à faire et faites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskListDto {
    pub id: u32,
    /// Texte brut, affiché échappé.
    pub name: String,
    /// « Mes tâches » : renommable, jamais supprimée.
    pub default: bool,
    pub open: u32,
    pub done: u32,
    /// Reliée à une liste du serveur en lecture seule : ses tâches se
    /// lisent sans se créer, se modifier, se cocher ni se supprimer ici.
    pub read_only: bool,
}

/// Échéance d'une tâche : un jour, ou un jour et une heure murale du
/// fuseau de l'utilisateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TaskDueDto {
    Day { date: CivilDateDto },
    At { at: CivilDateTimeDto },
}

/// Une tâche. Textes bruts, affichés échappés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskDto {
    pub id: u32,
    pub list: u32,
    pub title: String,
    /// Notes complètes pour une tâche lue seule (`get_task`, ou rendue
    /// par une écriture) ; dans une page (`list_tasks`, `view_tasks`),
    /// leur début seulement.
    pub notes: String,
    /// Les notes sont plus longues que `notes` (page) : la fiche les
    /// relit par `get_task` avant de les montrer ou de les enregistrer.
    pub notes_truncated: bool,
    pub due: Option<TaskDueDto>,
    pub done: bool,
    /// Mail d'où la tâche a été créée (lien « Ouvrir le mail d'origine »).
    pub mail: Option<MailLinkDto>,
    /// Rappels : décalage de l'échéance (`from_end`) ou instant fixé.
    pub reminders: Vec<ReminderDto>,
    /// Répétition, appliquée à l'échéance : une tâche cochée avance à
    /// l'échéance suivante.
    pub repeat: RepeatDto,
    /// Niveau de priorité ; absent : aucune priorité.
    pub priority: Option<TaskPriorityDto>,
    /// « En cours ».
    pub in_process: bool,
}

/// Niveau de priorité d'une tâche (la valeur reçue d'un serveur est
/// gardée tant que le niveau ne change pas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TaskPriorityDto {
    High,
    Normal,
    Low,
}

/// Filtre de la vue Tâches : à faire, aujourd'hui, en retard, terminées,
/// toutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TaskFilterDto {
    Open,
    Today,
    Overdue,
    Done,
    All,
}

/// Tri de la vue Tâches : ordre d'ajout, échéance, priorité.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TaskOrderDto {
    Added,
    Due,
    Priority,
}

/// Page de tâches du premier niveau filtrée et triée ; `next` : curseur
/// opaque à repasser comme `after` pour la page suivante, absent à la
/// fin. `subtasks` : les sous-tâches de celles qui en ont, comme
/// [`TaskPageDto`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskViewPageDto {
    pub tasks: Vec<TaskDto>,
    pub next: Option<String>,
    pub subtasks: Vec<SubtaskGroupDto>,
}

/// Saisie d'une tâche, revalidée par le domaine. `reminders` absent : la
/// saisie ne les propose pas, ceux de la tâche modifiée restent ; un
/// décalage se rapporte à l'échéance.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
pub struct TaskDraftDto {
    pub title: String,
    pub notes: String,
    pub due: Option<TaskDueDto>,
    /// Mail d'où la tâche est créée ; lu à la création seulement.
    pub mail: Option<MailLinkDto>,
    /// Rappels saisis ; absent : ceux de la tâche sont gardés, liste vide :
    /// retirés.
    pub reminders: Option<Vec<ReminderDto>>,
    /// Répétition saisie ; `Keep` garde celle de la tâche modifiée.
    pub repeat: RepeatInputDto,
}

/// Page de tâches du premier niveau ; `next` : identifiant à repasser
/// comme `after` pour la page suivante, absent à la fin. `subtasks` : les
/// sous-tâches de celles qui en ont, à plat (un seul niveau affiché).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TaskPageDto {
    pub tasks: Vec<TaskDto>,
    pub next: Option<u32>,
    pub subtasks: Vec<SubtaskGroupDto>,
}

/// Sous-tâches d'une tâche de la page, par ordre d'ajout, et son
/// avancement : `done` faites sur `total` (« 2 sur 5 »), sur toutes.
/// `items` n'en porte que les premières (borne du domaine) ; `hidden` :
/// nombre des autres, non envoyées (« + 3 autres »).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SubtaskGroupDto {
    pub parent: u32,
    pub done: u32,
    pub total: u32,
    pub items: Vec<SubtaskDto>,
    pub hidden: u32,
}

/// Une sous-tâche ; `below` : sous-tâches qu'elle emporte si elle est
/// supprimée (niveaux plus profonds reçus, affichés à plat).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SubtaskDto {
    pub task: TaskDto,
    pub below: u32,
}
