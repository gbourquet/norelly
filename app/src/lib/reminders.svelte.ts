// Rappels de l'agenda (runes Svelte 5, ADR-018) : rappels manqués
// présentés au lancement dans un seul panneau, rappels arrivés à
// échéance notifiés (texte composé ici, dans la langue de l'utilisateur,
// revalidé par Rust : titre et heure seulement), report et acquittement.
// Rust décide de tout (échéances, rattrapage borné, plafond, regroupement
// des notifications) ; l'interface compose seulement le texte de chaque
// notification reçue.

import type { Api, ReminderAlertDto, ReminderEventDto, ReminderNotificationDto } from "./ipc/api";
import { errorText } from "./errors";
import { formatDay, formatTime } from "./calendar-format";
import { m } from "./paraglide/messages.js";

export type RemindersApi = Pick<
  Api,
  | "startReminders"
  | "listReminders"
  | "snoozeReminder"
  | "dismissReminder"
  | "dismissAllReminders"
  | "showNotification"
>;

export interface RemindersOptions {
  /** Fuseau IANA de l'utilisateur. */
  zone: () => string;
  /** Langue active (dates et heures). */
  locale: () => string;
}

/** Reports proposés, en minutes. */
export const SNOOZE_MINUTES = [5, 10, 15, 60, 1440];

const DAY: Intl.DateTimeFormatOptions = { weekday: "long", day: "numeric", month: "long" };

/** Libellé d'un report. */
export function snoozeLabel(minutes: number): string {
  if (minutes === 60) return m.reminders_snooze_hour();
  if (minutes === 1440) return m.reminders_snooze_day();
  return m.reminders_snooze_minutes({ count: minutes });
}

/** Titre d'un rappel (texte brut) ; « Sans titre » s'il est vide. */
export function alertTitle(alert: ReminderAlertDto): string {
  return alert.title.trim() === "" ? m.reminders_untitled() : alert.title;
}

/** Quand a lieu l'occurrence d'un rappel : jour et heure, ou jour d'une
 * journée entière ; l'échéance d'une tâche. */
export function alertWhen(alert: ReminderAlertDto, locale: string): string {
  const day = formatDay(alert.start.slice(0, 10), locale, DAY);
  if (isTaskAlert(alert)) {
    return alert.all_day
      ? m.reminders_task_due_day({ day })
      : m.reminders_task_due_at({ day, time: formatTime(alert.start, locale) });
  }
  return alert.all_day
    ? m.reminders_all_day({ day })
    : m.reminders_at({ day, time: formatTime(alert.start, locale) });
}

/** Le rappel est celui d'une tâche (son échéance), pas d'un événement. */
export function isTaskAlert(alert: ReminderAlertDto): boolean {
  return alert.task !== 0;
}

/** Clé d'un rappel présenté : source (agenda ou tâche), `UID`, occurrence. */
export function alertKey(alert: ReminderAlertDto): string {
  return `${alert.calendar}/${alert.task}/${alert.uid}/${alert.occurrence}`;
}

/** Texte d'une notification décidée par Rust : titre et heure d'un
 * rappel seul, ou nombre de rappels regroupés et titre du premier. */
export function notificationText(
  notification: ReminderNotificationDto,
  locale: string,
): { title: string; body: string } {
  if (notification.kind === "single") {
    return {
      title: alertTitle(notification.reminder),
      body: alertWhen(notification.reminder, locale),
    };
  }
  return {
    title: m.reminders_notification_many({ count: notification.count }),
    body: m.reminders_notification_many_body({
      first: alertTitle(notification.first),
      others: notification.count - 1,
    }),
  };
}

export class RemindersState {
  readonly #api: RemindersApi;
  readonly #options: RemindersOptions;

  /** Rappels présentés, les plus récents d'abord. */
  alerts = $state<ReminderAlertDto[]>([]);
  /** Rappels plus anciens, comptés sans être listés. */
  omitted = $state(0);
  /** Le panneau des rappels est ouvert. */
  open = $state(false);
  /** Le panneau présente les rappels manqués pendant la fermeture. */
  missed = $state(false);
  busy = $state(false);
  error = $state<string | null>(null);

  constructor(api: RemindersApi, options: RemindersOptions) {
    this.#api = api;
    this.#options = options;
  }

  /** Démarre les rappels ; les rappels manqués s'affichent ensemble dans
   * le panneau, sans notification. */
  async start(): Promise<void> {
    try {
      const list = await this.#api.startReminders(this.#options.zone());
      this.alerts = list.reminders;
      this.omitted = list.omitted;
      this.error = null;
      if (list.reminders.length > 0) {
        this.missed = true;
        this.open = true;
      }
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Rappels arrivés à échéance : notifiés, puis présentés. */
  async onDue(event: ReminderEventDto): Promise<void> {
    for (const notification of event.notifications) {
      const { title, body } = notificationText(notification, this.#options.locale());
      void this.#api.showNotification(title, body).catch(() => undefined);
    }
    await this.refresh();
    if (this.alerts.length > 0) {
      this.missed = false;
      this.open = true;
    }
  }

  async refresh(): Promise<void> {
    try {
      const list = await this.#api.listReminders(this.#options.zone());
      this.alerts = list.reminders;
      this.omitted = list.omitted;
      this.error = null;
    } catch (e) {
      this.error = errorText(e);
    }
  }

  /** Ouvre le panneau (bouton « Rappels »). */
  async show(): Promise<void> {
    this.missed = false;
    this.open = true;
    await this.refresh();
  }

  close(): void {
    this.open = false;
    this.missed = false;
    this.error = null;
  }

  async #act(action: () => Promise<unknown>): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    let failure: string | null = null;
    try {
      await action();
    } catch (e) {
      failure = errorText(e);
    } finally {
      this.busy = false;
    }
    // Liste relue même après un refus (rappel ignoré ailleurs).
    await this.refresh();
    if (failure !== null) this.error = failure;
    else if (this.alerts.length === 0 && this.error === null) this.close();
  }

  /** Reporte le rappel de `minutes` minutes. */
  snooze(alert: ReminderAlertDto, minutes: number): Promise<void> {
    return this.#act(() => this.#api.snoozeReminder(alert, minutes));
  }

  dismiss(alert: ReminderAlertDto): Promise<void> {
    return this.#act(() => this.#api.dismissReminder(alert));
  }

  dismissAll(): Promise<void> {
    return this.#act(() => this.#api.dismissAllReminders());
  }
}
