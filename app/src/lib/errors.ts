// Traduction des erreurs IPC (ADR-011) : Rust envoie un code, le champ
// concerné et un détail technique brut facultatif ; l'interface compose le
// message dans la langue active. Le détail est cité tel quel, jamais
// traduit. Aucune décision de sécurité ici.

import type { ErrorCodeDto, FailureKindDto, FieldDto } from "./ipc/bindings";
import { MAX_CONTACTS, MAX_CONTACT_SELECTION, MAX_RECIPIENTS } from "./ipc/bindings";
import { activeLocale } from "./i18n";
import { m } from "./paraglide/messages.js";

/** Refus d'une sélection de contacts trop grande, avec la borne du
 * domaine écrite dans la langue active. */
export function contactSelectionLimitText(): string {
  const max = new Intl.NumberFormat(activeLocale()).format(MAX_CONTACT_SELECTION);
  return m.err_contact_selection_too_many({ max });
}

/** Destinataires refusés à l'ajout : le message en compterait `count`,
 * au-delà de la limite du domaine, nombres écrits dans la langue active. */
export function recipientLimitText(count: number): string {
  const format = new Intl.NumberFormat(activeLocale());
  return m.compose_too_many_recipients({
    count: format.format(count),
    max: format.format(MAX_RECIPIENTS),
  });
}

/** Erreur IPC structurée (voir `IpcError` côté Rust). */
export class IpcFailure extends Error {
  readonly code: ErrorCodeDto;
  readonly field: FieldDto | null;
  readonly detail: string | null;

  constructor(code: ErrorCodeDto, field: FieldDto | null = null, detail: string | null = null) {
    // Message technique (journaux, tests) ; l'affichage passe par errorText.
    super(`${code}${field ? ` (${field})` : ""}${detail ? ` : ${detail}` : ""}`);
    this.code = code;
    this.field = field;
    this.detail = detail;
  }
}

/** Ajoute un détail technique brut, cité tel quel. */
export function withDetail(message: string, detail: string | null | undefined): string {
  return detail ? m.err_detail({ message, detail }) : message;
}

export function fieldLabel(field: FieldDto | null): string {
  switch (field) {
    case "address":
      return m.field_address();
    case "display_name":
      return m.field_display_name();
    case "host":
      return m.field_host();
    case "port":
      return m.field_port();
    case "username":
      return m.field_username();
    case "servers":
      return m.field_servers();
    case "account":
      return m.field_account();
    case "message":
      return m.field_message();
    case "part":
      return m.field_part();
    case "mailbox":
      return m.field_mailbox();
    case "role":
      return m.field_role();
    case "cursor":
      return m.field_cursor();
    case "conversation":
      return m.field_conversation();
    case "folder":
      return m.field_folder();
    case "certificate":
      return m.field_certificate();
    case "draft":
      return m.field_draft();
    case "attachment":
      return m.field_attachment();
    case "outbox":
      return m.field_outbox();
    case "query":
      return m.field_query();
    case "settings":
      return m.field_settings();
    case "update":
      return m.field_update();
    case "contact":
      return m.field_contact();
    case "contact_email":
      return m.field_contact_email();
    case "contact_phone":
      return m.field_contact_phone();
    case "given_name":
      return m.field_given_name();
    case "family_name":
      return m.field_family_name();
    case "nickname":
      return m.field_nickname();
    case "organization":
      return m.field_organization();
    case "notes":
      return m.field_notes();
    case "title":
      return m.field_title();
    case "birthday":
      return m.field_birthday();
    case "postal_address":
      return m.field_postal_address();
    case "website":
      return m.field_website();
    case "contact_list":
      return m.field_contact_list();
    case "list_name":
      return m.field_list_name();
    case "list_description":
      return m.field_list_description();
    case "label":
      return m.field_label();
    case "label_name":
      return m.field_label_name();
    case "label_color":
      return m.field_label_color();
    case "password":
      return m.field_password();
    case "card_dav_server":
      return m.field_carddav_server();
    case "card_dav_book":
      return m.field_carddav_book();
    case "calendar":
      return m.field_calendar();
    case "calendar_name":
      return m.field_calendar_name();
    case "calendar_color":
      return m.field_calendar_color();
    case "calendar_feed_url":
      return m.field_calendar_feed_url();
    case "online_calendar_server":
      return m.field_online_calendar_server();
    case "online_calendar_choice":
      return m.field_online_calendar_choice();
    case "period":
      return m.field_period();
    case "time_zone":
      return m.field_time_zone();
    case "event":
      return m.field_event();
    case "event_title":
      return m.field_event_title();
    case "event_times":
      return m.field_event_times();
    case "event_location":
      return m.field_event_location();
    case "event_description":
      return m.field_event_description();
    case "event_link":
      return m.field_event_link();
    case "event_repeat":
      return m.field_event_repeat();
    case "event_reminders":
      return m.field_event_reminders();
    case "reminder":
      return m.field_reminder();
    case "invitation_comment":
      return m.field_invitation_comment();
    case "task_list":
      return m.field_task_list();
    case "task_list_name":
      return m.field_task_list_name();
    case "task":
      return m.field_task();
    case "task_title":
      return m.field_task_title();
    case "task_notes":
      return m.field_task_notes();
    case "task_due":
      return m.field_task_due();
    case "task_reminders":
      return m.field_task_reminders();
    case "task_repeat":
      return m.field_task_repeat();
    case null:
      return "?";
  }
}

function codeText(code: ErrorCodeDto, field: FieldDto | null): string {
  switch (code) {
    case "invalid_input":
      return m.err_invalid_input({ field: fieldLabel(field) });
    case "display_name_looks_like_address":
      return m.err_display_name_looks_like_address();
    case "not_found":
      return m.err_not_found({ field: fieldLabel(field) });
    case "no_valid_sender":
      return m.err_no_valid_sender();
    case "download_failed":
      return m.err_download_failed();
    case "storage":
      return m.err_storage();
    case "secret_store":
      return m.err_secret_store();
    case "link_refused":
      return m.err_link_refused();
    case "executable_attachment":
      return m.err_executable_attachment();
    case "write_failed":
      return m.err_write_failed();
    case "open_failed":
      return m.err_open_failed();
    case "no_trash":
      return m.err_no_trash();
    case "no_archive":
      return m.err_no_archive();
    case "same_folder":
      return m.err_same_folder();
    case "folder_not_selectable":
      return m.err_folder_not_selectable();
    case "too_many_messages":
      return m.err_too_many_messages();
    case "pending_queue_full":
      return m.err_pending_queue_full();
    case "no_recipient":
      return m.err_no_recipient();
    case "too_many_recipients":
      return m.err_too_many_recipients();
    case "invalid_subject":
      return m.err_invalid_subject();
    case "body_too_large":
      return m.err_body_too_large();
    case "attachments_too_large":
      return m.err_attachments_too_large();
    case "too_many_attachments":
      return m.err_too_many_attachments();
    case "schedule_too_far":
      return m.err_schedule_too_far();
    case "outbox_busy":
      return m.err_outbox_busy();
    case "folder_name_empty":
      return m.err_folder_name_empty();
    case "folder_name_too_long":
      return m.err_folder_name_too_long();
    case "folder_name_invalid":
      return m.err_folder_name_invalid();
    case "folder_name_reserved":
      return m.err_folder_name_reserved();
    case "folder_name_delimiter":
      return m.err_folder_name_delimiter();
    case "folder_exists":
      return m.err_folder_exists();
    case "no_subfolders":
      return m.err_no_subfolders();
    case "folder_create_failed":
      return m.err_folder_create_failed();
    case "folder_protected":
      return m.err_folder_protected();
    case "folder_has_subfolders":
      return m.err_folder_has_subfolders();
    case "folder_contains_special":
      return m.err_folder_contains_special();
    case "folder_into_itself":
      return m.err_folder_into_itself();
    case "folder_reserved_name":
      return m.err_folder_reserved_name();
    case "folder_rename_failed":
      return m.err_folder_rename_failed();
    case "folder_move_failed":
      return m.err_folder_move_failed();
    case "folder_delete_failed":
      return m.err_folder_delete_failed();
    case "folder_outcome_unknown":
      return m.err_folder_outcome_unknown();
    case "update_failed":
      return m.err_update_failed();
    case "contact_no_address":
      return m.err_contact_no_address();
    case "contact_invalid":
      return m.err_contact_invalid({ field: fieldLabel(field) });
    case "contact_too_long":
      return m.err_contact_too_long({ field: fieldLabel(field) });
    case "contact_name_looks_like_address":
      return m.err_contact_name_looks_like_address();
    case "contact_repeated_address":
      return m.err_contact_repeated_address();
    case "contact_duplicate_address":
      return m.err_contact_duplicate_address();
    case "contact_not_found":
      return m.err_contact_not_found();
    case "contact_selection_too_many":
      return contactSelectionLimitText();
    case "contact_list_no_name":
      return m.err_contact_list_no_name();
    case "contact_list_invalid":
      return m.err_contact_list_invalid({ field: fieldLabel(field) });
    case "contact_list_too_long":
      return m.err_contact_list_too_long({ field: fieldLabel(field) });
    case "contact_list_duplicate_name":
      return m.err_contact_list_duplicate_name();
    case "contact_list_too_many_members":
      return m.err_contact_list_too_many_members();
    case "contact_list_empty":
      return m.err_contact_list_empty();
    case "contact_book_full":
      return m.err_contact_book_full({
        max: new Intl.NumberFormat(activeLocale()).format(MAX_CONTACTS),
      });
    case "contact_import_too_large":
      return m.err_contact_import_too_large();
    case "contact_import_too_many_cards":
      return m.err_contact_import_too_many_cards();
    case "contact_import_unknown_format":
      return m.err_contact_import_unknown_format();
    case "contact_import_read_failed":
      return m.err_contact_import_read_failed();
    case "contact_import_expired":
      return m.err_contact_import_expired();
    case "contact_import_conflict":
      return m.err_contact_import_conflict();
    case "contact_export_empty":
      return m.err_contact_export_empty();
    case "contact_export_too_large":
      return m.err_contact_export_too_large();
    case "contact_export_changed":
      return m.err_contact_export_changed();
    case "contact_duplicates_too_many":
      return m.err_contact_duplicates_too_many();
    case "contact_merge_too_large":
      return m.err_contact_merge_too_large();
    case "contact_merge_conflict":
      return m.err_contact_merge_conflict();
    case "label_refused":
      return m.err_label_refused();
    case "label_name_invalid":
      return m.err_label_name_invalid();
    case "label_name_too_long":
      return m.err_label_name_too_long();
    case "label_exists":
      return m.err_label_exists();
    case "label_too_many":
      return m.err_label_too_many();
    case "label_name_reserved":
      return m.err_label_name_reserved();
    case "label_rewrites_pending":
      return m.err_label_rewrites_pending();
    case "contact_list_not_found":
      return m.err_contact_list_not_found();
    case "card_dav_unauthorized":
      return m.err_carddav_unauthorized();
    case "card_dav_unreachable":
      return m.err_carddav_unreachable();
    case "card_dav_certificate":
      return m.err_carddav_certificate();
    case "card_dav_no_address_book":
      return m.err_carddav_no_address_book();
    case "card_dav_too_large":
      return m.err_carddav_too_large();
    case "card_dav_server_error":
      return m.err_carddav_server_error();
    case "card_dav_not_configured":
      return m.err_carddav_not_configured();
    case "card_dav_sync_busy":
      return m.err_carddav_sync_busy();
    case "online_calendar_unauthorized":
      return m.err_online_calendar_unauthorized();
    case "online_calendar_unreachable":
      return m.err_online_calendar_unreachable();
    case "online_calendar_certificate":
      return m.err_online_calendar_certificate();
    case "online_calendar_not_found":
      return m.err_online_calendar_not_found();
    case "online_calendar_too_large":
      return m.err_online_calendar_too_large();
    case "online_calendar_server_error":
      return m.err_online_calendar_server_error();
    case "online_calendar_not_linked":
      return m.err_online_calendar_not_linked();
    case "online_calendar_already_linked":
      return m.err_online_calendar_already_linked();
    case "online_calendar_search_expired":
      return m.err_online_calendar_search_expired();
    case "online_calendar_mail_password_unavailable":
      return m.err_online_calendar_mail_password_unavailable();
    case "online_calendar_mail_password_oauth":
      return m.err_online_calendar_mail_password_oauth();
    case "calendar_exists":
      return m.err_calendar_exists();
    case "calendar_primary":
      return m.err_calendar_primary();
    case "calendar_import_too_large":
      return m.err_calendar_import_too_large();
    case "calendar_import_too_many_events":
      return m.err_calendar_import_too_many_events();
    case "calendar_import_unknown_format":
      return m.err_calendar_import_unknown_format();
    case "calendar_import_read_failed":
      return m.err_calendar_import_read_failed();
    case "calendar_import_expired":
      return m.err_calendar_import_expired();
    case "calendar_import_no_events":
      return m.err_calendar_import_no_events();
    case "calendar_import_not_an_agenda":
      return m.err_calendar_import_not_an_agenda();
    case "calendar_import_conflict":
      return m.err_calendar_import_conflict();
    case "event_end_before_start":
      return m.err_event_end_before_start();
    case "event_series_read_only":
      return m.err_event_series_read_only();
    case "event_occurrence_move":
      return m.err_event_occurrence_move();
    case "event_not_organizer":
      return m.err_event_not_organizer();
    case "invitation_action_unavailable":
      return m.err_invitation_action_unavailable();
    case "calendar_no_primary":
      return m.err_calendar_no_primary();
    case "calendar_export_empty":
      return m.err_calendar_export_empty();
    case "calendar_export_too_large":
      return m.err_calendar_export_too_large();
    case "calendar_read_only":
      return m.err_calendar_read_only();
    case "calendar_already_subscribed":
      return m.err_calendar_already_subscribed();
    case "calendar_feed_unreachable":
      return m.err_calendar_feed_unreachable();
    case "calendar_feed_certificate":
      return m.err_calendar_feed_certificate();
    case "calendar_feed_not_found":
      return m.err_calendar_feed_not_found();
    case "calendar_feed_refused":
      return m.err_calendar_feed_refused();
    case "calendar_feed_server_error":
      return m.err_calendar_feed_server_error();
    case "calendar_feed_invalid":
      return m.err_calendar_feed_invalid();
    case "counter_not_pending":
      return m.err_counter_not_pending();
    case "calendar_share_not_online":
      return m.err_calendar_share_not_online();
    case "calendar_share_not_owner":
      return m.err_calendar_share_not_owner();
    case "calendar_share_not_supported":
      return m.err_calendar_share_not_supported();
    case "calendar_share_own_address":
      return m.err_calendar_share_own_address();
    case "calendar_share_too_many":
      return m.err_calendar_share_too_many();
    case "calendar_share_unknown":
      return m.err_calendar_share_unknown();
    case "calendar_share_no_password":
      return m.err_calendar_share_no_password();
    case "calendar_share_refused":
      return m.err_calendar_share_refused();
    case "calendar_share_forbidden":
      return m.err_calendar_share_forbidden();
    case "calendar_share_unreachable":
      return m.err_calendar_share_unreachable();
    case "calendar_share_certificate":
      return m.err_calendar_share_certificate();
    case "calendar_share_server_error":
      return m.err_calendar_share_server_error();
    case "task_list_exists":
      return m.err_task_list_exists();
    case "task_list_default":
      return m.err_task_list_default();
    case "task_list_export_empty":
      return m.err_task_list_export_empty();
    case "task_list_export_too_large":
      return m.err_task_list_export_too_large();
    case "task_list_read_only":
      return m.err_task_list_read_only();
    case "internal":
      return m.err_internal();
  }
}

/** Message affichable d'une erreur quelconque (IPC ou inattendue). */
export function errorText(e: unknown): string {
  if (e instanceof IpcFailure) return withDetail(codeText(e.code, e.field), e.detail);
  return m.err_unexpected();
}

/** Libellé court d'une catégorie d'échec de connexion. */
export function failureText(failure: FailureKindDto): string {
  switch (failure) {
    case "network":
      return m.failure_network();
    case "unresponsive":
      return m.failure_unresponsive();
    case "closed_before_encryption":
      return m.failure_closed_before_encryption();
    case "authentication_interrupted":
      return m.failure_authentication_interrupted();
    case "authentication":
      return m.failure_authentication();
    case "google_app_password":
      return m.failure_google_app_password();
    case "microsoft_smtp_disabled":
      return m.failure_microsoft_smtp_disabled();
    case "microsoft_imap_unavailable":
      return m.failure_microsoft_imap_unavailable();
    case "reauth_required":
      return m.failure_reauth_required();
    case "oauth_cancelled":
      return m.failure_oauth_cancelled();
    case "oauth_google_refused":
      return m.failure_oauth_google_refused();
    case "oauth_mail_access":
      return m.failure_oauth_mail_access();
    case "oauth_not_configured":
      return m.failure_oauth_not_configured();
    case "oauth_wrong_account":
      return m.failure_oauth_wrong_account();
    case "oauth_offline_access":
      return m.failure_oauth_offline_access();
    case "oauth":
      return m.failure_oauth();
    case "security":
      return m.failure_security();
    case "protocol":
      return m.failure_protocol();
    case "invalid_input":
      return m.failure_invalid_input();
    case "secret_store":
      return m.failure_secret_store();
    case "storage":
      return m.failure_storage();
    case "internal":
      return m.failure_internal();
  }
}
