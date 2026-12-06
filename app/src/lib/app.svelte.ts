// État de l'interface (runes Svelte 5) et registre de commandes de
// l'application.

import { tick } from "svelte";
import { CommandRegistry } from "./commands/registry";
import {
  api,
  type AccountDto,
  type ComposeKindDto,
  type CorrespondentDto,
  type DraftsDto,
  type FolderDto,
  type OutboxItemDto,
} from "./ipc/api";
import { isEditableFolder } from "./folder-edit.svelte";
import { canHoldFolders, type CreatedFolder, type NewFolderPreset } from "./new-folder.svelte";
import { ComposeState } from "./compose.svelte";
import { MailState, windowPresence, type FrozenTargets } from "./mail.svelte";
import { ContactFormState, ContactsState, DeleteContactsState } from "./contacts.svelte";
import { ContactExportState } from "./contact-export.svelte";
import { ContactDuplicatesState } from "./contact-duplicates.svelte";
import { ContactImportState } from "./contact-import.svelte";
import { CalendarImportState } from "./calendar-import.svelte";
import { CardDavState } from "./carddav.svelte";
import { OnlineCalendarState, syncAllOnline } from "./online-calendar.svelte";
import {
  AddToListState,
  ContactListFormState,
  ContactListsState,
  DeleteContactListState,
} from "./contact-lists.svelte";
import { SearchState } from "./search.svelte";
import { CalendarState } from "./calendar.svelte";
import { CalendarSearchState } from "./calendar-search.svelte";
import { CalendarManager, writableCalendars } from "./calendar-manage.svelte";
import { CalendarSharing } from "./calendar-sharing.svelte";
import { EventEditorState } from "./event-editor.svelte";
import { defaultSender } from "./meeting";
import { RemindersState } from "./reminders.svelte";
import { EventDrag } from "./event-drag.svelte";
import { systemClock, systemTimeZone } from "./calendar-format";
import { civilDate, parseIsoDate } from "./calendar-dates";
import {
  AVAILABILITY_DAYS,
  MeetingAvailability,
  availabilityMail,
} from "./meeting-availability.svelte";
import { SettingsState, markSeenDelayMs } from "./settings.svelte";
import { LabelMenuState, LabelSettingsState, LabelsState, labelQuery } from "./labels.svelte";
import type {
  CalendarDto,
  CalendarOwnerDto,
  LabelDto,
  MailLinkDto,
  ScopeDto,
  SitePageDto,
  TaskDraftDto,
  TaskDto,
  TaskListDto,
} from "./ipc/api";
import { TasksState } from "./tasks.svelte";
import { longDate } from "./format";
import { UpdatesState } from "./updates.svelte";
import type { ConversationMessage } from "./ipc/api";
import { failureLabel } from "./outbox";
import type { PersonKind } from "./visible-actions";
import {
  INVITATION_COMMANDS,
  invitationActions,
  type InvitationAction,
} from "./invitation-actions.svelte";
import { m } from "./paraglide/messages.js";
import { errorText } from "./errors";
import { activeLocale } from "./i18n";

/** Mots-clés de recherche d'un message « a b c ». */
const words = (s: string): string[] => s.split(" ").filter(Boolean);

/** Durée minimale d'un moment libre écrit dans « Mes disponibilités ». */
const AVAILABILITY_MAIL_MINUTES = 30;

export type DialogName =
  | "palette"
  | "help"
  | "add-account"
  | "remove-account"
  | "change-password"
  | "change-servers"
  | "move"
  | "label"
  | "archive-folder"
  | "new-folder"
  | "rename-folder"
  | "move-folder"
  | "delete-folder"
  | "compose"
  | "outbox"
  | "settings"
  | "drafts"
  | "contact"
  | "delete-contacts"
  | "contact-list"
  | "delete-contact-list"
  | "add-to-list"
  | "contact-import"
  | "contact-export"
  | "contact-duplicates"
  | "carddav"
  | "online-calendar"
  | "calendar-edit"
  | "calendar-delete"
  | "calendar-import"
  | "task-list-new"
  | "task-list-rename"
  | "task-list-delete"
  | "task-edit";

export interface AppContext {
  selectedAccount: AccountDto | null;
  /** Dossier visé par les commandes de dossier : celui dont le menu est
   * ouvert, sinon le dossier affiché. */
  folder: FolderDto | null;
  dialog: DialogName | null;
  /** Nombre de conversations affichées. */
  conversations: number;
  /** Une conversation est ouverte (vue de lecture). */
  reading: boolean;
  /** Une action peut viser au moins une conversation. */
  hasTargets: boolean;
  /** Le serveur refuse les étiquettes dans un dossier des conversations
   * visées : « Étiqueter » est désactivé, avec une explication. */
  labelsRefused: boolean;
  /** Nombre de conversations cochées. */
  marked: number;
  /** La dernière action peut être annulée. */
  canUndo: boolean;
  /** La recherche est affichée à la place de la liste. */
  searching: boolean;
  /** Nombre de résultats de recherche affichés. */
  results: number;
  /** Le carnet d'adresses est affiché. */
  contactsView: boolean;
  /** Le carnet d'adresses affiché est vide (rien à exporter). Hors de la
   * vue Contacts : non, le carnet est relu en l'ouvrant. */
  contactsEmpty: boolean;
  /** Nombre de contacts visés (menu d'une ligne, cochés, fiche ouverte). */
  contactTargets: number;
  /** Nombre de contacts cochés. */
  contactsMarked: number;
  /** La section « Listes » de la vue Contacts est affichée. */
  listsView: boolean;
  /** L'agenda est affiché. */
  calendarView: boolean;
  /** Une liste est visée (menu d'une ligne, liste ouverte). */
  listTargets: number;
  /** Personne d'un message visée ([`AppState.targetPerson`]) : déjà dans
   * le carnet, inconnue du carnet, ou aucune. */
  person: PersonKind;
}

/** Nature d'une personne pour les commandes du carnet. */
function personKind(person: CorrespondentDto | null): PersonKind {
  if (person === null || person.address === "") return null;
  return person.contact !== null ? "contact" : "stranger";
}

/** Vue affichée dans les panneaux de liste et de lecture. */
export type ViewName = "mail" | "contacts" | "calendar" | "tasks";

class AppState {
  accounts = $state<AccountDto[]>([]);
  view = $state<ViewName>("mail");
  /** Contact dont le menu contextuel est ouvert (sinon : les cochés, ou
   * la fiche ouverte). */
  contactTarget = $state<number | null>(null);
  /** Liste dont le menu contextuel est ouvert (sinon : la liste ouverte). */
  listTarget = $state<number | null>(null);
  /** Liste dont la suppression est demandée (dialogue ouvert). */
  listToDelete = $state<number | null>(null);
  /** Contacts à ajouter à une liste (dialogue ouvert). */
  contactsToAdd = $state<number[]>([]);
  /** Personne d'un message dont le menu est ouvert (expéditeur,
   * destinataire, ligne de la liste). */
  personTarget = $state<CorrespondentDto | null>(null);
  selectedAccountId = $state<number | null>(null);
  dialog = $state<DialogName | null>(null);
  loadError = $state<string | null>(null);
  /** Nature de la rédaction ouverte. */
  composeKind = $state<ComposeKindDto>("new");
  /** File d'envoi du compte affiché dans la boîte d'envoi. */
  outbox = $state<OutboxItemDto[]>([]);
  outboxAccount = $state<number | null>(null);
  /** Brouillons du compte sélectionné (liste des brouillons). */
  drafts = $state<DraftsDto>({ local: [], remote: [] });
  /** Compte de la liste des brouillons affichée. */
  draftsAccount = $state<number | null>(null);
  /** Préférence « texte brut », affichée dans les paramètres. */
  plainText = $state(false);
  /** Dossier dont le menu a été ouvert (sinon : le dossier affiché). */
  folderTarget = $state<FolderDto | null>(null);
  /** Emplacement et nom proposés par la création de dossier ouverte. */
  newFolderPreset = $state<NewFolderPreset>({});
  /** La création de dossier ouverte vient de « Déplacer vers… » : les
   * conversations visées au moment du choix, déplacées une fois le
   * dossier créé (`null` : simple création). */
  moveAfterCreate = $state<FrozenTargets | null>(null);
  /** Échecs déjà signalés (identifiants dans la file). */
  #reported = new Set<number>();

  readonly selectedAccount = $derived(
    this.accounts.find((a) => a.id === this.selectedAccountId) ?? null,
  );

  accountById(id: number): AccountDto | null {
    return this.accounts.find((a) => a.id === id) ?? null;
  }

  /** Dossier visé par les commandes de dossier ([`AppContext.folder`]). */
  targetFolder(): FolderDto | null {
    if (this.folderTarget !== null) return this.folderTarget;
    const scope = mail.scope;
    if (scope.kind !== "mailbox" || this.selectedAccountId === null) return null;
    return (mail.folders[this.selectedAccountId] ?? []).find((f) => f.id === scope.id) ?? null;
  }

  context(): AppContext {
    if (this.view === "calendar" || this.view === "tasks") {
      // Courrier et carnet masqués : leurs commandes ne visent rien ;
      // celles de l'agenda non plus dans les tâches.
      return {
        selectedAccount: this.selectedAccount,
        folder: null,
        dialog: this.dialog,
        conversations: 0,
        reading: false,
        hasTargets: false,
        labelsRefused: false,
        marked: 0,
        canUndo: mail.lastAction !== null,
        searching: false,
        results: 0,
        contactsView: false,
        contactsEmpty: false,
        contactTargets: 0,
        contactsMarked: 0,
        listsView: false,
        listTargets: 0,
        person: null,
        calendarView: this.view === "calendar",
      };
    }
    if (this.view === "contacts") {
      // Courrier masqué : ses commandes ne visent rien ; section « Listes »
      // affichée : celles des contacts non plus.
      const listsView = lists.shown;
      return {
        selectedAccount: this.selectedAccount,
        folder: null,
        dialog: this.dialog,
        conversations: 0,
        reading: false,
        hasTargets: false,
        labelsRefused: false,
        marked: 0,
        canUndo: mail.lastAction !== null,
        searching: false,
        results: 0,
        contactsView: true,
        contactsEmpty: contacts.bookEmpty,
        contactTargets: listsView ? 0 : this.contactTargets().length,
        contactsMarked: listsView ? 0 : contacts.marked.length,
        listsView,
        listTargets: listsView && this.listTargetId() !== null ? 1 : 0,
        person: null,
        calendarView: false,
      };
    }
    return {
      selectedAccount: this.selectedAccount,
      folder: this.targetFolder(),
      dialog: this.dialog,
      conversations: mail.conversations.length,
      reading: mail.opened !== null,
      // Liste des résultats sans conversation ouverte : rien à viser (la
      // liste des conversations est masquée).
      hasTargets: search.active && mail.opened === null ? false : mail.targets().length > 0,
      labelsRefused: mail
        .targets()
        .some(
          (c) =>
            (mail.folders[c.account] ?? []).find((f) => f.id === c.mailbox)?.labels_refused ===
            true,
        ),
      marked: mail.marked.length,
      canUndo: mail.lastAction !== null,
      searching: search.active,
      results: search.hits.length,
      contactsView: false,
      contactsEmpty: false,
      contactTargets: 0,
      contactsMarked: 0,
      listsView: false,
      listTargets: 0,
      person: personKind(this.targetPerson()),
      calendarView: false,
    };
  }

  /** Personne visée par « Ajouter au carnet » et « Voir le contact » :
   * celle dont le menu est ouvert, sinon l'expéditeur du dernier message
   * de la conversation ouverte. */
  targetPerson(): CorrespondentDto | null {
    if (this.view !== "mail") return null;
    if (this.personTarget !== null) return this.personTarget;
    if (mail.opened === null) return null;
    return mail.messages.at(-1)?.from ?? null;
  }

  /** Personne visée, puis menu oublié (la commande l'a prise en charge). */
  takePerson(): CorrespondentDto | null {
    const person = this.targetPerson();
    this.personTarget = null;
    return person;
  }

  /** Contexte des commandes qui visent `person` (menu d'une personne). */
  contextForPerson(person: CorrespondentDto): AppContext {
    return { ...this.context(), person: personKind(person) };
  }

  /** Contacts visés par les commandes du carnet : celui dont le menu est
   * ouvert, sinon les cochés, sinon la fiche ouverte. */
  contactTargets(): number[] {
    return this.contactTarget !== null ? [this.contactTarget] : contacts.targets();
  }

  /** Contacts visés, puis menu d'une ligne oublié (la commande les a
   * pris en charge). */
  takeContactTargets(): number[] {
    const targets = this.contactTargets();
    this.contactTarget = null;
    return targets;
  }

  /** Liste visée par les commandes des listes : celle dont le menu est
   * ouvert, sinon la liste ouverte. */
  listTargetId(): number | null {
    return this.listTarget ?? lists.selectedId;
  }

  /** Liste visée, puis menu d'une ligne oublié. */
  takeListTarget(): number | null {
    const id = this.listTargetId();
    this.listTarget = null;
    return id;
  }

  /** Contexte des commandes qui visent la liste `id` (menu d'une ligne). */
  contextForList(id: number): AppContext {
    return { ...this.context(), listTargets: id > 0 ? 1 : 0 };
  }

  /** Contacts dont la suppression est demandée (dialogue ouvert). */
  contactsToDelete = $state<number[]>([]);

  /** Liste de tâches à renommer ou à supprimer (dialogue ouvert). */
  taskListTarget = $state<TaskListDto | null>(null);
  /** Tâche ouverte dans son dialogue (notes, échéance). */
  taskToEdit = $state<TaskDto | null>(null);
  /** Nouvelle tâche préremplie d'après un mail (fiche ouverte sans tâche
   * enregistrée). */
  taskFromMail = $state<TaskDraftDto | null>(null);
  /** Le mail d'origine de la tâche ouverte n'est plus là (signalé sur la
   * fiche). */
  taskMailMissing = $state(false);

  /** Affiche les tâches à la place du courrier : « Mes tâches » créée
   * d'office, avec son nom dans la langue de l'interface. */
  async showTasks(): Promise<void> {
    if (this.view === "tasks") return;
    this.view = "tasks";
    this.contactTarget = null;
    search.close();
    await tasks.show(m.tasks_default_list());
  }

  /** Dialogue d'une liste de tâches : renommer ou supprimer `list`. */
  openTaskList(dialog: "task-list-rename" | "task-list-delete", list: TaskListDto): void {
    this.taskListTarget = list;
    this.open(dialog);
  }

  /** Ouvre la tâche `id` (depuis la liste, l'agenda ou un rappel),
   * relue avec ses notes complètes ; un refus (tâche supprimée
   * entre-temps) s'affiche dans la vue Tâches ou dans l'agenda. */
  async openTaskById(id: number): Promise<void> {
    let task: TaskDto;
    try {
      task = await api.getTask(id, systemTimeZone());
    } catch (e) {
      if (this.view === "tasks") tasks.error = errorText(e);
      else calendar.error = errorText(e);
      return;
    }
    await this.openTask(task);
  }

  /** Dialogue de la tâche `task` : titre, notes, échéance. Une tâche
   * d'une page ne porte que le début de ses notes : relue d'abord, la
   * fiche ne montre ni n'enregistre jamais l'extrait. */
  async openTask(task: TaskDto): Promise<void> {
    if (task.notes_truncated) {
      await this.openTaskById(task.id);
      return;
    }
    this.taskToEdit = task;
    this.taskFromMail = null;
    this.taskMailMissing = false;
    this.open("task-edit");
  }

  /** Fiche d'une nouvelle tâche préremplie (`draft`, d'après un mail). */
  newTaskFromMail(draft: TaskDraftDto): void {
    this.taskToEdit = null;
    this.taskFromMail = draft;
    this.taskMailMissing = false;
    this.open("task-edit");
  }

  /** « Ouvrir le mail d'origine » de la tâche ouverte : courrier affiché
   * sur le mail, fiche fermée ; mail supprimé : signalé sur la fiche. */
  async openTaskMail(): Promise<void> {
    const link = this.taskToEdit?.mail ?? null;
    if (link === null) return;
    if (await openLinkedMail(link)) this.close();
    else this.taskMailMissing = true;
  }

  /** Affiche le carnet d'adresses à la place du courrier. */
  async showContacts(): Promise<void> {
    this.view = "contacts";
    search.close();
    await contacts.load();
  }

  /** Revient au courrier, relu : les noms tiennent compte des fiches
   * modifiées dans le carnet. */
  showMail(): void {
    const fromContacts = this.view === "contacts";
    this.view = "mail";
    this.contactTarget = null;
    if (fromContacts) void mail.reload();
  }

  /** Affiche l'agenda à la place du courrier, sur la période qui contient
   * aujourd'hui (ADR-018) ; déjà affiché : rien ne change. */
  async showCalendar(): Promise<void> {
    if (this.view === "calendar") return;
    this.view = "calendar";
    this.contactTarget = null;
    search.close();
    // Partage et invitations reçues : relus sans retarder l'affichage
    // (le serveur de l'agenda en ligne peut être lent).
    void calendarSharing.loadSupport();
    void calendarSharing.loadInvitations();
    await calendar.open();
  }

  /** « Ajouter à l'agenda » d'un fichier d'agenda joint (billet,
   * programme) : aperçu de l'import dans sa fenêtre, le courrier restant
   * affiché ; rien à ajouter ou refus : un message. */
  async addAttachmentToCalendar(message: number, part: string): Promise<void> {
    try {
      await calendar.loadCalendars();
      if (await calendarImport.fromAttachment(message, part, calendar.calendars)) {
        this.open("calendar-import");
      } else {
        mail.notice = { text: m.calendar_attachment_nothing(), undoable: false };
      }
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Crée les agendas principaux qui manquent (cet ordinateur, chaque
   * compte), nommés dans la langue de l'interface (ADR-011) ; au
   * démarrage et après l'ajout d'un compte. Un échec est sans
   * conséquence : réessayé au prochain démarrage. */
  async ensurePrimaryCalendars(): Promise<void> {
    try {
      await calendar.ensurePrimary({
        this_computer: m.calendar_primary_this_computer(),
        account: m.calendar_primary_account(),
      });
    } catch {
      // Rien à afficher : l'agenda reste lisible sans eux.
    }
  }

  /** Contexte des commandes qui visent le contact `id` (menu d'une
   * ligne). */
  contextFor(id: number): AppContext {
    return { ...this.context(), contactTargets: id > 0 ? 1 : 0 };
  }

  open(dialog: DialogName): void {
    this.dialog = dialog;
  }

  /** Ouvre la création d'un dossier, avec emplacement ou nom proposés ;
   * `move` : conversations relevées, à y déplacer. */
  openNewFolder(preset: NewFolderPreset, move: FrozenTargets | null = null): void {
    this.newFolderPreset = preset;
    this.moveAfterCreate = move;
    this.dialog = "new-folder";
  }

  /** Compte où créer le dossier : celui des conversations à déplacer, sinon
   * le compte sélectionné (qui ne change pas). */
  newFolderAccountId(): number | null {
    return this.moveAfterCreate?.targets[0]?.account ?? this.selectedAccountId;
  }

  /** Dossier créé : annoncé, ou conversations relevées déplacées dedans si
   * la création vient de « Déplacer vers… » ; puis liste des dossiers
   * relue. */
  async folderCreated(created: CreatedFolder): Promise<void> {
    const move = this.moveAfterCreate;
    const account = this.newFolderAccountId();
    this.close();
    if (move === null) {
      mail.notice = { text: m.action_folder_created({ folder: created.name }), undoable: false };
    } else if (created.id === null) {
      mail.notice = {
        text: m.action_folder_created_not_moved({ folder: created.name }),
        undoable: false,
      };
    } else {
      await mail.actOn(
        move,
        { kind: "move", mailbox: created.id },
        m.action_moved({ folder: created.name }),
      );
    }
    if (account !== null) await mail.loadFolders(account);
  }

  close(): void {
    this.dialog = null;
    this.folderTarget = null;
    this.newFolderPreset = {};
    this.moveAfterCreate = null;
    this.contactTarget = null;
    this.personTarget = null;
    this.listTarget = null;
    calendarManager.cancel();
    calendarImport.close();
  }

  /** Ouvre le dialogue d'un agenda : création (pour `owner`, cet
   * ordinateur par défaut) ou modification de `target`. */
  openCalendarForm(target: CalendarDto | null, owner?: CalendarOwnerDto): void {
    if (target === null) calendarManager.startCreate(owner);
    else calendarManager.startEdit(target);
    this.dialog = "calendar-edit";
  }

  /** Ouvre l'abonnement à un agenda publié par lien. */
  openCalendarSubscribe(): void {
    calendarManager.startSubscribe();
    this.dialog = "calendar-edit";
  }

  /** Ouvre la confirmation de suppression de `target` (son nombre
   * d'événements est lu) ; rien pour un agenda principal. */
  openCalendarDeletion(target: CalendarDto): void {
    if (target.primary) return;
    this.dialog = "calendar-delete";
    void calendarManager.startDelete(target);
  }

  /** Ouvre l'éditeur : nouveau message, réponse ou transfert. */
  async compose(
    kind: ComposeKindDto,
    account: number,
    message: ConversationMessage | null,
  ): Promise<void> {
    this.composeKind = kind;
    this.dialog = "compose";
    await compose.open(account, kind, message);
  }

  /** Relit la file d'un compte ; signale une fois chaque nouvel échec. */
  async refreshOutbox(account: number): Promise<void> {
    try {
      const items = await api.outbox(account);
      if (this.outboxAccount === account) this.outbox = items;
      for (const item of items) {
        if (item.state.state === "failed" && !this.#reported.has(item.id)) {
          this.#reported.add(item.id);
          mail.notice = {
            text: m.compose_send_failed({
              subject: item.subject || m.outbox_no_subject(),
              reason: failureLabel(item.state.failure),
            }),
            undoable: false,
          };
        }
      }
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Liste des brouillons d'un compte. */
  async showDrafts(account: number): Promise<void> {
    try {
      this.drafts = await api.listDrafts(account);
      this.draftsAccount = account;
      this.dialog = "drafts";
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Rouvre un brouillon enregistré dans l'éditeur. */
  async openDraft(id: number): Promise<void> {
    try {
      const draft = await api.openDraft(id);
      this.composeKind = "new";
      compose.resume(draft);
      this.dialog = "compose";
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Nouveau message portant l'événement `uid` de l'agenda `calendar` en
   * pièce jointe, du compte de l'agenda (« Sur cet ordinateur » : le
   * compte affiché, sinon le premier, choisi par Rust). Un refus remonte à
   * l'appelant (la fiche de l'événement l'affiche). */
  async mailEvent(calendar: number, uid: string): Promise<void> {
    const draft = await api.prepareEventMail(calendar, uid, this.selectedAccountId);
    this.composeKind = "new";
    compose.resume(draft);
    this.dialog = "compose";
  }

  /** Nouveau message « Mes disponibilités » : les moments libres des
   * prochains jours (heures de travail), lus par Rust dans l'agenda, du
   * compte affiché (sinon le premier). Sans compte, un message
   * l'explique. */
  async sendAvailability(): Promise<void> {
    const account = this.selectedAccountId ?? this.accounts[0]?.id ?? null;
    if (account === null) {
      mail.notice = { text: m.availability_no_account(), undoable: false };
      return;
    }
    const zone = systemTimeZone();
    try {
      const result = await api.calendarAvailability({
        first: parseIsoDate(civilDate(systemClock())),
        days: AVAILABILITY_DAYS,
        zone,
        minutes: AVAILABILITY_MAIL_MINUTES,
        account,
        attendees: [],
        exclude: null,
      });
      const text = availabilityMail(result.free, activeLocale(), zone);
      this.composeKind = "new";
      await compose.open(account, "new", null);
      compose.prefill(text.subject, text.text);
      this.dialog = "compose";
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Reprend un brouillon du dossier « Brouillons » écrit ailleurs. */
  async resumeRemoteDraft(account: number, message: number): Promise<void> {
    try {
      const draft = await api.prepareCompose(account, "resume", message, "");
      this.composeKind = "new";
      compose.resume(draft);
      this.dialog = "compose";
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  /** Reprend un envoi programmé pour le modifier. */
  async editScheduled(account: number, id: number): Promise<void> {
    try {
      const draft = await api.unscheduleSend(account, id);
      this.composeKind = "new";
      compose.resume(draft);
      this.dialog = "compose";
    } catch (e) {
      mail.notice = { text: errorText(e), undoable: false };
    }
  }

  async showOutbox(account: number): Promise<void> {
    this.outboxAccount = account;
    this.outbox = [];
    this.dialog = "outbox";
    await this.refreshOutbox(account);
  }

  async refreshAccounts(): Promise<void> {
    try {
      this.accounts = await api.listAccounts();
      performance.mark("norelly:accounts-listed");
      this.loadError = null;
      if (
        this.selectedAccountId !== null &&
        !this.accounts.some((a) => a.id === this.selectedAccountId)
      ) {
        this.selectedAccountId = null;
      }
      if (this.selectedAccountId === null) {
        this.selectedAccountId = this.accounts[0]?.id ?? null;
      }
      await Promise.all(this.accounts.map((a) => mail.loadFolders(a.id)));
    } catch (e) {
      this.loadError = errorText(e);
    }
  }
}

/** Exécute la commande `id` pour `person` (menu d'une personne d'un
 * message, d'une ligne de la liste). */
export async function runForPerson(id: string, person: CorrespondentDto): Promise<void> {
  const context = app.contextForPerson(person);
  app.personTarget = person;
  try {
    await registry.execute(id, context);
  } finally {
    app.personTarget = null;
  }
}

export const mail = new MailState(
  api,
  () => markSeenDelayMs(settings.current),
  // `getCurrentWindow` lève hors de Tauri (tests) : le focus est alors
  // inaccessible et seule la visibilité compte.
  windowPresence({
    isFocused: async () => api.isWindowFocused(),
    onFocusChanged: async (listener) => api.onWindowFocusChanged(listener),
  }),
);

export const search = new SearchState(api);

/** Agenda : vues jour et semaine, dans le fuseau du système et la langue
 * de l'interface. */
export const calendar = new CalendarState(api, { locale: () => activeLocale(), tasks: api });

/** Recherche dans l'agenda (champ de la barre de l'agenda, « / »). */
export const calendarSearch = new CalendarSearchState(api);

/** Gestion des agendas : créer, renommer, couleur, afficher, supprimer. */
export const calendarManager = new CalendarManager(api, calendar);

/** Tâches : listes et tâches de la liste choisie, échéances dans le
 * fuseau du système. */
export const tasks = new TasksState(api);
/** Partage des agendas en ligne et invitations reçues. */
export const calendarSharing = new CalendarSharing(api, calendar);
/** Import d'un agenda : aperçu d'un fichier, agenda de destination,
 * confirmation. */
export const calendarImport = new CalendarImportState(api, {
  defaultTaskList: () => m.tasks_default_list(),
});
/** Événement de l'agenda : création rapide, fiche, dialogue ; la grille
 * est relue après chaque enregistrement. Un nouvel événement va dans le
 * premier agenda affiché. La fiche d'un événement créé depuis un mail
 * rouvre ce mail ([`openLinkedMail`]). */
export const eventEditor = new EventEditorState(api, {
  zone: systemTimeZone,
  defaultCalendar: () => {
    // Jamais un agenda en lecture seule (abonné, ou en ligne sans droit
    // d'écriture).
    const writable = writableCalendars(calendar.calendars);
    return (writable.find((c) => c.visible) ?? writable[0])?.id ?? null;
  },
  // Rappel par défaut des réglages (lus au lancement).
  defaultReminder: () => settings.current?.default_reminder_minutes ?? null,
  onSaved: () => calendar.load(),
  openMail: (link) => openLinkedMail(link),
  // Réunions : invitations envoyées par le compte de l'agenda (sinon le
  // premier compte), dans la langue de l'interface.
  meeting: {
    api,
    defaultSender: (id) => defaultSender(id, calendar.calendars, app.accounts),
    locale: () => activeLocale(),
    invitationRoute: (id, account) => api.invitationRoute(id, account),
  },
  // « Envoyer par mail » : proposé dès qu'un compte peut envoyer.
  mail: {
    available: () => app.accounts.length > 0,
    send: (id, uid) => app.mailEvent(id, uid),
  },
});

/** Disponibilités des participants et créneaux proposés, dans le
 * dialogue d'une réunion. */
export const meetingAvailability = new MeetingAvailability(api, systemTimeZone);

/** Déplacer et redimensionner un événement à la souris dans les vues jour
 * et semaine ; même question de portée que le dialogue, grille relue
 * après l'enregistrement. */
export const eventDrag = new EventDrag(api, {
  zone: systemTimeZone,
  scope: eventEditor.scope,
  onSaved: () => calendar.load(),
});

/** Rouvre le mail d'origine d'un événement : courrier affiché sur le
 * dossier du mail, conversation ouverte ; faux s'il n'est plus là
 * (supprimé), sans rien changer. */
export async function openLinkedMail(link: MailLinkDto): Promise<boolean> {
  const conversation = await api.findLinkedMail(link);
  if (conversation === null) return false;
  const scope: ScopeDto = { kind: "mailbox", id: conversation.mailbox };
  app.showMail();
  app.selectedAccountId = conversation.account;
  search.close();
  await mail.show(scope);
  await mail.openConversation(conversation, scope);
  return true;
}

/** Expéditeur tel que cité dans la description : « Nom <adresse> ». */
function citedSender(from: CorrespondentDto | null): string {
  if (from === null) return m.common_unknown_sender();
  return from.name !== "" && from.name !== from.address
    ? `${from.name} <${from.address}>`
    : from.address;
}

/** « Créer un événement » : le dernier message de la conversation ouverte
 * (ou visée, ouverte d'abord) préremplit le dialogue d'un nouvel
 * événement (titre, citation, lien vers le mail, décidés par Rust), à
 * l'heure pleine qui suit, dans l'agenda affiché. */
async function createEventFromMessage(): Promise<void> {
  if (mail.opened === null) await mail.open();
  const message = mail.messages.at(-1);
  if (message === undefined) return;
  let prefill;
  try {
    prefill = await api.prepareEventFromMessage(
      message.id,
      m.event_from_mail_attribution({
        from: citedSender(message.from),
        date: longDate(message.date),
      }),
    );
  } catch (e) {
    mail.notice = { text: errorText(e), undoable: false };
    return;
  }
  await app.showCalendar();
  eventEditor.newEvent(calendar.today, calendar.nowMinutes, {
    title: prefill.title,
    description: prefill.description,
    mail: prefill.mail,
  });
}
/** « Créer une tâche » : le dernier message de la conversation ouverte
 * (ou visée, ouverte d'abord) préremplit la fiche d'une nouvelle tâche
 * (titre, notes citant l'expéditeur et la date, lien vers le mail,
 * décidés par Rust), dans la liste de tâches affichée. */
async function createTaskFromMessage(): Promise<void> {
  if (mail.opened === null) await mail.open();
  const message = mail.messages.at(-1);
  if (message === undefined) return;
  let prefill;
  try {
    prefill = await api.prepareTaskFromMessage(
      message.id,
      m.task_from_mail_attribution({
        from: citedSender(message.from),
        date: longDate(message.date),
      }),
    );
  } catch (e) {
    mail.notice = { text: errorText(e), undoable: false };
    return;
  }
  await app.showTasks();
  app.newTaskFromMail({
    title: prefill.title,
    notes: prefill.notes,
    due: null,
    mail: prefill.mail,
    repeat: { kind: "never" },
  });
}

/** Rappels de l'agenda : manqués présentés au lancement, rappels à
 * échéance notifiés, report et acquittement. */
export const reminders = new RemindersState(api, {
  zone: systemTimeZone,
  locale: () => activeLocale(),
});

/** Étiquettes de chaque compte, relues avec ses dossiers. */
export const labels = new LabelsState(api);
mail.onFolders = (account) => void labels.load(account);

/** Conversations visées à l'ouverture du dialogue « Étiqueter… » : ses
 * cases s'y appliquent, même après qu'une première a décoché la sélection. */
let labelTargets: FrozenTargets | null = null;

/** Dialogue « Étiqueter… » de la sélection. */
export const labelMenu = new LabelMenuState(api, (action, done) =>
  labelTargets === null ? Promise.resolve() : mail.actOn(labelTargets, action, done),
);

/** Réglages des étiquettes. */
export const labelSettings = new LabelSettingsState(api, labels);

/** Recherche des messages d'une étiquette (clic sur une pastille). */
export function searchLabel(label: LabelDto): void {
  app.showMail();
  void search.searchFor(labelQuery(label));
}

export const contacts = new ContactsState(api);

/** Formulaire d'ajout ou de modification d'un contact. */
export const contactForm = new ContactFormState(api);

/** Confirmation de suppression de contacts. */
export const contactDeletion = new DeleteContactsState(api);
export const contactImport = new ContactImportState(api);
export const contactExport = new ContactExportState(api);
export const contactDuplicates = new ContactDuplicatesState(api);
/** Synchronisation du carnet avec un serveur CardDAV. */
export const carddav = new CardDavState(api);
/** Agenda en ligne d'un compte (CalDAV). */
export const onlineCalendar = new OnlineCalendarState(api);

/** Listes de diffusion (section « Listes » de la vue Contacts). */
export const lists = new ContactListsState(api);

/** Formulaire de création ou de modification d'une liste. */
export const listForm = new ContactListFormState(api);

/** Ajout de contacts à une liste. */
export const addToList = new AddToListState(api);

/** Confirmation de suppression d'une liste. */
export const listDeletion = new DeleteContactListState(api);

export const settings = new SettingsState(api);

export const updates = new UpdatesState(api);

// Une action peut retirer un résultat (suppression, déplacement…).
mail.onActed = () => void search.refresh();

/** Ouvre la conversation du résultat sélectionné, dans son dossier. */
export async function openSelectedHit(): Promise<void> {
  const hit = search.selected;
  if (hit === null) return;
  const conversation = search.conversationOf(hit);
  if (conversation === null) return;
  await mail.openConversation(conversation, { kind: "mailbox", id: hit.mailbox });
}

/** Résultat suivant ou précédent ; ouvert si la lecture est affichée. */
async function stepHit(forward: boolean): Promise<void> {
  if (forward) search.next();
  else search.previous();
  if (mail.opened !== null) await openSelectedHit();
}

export const compose = new ComposeState(api);

export const app = new AppState();

export const registry = new CommandRegistry<AppContext>();

/** Compte des conversations visées par « déplacer » ; `null` s'il y en a
 * plusieurs (un dossier n'appartient qu'à un compte) ou aucune. */
export function moveAccount(): number | null {
  const all = mail.targets().map((c) => c.account);
  const accounts = all.filter((a, i) => all.indexOf(a) === i);
  return accounts.length === 1 ? (accounts[0] ?? null) : null;
}

/** Ouvre une page du site dans la langue de l'interface (les langues du
 * site sont celles de l'interface : une langue ajoutée à l'une sans
 * l'autre ne compile pas) ; un échec s'affiche dans la bande
 * d'information. */
async function openSitePage(page: SitePageDto): Promise<void> {
  try {
    await api.openSitePage(page, activeLocale());
  } catch (e) {
    mail.notice = { text: errorText(e), undoable: false };
  }
}

/** Messages de la conversation ouverte, dans l'ordre. */
function openedMessageIds(): number[] {
  return mail.messages.map((message) => message.id);
}

/** Actions que propose la carte d'invitation visée dans la conversation
 * ouverte (celle du dernier message ouvert qui en propose). */
export function openedInvitationActions(): InvitationAction[] {
  return invitationActions.available(openedMessageIds());
}

/** Commandes de base de l'application. Renvoie la fonction de retrait. */
export function registerAppCommands(): () => void {
  const offs = [
    registry.register({
      id: "palette.open",
      title: m.cmd_palette(),
      group: m.group_general(),
      shortcut: "Ctrl+K",
      inPalette: false,
      run: () => app.open("palette"),
    }),
    registry.register({
      id: "help.shortcuts",
      title: m.cmd_help(),
      group: m.group_general(),
      shortcut: "?",
      keywords: words(m.cmd_help_keywords()),
      run: () => app.open("help"),
    }),
    registry.register({
      id: "help.guide",
      title: m.cmd_help_guide(),
      group: m.group_general(),
      keywords: words(m.cmd_help_guide_keywords()),
      run: () => openSitePage("guide"),
    }),
    registry.register({
      id: "help.website",
      title: m.cmd_help_website(),
      group: m.group_general(),
      keywords: words(m.cmd_help_website_keywords()),
      run: () => openSitePage("home"),
    }),
    registry.register({
      id: "settings.open",
      title: m.cmd_settings(),
      group: m.group_general(),
      shortcut: "Ctrl+,",
      keywords: words(m.cmd_settings_keywords()),
      run: async () => {
        const prefs = await api.readingPreferences().catch(() => null);
        app.plainText = prefs?.prefer_plain_text ?? false;
        app.open("settings");
      },
    }),
    registry.register({
      id: "account.add",
      title: m.cmd_account_add(),
      group: m.group_accounts(),
      keywords: words(m.cmd_account_add_keywords()),
      run: () => app.open("add-account"),
    }),
    registry.register({
      id: "conversation.next",
      title: m.cmd_next(),
      group: m.group_reading(),
      shortcut: "j",
      when: (ctx) => (ctx.searching ? ctx.results > 0 : ctx.conversations > 0),
      run: () => (search.active ? stepHit(true) : mail.next()),
    }),
    registry.register({
      id: "conversation.previous",
      title: m.cmd_previous(),
      group: m.group_reading(),
      shortcut: "k",
      when: (ctx) => (ctx.searching ? ctx.results > 0 : ctx.conversations > 0),
      run: () => (search.active ? stepHit(false) : mail.previous()),
    }),
    registry.register({
      id: "conversation.open",
      title: m.cmd_open(),
      group: m.group_reading(),
      shortcut: "Enter",
      when: (ctx) => !ctx.reading && (ctx.searching ? ctx.results > 0 : ctx.conversations > 0),
      run: () => (search.active ? openSelectedHit() : mail.open()),
    }),
    registry.register({
      id: "conversation.back",
      title: m.cmd_back(),
      group: m.group_reading(),
      shortcut: "Escape",
      when: (ctx) => ctx.reading || ctx.searching,
      run: (ctx) => (ctx.reading ? mail.back() : search.close()),
    }),
    registry.register({
      id: "search.open",
      title: m.cmd_search(),
      group: m.group_reading(),
      shortcut: "/",
      keywords: words(m.cmd_search_keywords()),
      // Dans la vue affichée : les événements dans l'agenda, les
      // messages ailleurs.
      run: () => {
        if (app.view === "calendar") {
          calendarSearch.open();
          return;
        }
        app.showMail();
        search.open();
      },
    }),
    registry.register({
      id: "mailbox.unified",
      title: m.cmd_unified(),
      group: m.group_reading(),
      keywords: words(m.cmd_unified_keywords()),
      run: () => {
        app.showMail();
        return mail.show({ kind: "unified", role: "inbox" });
      },
    }),
    registry.register({
      id: "reading.plain-text",
      title: m.cmd_plain_text(),
      group: m.group_reading(),
      keywords: words(m.cmd_plain_text_keywords()),
      run: async () => {
        const prefs = await api.readingPreferences();
        await api.setPreferPlainText(!prefs.prefer_plain_text);
        if (mail.opened !== null) await mail.open();
      },
    }),
    registry.register({
      id: "reading.print",
      title: m.cmd_print(),
      group: m.group_reading(),
      shortcut: "Ctrl+P",
      keywords: words(m.cmd_print_keywords()),
      when: (ctx) => ctx.reading,
      run: async () => {
        // Le menu qui a lancé la commande se ferme d'abord ; la feuille
        // d'impression ne garde que la conversation ouverte
        // (`data-print-root`). Le corps reste dans son cadre isolé : rien
        // n'est rechargé ni relâché pour le papier.
        await tick();
        window.print();
      },
    }),
    registry.register({
      id: "action.archive",
      title: m.cmd_archive(),
      group: m.group_actions(),
      shortcut: "e",
      keywords: words(m.cmd_archive_keywords()),
      when: (ctx) => ctx.hasTargets,
      run: () => mail.act({ kind: "archive" }, m.action_archived()),
    }),
    registry.register({
      id: "action.delete",
      title: m.cmd_delete(),
      group: m.group_actions(),
      shortcut: "#",
      keywords: words(m.cmd_delete_keywords()),
      when: (ctx) => ctx.hasTargets,
      run: () => mail.act({ kind: "delete" }, m.action_deleted()),
    }),
    registry.register({
      id: "action.flag",
      title: m.cmd_flag(),
      group: m.group_actions(),
      shortcut: "s",
      keywords: words(m.cmd_flag_keywords()),
      when: (ctx) => ctx.hasTargets,
      run: () => {
        // Tout est déjà suivi : on retire le suivi ; sinon on l'ajoute.
        const value = !mail.targets().every((c) => c.flagged);
        return mail.act(
          { kind: "mark_flagged", value },
          value ? m.action_flagged() : m.action_unflagged(),
        );
      },
    }),
    registry.register({
      id: "action.mark-read",
      title: m.cmd_mark_read(),
      group: m.group_actions(),
      shortcut: "Shift+I",
      keywords: words(m.cmd_mark_read_keywords()),
      when: (ctx) => ctx.hasTargets,
      run: () => mail.act({ kind: "mark_seen", value: true }, m.action_marked_read()),
    }),
    registry.register({
      id: "action.mark-unread",
      title: m.cmd_mark_unread(),
      group: m.group_actions(),
      shortcut: "Shift+U",
      keywords: words(m.cmd_mark_unread_keywords()),
      when: (ctx) => ctx.hasTargets,
      run: () => mail.act({ kind: "mark_seen", value: false }, m.action_marked_unread()),
    }),
    registry.register({
      id: "action.move",
      title: m.cmd_move(),
      group: m.group_actions(),
      shortcut: "v",
      keywords: words(m.cmd_move_keywords()),
      when: (ctx) => ctx.hasTargets,
      run: () => {
        if (moveAccount() === null) {
          mail.notice = { text: m.action_one_account(), undoable: false };
          return;
        }
        app.open("move");
      },
    }),
    registry.register({
      id: "action.label",
      title: m.cmd_label(),
      group: m.group_actions(),
      shortcut: "l",
      keywords: words(m.cmd_label_keywords()),
      when: (ctx) => ctx.hasTargets && !ctx.labelsRefused,
      unavailable: (ctx) => (ctx.hasTargets && ctx.labelsRefused ? m.label_refused() : null),
      run: async () => {
        const targets = mail.captureTargets();
        labelTargets = targets;
        app.open("label");
        await labelMenu.load(
          targets.targets.map((c) => c.id),
          targets.scope,
        );
      },
    }),
    registry.register({
      id: "action.toggle-mark",
      title: m.cmd_toggle_mark(),
      group: m.group_actions(),
      shortcut: "x",
      keywords: words(m.cmd_toggle_mark_keywords()),
      when: (ctx) => ctx.conversations > 0 && !ctx.reading,
      run: () => mail.toggleMark(),
    }),
    registry.register({
      id: "selection.clear",
      title: m.cmd_clear_selection(),
      group: m.group_actions(),
      keywords: words(m.cmd_clear_selection_keywords()),
      when: (ctx) => ctx.marked > 0,
      run: () => mail.clearMarks(),
    }),
    registry.register({
      id: "action.undo",
      title: m.cmd_undo(),
      group: m.group_actions(),
      shortcut: "z",
      keywords: words(m.cmd_undo_keywords()),
      when: (ctx) => ctx.canUndo,
      run: () => mail.undo(),
    }),
    registry.register({
      id: "compose.new",
      title: m.cmd_compose(),
      group: m.group_compose(),
      shortcut: "c",
      keywords: words(m.cmd_compose_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: (ctx) =>
        ctx.selectedAccount ? app.compose("new", ctx.selectedAccount.id, null) : undefined,
    }),
    ...(
      [
        ["compose.reply", m.cmd_reply(), "r", "reply"],
        ["compose.reply-all", m.cmd_reply_all(), "a", "reply_all"],
        ["compose.forward", m.cmd_forward(), "f", "forward"],
      ] as const
    ).map(([id, title, shortcut, kind]) =>
      registry.register({
        id,
        title,
        group: m.group_compose(),
        shortcut,
        // Conversation ouverte, ou une seule visée dans la liste (menu
        // contextuel, raccourci) : elle est ouverte d'abord.
        when: (ctx) =>
          ctx.reading ? mail.messages.length > 0 : ctx.hasTargets && ctx.marked === 0,
        run: async () => {
          if (mail.opened === null) await mail.open();
          const message = mail.messages.at(-1);
          return message ? app.compose(kind, message.account, message) : undefined;
        },
      }),
    ),
    registry.register({
      id: "drafts.open",
      title: m.cmd_drafts(),
      group: m.group_compose(),
      keywords: words(m.cmd_drafts_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: (ctx) => (ctx.selectedAccount ? app.showDrafts(ctx.selectedAccount.id) : undefined),
    }),
    registry.register({
      id: "compose.outbox",
      title: m.cmd_outbox(),
      group: m.group_compose(),
      keywords: words(m.cmd_outbox_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: (ctx) => (ctx.selectedAccount ? app.showOutbox(ctx.selectedAccount.id) : undefined),
    }),
    registry.register({
      id: "account.archive-folder",
      title: m.cmd_archive_folder(),
      group: m.group_accounts(),
      keywords: words(m.cmd_archive_folder_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: () => app.open("archive-folder"),
    }),
    registry.register({
      id: "account.new-folder",
      title: m.cmd_new_folder(),
      group: m.group_accounts(),
      keywords: words(m.cmd_new_folder_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: () => app.openNewFolder({}),
    }),
    registry.register({
      id: "folder.new-subfolder",
      title: m.cmd_new_subfolder(),
      group: m.group_accounts(),
      keywords: words(m.cmd_new_subfolder_keywords()),
      when: (ctx) =>
        ctx.selectedAccount !== null && ctx.folder !== null && canHoldFolders(ctx.folder),
      run: (ctx) => app.openNewFolder({ parent: ctx.folder?.id ?? null }),
    }),
    registry.register({
      id: "folder.rename",
      title: m.cmd_rename_folder(),
      group: m.group_accounts(),
      keywords: words(m.cmd_rename_folder_keywords()),
      when: (ctx) =>
        ctx.selectedAccount !== null && ctx.folder !== null && isEditableFolder(ctx.folder),
      run: () => app.open("rename-folder"),
    }),
    registry.register({
      id: "folder.move",
      title: m.cmd_move_folder(),
      group: m.group_accounts(),
      keywords: words(m.cmd_move_folder_keywords()),
      when: (ctx) =>
        ctx.selectedAccount !== null && ctx.folder !== null && isEditableFolder(ctx.folder),
      run: () => app.open("move-folder"),
    }),
    registry.register({
      id: "folder.delete",
      title: m.cmd_delete_folder(),
      group: m.group_accounts(),
      keywords: words(m.cmd_delete_folder_keywords()),
      when: (ctx) =>
        ctx.selectedAccount !== null && ctx.folder !== null && isEditableFolder(ctx.folder),
      run: () => app.open("delete-folder"),
    }),
    registry.register({
      id: "mail.open",
      title: m.cmd_mail(),
      group: m.group_general(),
      shortcut: "Ctrl+1",
      keywords: words(m.cmd_mail_keywords()),
      run: () => app.showMail(),
    }),
    registry.register({
      id: "calendar.open",
      title: m.cmd_calendar(),
      group: m.group_calendar(),
      shortcut: "Ctrl+2",
      keywords: words(m.cmd_calendar_keywords()),
      run: () => app.showCalendar(),
    }),
    registry.register({
      id: "tasks.open",
      title: m.cmd_tasks(),
      group: m.group_tasks(),
      shortcut: "Ctrl+3",
      keywords: words(m.cmd_tasks_keywords()),
      run: () => app.showTasks(),
    }),
    registry.register({
      id: "tasks.new-list",
      title: m.cmd_tasks_new_list(),
      group: m.group_tasks(),
      keywords: words(m.cmd_tasks_new_list_keywords()),
      run: async () => {
        await app.showTasks();
        app.open("task-list-new");
      },
    }),
    registry.register({
      id: "calendar.reminders",
      title: m.cmd_calendar_reminders(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_reminders_keywords()),
      run: () => reminders.show(),
    }),
    registry.register({
      id: "calendar.toggle-tasks",
      title: m.cmd_calendar_toggle_tasks(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_toggle_tasks_keywords()),
      when: (ctx) => ctx.calendarView,
      run: () => calendar.setShowTasks(!calendar.showTasks),
    }),
    registry.register({
      id: "calendar.new",
      title: m.cmd_calendar_new(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_new_keywords()),
      run: async () => {
        await app.showCalendar();
        app.openCalendarForm(null);
      },
    }),
    registry.register({
      id: "calendar.import",
      title: m.cmd_calendar_import(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_import_keywords()),
      run: async () => {
        await app.showCalendar();
        try {
          // Jamais vers un agenda en lecture seule.
          const shown = await calendarImport.choose(
            m.calendar_import_pick_title(),
            m.calendar_import_pick_filter(),
            writableCalendars(calendar.calendars),
          );
          if (shown) app.open("calendar-import");
        } catch (e) {
          mail.notice = { text: errorText(e), undoable: false };
        }
      },
    }),
    registry.register({
      id: "calendar.subscribe",
      title: m.cmd_calendar_subscribe(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_subscribe_keywords()),
      run: async () => {
        await app.showCalendar();
        app.openCalendarSubscribe();
      },
    }),
    registry.register({
      id: "calendar.sync-online",
      title: m.cmd_calendar_sync_online(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_sync_online_keywords()),
      run: async () => {
        try {
          const report = await syncAllOnline(
            api,
            app.accounts.map((a) => a.id),
          );
          mail.notice = {
            text:
              report === null
                ? m.online_calendar_none_linked()
                : m.online_calendar_notice({ pulled: report.pulled, pushed: report.pushed }),
            undoable: false,
          };
          if (report !== null && report.pulled > 0) {
            void calendar.loadCalendars();
            void calendar.load();
          }
        } catch (e) {
          mail.notice = { text: errorText(e), undoable: false };
        }
      },
    }),
    registry.register({
      id: "calendar.send-availability",
      title: m.cmd_calendar_send_availability(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_send_availability_keywords()),
      run: () => app.sendAvailability(),
    }),
    registry.register({
      id: "calendar.today",
      title: m.cmd_calendar_today(),
      group: m.group_calendar(),
      shortcut: "t",
      keywords: words(m.cmd_calendar_today_keywords()),
      when: (ctx) => ctx.calendarView,
      run: () => calendar.goToday(),
    }),
    registry.register({
      id: "calendar.previous",
      title: m.cmd_calendar_previous(),
      group: m.group_calendar(),
      shortcut: "Alt+Left",
      keywords: words(m.cmd_calendar_previous_keywords()),
      when: (ctx) => ctx.calendarView,
      run: () => calendar.previous(),
    }),
    registry.register({
      id: "calendar.next",
      title: m.cmd_calendar_next(),
      group: m.group_calendar(),
      shortcut: "Alt+Right",
      keywords: words(m.cmd_calendar_next_keywords()),
      when: (ctx) => ctx.calendarView,
      run: () => calendar.next(),
    }),
    registry.register({
      id: "calendar.day",
      title: m.cmd_calendar_day(),
      group: m.group_calendar(),
      shortcut: "1",
      keywords: words(m.cmd_calendar_day_keywords()),
      run: async () => {
        await app.showCalendar();
        await calendar.setView("day");
      },
    }),
    registry.register({
      id: "calendar.week",
      title: m.cmd_calendar_week(),
      group: m.group_calendar(),
      shortcut: "2",
      keywords: words(m.cmd_calendar_week_keywords()),
      run: async () => {
        await app.showCalendar();
        await calendar.setView("week");
      },
    }),
    registry.register({
      id: "calendar.month",
      title: m.cmd_calendar_month(),
      group: m.group_calendar(),
      shortcut: "3",
      keywords: words(m.cmd_calendar_month_keywords()),
      run: async () => {
        await app.showCalendar();
        await calendar.setView("month");
      },
    }),
    registry.register({
      id: "calendar.agenda",
      title: m.cmd_calendar_agenda(),
      group: m.group_calendar(),
      shortcut: "4",
      keywords: words(m.cmd_calendar_agenda_keywords()),
      run: async () => {
        await app.showCalendar();
        await calendar.setView("agenda");
      },
    }),
    registry.register({
      id: "calendar.new-event",
      title: m.cmd_calendar_new_event(),
      group: m.group_calendar(),
      shortcut: "Shift+C",
      keywords: words(m.cmd_calendar_new_event_keywords()),
      run: async () => {
        await app.showCalendar();
        // Aujourd'hui à l'heure pleine suivante s'il est affiché, sinon le
        // premier jour affiché, à 9 h.
        const today = calendar.showsToday;
        eventEditor.newEvent(
          today ? calendar.today : (calendar.days[0] ?? calendar.today),
          today ? calendar.nowMinutes : 8 * 60,
        );
      },
    }),
    registry.register({
      id: "calendar.from-message",
      title: m.cmd_calendar_from_message(),
      group: m.group_calendar(),
      keywords: words(m.cmd_calendar_from_message_keywords()),
      // Comme « Répondre » : conversation ouverte, ou une seule visée dans
      // la liste (menu contextuel), ouverte d'abord.
      when: (ctx) => (ctx.reading ? mail.messages.length > 0 : ctx.hasTargets && ctx.marked === 0),
      run: () => createEventFromMessage(),
    }),
    registry.register({
      id: "tasks.from-message",
      title: m.cmd_tasks_from_message(),
      group: m.group_tasks(),
      keywords: words(m.cmd_tasks_from_message_keywords()),
      // Comme « Créer un événement » : conversation ouverte, ou une seule
      // visée dans la liste (menu contextuel), ouverte d'abord.
      when: (ctx) => (ctx.reading ? mail.messages.length > 0 : ctx.hasTargets && ctx.marked === 0),
      run: () => createTaskFromMessage(),
    }),
    ...(
      [
        ["accept", m.cmd_invitation_accept, m.cmd_invitation_accept_keywords],
        ["maybe", m.cmd_invitation_maybe, m.cmd_invitation_maybe_keywords],
        ["decline", m.cmd_invitation_decline, m.cmd_invitation_decline_keywords],
        ["propose-time", m.cmd_invitation_propose_time, m.cmd_invitation_propose_time_keywords],
        [
          "add-to-calendar",
          m.cmd_invitation_add_to_calendar,
          m.cmd_invitation_add_to_calendar_keywords,
        ],
        [
          "remove-from-calendar",
          m.cmd_invitation_remove_from_calendar,
          m.cmd_invitation_remove_from_calendar_keywords,
        ],
        [
          "accept-proposal",
          m.cmd_invitation_accept_proposal,
          m.cmd_invitation_accept_proposal_keywords,
        ],
        [
          "decline-proposal",
          m.cmd_invitation_decline_proposal,
          m.cmd_invitation_decline_proposal_keywords,
        ],
      ] as const
    ).map(([action, title, keywords]) =>
      registry.register({
        id: INVITATION_COMMANDS[action].id,
        title: title(),
        group: m.group_invitations(),
        shortcut: INVITATION_COMMANDS[action].shortcut,
        keywords: words(keywords()),
        // Seulement quand la carte d'un message de la conversation ouverte
        // propose l'action (d'après Rust) ; lancée sur cette carte.
        when: (ctx) => ctx.reading && openedInvitationActions().includes(action),
        run: async () => {
          await invitationActions.run(openedMessageIds(), action);
        },
      }),
    ),
    registry.register({
      id: "contacts.open",
      title: m.cmd_contacts(),
      group: m.group_contacts(),
      shortcut: "Ctrl+Shift+B",
      keywords: words(m.cmd_contacts_keywords()),
      run: () => app.showContacts(),
    }),
    registry.register({
      id: "contacts.new",
      title: m.cmd_contact_new(),
      group: m.group_contacts(),
      shortcut: "n",
      keywords: words(m.cmd_contact_new_keywords()),
      run: async () => {
        if (app.view !== "contacts") await app.showContacts();
        app.contactTarget = null;
        contactForm.reset(null);
        app.open("contact");
      },
    }),
    registry.register({
      id: "contacts.import",
      title: m.cmd_contacts_import(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contacts_import_keywords()),
      run: async () => {
        if (app.view !== "contacts") await app.showContacts();
        try {
          const shown = await contactImport.choose(
            m.contacts_import_pick_title(),
            m.contacts_import_pick_filter(),
          );
          if (shown) app.open("contact-import");
        } catch (e) {
          mail.notice = { text: errorText(e), undoable: false };
        }
      },
    }),
    registry.register({
      id: "contacts.export",
      title: m.cmd_contacts_export(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contacts_export_keywords()),
      when: (ctx) => !ctx.contactsEmpty,
      unavailable: (ctx) => (ctx.contactsEmpty ? m.contacts_export_unavailable_empty() : null),
      run: async () => {
        if (app.view !== "contacts") await app.showContacts();
        // Carnet vide découvert en l'ouvrant : pas de choix de format.
        if (contacts.bookEmpty) {
          mail.notice = { text: m.err_contact_export_empty(), undoable: false };
          return;
        }
        contactExport.open({ kind: "all" });
        app.open("contact-export");
      },
    }),
    registry.register({
      id: "contacts.export-selected",
      title: m.cmd_contacts_export_selected(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contacts_export_selected_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactTargets > 0,
      run: () => {
        const ids = app.takeContactTargets();
        if (ids.length === 0) return;
        contactExport.open({ kind: "contacts", ids });
        app.open("contact-export");
      },
    }),
    registry.register({
      id: "contacts.find-duplicates",
      title: m.cmd_contacts_find_duplicates(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contacts_find_duplicates_keywords()),
      run: async () => {
        if (app.view !== "contacts") await app.showContacts();
        app.open("contact-duplicates");
        await contactDuplicates.open();
      },
    }),
    registry.register({
      id: "contacts.carddav",
      title: m.cmd_contacts_carddav(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contacts_carddav_keywords()),
      run: async () => {
        if (app.view !== "contacts") await app.showContacts();
        app.open("carddav");
        await carddav.open();
      },
    }),
    registry.register({
      id: "contacts.edit",
      title: m.cmd_contact_edit(),
      group: m.group_contacts(),
      shortcut: "Shift+E",
      keywords: words(m.cmd_contact_edit_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactTargets === 1,
      run: async () => {
        const [id] = app.takeContactTargets();
        if (id === undefined) return;
        try {
          contactForm.reset(await api.getContact(id));
          app.open("contact");
        } catch (e) {
          mail.notice = { text: errorText(e), undoable: false };
        }
      },
    }),
    registry.register({
      id: "contacts.write",
      title: m.cmd_contact_write(),
      group: m.group_contacts(),
      shortcut: "w",
      keywords: words(m.cmd_contact_write_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactTargets > 0 && ctx.selectedAccount !== null,
      run: async (ctx) => {
        const account = ctx.selectedAccount;
        const recipients = await contacts.recipients(app.takeContactTargets());
        if (account === null || recipients.length === 0) return;
        await app.compose("new", account.id, null);
        await compose.addRecipients("to", recipients);
      },
    }),
    registry.register({
      id: "contacts.favorite",
      title: m.cmd_contact_favorite(),
      group: m.group_contacts(),
      shortcut: "Shift+S",
      keywords: words(m.cmd_contact_favorite_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactTargets === 1,
      run: async () => {
        const [id] = app.takeContactTargets();
        if (id === undefined) return;
        if (contacts.selectedId !== id) await contacts.select(id);
        const name = contacts.selected?.name ?? "";
        const favorite = await contacts.toggleFavorite();
        if (favorite === null) {
          if (contacts.error !== null) mail.notice = { text: contacts.error, undoable: false };
          return;
        }
        mail.notice = {
          text: favorite
            ? m.contacts_notice_favorited({ name })
            : m.contacts_notice_unfavorited({ name }),
          undoable: false,
        };
      },
    }),
    registry.register({
      id: "contacts.delete",
      title: m.cmd_contact_delete(),
      group: m.group_contacts(),
      shortcut: "Delete",
      keywords: words(m.cmd_contact_delete_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactTargets > 0,
      run: () => {
        app.contactsToDelete = app.takeContactTargets();
        contactDeletion.reset();
        app.open("delete-contacts");
      },
    }),
    registry.register({
      id: "contacts.add-to-list",
      title: m.cmd_contact_add_to_list(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contact_add_to_list_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactTargets > 0,
      run: async () => {
        app.contactsToAdd = app.takeContactTargets();
        app.open("add-to-list");
        await addToList.open();
      },
    }),
    registry.register({
      id: "lists.new",
      title: m.cmd_list_new(),
      group: m.group_contacts(),
      keywords: words(m.cmd_list_new_keywords()),
      run: async () => {
        if (app.view !== "contacts") await app.showContacts();
        if (!lists.shown) await lists.show(true);
        app.listTarget = null;
        listForm.reset(null);
        app.open("contact-list");
      },
    }),
    registry.register({
      id: "lists.edit",
      title: m.cmd_list_edit(),
      group: m.group_contacts(),
      keywords: words(m.cmd_list_edit_keywords()),
      when: (ctx) => ctx.listsView && ctx.listTargets === 1,
      run: async () => {
        const id = app.takeListTarget();
        if (id === null) return;
        try {
          listForm.reset(await api.getContactList(id));
          app.open("contact-list");
        } catch (e) {
          mail.notice = { text: errorText(e), undoable: false };
        }
      },
    }),
    registry.register({
      id: "lists.write",
      title: m.cmd_list_write(),
      group: m.group_contacts(),
      keywords: words(m.cmd_list_write_keywords()),
      when: (ctx) => ctx.listsView && ctx.listTargets === 1 && ctx.selectedAccount !== null,
      run: async (ctx) => {
        const account = ctx.selectedAccount;
        const id = app.takeListTarget();
        if (account === null || id === null) return;
        await app.compose("new", account.id, null);
        await compose.addList("to", id);
      },
    }),
    registry.register({
      id: "lists.delete",
      title: m.cmd_list_delete(),
      group: m.group_contacts(),
      keywords: words(m.cmd_list_delete_keywords()),
      when: (ctx) => ctx.listsView && ctx.listTargets === 1,
      run: () => {
        app.listToDelete = app.takeListTarget();
        listDeletion.reset();
        app.open("delete-contact-list");
      },
    }),
    registry.register({
      id: "contacts.add-person",
      title: m.cmd_person_add(),
      group: m.group_contacts(),
      keywords: words(m.cmd_person_add_keywords()),
      when: (ctx) => ctx.person === "stranger",
      run: () => {
        const person = app.takePerson();
        if (person === null) return;
        contactForm.prefill(person);
        app.open("contact");
      },
    }),
    registry.register({
      id: "contacts.show-person",
      title: m.cmd_person_show(),
      group: m.group_contacts(),
      keywords: words(m.cmd_person_show_keywords()),
      when: (ctx) => ctx.person === "contact",
      run: async () => {
        const id = app.takePerson()?.contact ?? null;
        if (id === null) return;
        await app.showContacts();
        await contacts.select(id);
      },
    }),
    registry.register({
      id: "contacts.clear-selection",
      title: m.cmd_contacts_clear_selection(),
      group: m.group_contacts(),
      keywords: words(m.cmd_contacts_clear_selection_keywords()),
      when: (ctx) => ctx.contactsView && ctx.contactsMarked > 0,
      run: () => contacts.clearMarks(),
    }),
    registry.register({
      id: "account.sync",
      title: m.cmd_sync(),
      group: m.group_accounts(),
      keywords: words(m.cmd_sync_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: (ctx) => (ctx.selectedAccount ? api.syncAccount(ctx.selectedAccount.id) : undefined),
    }),
    registry.register({
      id: "account.reconnect",
      title: m.cmd_account_reconnect(),
      group: m.group_accounts(),
      keywords: words(m.cmd_account_reconnect_keywords()),
      when: (ctx) => (ctx.selectedAccount?.oauth_provider ?? null) !== null,
      run: (ctx) => (ctx.selectedAccount ? mail.reconnect(ctx.selectedAccount.id) : undefined),
    }),
    registry.register({
      id: "account.change-password",
      title: m.cmd_account_change_password(),
      group: m.group_accounts(),
      keywords: words(m.cmd_account_change_password_keywords()),
      when: (ctx) => ctx.selectedAccount !== null && ctx.selectedAccount.oauth_provider === null,
      run: () => app.open("change-password"),
    }),
    registry.register({
      id: "account.change-servers",
      title: m.cmd_account_change_servers(),
      group: m.group_accounts(),
      keywords: words(m.cmd_account_change_servers_keywords()),
      when: (ctx) => ctx.selectedAccount !== null && ctx.selectedAccount.oauth_provider === null,
      run: () => app.open("change-servers"),
    }),
    registry.register({
      id: "account.remove",
      title: m.cmd_account_remove(),
      group: m.group_accounts(),
      keywords: words(m.cmd_account_remove_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: () => app.open("remove-account"),
    }),
    registry.register({
      id: "account.online-calendar",
      title: m.cmd_account_online_calendar(),
      group: m.group_accounts(),
      keywords: words(m.cmd_account_online_calendar_keywords()),
      when: (ctx) => ctx.selectedAccount !== null,
      run: async (ctx) => {
        const account = ctx.selectedAccount;
        if (account === null) return;
        app.open("online-calendar");
        await onlineCalendar.open(account.id);
      },
    }),
  ];
  return () => offs.forEach((off) => off());
}
