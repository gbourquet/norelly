// Partage des agendas en ligne (runes Svelte 5) : possibilité de partager
// chaque agenda (lue à l'ouverture de l'agenda), fenêtre de partage
// (personnes qui ont accès, inviter, retirer), invitations reçues
// (accepter, refuser). Rust décide de tout (agenda partageable, adresse
// invitée, personne à retirer, invitation acceptée) ; aucune décision
// ici.

import type {
  Api,
  CalendarDto,
  CalendarSharingDto,
  CalendarSharingStateDto,
  ShareAccessDto,
  ShareInvitationDto,
  ShareeDto,
} from "./ipc/api";
import { errorText } from "./errors";
import { m } from "./paraglide/messages.js";
import type { CalendarReload } from "./calendar-manage.svelte";

export type CalendarSharingApi = Pick<
  Api,
  | "calendarSharingSupport"
  | "calendarShares"
  | "shareCalendar"
  | "unshareCalendar"
  | "calendarShareInvitations"
  | "replyCalendarShare"
>;

/** Fenêtre de partage d'un agenda. */
export class ShareDialog {
  readonly calendarId: number;
  readonly name: string;
  sharees = $state<ShareeDto[]>([]);
  /** Personnes listées par le serveur mais pas présentées. */
  omitted = $state(0);
  address = $state("");
  access = $state<ShareAccessDto>("read");
  loading = $state(true);
  busy = $state(false);
  error = $state<string | null>(null);

  constructor(calendar: CalendarDto) {
    this.calendarId = calendar.id;
    this.name = calendar.name;
  }

  get canInvite(): boolean {
    return !this.busy && !this.loading && this.address.trim() !== "";
  }
}

export class CalendarSharing {
  readonly #api: CalendarSharingApi;
  readonly #view: CalendarReload;

  #states = $state<CalendarSharingDto[]>([]);
  invitations = $state<ShareInvitationDto[]>([]);
  dialog = $state<ShareDialog | null>(null);
  /** Invitation en cours de réponse (`uid`). */
  replying = $state<string | null>(null);
  /** Échec de la réponse à une invitation. */
  error = $state<string | null>(null);
  /** Bilan de la dernière invitation acceptée. */
  notice = $state<string | null>(null);

  constructor(api: CalendarSharingApi, view: CalendarReload) {
    this.#api = api;
    this.#view = view;
  }

  /** Possibilité de partager `calendar` ; inconnue tant que Rust n'a pas
   * répondu. */
  stateOf(calendar: number): CalendarSharingStateDto {
    return this.#states.find((s) => s.calendar_id === calendar)?.state ?? "unknown";
  }

  /** Phrase qui remplace « Partager… » quand le partage n'est pas
   * possible ; `null` s'il l'est. */
  unavailableText(state: CalendarSharingStateDto): string | null {
    switch (state) {
      case "available":
        return null;
      case "not_online":
        return m.calendar_share_not_online();
      case "not_owner":
        return m.calendar_share_not_owner();
      case "not_supported":
        return m.calendar_share_not_supported();
      case "unknown":
        return m.calendar_share_unknown();
    }
  }

  /** Relit la possibilité de partager chaque agenda ; un échec laisse
   * tous les agendas en état inconnu (action masquée). */
  async loadSupport(): Promise<void> {
    try {
      this.#states = await this.#api.calendarSharingSupport();
    } catch {
      this.#states = [];
    }
  }

  /** Relit les invitations reçues ; un échec n'en montre aucune. */
  async loadInvitations(): Promise<void> {
    try {
      this.invitations = await this.#api.calendarShareInvitations();
    } catch {
      this.invitations = [];
    }
  }

  /** Ouvre la fenêtre de partage de `calendar` et relit les personnes
   * qui y ont accès. */
  async open(calendar: CalendarDto): Promise<void> {
    const dialog = new ShareDialog(calendar);
    this.dialog = dialog;
    try {
      const shares = await this.#api.calendarShares(calendar.id);
      dialog.sharees = shares.sharees;
      dialog.omitted = shares.omitted;
    } catch (e) {
      dialog.error = errorText(e);
    } finally {
      dialog.loading = false;
    }
  }

  /** Invite l'adresse saisie avec le droit choisi ; un refus reste dans
   * la fenêtre, l'adresse est gardée. */
  async invite(): Promise<void> {
    const dialog = this.dialog;
    if (dialog === null || !dialog.canInvite) return;
    dialog.busy = true;
    dialog.error = null;
    try {
      const shares = await this.#api.shareCalendar(
        dialog.calendarId,
        dialog.address.trim(),
        dialog.access,
      );
      dialog.sharees = shares.sharees;
      dialog.omitted = shares.omitted;
      dialog.address = "";
    } catch (e) {
      dialog.error = errorText(e);
    } finally {
      dialog.busy = false;
    }
  }

  /** Retire l'accès de la personne `sharee` (désignation du serveur). */
  async remove(sharee: string): Promise<void> {
    const dialog = this.dialog;
    if (dialog === null || dialog.busy) return;
    dialog.busy = true;
    dialog.error = null;
    try {
      const shares = await this.#api.unshareCalendar(dialog.calendarId, sharee);
      dialog.sharees = shares.sharees;
      dialog.omitted = shares.omitted;
    } catch (e) {
      dialog.error = errorText(e);
    } finally {
      dialog.busy = false;
    }
  }

  close(): void {
    this.dialog = null;
  }

  /** Nom de l'agenda d'une invitation ; s'il n'en a pas, le nom que Rust
   * lui donnera à l'acceptation (`fallback_name` : l'invitant, nom suivi
   * de l'adresse quand elle est connue, raccourci au besoin). */
  invitationName(invitation: ShareInvitationDto): string {
    if (invitation.calendar_name !== "") return invitation.calendar_name;
    if (invitation.fallback_name !== "") return invitation.fallback_name;
    return this.inviter(invitation);
  }

  /** Personne qui invite : son nom suivi de son adresse quand elle est
   * connue. Le nom vient de Rust, qui l'écarte s'il imite une adresse. */
  inviter(invitation: ShareInvitationDto): string {
    const { owner_name: name, owner_address: address } = invitation;
    if (name !== "" && address !== null) return m.calendar_share_inviter({ name, address });
    if (name !== "") return name;
    return address ?? m.calendar_share_someone();
  }

  /** Accepte ou refuse `invitation` ; acceptée, la liste des agendas est
   * relue. Les invitations sont relues dans tous les cas. */
  async reply(invitation: ShareInvitationDto, accept: boolean): Promise<void> {
    if (this.replying !== null) return;
    this.replying = invitation.uid;
    this.error = null;
    this.notice = null;
    const name = this.invitationName(invitation);
    try {
      const outcome = await this.#api.replyCalendarShare(
        invitation.account_id,
        invitation.uid,
        accept,
      );
      if (outcome.outcome === "linked") {
        this.notice = m.calendar_share_accepted({ name });
        await Promise.all([this.#view.loadCalendars(), this.#view.load(), this.loadSupport()]);
      } else if (outcome.outcome === "accepted_not_linked") {
        this.notice = m.calendar_share_accepted_not_linked();
      }
    } catch (e) {
      this.error = errorText(e);
    } finally {
      this.replying = null;
    }
    await this.loadInvitations();
  }
}
