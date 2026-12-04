// Actions proposées à la souris (barre d'actions, survol des lignes, menu
// contextuel). Elles ne font qu'exécuter des commandes du registre
// (ADR-005) : mêmes conditions, mêmes effets que les raccourcis.

import type { Component } from "svelte";
import ArchiveIcon from "@lucide/svelte/icons/archive";
import TrashIcon from "@lucide/svelte/icons/trash-2";
import FolderInputIcon from "@lucide/svelte/icons/folder-input";
import FlagIcon from "@lucide/svelte/icons/flag";
import FlagOffIcon from "@lucide/svelte/icons/flag-off";
import TagIcon from "@lucide/svelte/icons/tag";
import MailOpenIcon from "@lucide/svelte/icons/mail-open";
import MailIcon from "@lucide/svelte/icons/mail";
import ReplyIcon from "@lucide/svelte/icons/reply";
import ReplyAllIcon from "@lucide/svelte/icons/reply-all";
import ForwardIcon from "@lucide/svelte/icons/forward";
import FileTextIcon from "@lucide/svelte/icons/file-text";
import PrinterIcon from "@lucide/svelte/icons/printer";
import ChevronUpIcon from "@lucide/svelte/icons/chevron-up";
import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
import EyeIcon from "@lucide/svelte/icons/eye";
import UserPenIcon from "@lucide/svelte/icons/user-pen";
import SquarePenIcon from "@lucide/svelte/icons/square-pen";
import StarIcon from "@lucide/svelte/icons/star";
import StarOffIcon from "@lucide/svelte/icons/star-off";
import UserPlusIcon from "@lucide/svelte/icons/user-plus";
import BookUserIcon from "@lucide/svelte/icons/book-user";
import ListPlusIcon from "@lucide/svelte/icons/list-plus";
import DownloadIcon from "@lucide/svelte/icons/download";
import ImportIcon from "@lucide/svelte/icons/import";
import PencilIcon from "@lucide/svelte/icons/pencil";
import UsersIcon from "@lucide/svelte/icons/users";
import CloudSyncIcon from "@lucide/svelte/icons/cloud-sync";
import FolderPlusIcon from "@lucide/svelte/icons/folder-plus";
import FolderXIcon from "@lucide/svelte/icons/folder-x";
import BookOpenIcon from "@lucide/svelte/icons/book-open";
import KeyboardIcon from "@lucide/svelte/icons/keyboard";
import GlobeIcon from "@lucide/svelte/icons/globe";
import InboxIcon from "@lucide/svelte/icons/inbox";
import CalendarIcon from "@lucide/svelte/icons/calendar";
import ListTodoIcon from "@lucide/svelte/icons/list-todo";
import CalendarCheckIcon from "@lucide/svelte/icons/calendar-check";
import CalendarDayIcon from "@lucide/svelte/icons/calendar-1";
import CalendarRangeIcon from "@lucide/svelte/icons/calendar-range";
import CalendarPlusIcon from "@lucide/svelte/icons/calendar-plus";
import CalendarDaysIcon from "@lucide/svelte/icons/calendar-days";
import ListIcon from "@lucide/svelte/icons/list";
import SearchIcon from "@lucide/svelte/icons/search";
import ChevronLeftIcon from "@lucide/svelte/icons/chevron-left";
import ChevronRightIcon from "@lucide/svelte/icons/chevron-right";
import BellIcon from "@lucide/svelte/icons/bell";
import CheckIcon from "@lucide/svelte/icons/check";
import CircleHelpIcon from "@lucide/svelte/icons/circle-help";
import XIcon from "@lucide/svelte/icons/x";
import CalendarClockIcon from "@lucide/svelte/icons/calendar-clock";
import CalendarXIcon from "@lucide/svelte/icons/calendar-x";
import RssIcon from "@lucide/svelte/icons/rss";
import CalendarSyncIcon from "@lucide/svelte/icons/calendar-sync";
import { m } from "./paraglide/messages.js";
import type { FolderDto } from "./ipc/api";
import type { CalendarViewName } from "./calendar.svelte";
import { isEditableFolder } from "./folder-edit.svelte";
import { canHoldFolders } from "./new-folder.svelte";
import { INVITATION_COMMANDS, type InvitationAction } from "./invitation-actions.svelte";

export interface VisibleAction {
  /** Identifiant de la commande du registre. */
  command: string;
  icon: Component<{ size?: number; "aria-hidden"?: "true" }>;
  /** Libellé selon l'état ; sinon, le titre de la commande. */
  label?: () => string;
  /** Rang de maintien quand la place manque (1 : gardé le plus
   * longtemps) ; les autres passent dans « Plus… ». */
  priority?: number;
  /** Groupe dans un menu : un séparateur entre deux groupes. */
  section?: number;
}

/** État d'une conversation qui choisit les bascules proposées. */
export interface ActionSubject {
  unread: number;
  flagged: boolean;
}

const archive: VisibleAction = { command: "action.archive", icon: ArchiveIcon };
const remove: VisibleAction = { command: "action.delete", icon: TrashIcon };
const move: VisibleAction = { command: "action.move", icon: FolderInputIcon };
const label: VisibleAction = { command: "action.label", icon: TagIcon };
/** Créer un événement de l'agenda depuis le mail (dialogue prérempli). */
const createEvent: VisibleAction = { command: "calendar.from-message", icon: CalendarPlusIcon };
/** Créer une tâche depuis le mail (fiche préremplie). */
const createTask: VisibleAction = { command: "tasks.from-message", icon: ListTodoIcon };

/** Bascule lu / non lu : propose l'état inverse de la conversation. */
function readToggle(subject: ActionSubject | null): VisibleAction {
  return subject !== null && subject.unread > 0
    ? { command: "action.mark-read", icon: MailOpenIcon }
    : { command: "action.mark-unread", icon: MailIcon };
}

function flagToggle(subject: ActionSubject | null): VisibleAction {
  const flagged = subject?.flagged ?? false;
  return {
    command: "action.flag",
    icon: flagged ? FlagOffIcon : FlagIcon,
    label: flagged ? m.action_unfollow : m.action_follow,
  };
}

/** Personne d'un message pour les commandes du carnet : déjà dans le
 * carnet, inconnue du carnet, ou aucune. */
export type PersonKind = "contact" | "stranger" | null;

/** Actions sur une personne d'un message (son menu) : l'ajouter au
 * carnet, ou voir sa fiche si elle y est déjà. */
export function personActions(person: PersonKind): VisibleAction[] {
  if (person === "stranger") return [{ command: "contacts.add-person", icon: UserPlusIcon }];
  if (person === "contact") return [{ command: "contacts.show-person", icon: BookUserIcon }];
  return [];
}

/** Actions sur une personne, en dernier groupe d'un menu. */
const personSection = (person: PersonKind, section: number): VisibleAction[] =>
  personActions(person).map((a) => ({ ...a, section }));

/** Icône de chaque action d'une carte d'invitation. */
const INVITATION_ICONS: Record<InvitationAction, VisibleAction["icon"]> = {
  accept: CheckIcon,
  maybe: CircleHelpIcon,
  decline: XIcon,
  "propose-time": CalendarClockIcon,
  "add-to-calendar": CalendarPlusIcon,
  "remove-from-calendar": CalendarXIcon,
  "accept-proposal": CheckIcon,
  "decline-proposal": XIcon,
};

/** Actions que propose la carte d'invitation du message ouvert, comme
 * ses boutons. */
export function invitationMenuActions(actions: InvitationAction[]): VisibleAction[] {
  return actions.map((action) => ({
    command: INVITATION_COMMANDS[action].id,
    icon: INVITATION_ICONS[action],
  }));
}

/** Barre du mail ouvert : actions principales, libellées, et actions
 * secondaires du menu « Plus… » (d'abord celles que propose la carte
 * d'invitation du message ouvert, `invitation` ; à la fin l'expéditeur du
 * dernier message, `person`). Sur deux rangées (`rows`) au besoin, pour garder les cinq
 * actions principales visibles avec les largeurs de panneaux par défaut. */
export function readerActions(
  subject: ActionSubject | null,
  person: PersonKind = null,
  invitation: InvitationAction[] = [],
): {
  primary: VisibleAction[];
  more: VisibleAction[];
  rows: number;
} {
  return {
    rows: 2,
    primary: [
      { command: "compose.reply", icon: ReplyIcon, priority: 1 },
      { command: "compose.reply-all", icon: ReplyAllIcon, priority: 5 },
      { command: "compose.forward", icon: ForwardIcon, priority: 4 },
      { ...archive, priority: 2 },
      { ...remove, priority: 3 },
    ],
    more: [
      ...invitationMenuActions(invitation).map((a) => ({ ...a, section: 1 })),
      { ...readToggle(subject), section: 2 },
      { ...flagToggle(subject), section: 2 },
      { ...label, section: 2 },
      { ...move, section: 2 },
      { ...createEvent, section: 2 },
      { ...createTask, section: 2 },
      { command: "reading.plain-text", icon: FileTextIcon, section: 3 },
      { command: "reading.print", icon: PrinterIcon, section: 3 },
      { command: "conversation.previous", icon: ChevronUpIcon, section: 4 },
      { command: "conversation.next", icon: ChevronDownIcon, section: 4 },
      ...personSection(person, 5),
    ],
  };
}

/** Barre des conversations cochées : les deux bascules lu / non lu sont
 * proposées (sélection mêlée). */
export function bulkActions(): { primary: VisibleAction[]; more: VisibleAction[] } {
  return {
    primary: [
      { ...archive, priority: 1 },
      { ...remove, priority: 2 },
      { command: "action.mark-read", icon: MailOpenIcon, priority: 3 },
      { command: "action.mark-unread", icon: MailIcon, priority: 4 },
      { ...move, priority: 5 },
    ],
    more: [{ command: "action.flag", icon: FlagIcon }, label],
  };
}

/** État résumé des conversations visées, tel que les commandes le
 * traitent : suivies si toutes le sont, non lues si une l'est. */
export function subjectOf(targets: ActionSubject[]): ActionSubject | null {
  if (targets.length === 0) return null;
  return {
    unread: targets.some((t) => t.unread > 0) ? 1 : 0,
    flagged: targets.every((t) => t.flagged),
  };
}

/** Menu contextuel d'une ligne : ouvrir, puis les actions de la barre du
 * mail ouvert (créer un événement ou une tâche avec répondre et
 * transférer), en
 * groupes, puis le dernier expéditeur (`person`). */
export function menuActions(
  subject: ActionSubject | null,
  person: PersonKind = null,
): VisibleAction[] {
  return [
    { command: "conversation.open", icon: EyeIcon, section: 0 },
    { command: "compose.reply", icon: ReplyIcon, section: 1 },
    { command: "compose.reply-all", icon: ReplyAllIcon, section: 1 },
    { command: "compose.forward", icon: ForwardIcon, section: 1 },
    { ...createEvent, section: 1 },
    { ...createTask, section: 1 },
    { ...archive, section: 2 },
    { ...remove, section: 2 },
    { ...readToggle(subject), section: 3 },
    { ...flagToggle(subject), section: 3 },
    { ...label, section: 3 },
    { ...move, section: 3 },
    ...personSection(person, 4),
  ];
}

/** État d'un contact qui choisit la bascule de favori. */
export interface ContactSubject {
  favorite: boolean;
}

const writeContact: VisibleAction = { command: "contacts.write", icon: SquarePenIcon };
const editContact: VisibleAction = { command: "contacts.edit", icon: UserPenIcon };
const deleteContact: VisibleAction = { command: "contacts.delete", icon: TrashIcon };
const addToList: VisibleAction = { command: "contacts.add-to-list", icon: ListPlusIcon };
const writeList: VisibleAction = { command: "lists.write", icon: SquarePenIcon };
const editList: VisibleAction = { command: "lists.edit", icon: PencilIcon };
const deleteList: VisibleAction = { command: "lists.delete", icon: TrashIcon };

/** Bascule de favori : propose l'état inverse du contact. */
function favoriteToggle(subject: ContactSubject | null): VisibleAction {
  const favorite = subject?.favorite ?? false;
  return {
    command: "contacts.favorite",
    icon: favorite ? StarOffIcon : StarIcon,
    label: favorite ? m.contacts_unfavorite : m.contacts_favorite,
  };
}

/** Barre de la fiche ouverte et son menu « Plus… ». */
export function contactsToolbar(subject: ContactSubject | null): {
  primary: VisibleAction[];
  more: VisibleAction[];
} {
  return {
    primary: [
      { ...writeContact, priority: 1 },
      { ...editContact, priority: 2 },
      { ...deleteContact, priority: 3 },
    ],
    more: [favoriteToggle(subject), addToList],
  };
}

/** Menu contextuel d'une ligne de la liste des contacts. */
export function contactMenuActions(subject: ContactSubject | null): VisibleAction[] {
  return [
    { ...editContact, section: 0 },
    { ...writeContact, section: 0 },
    { ...favoriteToggle(subject), section: 0 },
    { ...addToList, section: 0 },
    { ...deleteContact, section: 1 },
  ];
}

/** Barre des contacts cochés. */
export function contactBulkActions(): { primary: VisibleAction[]; more: VisibleAction[] } {
  return {
    primary: [
      { ...writeContact, priority: 1 },
      { ...deleteContact, priority: 2 },
      {
        command: "contacts.export-selected",
        icon: DownloadIcon,
        label: m.contacts_export_button,
        priority: 3,
      },
    ],
    more: [addToList],
  };
}

/** Menu d'un dossier (« ⋯ » et clic droit) : seulement ce qui a un sens
 * pour lui. Un dossier spécial ne se renomme, ne se déplace ni ne se
 * supprime ; rien ne se range dans un dossier virtuel (Rust refuse aussi). */
export function folderMenuActions(folder: FolderDto): VisibleAction[] {
  const subfolder: VisibleAction[] = canHoldFolders(folder)
    ? [{ command: "folder.new-subfolder", icon: FolderPlusIcon, section: 0 }]
    : [];
  if (!isEditableFolder(folder)) return subfolder;
  return [
    ...subfolder,
    { command: "folder.rename", icon: PencilIcon, section: 1 },
    { command: "folder.move", icon: FolderInputIcon, section: 1 },
    { command: "folder.delete", icon: FolderXIcon, section: 2 },
  ];
}

/** Actions rapides au survol d'une ligne de la liste. */
export function rowActions(subject: ActionSubject | null): VisibleAction[] {
  return [archive, remove, readToggle(subject)];
}

/**
 * Nombre de rangées occupées par des boutons de largeurs `widths`, dans
 * l'ordre de la barre, quand chaque rangée offre `available` px et que les
 * boutons passent à la ligne suivante dès qu'ils ne tiennent plus.
 */
function rowsNeeded(widths: number[], available: number, gap: number): number {
  let rows = 0;
  let line = 0;
  for (const width of widths) {
    if (rows > 0 && line + gap + width <= available) {
      line += gap + width;
    } else {
      rows += 1;
      line = width;
    }
  }
  return rows;
}

/**
 * Boutons gardés visibles dans une largeur donnée : par priorité
 * croissante, tant qu'ils tiennent sur `rows` rangées (une par défaut)
 * avec le bouton « Plus… » (`moreWidth`, en dernier) et les espaces
 * (`gap`) ; le passage à la ligne suit l'ordre de la barre. Le plus
 * prioritaire reste toujours. Sans action secondaire (`secondary` faux),
 * « Plus… » ne compte que s'il sert : tout reste visible si tout tient
 * sans lui. Largeur disponible nulle (pas encore mesurée) : tout reste
 * visible. Une action absente (`absent`, non affichée) ne compte pas et
 * n'est jamais visible.
 */
export function fitByPriority(
  items: { width: number; priority: number; absent?: boolean }[],
  available: number,
  moreWidth: number,
  gap: number,
  secondary = true,
  rows = 1,
): boolean[] {
  const present = items.map((item) => item.absent !== true);
  if (available <= 0) return present;
  const fits = (visible: boolean[], more: boolean): boolean => {
    const widths = items.filter((_, i) => visible[i]).map((item) => item.width);
    return rowsNeeded(more ? [...widths, moreWidth] : widths, available, gap) <= rows;
  };
  if (!secondary && fits(present, false)) return present;
  const order = items
    .map((item, index) => ({ ...item, index }))
    .filter((item) => item.absent !== true);
  order.sort((a, b) => a.priority - b.priority);
  const visible = items.map(() => false);
  for (const [rank, item] of order.entries()) {
    visible[item.index] = true;
    if (rank > 0 && !fits(visible, true)) {
      visible[item.index] = false;
      break;
    }
  }
  return visible;
}

/** Barre d'une liste de diffusion ouverte. */
export function contactListToolbar(): { primary: VisibleAction[]; more: VisibleAction[] } {
  return {
    primary: [
      { ...writeList, priority: 1 },
      { ...editList, priority: 2 },
      { ...deleteList, priority: 3 },
    ],
    more: [],
  };
}

/** Menu contextuel d'une ligne de la section « Listes ». */
export function contactListMenuActions(): VisibleAction[] {
  return [
    { ...editList, section: 0 },
    { ...writeList, section: 0 },
    { ...deleteList, section: 1 },
  ];
}

/** En-tête de la vue Contacts, à côté de « Nouveau contact » : « Exporter… »
 * puis « Importer… » passent dans « Plus… » si la place manque ;
 * « Rechercher les doublons… » et « Synchroniser avec un serveur… »,
 * rares, y sont toujours. */
export function contactsHeaderActions(): { primary: VisibleAction[]; more: VisibleAction[] } {
  return {
    primary: [
      { command: "lists.new", icon: ListPlusIcon, priority: 1 },
      {
        command: "contacts.import",
        icon: ImportIcon,
        label: m.contacts_import_button,
        priority: 2,
      },
      {
        command: "contacts.export",
        icon: DownloadIcon,
        label: m.contacts_export_button,
        priority: 3,
      },
    ],
    more: [
      { command: "contacts.find-duplicates", icon: UsersIcon },
      { command: "contacts.carddav", icon: CloudSyncIcon },
    ],
  };
}

/** Bascule en haut du panneau de navigation (ADR-018) : le courrier,
 * l'agenda, puis les tâches. */
export function viewSwitchActions(): VisibleAction[] {
  return [
    { command: "mail.open", icon: InboxIcon, label: m.sidebar_mail },
    { command: "calendar.open", icon: CalendarIcon, label: m.sidebar_calendar },
    { command: "tasks.open", icon: ListTodoIcon, label: m.sidebar_tasks },
  ];
}

/** Vue ouverte par chaque bouton de la bascule. */
const SWITCH_VIEWS: Record<string, "mail" | "calendar" | "tasks"> = {
  "mail.open": "mail",
  "calendar.open": "calendar",
  "tasks.open": "tasks",
};

/** Le bouton de la bascule est pressé quand il ouvre la vue affichée : en
 * vue Contacts (qui a sa propre entrée), aucun ne l'est. */
export function viewSwitchPressed(
  command: string,
  view: "mail" | "contacts" | "calendar" | "tasks",
): boolean {
  return SWITCH_VIEWS[command] === view;
}

/** Libellés de « précédent » et « suivant » selon la vue (le planning
 * avance d'une semaine). */
const CALENDAR_STEPS: Record<CalendarViewName, { previous: () => string; next: () => string }> = {
  day: { previous: m.calendar_previous_day, next: m.calendar_next_day },
  week: { previous: m.calendar_previous_week, next: m.calendar_next_week },
  month: { previous: m.calendar_previous_month, next: m.calendar_next_month },
  agenda: { previous: m.calendar_previous_week, next: m.calendar_next_week },
};

/** Barre de l'agenda : revenir à aujourd'hui, période précédente et
 * suivante (libellées selon la vue), le choix de la vue (jour, semaine,
 * mois, planning), le champ de recherche des événements (« / » cherche
 * dans la vue affichée), puis les rappels (à venir et manqués). */
export function calendarToolbar(view: CalendarViewName): {
  navigation: VisibleAction[];
  views: VisibleAction[];
  search: VisibleAction;
  /** Afficher ou masquer les tâches à échéance (bouton enfoncé). */
  tasks: VisibleAction;
  reminders: VisibleAction;
} {
  const step = CALENDAR_STEPS[view];
  return {
    navigation: [
      { command: "calendar.today", icon: CalendarCheckIcon, label: m.calendar_today },
      { command: "calendar.previous", icon: ChevronLeftIcon, label: step.previous },
      { command: "calendar.next", icon: ChevronRightIcon, label: step.next },
    ],
    views: [
      { command: "calendar.day", icon: CalendarDayIcon, label: m.calendar_view_day },
      { command: "calendar.week", icon: CalendarRangeIcon, label: m.calendar_view_week },
      { command: "calendar.month", icon: CalendarDaysIcon, label: m.calendar_view_month },
      { command: "calendar.agenda", icon: ListIcon, label: m.calendar_view_agenda },
    ],
    search: { command: "search.open", icon: SearchIcon, label: m.calendar_search },
    tasks: { command: "calendar.toggle-tasks", icon: ListTodoIcon, label: m.calendar_tasks_button },
    reminders: { command: "calendar.reminders", icon: BellIcon, label: m.reminders_button },
  };
}

/** Sous la liste des agendas : créer un agenda (le propriétaire se
 * choisit dans le dialogue) et s'abonner, en boutons ; importer,
 * synchroniser maintenant les agendas en ligne des comptes et envoyer ses
 * disponibilités par mail, plus rares, dans « Plus… ». Les actions d'un
 * agenda (renommer, couleur, supprimer) sont dans son menu « ⋯ »,
 * l'affichage dans sa case. */
export function calendarListActions(): { primary: VisibleAction[]; more: VisibleAction[] } {
  return {
    primary: [
      { command: "calendar.new", icon: CalendarPlusIcon, label: m.calendar_new },
      { command: "calendar.subscribe", icon: RssIcon, label: m.calendar_subscribe },
    ],
    more: [
      { command: "calendar.import", icon: ImportIcon, label: m.calendar_import },
      { command: "calendar.sync-online", icon: CalendarSyncIcon, label: m.calendar_sync_online },
      {
        command: "calendar.send-availability",
        icon: CalendarClockIcon,
        label: m.calendar_send_availability,
      },
    ],
  };
}

/** Bouton principal du panneau de navigation en mode agenda, à la place
 * de « Nouveau message » : créer un événement. */
export function calendarCreateAction(): VisibleAction {
  return {
    command: "calendar.new-event",
    icon: CalendarPlusIcon,
    label: m.cmd_calendar_new_event,
  };
}

/** Menu « Aide » du bas du panneau de navigation : le guide (sur le site),
 * l'aide des raccourcis, puis le site lui-même. */
export function helpMenuActions(): VisibleAction[] {
  return [
    { command: "help.guide", icon: BookOpenIcon, section: 0 },
    { command: "help.shortcuts", icon: KeyboardIcon, section: 0 },
    { command: "help.website", icon: GlobeIcon, section: 1 },
  ];
}
