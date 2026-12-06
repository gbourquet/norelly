// Accès au contrat IPC généré (bindings.ts) : les erreurs deviennent des
// exceptions `IpcFailure`. Aucune logique de sécurité ici : le Rust
// revalide tout.

import { Channel } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  commands,
  events,
  type AccountDto_Serialize,
  type AddOAuthAccountInput_Deserialize,
  type OAuthProviderDto,
  type OAuthSignInStepDto,
  type ConversationCursorDto,
  type ConversationDto_Serialize,
  type ConversationMessageDto_Serialize,
  type ConversationPageDto_Serialize,
  type FolderDto,
  type MessageViewDto,
  type ReadingPreferencesDto,
  type ScopeDto,
  type SyncEventDto,
  type AddAccountInput_Deserialize,
  type ChangeServersInput,
  type AddAccountResultDto_Serialize,
  type DiscoveryDto_Serialize,
  type DiscoverySourceDto,
  type IpcError,
  type ActionDto,
  type ActionResultDto,
  type ComposeEventDto,
  type ComposeKindDto,
  type DraftAttachmentDto,
  type DraftDto_Serialize,
  type OutboxItemDto,
  type RecipientDto,
  type RecipientSuggestionDto_Serialize,
  type SavedDraftDto,
  type SearchHitDto_Serialize,
  type SearchPageDto_Serialize,
  type SearchScopeDto,
  type SiteLanguageDto,
  type SitePageDto,
  type SettingsDto_Serialize,
  type DraftsDto,
  type UpdateEventDto,
  type UpdateStatusDto_Serialize,
  type ContactCursorDto,
  type ContactDto,
  type ContactDuplicateGroupDto,
  type ContactMergePreviewDto,
  type ContactImportOutcomeDto,
  type ContactImportPreviewDto,
  type ContactExportFormatDto,
  type ContactExportOutcomeDto,
  type CalendarExportOutcomeDto,
  type ContactExportSelectionDto,
  type DuplicatePolicyDto,
  type ContactFieldsDto,
  type ContactPageDto_Serialize,
  type ContactListCursorDto,
  type ContactListDto_Serialize,
  type ContactListFieldsDto,
  type ContactListItemDto,
  type ContactListPageDto_Serialize,
  type ExpandedListDto,
  type RecipientFieldDto,
  type CorrespondentDto_Serialize,
  type SecretsBackendDto,
  type LabelDto_Serialize,
  type LabelMenuDto_Serialize,
  type CardDavBookDto,
  type CardDavReportDto,
  type CardDavStatusDto_Serialize,
  type CalendarDto,
  type CalendarImportCountsDto,
  type CalendarImportDestinationDto,
  type CalendarImportOutcomeDto_Serialize,
  type CalendarImportPreviewDto_Serialize,
  type CalendarOwnerDto,
  type CalendarPeriodDto_Serialize,
  type CalendarPlanningDto_Serialize,
  type CivilDateDto,
  type CivilDateTimeDto,
  type TaskListDto,
  type TaskImportPreviewDto,
  type TaskImportTargetDto,
  type TaskListExportOutcomeDto,
  type TaskDto_Serialize,
  type TaskDueDto,
  type TaskDraftDto_Deserialize,
  type TaskPageDto_Serialize,
  type SubtaskDto_Serialize,
  type SubtaskGroupDto_Serialize,
  type TaskFilterDto,
  type TaskOrderDto,
  type TaskPriorityDto,
  type TaskViewPageDto_Serialize,
  type PrimaryCalendarNamesDto,
  type CalendarEventDto_Serialize,
  type CalendarEventRefDto,
  type EventDraftDto,
  type MeetingDto,
  type AttendeeNoticeDto,
  type AttendeeDto,
  type AttendeeResponseDto,
  type EventFromMailDto,
  type TaskFromMailDto,
  type InvitationDto_Serialize,
  type InvitationReplyDto,
  type InvitationResponseDto,
  type CounterProposalDto,
  type EventTimesInputDto,
  type MailLinkDto,
  type EditScopeDto,
  type EventTimeDto,
  type RepeatDto_Serialize,
  type RepeatEndDto,
  type RepeatFrequencyDto,
  type RepeatInputDto,
  type RuleFrequencyDto,
  type SimpleRepeatDto,
  type WeekdayDto,
  type ReminderDto,
  type ReminderAlertDto,
  type CalendarTaskDto,
  type ReminderListDto,
  type ReminderEventDto,
  type ReminderNotificationDto,
  type CalendarAttachmentDto,
  type CalendarFeedFailureDto,
  type CalendarSubscriptionDto,
  type CalendarSubscriptionEventDto,
  type OnlineCalendarChoiceDto_Serialize,
  type OnlineCalendarEventDto,
  type OnlineCalendarFailureDto,
  type OnlineCalendarProposalDto,
  type OnlineCalendarReportDto,
  type OnlineCalendarSearchDto_Serialize,
  type OnlineCalendarStatusDto_Serialize,
  type AvailabilityDto_Serialize,
  type AvailabilityRequestDto_Deserialize,
  type AvailabilitySourceDto,
  type TimeSlotDto,
  type CalendarSharesDto_Serialize,
  type CalendarSharingDto,
  type CalendarSharingStateDto,
  type ShareAccessDto,
  type ShareInvitationDto_Serialize,
  type ShareReplyDto_Serialize,
  type ShareStatusDto,
  type ShareeDto_Serialize,
  type InvitationRouteDto,
} from "./bindings";
import { IpcFailure } from "../errors";

export type {
  CardDavBookDto,
  ChangeServersInput,
  CardDavFailureDto,
  CardDavReportDto,
  OAuthProviderDto,
  OAuthSignInStepDto,
  ContactExportFormatDto,
  ContactExportOutcomeDto,
  ContactExportSelectionDto,
  ContactImportFormatDto,
  ContactImportOutcomeDto,
  ContactImportPreviewDto,
  DuplicatePolicyDto,
  ImportRejectReasonDto,
  SecretsBackendDto,
  ContactListCursorDto,
  ContactListFieldsDto,
  ContactListItemDto,
  ExpandedListDto,
  ContactCursorDto,
  ContactDto,
  ContactDuplicateGroupDto,
  ContactMergePreviewDto,
  DuplicateCardDto,
  DuplicateReasonDto,
  ContactEmailDto,
  ContactLabelKindDto,
  ContactFieldsDto,
  ContactPhoneDto,
  ContactPostalAddressDto,
  ContactWebsiteDto,
  ComposeEventDto,
  ComposeKindDto,
  DraftAttachmentDto,
  OutboxItemDto,
  OutboxStateDto,
  RecipientDto,
  SavedDraftDto,
  SendFailureDto,
  ActionDto,
  ActionResultDto,
  AttachmentDto,
  BodyModeDto,
  ConversationCursorDto,
  FolderDto,
  MessageViewDto,
  ReadingPreferencesDto,
  ScopeDto,
  SyncEventDto,
  CertificateProblemDto,
  DiscoveredServerDto,
  DiscoverySourceDto,
  EndpointDto,
  ErrorCodeDto,
  FailureKindDto,
  FieldDto,
  SecurityDto,
  ServerDto,
  SearchScopeDto,
  SiteLanguageDto,
  SitePageDto,
  SegmentDto,
  DraftSummaryDto,
  DraftsDto,
  RemoteDraftDto,
  LanguageDto,
  UpdateCheckDto,
  UpdateEventDto,
  InvitationRouteDto,
} from "./bindings";
export type AddAccountInput = AddAccountInput_Deserialize;
export type AddOAuthAccountInput = AddOAuthAccountInput_Deserialize;
export type AccountDto = AccountDto_Serialize;
/** Paramètres : délai du marquage comme lu toujours présent (`null` :
 * jamais), ce qui convient aussi à l'enregistrement. */
export type SettingsDto = SettingsDto_Serialize;
export type AddAccountResult = AddAccountResultDto_Serialize;
export type Discovery = DiscoveryDto_Serialize;
export type ConversationPage = ConversationPageDto_Serialize;
export type ContactPage = ContactPageDto_Serialize;
export type ContactItem = ContactPage["items"][number];
/** Liste de diffusion ouverte : champs et fiches des membres. */
export type ContactList = ContactListDto_Serialize;
export type ContactListPage = ContactListPageDto_Serialize;
export type ConversationDto = ConversationDto_Serialize;
/** Étiquette d'un compte : mot-clé, nom (Thunderbird, décodé, ou mot-clé
 * illisible), couleurs validées par Rust. */
export type LabelDto = LabelDto_Serialize;
/** Menu « Étiqueter… » d'une sélection, décidé par Rust. */
export type LabelMenu = LabelMenuDto_Serialize;
export type LabelChoice = LabelMenu["choices"][number];
/** Correspondant affiché : `contact`, la fiche du carnet qui porte
 * l'adresse. */
export type CorrespondentDto = CorrespondentDto_Serialize;
export type ConversationMessage = ConversationMessageDto_Serialize;
/** Destinataire proposé pendant la saisie : `contact`, la fiche du carnet
 * qui porte l'adresse ; absent : adresse déjà utilisée dans le courrier. */
export type RecipientSuggestion = RecipientSuggestionDto_Serialize;
export type SearchHit = SearchHitDto_Serialize;
export type SearchPage = SearchPageDto_Serialize;
/** Brouillon échangé avec l'éditeur (même forme dans les deux sens). */
export type Draft = DraftDto_Serialize;
/** Compte CardDAV relié et dernière synchronisation du carnet. */
export type CardDavStatus = CardDavStatusDto_Serialize;
export type {
  CalendarDto,
  CalendarImportCountsDto,
  CalendarImportDestinationDto,
  CalendarOwnerDto,
  CivilDateDto,
  PrimaryCalendarNamesDto,
};
export type { CalendarExportOutcomeDto };
/** Aperçu d'un import : événements, et tâches si le fichier en porte. */
export type CalendarImportPreviewDto = CalendarImportPreviewDto_Serialize;
/** Bilan d'un import écrit : agenda et liste de tâches, s'il y a lieu. */
export type CalendarImportOutcomeDto = CalendarImportOutcomeDto_Serialize;
export type { CalendarSharingDto, CalendarSharingStateDto, ShareAccessDto, ShareStatusDto };
/** Personnes qui ont accès à un agenda (textes bruts, affichés
 * échappés). */
export type CalendarSharesDto = CalendarSharesDto_Serialize;
export type ShareeDto = ShareeDto_Serialize;
/** Invitation reçue à un agenda partagé (textes bruts, affichés
 * échappés). */
export type ShareInvitationDto = ShareInvitationDto_Serialize;
export type ShareReplyDto = ShareReplyDto_Serialize;
export type CalendarPeriod = CalendarPeriodDto_Serialize;
export type CalendarOccurrence = CalendarPeriod["occurrences"][number];
export type CalendarPlanning = CalendarPlanningDto_Serialize;
export type { EventFromMailDto, MailLinkDto, TaskFromMailDto };
export type { CalendarAttachmentDto };
/** Carte d'une invitation reçue (textes bruts, affichés échappés). */
export type Invitation = InvitationDto_Serialize;
export type InvitationParticipant = Invitation["attendees"][number];
export type { CounterProposalDto, EventTimesInputDto };
export type CalendarEventDto = CalendarEventDto_Serialize;
export type RepeatDto = RepeatDto_Serialize;
export type { CalendarEventRefDto, EventDraftDto };
export type { AttendeeDto, AttendeeResponseDto, AttendeeNoticeDto, MeetingDto };
export type {
  EditScopeDto,
  EventTimeDto,
  RepeatEndDto,
  RepeatFrequencyDto,
  RepeatInputDto,
  RuleFrequencyDto,
  SimpleRepeatDto,
  WeekdayDto,
};
export type {
  CalendarTaskDto,
  ReminderDto,
  ReminderAlertDto,
  ReminderListDto,
  ReminderEventDto,
  ReminderNotificationDto,
};
export type { CalendarFeedFailureDto, CalendarSubscriptionDto, CalendarSubscriptionEventDto };
export type {
  OnlineCalendarEventDto,
  OnlineCalendarFailureDto,
  OnlineCalendarProposalDto,
  OnlineCalendarReportDto,
};
/** Agenda trouvé sur le serveur, proposé à la liaison. */
export type OnlineCalendarChoiceDto = OnlineCalendarChoiceDto_Serialize;
/** Étape de la recherche des agendas : hôte à confirmer, ou agendas trouvés. */
export type OnlineCalendarSearchDto = OnlineCalendarSearchDto_Serialize;
/** Agenda en ligne d'un compte : liaison et dernière synchronisation. */
export type OnlineCalendarStatus = OnlineCalendarStatusDto_Serialize;
export type { AvailabilitySourceDto, TimeSlotDto };
/** Disponibilités d'une réunion et créneaux proposés. */
export type AvailabilityDto = AvailabilityDto_Serialize;
/** Disponibilités demandées (revalidées par Rust). */
export type AvailabilityRequestDto = AvailabilityRequestDto_Deserialize;

export type { CivilDateTimeDto, TaskListDto, TaskDueDto };
export type { TaskImportPreviewDto, TaskImportTargetDto, TaskListExportOutcomeDto };
/** Une tâche (textes bruts, affichés échappés). */
export type TaskDto = TaskDto_Serialize;
/** Saisie d'une tâche (revalidée par Rust). */
export type TaskDraftDto = TaskDraftDto_Deserialize;
/** Page de tâches ; `next` : identifiant à repasser pour la suite. */
export type TaskPageDto = TaskPageDto_Serialize;
/** Sous-tâches d'une tâche de la page et son avancement. */
export type SubtaskGroupDto = SubtaskGroupDto_Serialize;
/** Une sous-tâche ; `below` : sous-tâches qu'elle emporte si elle est
 * supprimée. */
export type SubtaskDto = SubtaskDto_Serialize;
export type { TaskFilterDto, TaskOrderDto, TaskPriorityDto };
/** Page filtrée et triée ; `next` : curseur opaque à repasser pour la
 * suite. */
export type TaskViewPageDto = TaskViewPageDto_Serialize;

export { IpcFailure } from "../errors";

type Result<T> = { status: "ok"; data: T } | { status: "error"; error: IpcError };

async function unwrap<T>(pending: Promise<Result<T>>): Promise<T> {
  const result = await pending;
  if (result.status === "error") {
    const { code, field, detail } = result.error;
    throw new IpcFailure(code, field ?? null, detail ?? null);
  }
  return result.data;
}

export const api = {
  listAccounts: (): Promise<AccountDto[]> => unwrap(commands.listAccounts()),

  discoverSettings: (
    address: string,
    onProgress: (source: DiscoverySourceDto) => void,
  ): Promise<Discovery> => {
    const channel = new Channel<DiscoverySourceDto>();
    channel.onmessage = onProgress;
    return unwrap(commands.discoverSettings(address, channel));
  },

  addAccount: (input: AddAccountInput): Promise<AddAccountResult> =>
    unwrap(commands.addAccount(input)),

  /** Nom d'affichage saisi pour un compte, vérifié par Rust (mêmes règles
   * que l'ajout) ; refusé : `IpcFailure`. */
  checkDisplayName: (name: string): Promise<null> => unwrap(commands.checkDisplayName(name)),

  /** Fournisseur OAuth de l'adresse (décidé par Rust), `null` sinon. */
  oauthProviderFor: (address: string): Promise<OAuthProviderDto | null> =>
    commands.oauthProviderFor(address),

  /** Fenêtre d'ajout fermée ou annulée : Rust arrête l'attente du
   * navigateur et oublie la connexion d'un essai échoué. */
  cancelOAuthSignIn: (): Promise<void> => commands.cancelOauthSignIn(),

  /** « Se connecter avec … » : `onProgress` reçoit chaque étape, dont
   * l'ouverture du navigateur quand elle a vraiment lieu. */
  addOAuthAccount: (
    input: AddOAuthAccountInput,
    onProgress: (step: OAuthSignInStepDto) => void,
  ): Promise<AddAccountResult> => {
    const channel = new Channel<OAuthSignInStepDto>();
    channel.onmessage = onProgress;
    return unwrap(commands.addOauthAccount(input, channel));
  },

  /** Reconnexion chez le fournisseur d'un compte OAuth. */
  reconnectAccount: (account: number): Promise<AddAccountResult> =>
    unwrap(commands.reconnectAccount(account)),

  /** Nouveau mot de passe d'un compte, essayé avant de remplacer l'ancien. */
  changePassword: (account: number, password: string): Promise<AddAccountResult> =>
    unwrap(commands.changePassword(account, password)),

  /** Nouveaux serveurs d'un compte, essayés avec son mot de passe avant de
   * remplacer les anciens. */
  changeServers: (input: ChangeServersInput): Promise<AddAccountResult> =>
    unwrap(commands.changeServers(input)),

  trustCertificate: (host: string, fingerprint: string): Promise<void> =>
    unwrap(commands.trustCertificate(host, fingerprint)).then(() => undefined),

  removeAccount: (id: number): Promise<void> =>
    unwrap(commands.removeAccount(id)).then(() => undefined),

  allowFileSecrets: (): Promise<void> => unwrap(commands.allowFileSecrets()).then(() => undefined),

  /** Où Rust conservera les mots de passe : décide de la garantie
   *  affichée à l'ajout d'un compte. */
  secretsBackend: (): Promise<SecretsBackendDto> => unwrap(commands.secretsBackend()),

  listFolders: (account: number): Promise<FolderDto[]> => unwrap(commands.listFolders(account)),

  listConversations: (
    scope: ScopeDto,
    cursor: ConversationCursorDto | null,
    limit: number,
  ): Promise<ConversationPage> => unwrap(commands.listConversations(scope, cursor, limit)),

  conversationMessages: (conversation: number): Promise<ConversationMessage[]> =>
    unwrap(commands.conversationMessages(conversation)),

  openMessage: (message: number): Promise<MessageViewDto> => unwrap(commands.openMessage(message)),

  allowRemoteImages: (message: number): Promise<void> =>
    unwrap(commands.allowRemoteImages(message)).then(() => undefined),

  readingPreferences: (): Promise<ReadingPreferencesDto> => unwrap(commands.readingPreferences()),

  setPreferPlainText: (prefer: boolean): Promise<void> =>
    unwrap(commands.setPreferPlainText(prefer)).then(() => undefined),

  syncAccount: (account: number): Promise<void> =>
    unwrap(commands.syncAccount(account)).then(() => undefined),

  openExternal: (url: string): Promise<void> =>
    unwrap(commands.openExternal(url)).then(() => undefined),

  /** Ouvre une page du site de Norelly ; l'adresse est construite en Rust. */
  openSitePage: (page: SitePageDto, language: SiteLanguageDto): Promise<void> =>
    unwrap(commands.openSitePage(page, language)).then(() => undefined),

  /** `title` : titre du sélecteur de dossier, localisé. */
  saveAttachment: (message: number, part: string, title: string): Promise<string | null> =>
    unwrap(commands.saveAttachment(message, part, title)),

  openAttachment: (message: number, part: string): Promise<void> =>
    unwrap(commands.openAttachment(message, part)).then(() => undefined),

  /** Recherche locale (hors ligne) ; `utcOffsetMinutes` : fuseau de
   * l'utilisateur, pour `before:` et `after:`. */
  searchMessages: (
    query: string,
    scope: SearchScopeDto,
    utcOffsetMinutes: number,
    offset: number,
    limit: number,
  ): Promise<SearchPage> =>
    unwrap(commands.searchMessages(query, scope, utcOffsetMinutes, offset, limit)),

  getSettings: (): Promise<SettingsDto> => unwrap(commands.getSettings()),

  saveSettings: (settings: SettingsDto): Promise<void> =>
    unwrap(commands.saveSettings(settings)).then(() => undefined),

  /** Notification du système ; le texte est revalidé côté Rust. */
  showNotification: (title: string, body: string): Promise<void> =>
    unwrap(commands.showNotification(title, body)).then(() => undefined),

  /** Action sur des conversations de la portée affichée. */
  performAction: (
    conversations: number[],
    scope: ScopeDto,
    action: ActionDto,
  ): Promise<ActionResultDto> => unwrap(commands.performAction(conversations, scope, action)),

  /** Marque lus les messages `shown` (affichés non lus à l'ouverture)
   * d'une conversation restée ouverte ; Rust choisit les messages visés. */
  markOpenedSeen: (
    conversation: number,
    shown: number[],
    knownUntil: number,
  ): Promise<ActionResultDto> => unwrap(commands.markOpenedSeen(conversation, shown, knownUntil)),

  /** Annule des opérations en attente ; renvoie le nombre annulé. */
  undoActions: (ops: number[]): Promise<number> => unwrap(commands.undoActions(ops)),

  setArchiveFolder: (account: number, mailbox: number | null): Promise<void> =>
    unwrap(commands.setArchiveFolder(account, mailbox)).then(() => undefined),

  /** Étiquettes d'un compte. */
  listLabels: (account: number): Promise<LabelDto[]> => unwrap(commands.listLabels(account)),

  /** Menu « Étiqueter… » des conversations visées dans `scope`. */
  labelMenu: (conversations: number[], scope: ScopeDto): Promise<LabelMenu> =>
    unwrap(commands.labelMenu(conversations, scope)),

  /** Crée une étiquette (`color` : `#rrggbb`, revalidée par Rust) ;
   * `reuse` : rend celle qui porte déjà ce nom au lieu d'un refus. */
  createLabel: (
    account: number,
    name: string,
    color: string | null,
    reuse: boolean,
  ): Promise<LabelDto> => unwrap(commands.createLabel(account, name, color, reuse)),

  setLabelColor: (account: number, keyword: string, color: string | null): Promise<void> =>
    unwrap(commands.setLabelColor(account, keyword, color)).then(() => undefined),

  /** Renomme une étiquette ; les messages du serveur suivent en arrière-plan. */
  renameLabel: (account: number, keyword: string, name: string): Promise<LabelDto> =>
    unwrap(commands.renameLabel(account, keyword, name)),

  /** Supprime une étiquette de la liste ; avec `removeFromMessages`, la
   * retire aussi de tous les messages. */
  deleteLabel: (account: number, keyword: string, removeFromMessages: boolean): Promise<void> =>
    unwrap(commands.deleteLabel(account, keyword, removeFromMessages)).then(() => undefined),

  /** Crée un dossier (sous `parent`, ou au premier niveau) ; renvoie son
   * identifiant local (`null` si la liste n'est pas encore relue). */
  createFolder: (account: number, name: string, parent: number | null): Promise<number | null> =>
    unwrap(commands.createFolder(account, name, parent)),

  /** Renomme un dossier, à la même place ; renvoie son identifiant sous
   * son nouveau nom (`null` si la liste n'est pas encore relue). */
  renameFolder: (account: number, mailbox: number, name: string): Promise<number | null> =>
    unwrap(commands.renameFolder(account, mailbox, name)),

  /** Déplace un dossier (sous `parent`, ou au premier niveau), avec ses
   * sous-dossiers ; renvoie son identifiant à sa nouvelle place (`null` si
   * la liste n'est pas encore relue). */
  moveFolder: (account: number, mailbox: number, parent: number | null): Promise<number | null> =>
    unwrap(commands.moveFolder(account, mailbox, parent)),

  /** Supprime un dossier et ses messages, sur le serveur. */
  deleteFolder: (account: number, mailbox: number): Promise<void> =>
    unwrap(commands.deleteFolder(account, mailbox)).then(() => undefined),

  /** Brouillon de départ ; `attribution` : en-tête de citation localisé. */
  prepareCompose: (
    account: number,
    kind: ComposeKindDto,
    message: number | null,
    attribution: string,
  ): Promise<Draft> => unwrap(commands.prepareCompose(account, kind, message, attribution)),

  saveDraft: (draft: Draft): Promise<SavedDraftDto> => unwrap(commands.saveDraft(draft)),

  /** Met en file d'envoi ; renvoie l'identifiant dans la file. */
  sendDraft: (draft: Draft): Promise<number> => unwrap(commands.sendDraft(draft)),

  /** Programme l'envoi à `at` (secondes Unix). */
  scheduleDraft: (draft: Draft, at: number): Promise<number> =>
    unwrap(commands.scheduleDraft(draft, at)),

  /** Reprend un envoi programmé : son brouillon. */
  unscheduleSend: (account: number, id: number): Promise<Draft> =>
    unwrap(commands.unscheduleSend(account, id)),

  listDrafts: (account: number): Promise<DraftsDto> => unwrap(commands.listDrafts(account)),

  openDraft: (id: number): Promise<Draft> => unwrap(commands.openDraft(id)),

  discardDraft: (id: number): Promise<void> =>
    unwrap(commands.discardDraft(id)).then(() => undefined),

  outbox: (account: number): Promise<OutboxItemDto[]> => unwrap(commands.outbox(account)),

  retrySend: (account: number, id: number): Promise<void> =>
    unwrap(commands.retrySend(account, id)).then(() => undefined),

  cancelSend: (account: number, id: number): Promise<void> =>
    unwrap(commands.cancelSend(account, id)).then(() => undefined),

  /** Destinataire saisi ou collé, lu et validé en Rust (nom qui imite une
   * adresse écarté) ; `IpcFailure` si la saisie n'est pas une adresse. */
  parseRecipient: (raw: string): Promise<RecipientDto> => unwrap(commands.parseRecipient(raw)),

  /** Un message peut-il compter `count` destinataires, décidé en Rust ;
   * `IpcFailure` `too_many_recipients` sinon. */
  checkRecipients: (count: number): Promise<void> =>
    unwrap(commands.checkRecipients(count)).then(() => undefined),

  suggestContacts: (account: number, text: string): Promise<RecipientSuggestion[]> =>
    unwrap(commands.suggestContacts(account, text)),

  /** `title` : titre du sélecteur de fichiers, localisé. */
  pickAttachments: (account: number, title: string): Promise<DraftAttachmentDto[]> =>
    unwrap(commands.pickAttachments(account, title)),

  attachDropped: (account: number, token: number): Promise<DraftAttachmentDto[]> =>
    unwrap(commands.attachDropped(account, token)),

  /** Page du carnet d'adresses filtrée sur `text` (vide : tous). */
  listContacts: (
    text: string,
    favoritesOnly: boolean,
    cursor: ContactCursorDto | null,
    limit: number,
  ): Promise<ContactPage> => unwrap(commands.listContacts(text, favoritesOnly, cursor, limit)),

  getContact: (id: number): Promise<ContactDto> => unwrap(commands.getContact(id)),

  createContact: (contact: ContactFieldsDto): Promise<ContactDto> =>
    unwrap(commands.createContact(contact)),

  updateContact: (id: number, contact: ContactFieldsDto): Promise<ContactDto> =>
    unwrap(commands.updateContact(id, contact)),

  /** Supprime des fiches ; renvoie le nombre de fiches supprimées. */
  deleteContacts: (ids: number[]): Promise<number> => unwrap(commands.deleteContacts(ids)),

  /**
   * Ouvre le sélecteur de fichiers (titre et nom du filtre localisés), lit
   * le fichier choisi et en chiffre l'import ; `null` si l'utilisateur
   * annule.
   */
  previewContactImport: (title: string, filter: string): Promise<ContactImportPreviewDto | null> =>
    unwrap(commands.previewContactImport(title, filter)),

  /** Importe les fiches de l'aperçu `token` en une transaction. */
  applyContactImport: (
    token: number,
    policy: DuplicatePolicyDto,
  ): Promise<ContactImportOutcomeDto> => unwrap(commands.applyContactImport(token, policy)),

  /** Oublie l'aperçu `token` (fenêtre fermée sans importer). */
  discardContactImport: (token: number): Promise<void> =>
    unwrap(commands.discardContactImport(token)).then(() => undefined),

  /**
   * Prépare l'export de `selection` au format `format`, ouvre le sélecteur
   * d'enregistrement (titre, nom du filtre et nom de base du fichier
   * proposé localisés ; Rust y ajoute l'extension du format) et écrit le
   * fichier choisi ; `null` si l'utilisateur annule.
   */
  exportContacts: (
    selection: ContactExportSelectionDto,
    format: ContactExportFormatDto,
    title: string,
    filter: string,
    fileName: string,
  ): Promise<ContactExportOutcomeDto | null> =>
    unwrap(commands.exportContacts(selection, format, title, filter, fileName)),

  /** Groupes de doublons du carnet, la fiche proposée à garder d'abord. */
  findContactDuplicates: (): Promise<ContactDuplicateGroupDto[]> =>
    unwrap(commands.findContactDuplicates()),

  /** Nom et adresse préférée que garderait `keep` après la fusion des
   * fiches `others`, sans rien écrire. */
  previewContactMerge: (keep: number, others: number[]): Promise<ContactMergePreviewDto> =>
    unwrap(commands.previewContactMerge(keep, others)),

  /** Retient le groupe passé `contacts` : il n'est plus proposé tant
   * qu'aucune de ses fiches ne change. */
  dismissContactDuplicates: (contacts: number[]): Promise<null> =>
    unwrap(commands.dismissContactDuplicates(contacts)),

  /** Fusionne les fiches `others` dans `keep` ; renvoie la fiche gardée. */
  mergeContacts: (keep: number, others: number[]): Promise<ContactDto> =>
    unwrap(commands.mergeContacts(keep, others)),

  /** Page des listes de diffusion filtrée sur le nom (vide : toutes). */
  listContactLists: (
    text: string,
    cursor: ContactListCursorDto | null,
    limit: number,
  ): Promise<ContactListPage> => unwrap(commands.listContactLists(text, cursor, limit)),

  getContactList: (id: number): Promise<ContactList> => unwrap(commands.getContactList(id)),

  createContactList: (list: ContactListFieldsDto): Promise<ContactList> =>
    unwrap(commands.createContactList(list)),

  updateContactList: (id: number, list: ContactListFieldsDto): Promise<ContactList> =>
    unwrap(commands.updateContactList(id, list)),

  /** Supprime une liste (ses contacts restent) ; `false` si elle n'existait plus. */
  deleteContactList: (id: number): Promise<boolean> => unwrap(commands.deleteContactList(id)),

  /** Ajoute des contacts à une liste (déjà membres : ignorés). */
  addToContactList: (id: number, contacts: number[]): Promise<ContactList> =>
    unwrap(commands.addToContactList(id, contacts)),

  /** Destinataires d'une liste, lus par Rust (adresse préférée de chaque membre). */
  expandContactList: (id: number, field: RecipientFieldDto): Promise<ExpandedListDto> =>
    unwrap(commands.expandContactList(id, field)),

  /** Listes proposées pendant la saisie d'un destinataire (vides écartées). */
  suggestContactLists: (text: string): Promise<ContactListItemDto[]> =>
    unwrap(commands.suggestContactLists(text)),

  /** Carnets d'adresses du compte sur le serveur CardDAV `server`
   * (adresse ou nom de domaine : Rust cherche l'adresse du carnet). */
  findCarddavBooks: (
    server: string,
    username: string,
    password: string,
  ): Promise<CardDavBookDto[]> => unwrap(commands.findCarddavBooks(server, username, password)),

  /** Relie le carnet `bookUrl`, proposé par la dernière recherche ; le mot
   * de passe va au trousseau. */
  connectCarddav: (
    server: string,
    username: string,
    password: string,
    bookUrl: string,
  ): Promise<CardDavStatus> => unwrap(commands.connectCarddav(server, username, password, bookUrl)),

  carddavStatus: (): Promise<CardDavStatus> => unwrap(commands.carddavStatus()),

  /** Synchronise le carnet avec le carnet distant, dans les deux sens. */
  syncCarddav: (): Promise<CardDavReportDto> => unwrap(commands.syncCarddav()),

  /** Oublie le carnet distant (les contacts restent). */
  disconnectCarddav: (): Promise<null> => unwrap(commands.disconnectCarddav()),

  /** Agendas (cet ordinateur, puis les comptes), lecture seule. */
  listCalendars: (): Promise<CalendarDto[]> => unwrap(commands.listCalendars()),

  /** Crée les agendas principaux qui manquent (noms dans la langue de
   * l'utilisateur) ; renvoie le nombre d'agendas créés. */
  ensurePrimaryCalendars: (names: PrimaryCalendarNamesDto): Promise<number> =>
    unwrap(commands.ensurePrimaryCalendars(names)),

  /** Occurrences des agendas affichés du jour `first` au jour `end`
   * (exclu), dans le fuseau IANA `zone` de l'utilisateur. */
  readCalendarPeriod: (
    first: CivilDateDto,
    end: CivilDateDto,
    zone: string,
  ): Promise<CalendarPeriod> => unwrap(commands.readCalendarPeriod(first, end, zone)),

  /** Tâches à échéance du jour `first` au jour `end` (exclu), faites ou
   * non, échéances dans le fuseau IANA `zone` de l'utilisateur. */
  readCalendarTasks: (
    first: CivilDateDto,
    end: CivilDateDto,
    zone: string,
  ): Promise<CalendarTaskDto[]> => unwrap(commands.readCalendarTasks(first, end, zone)),

  /** Nouvel agenda de `owner`, affiché ; nom et couleur `#rrggbb`
   * revalidés par Rust (nom libre chez ce propriétaire). */
  createCalendar: (owner: CalendarOwnerDto, name: string, color: string): Promise<CalendarDto> =>
    unwrap(commands.createCalendar(owner, name, color)),

  renameCalendar: (id: number, name: string): Promise<void> =>
    unwrap(commands.renameCalendar(id, name)).then(() => undefined),

  setCalendarColor: (id: number, color: string): Promise<void> =>
    unwrap(commands.setCalendarColor(id, color)).then(() => undefined),

  /** Affiche ou masque un agenda. */
  setCalendarVisible: (id: number, visible: boolean): Promise<void> =>
    unwrap(commands.setCalendarVisible(id, visible)).then(() => undefined),

  /** Nombre d'événements qu'effacerait la suppression de l'agenda. */
  calendarEventCount: (id: number): Promise<number> => unwrap(commands.calendarEventCount(id)),

  /** Supprime l'agenda et ses événements (pas un agenda principal) ;
   * renvoie leur nombre. */
  deleteCalendar: (id: number): Promise<number> => unwrap(commands.deleteCalendar(id)),

  /**
   * Exporte l'agenda `id` entier dans un fichier iCalendar : ouvre le
   * sélecteur d'enregistrement (titre et nom du filtre localisés ; Rust
   * propose le nom du fichier) et écrit le fichier choisi ; `null` si
   * l'utilisateur annule.
   */
  exportCalendar: (
    id: number,
    title: string,
    filter: string,
  ): Promise<CalendarExportOutcomeDto | null> => unwrap(commands.exportCalendar(id, title, filter)),

  /** Nouveau brouillon portant l'événement `uid` de l'agenda `calendar` en
   * pièce jointe, envoyé par le compte de l'agenda (« Sur cet ordinateur » :
   * le compte affiché `account`, sinon le premier). */
  prepareEventMail: (calendar: number, uid: string, account: number | null): Promise<Draft> =>
    unwrap(commands.prepareEventMail(calendar, uid, account)),

  /** S'abonne à l'agenda publié au lien `url` (`webcal://` ou
   * `https://`) : nouvel agenda en lecture seule, nommé `name` (vide : le
   * nom du site), de couleur `color` ; Rust revalide le lien et lit
   * l'agenda avant de le créer. */
  subscribeCalendar: (url: string, name: string, color: string): Promise<CalendarDto> =>
    unwrap(commands.subscribeCalendar(url, name, color)),

  /** Rafraîchit maintenant un agenda abonné ; `true` s'il a changé. */
  refreshCalendarSubscription: (id: number): Promise<boolean> =>
    unwrap(commands.refreshCalendarSubscription(id)),

  /** Se désabonne d'un agenda abonné (supprimé avec ses événements) ;
   * renvoie leur nombre. */
  unsubscribeCalendar: (id: number): Promise<number> => unwrap(commands.unsubscribeCalendar(id)),

  /** Adresse du serveur et identifiant de l'agenda en ligne, déduits du
   * compte. */
  proposeOnlineCalendar: (account: number): Promise<OnlineCalendarProposalDto> =>
    unwrap(commands.proposeOnlineCalendar(account)),

  /** Agendas du serveur, ou hôte à confirmer avant de lui envoyer le mot
   * de passe ; `sameAsMail` : Rust reprend le mot de passe du courrier au
   * trousseau (`password` est alors ignoré). */
  findOnlineCalendars: (
    account: number,
    server: string,
    username: string,
    sameAsMail: boolean,
    password: string,
  ): Promise<OnlineCalendarSearchDto> =>
    unwrap(commands.findOnlineCalendars(account, server, username, sameAsMail, password)),

  /** Confirme l'hôte `host` montré à l'étape `step` (`confirm_step`) de
   * la dernière recherche : Rust envoie le mot de passe à l'hôte qu'il a
   * gardé (refusé sans effet si l'étape ou l'hôte diffère) et la recherche
   * continue. */
  confirmOnlineCalendarHost: (
    account: number,
    step: string,
    host: string,
  ): Promise<OnlineCalendarSearchDto> =>
    unwrap(commands.confirmOnlineCalendarHost(account, step, host)),

  /** « Ne pas envoyer » : Rust écarte l'hôte `host` montré à l'étape
   * `step` pour toute la recherche et essaie l'adresse suivante. */
  skipOnlineCalendarHost: (
    account: number,
    step: string,
    host: string,
  ): Promise<OnlineCalendarSearchDto> =>
    unwrap(commands.skipOnlineCalendarHost(account, step, host)),

  /** Oublie la recherche en cours, mot de passe compris. */
  forgetOnlineCalendarSearch: (account: number): Promise<null> =>
    unwrap(commands.forgetOnlineCalendarSearch(account)),

  /** Relie les agendas choisis parmi ceux de la dernière recherche. */
  /** Relie les agendas `calendars` et les listes de tâches `taskLists`
   * (adresses de la dernière recherche) ; `taskListFallbackName` nomme une
   * liste que le serveur ne nomme pas (lu seulement si des listes sont
   * choisies). */
  linkOnlineCalendars: (
    account: number,
    calendars: string[],
    fallbackName: string,
    taskLists: string[] = [],
    taskListFallbackName = "",
  ): Promise<OnlineCalendarStatus> =>
    unwrap(
      commands.linkOnlineCalendars(
        account,
        calendars,
        fallbackName,
        taskLists,
        taskListFallbackName,
      ),
    ),

  onlineCalendarStatus: (account: number): Promise<OnlineCalendarStatus> =>
    unwrap(commands.onlineCalendarStatus(account)),

  /** Synchronise maintenant l'agenda en ligne du compte. */
  syncOnlineCalendar: (account: number): Promise<OnlineCalendarReportDto> =>
    unwrap(commands.syncOnlineCalendar(account)),

  /** Délie l'agenda en ligne : les événements restent ici. */
  /** Disponibilités d'une réunion : les vôtres, celles des participants si
   * le serveur du compte qui organise les donne, créneaux proposés. */
  calendarAvailability: (request: AvailabilityRequestDto): Promise<AvailabilityDto> =>
    unwrap(commands.calendarAvailability(request)),

  unlinkOnlineCalendar: (account: number): Promise<null> =>
    unwrap(commands.unlinkOnlineCalendar(account)),

  /** Possibilité de partager chaque agenda (Rust interroge le serveur de
   * chaque agenda en ligne). */
  calendarSharingSupport: (): Promise<CalendarSharingDto[]> =>
    unwrap(commands.calendarSharingSupport()),

  /** Personnes qui ont accès à l'agenda `id`, relues sur le serveur. */
  calendarShares: (id: number): Promise<CalendarSharesDto> => unwrap(commands.calendarShares(id)),

  /** Invite `address` à l'agenda `id` avec le droit `access` (Rust
   * revalide l'adresse) ; personnes qui ont accès ensuite. */
  shareCalendar: (
    id: number,
    address: string,
    access: ShareAccessDto,
  ): Promise<CalendarSharesDto> => unwrap(commands.shareCalendar(id, address, access)),

  /** Retire l'accès de `sharee` (désignation reçue de `calendarShares`). */
  unshareCalendar: (id: number, sharee: string): Promise<CalendarSharesDto> =>
    unwrap(commands.unshareCalendar(id, sharee)),

  /** Invitations reçues à un agenda partagé, de tous les comptes. */
  calendarShareInvitations: (): Promise<ShareInvitationDto[]> =>
    unwrap(commands.calendarShareInvitations()),

  /** Accepte ou refuse l'invitation `uid` du compte `account` ; acceptée,
   * l'agenda est ajouté au compte (nommé par Rust d'après l'invitant s'il
   * n'a pas de nom). */
  replyCalendarShare: (account: number, uid: string, accept: boolean): Promise<ShareReplyDto> =>
    unwrap(commands.replyCalendarShare(account, uid, accept)),

  /** Une page du planning : au plus `limit` occurrences à partir du jour
   * `from`, ou après le curseur `after` rendu par la page précédente,
   * dans le fuseau IANA `zone` de l'utilisateur. */
  readCalendarPlanning: (
    from: CivilDateDto,
    after: string | null,
    zone: string,
    limit: number,
  ): Promise<CalendarPlanning> => unwrap(commands.readCalendarPlanning(from, after, zone, limit)),
  /** Ouvre le sélecteur du système (titre et filtre localisés), lit le
   * fichier d'agenda choisi et en chiffre l'import pour chaque agenda ;
   * `null` si l'utilisateur annule. */
  previewCalendarImport: (
    title: string,
    filter: string,
  ): Promise<CalendarImportPreviewDto | null> =>
    unwrap(commands.previewCalendarImport(title, filter)),
  /** Chiffre l'import du fichier d'agenda joint `part` du message (même
   * aperçu et même confirmation qu'un fichier choisi) ; `null` s'il ne
   * propose rien. */
  previewCalendarAttachmentImport: (
    message: number,
    part: string,
  ): Promise<CalendarImportPreviewDto | null> =>
    unwrap(commands.previewCalendarAttachmentImport(message, part)),
  /** Importe l'aperçu `token` : ses événements dans `destination` (agenda
   * existant ou nouvel agenda), ses tâches dans la liste `taskList`, en une
   * transaction chacun ; `null` pour la partie que le fichier n'a pas. */
  applyCalendarImport: (
    token: number,
    destination: CalendarImportDestinationDto | null,
    taskList: number | null,
  ): Promise<CalendarImportOutcomeDto> =>
    unwrap(commands.applyCalendarImport(token, destination, taskList)),
  /** Oublie l'aperçu `token` (fenêtre fermée sans importer). */
  discardCalendarImport: (token: number): Promise<void> =>
    unwrap(commands.discardCalendarImport(token)).then(() => undefined),
  /** Une page des événements des agendas affichés qui correspondent à
   * `query` (titre, lieu, description) : une occurrence par événement ou
   * série, à venir d'abord puis passés ; `after` : curseur de la page
   * précédente (`null` : première page). */
  searchCalendarEvents: (
    query: string,
    zone: string,
    after: string | null,
    limit: number,
  ): Promise<CalendarPlanning> => unwrap(commands.searchCalendarEvents(query, zone, after, limit)),
  /** Crée un événement dans l'agenda `calendar` (brouillon revalidé par
   * Rust) ; renvoie son agenda et son UID. Réunion `meeting` : ses
   * invités reçoivent l'invitation, envoyée par la file du compte. */
  createCalendarEvent: (
    calendar: number,
    draft: EventDraftDto,
    meeting: MeetingDto | null = null,
  ): Promise<CalendarEventRefDto> => unwrap(commands.createCalendarEvent(calendar, draft, meeting)),

  /** Événement `uid` de l'agenda `calendar`, heures dans le fuseau IANA
   * `zone` de l'utilisateur. */
  getCalendarEvent: (calendar: number, uid: string, zone: string): Promise<CalendarEventDto> =>
    unwrap(commands.getCalendarEvent(calendar, uid, zone)),

  /** Modifie l'événement `uid` de l'agenda `calendar` et le range dans
   * l'agenda `target`. Réunion `meeting` : ses invités ajoutés reçoivent
   * l'invitation ; absente, organisateur et participants restent.
   * Avec `notice`, les participants d'une réunion que l'utilisateur
   * organise sont prévenus (mise à jour à tous, annulation aux retirés). */
  updateCalendarEvent: (
    calendar: number,
    uid: string,
    target: number,
    draft: EventDraftDto,
    meeting: MeetingDto | null = null,
    notice: AttendeeNoticeDto | null = null,
  ): Promise<CalendarEventRefDto> =>
    unwrap(commands.updateCalendarEvent(calendar, uid, target, draft, meeting, notice)),

  /** Supprime l'événement `uid` de l'agenda `calendar` ; avec `notice`, les
   * participants d'une réunion que l'utilisateur organise reçoivent
   * l'annulation. */
  deleteCalendarEvent: (
    calendar: number,
    uid: string,
    notice: AttendeeNoticeDto | null = null,
  ): Promise<void> =>
    unwrap(commands.deleteCalendarEvent(calendar, uid, notice)).then(() => undefined),

  /** Voie d'envoi des invitations d'une réunion de l'agenda `calendar`
   * organisée par le compte `account`, décidée en Rust : par mail, ou par
   * le serveur de l'agenda en ligne s'il les envoie lui-même. */
  invitationRoute: (calendar: number, account: number): Promise<InvitationRouteDto> =>
    unwrap(commands.invitationRoute(calendar, account)),

  /** Préremplissage d'un événement créé depuis le message `message` :
   * titre, citation (précédée de `attribution`, dans la langue de
   * l'interface) et lien vers le mail. */
  prepareEventFromMessage: (message: number, attribution: string): Promise<EventFromMailDto> =>
    unwrap(commands.prepareEventFromMessage(message, attribution)),

  /** Préremplissage d'une tâche créée depuis le message `message` : titre,
   * notes (`attribution`, dans la langue de l'interface, puis citation) et
   * lien vers le mail, rouvert par `findLinkedMail`. */
  prepareTaskFromMessage: (message: number, attribution: string): Promise<TaskFromMailDto> =>
    unwrap(commands.prepareTaskFromMessage(message, attribution)),

  /** Conversation du mail d'origine d'un événement ; `null` s'il n'est
   * plus là. */
  findLinkedMail: (link: MailLinkDto): Promise<ConversationDto | null> =>
    unwrap(commands.findLinkedMail(link)),
  /** Carte de l'invitation portée par le message, heures dans le fuseau
   * `zone` ; `null` s'il n'en porte pas. */
  messageInvitation: (message: number, zone: string): Promise<Invitation | null> =>
    unwrap(commands.messageInvitation(message, zone)),
  /** Ce que propose d'ajouter à l'agenda le fichier d'agenda joint `part`
   * du message (billet, programme), heures dans le fuseau `zone` ; `null`
   * s'il ne propose rien (invitation, fichier illisible). */
  calendarAttachment: (
    message: number,
    part: string,
    zone: string,
  ): Promise<CalendarAttachmentDto | null> =>
    unwrap(commands.calendarAttachment(message, part, zone)),
  /** Ajoute à l'agenda principal du compte l'événement de l'invitation du
   * message `message`, quand sa carte le propose ; l'agenda où il entre. */
  addInvitationToCalendar: (message: number): Promise<number> =>
    unwrap(commands.addInvitationToCalendar(message)),
  /** Retire de l'agenda l'événement (ou l'occurrence) qu'annule
   * l'invitation du message `message`, quand sa carte le propose. */
  removeCancelledEvent: (message: number): Promise<void> =>
    unwrap(commands.removeCancelledEvent(message)).then(() => undefined),
  /** Accepte la proposition d'horaire du message : la réunion est
   * déplacée et tous les participants reçoivent la mise à jour (sujet et
   * texte lisible écrits par l'interface). */
  acceptCounter: (message: number, subject: string, text: string): Promise<null> =>
    unwrap(commands.acceptCounter(message, subject, text)),
  /** Refuse la proposition d'horaire du message : le participant reçoit le
   * refus. */
  declineCounter: (message: number, subject: string, text: string): Promise<null> =>
    unwrap(commands.declineCounter(message, subject, text)),
  /** Répond à l'invitation du message (Rust la relit et décide) ; envoie
   * `reply` à l'organisateur, ou rien (`null` : réponse silencieuse). */
  respondToInvitation: (
    message: number,
    response: InvitationResponseDto,
    reply: InvitationReplyDto | null,
  ): Promise<null> => unwrap(commands.respondToInvitation(message, response, reply)),
  /** Propose un autre horaire à l'organisateur de l'invitation du message
   * `message` (horaire revalidé en Rust, message mis en file d'envoi). */
  proposeNewTime: (message: number, proposal: CounterProposalDto): Promise<void> =>
    unwrap(commands.proposeNewTime(message, proposal)).then(() => undefined),
  /** Occurrence `occurrence` (clé `recurrence_id` d'une occurrence lue) de
   * l'événement `uid`, à sa date, heures dans le fuseau `zone`. */
  getCalendarOccurrence: (
    calendar: number,
    uid: string,
    occurrence: EventTimeDto,
    zone: string,
  ): Promise<CalendarEventDto> =>
    unwrap(commands.getCalendarOccurrence(calendar, uid, occurrence, zone)),

  /** Modifie l'occurrence `occurrence` de l'événement `uid`, seule, avec
   * les suivantes ou toute la série (`scope`) ; heures saisies dans le
   * fuseau `zone`. Renvoie l'événement modifié (la nouvelle série pour
   * « celui-ci et les suivants »). */
  updateCalendarOccurrence: (
    calendar: number,
    uid: string,
    choice: { occurrence: EventTimeDto; scope: EditScopeDto },
    target: number,
    zone: string,
    draft: EventDraftDto,
    notice: AttendeeNoticeDto | null = null,
  ): Promise<CalendarEventRefDto> =>
    unwrap(commands.updateCalendarOccurrence(calendar, uid, choice, target, zone, draft, notice)),

  /** Supprime l'occurrence `occurrence` de l'événement `uid`, seule, avec
   * les suivantes ou toute la série (`scope`). */
  deleteCalendarOccurrence: (
    calendar: number,
    uid: string,
    choice: { occurrence: EventTimeDto; scope: EditScopeDto },
    notice: AttendeeNoticeDto | null = null,
  ): Promise<void> =>
    unwrap(commands.deleteCalendarOccurrence(calendar, uid, choice, notice)).then(() => undefined),
  /** Démarre les rappels dans le fuseau IANA `zone` (une fois ; ensuite
   * le fuseau seul change) ; rend les rappels à présenter, manqués
   * compris. */
  startReminders: (zone: string): Promise<ReminderListDto> => unwrap(commands.startReminders(zone)),

  /** Rappels à présenter, heures dans le fuseau IANA `zone`. */
  listReminders: (zone: string): Promise<ReminderListDto> => unwrap(commands.listReminders(zone)),

  /** Reporte de `minutes` minutes le rappel d'une occurrence ou d'une
   * tâche. */
  snoozeReminder: (alert: ReminderAlertDto, minutes: number): Promise<void> =>
    unwrap(
      commands.snoozeReminder(alert.calendar, alert.task, alert.uid, alert.occurrence, minutes),
    ).then(() => undefined),

  /** Ignore le rappel d'une occurrence ou d'une tâche. */
  dismissReminder: (alert: ReminderAlertDto): Promise<void> =>
    unwrap(commands.dismissReminder(alert.calendar, alert.task, alert.uid, alert.occurrence)).then(
      () => undefined,
    ),

  /** Ignore tous les rappels présentés (pas ceux reportés). */
  dismissAllReminders: (): Promise<number> => unwrap(commands.dismissAllReminders()),

  /** Rappels arrivés à échéance ; renvoie le retrait. */
  onReminderEvent: async (listener: (event: ReminderEventDto) => void): Promise<() => void> =>
    events.reminderEventDto.listen((e) => listener(e.payload)),

  /** Agendas abonnés mis à jour en arrière-plan ; renvoie le retrait. */
  onCalendarSubscriptionEvent: async (
    listener: (event: CalendarSubscriptionEventDto) => void,
  ): Promise<() => void> => events.calendarSubscriptionEventDto.listen((e) => listener(e.payload)),

  /** Agenda en ligne synchronisé en arrière-plan ; renvoie le retrait. */
  onOnlineCalendarEvent: async (
    listener: (event: OnlineCalendarEventDto) => void,
  ): Promise<() => void> => events.onlineCalendarEventDto.listen((e) => listener(e.payload)),

  onComposeEvent: async (listener: (event: ComposeEventDto) => void): Promise<() => void> =>
    events.composeEventDto.listen((e) => listener(e.payload)),

  /** Focus de la fenêtre native (permission `core:window:allow-is-focused`). */
  isWindowFocused: (): Promise<boolean> => getCurrentWindow().isFocused(),

  /** Abonnement aux changements de focus de la fenêtre native ; renvoie le retrait
   * (permissions `core:event:allow-listen` et `core:event:allow-unlisten`). */
  onWindowFocusChanged: async (listener: (focused: boolean) => void): Promise<() => void> =>
    getCurrentWindow().onFocusChanged((e) => listener(e.payload)),

  /** Mises à jour : canal pris en charge, version annoncée (signature vérifiée au téléchargement). */
  updateStatus: (): Promise<UpdateStatusDto_Serialize> => commands.updateStatus(),

  /** Listes de tâches, la liste par défaut d'abord. */
  listTaskLists: (): Promise<TaskListDto[]> => unwrap(commands.listTaskLists()),
  /** Crée « Mes tâches » (nom traduit) si elle manque. */
  ensureDefaultTaskList: (name: string): Promise<boolean> =>
    unwrap(commands.ensureDefaultTaskList(name)),
  createTaskList: (name: string): Promise<TaskListDto> => unwrap(commands.createTaskList(name)),
  renameTaskList: (list: number, name: string): Promise<void> =>
    unwrap(commands.renameTaskList(list, name)).then(() => undefined),
  /** Supprime la liste et ses tâches ; renvoie leur nombre. */
  deleteTaskList: (list: number): Promise<number> => unwrap(commands.deleteTaskList(list)),
  /** Exporte la liste `id` entière dans un fichier .ics choisi dans le
   * sélecteur d'enregistrement (titre `title`, filtre `filter`) ; `null`
   * si l'utilisateur annule. */
  exportTaskList: (
    id: number,
    title: string,
    filter: string,
  ): Promise<TaskListExportOutcomeDto | null> => unwrap(commands.exportTaskList(id, title, filter)),
  /** Page des tâches à faire (`done` faux) ou faites, dans l'ordre d'ajout. */
  listTasks: (
    list: number,
    done: boolean,
    after: number | null,
    limit: number,
    zone: string,
  ): Promise<TaskPageDto> => unwrap(commands.listTasks(list, done, after, limit, zone)),
  getTask: (task: number, zone: string): Promise<TaskDto> => unwrap(commands.getTask(task, zone)),
  createTask: (list: number, draft: TaskDraftDto, zone: string): Promise<TaskDto> =>
    unwrap(commands.createTask(list, draft, zone)),
  updateTask: (task: number, draft: TaskDraftDto, zone: string): Promise<TaskDto> =>
    unwrap(commands.updateTask(task, draft, zone)),
  setTaskDone: (task: number, done: boolean, zone: string): Promise<TaskDto> =>
    unwrap(commands.setTaskDone(task, done, zone)),
  /** Règle le niveau de priorité (`null` : aucune). */
  setTaskPriority: (
    task: number,
    priority: TaskPriorityDto | null,
    zone: string,
  ): Promise<TaskDto> => unwrap(commands.setTaskPriority(task, priority, zone)),
  /** Marque la tâche en cours (`on`) ou la remet à faire. */
  setTaskInProcess: (task: number, on: boolean, zone: string): Promise<TaskDto> =>
    unwrap(commands.setTaskInProcess(task, on, zone)),
  /** Page filtrée et triée ; `after` : curseur opaque rendu par la page
   * précédente. */
  viewTasks: (
    list: number,
    filter: TaskFilterDto,
    order: TaskOrderDto,
    after: string | null,
    limit: number,
    zone: string,
  ): Promise<TaskViewPageDto> =>
    unwrap(commands.viewTasks(list, filter, order, after, limit, zone)),
  deleteTask: (task: number): Promise<boolean> => unwrap(commands.deleteTask(task)),
  createSubtask: (parent: number, draft: TaskDraftDto, zone: string): Promise<TaskDto> =>
    unwrap(commands.createSubtask(parent, draft, zone)),
  completeTaskWithSubtasks: (task: number, zone: string): Promise<number> =>
    unwrap(commands.completeTaskWithSubtasks(task, zone)),

  /** Installe la mise à jour trouvée (l'installateur ferme l'application). */
  installUpdate: (): Promise<void> => unwrap(commands.installUpdate()).then(() => undefined),

  onUpdateEvent: async (listener: (event: UpdateEventDto) => void): Promise<() => void> =>
    events.updateEventDto.listen((e) => listener(e.payload)),

  /** Abonnement aux événements de synchronisation ; renvoie le retrait. */
  onSyncEvent: async (listener: (event: SyncEventDto) => void): Promise<() => void> =>
    events.syncEventDto.listen((e) => listener(e.payload)),
};

export type Api = typeof api;

/** Commandes des comptes (ajout, suppression). */
export type AccountApi = Pick<
  Api,
  | "listAccounts"
  | "discoverSettings"
  | "addAccount"
  | "checkDisplayName"
  | "oauthProviderFor"
  | "addOAuthAccount"
  | "cancelOAuthSignIn"
  | "trustCertificate"
  | "removeAccount"
  | "allowFileSecrets"
  | "secretsBackend"
  | "openExternal"
>;
