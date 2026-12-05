import { afterEach, describe, expect, it } from "vitest";
import type { ErrorCodeDto, FailureKindDto, FieldDto } from "./ipc/bindings";
import { IpcFailure, errorText, failureText, fieldLabel } from "./errors";
import { setLocale } from "./paraglide/runtime.js";

describe("traduction des erreurs IPC", () => {
  afterEach(() => setLocale("fr", { reload: false }));

  it("compose le message à partir du code et du champ", () => {
    expect(errorText(new IpcFailure("invalid_input", "address"))).toBe(
      "Valeur refusée : adresse électronique.",
    );
    expect(errorText(new IpcFailure("not_found", "part"))).toBe("Introuvable : pièce jointe.");
    expect(errorText(new IpcFailure("link_refused"))).toMatch(/http, https et mailto/);
  });

  it("explique une file d'actions pleine", () => {
    expect(errorText(new IpcFailure("pending_queue_full"))).toBe(
      "Trop d'actions attendent le serveur sur ce compte : réessayez une fois reconnecté.",
    );
  });

  it("explique les refus de la rédaction", () => {
    expect(errorText(new IpcFailure("no_recipient"))).toBe("Ajoutez au moins un destinataire.");
    expect(errorText(new IpcFailure("too_many_recipients"))).toBe("Trop de destinataires.");
    expect(errorText(new IpcFailure("invalid_subject"))).toBe(
      "Le sujet contient un caractère interdit ou est trop long.",
    );
    expect(errorText(new IpcFailure("body_too_large"))).toBe("Le message est trop long.");
    expect(errorText(new IpcFailure("attachments_too_large"))).toBe(
      "Les pièces jointes dépassent 25 Mio.",
    );
    expect(errorText(new IpcFailure("outbox_busy"))).toBe(
      "Ce message est en cours d'envoi : réessayez dans un instant.",
    );
    expect(errorText(new IpcFailure("not_found", "draft"))).toBe("Introuvable : brouillon.");
    expect(errorText(new IpcFailure("invalid_input", "attachment"))).toBe(
      "Valeur refusée : fichier joint.",
    );
    expect(errorText(new IpcFailure("not_found", "outbox"))).toBe(
      "Introuvable : message en attente d'envoi.",
    );
  });

  it("explique les refus du carnet d'adresses", () => {
    expect(errorText(new IpcFailure("contact_no_address"))).toBe(
      "Indiquez au moins une adresse électronique.",
    );
    expect(errorText(new IpcFailure("contact_invalid", "contact_email", "bob@"))).toBe(
      "Valeur refusée dans la fiche : adresse électronique du contact. (« bob@ »)",
    );
    expect(errorText(new IpcFailure("contact_too_long", "given_name"))).toBe(
      "Texte trop long : prénom.",
    );
    expect(errorText(new IpcFailure("contact_duplicate_address", null, "bob@example.com"))).toBe(
      "Cette adresse appartient déjà à un autre contact. (« bob@example.com »)",
    );
    expect(errorText(new IpcFailure("contact_not_found"))).toBe("Ce contact n'existe plus.");
    expect(errorText(new IpcFailure("contact_selection_too_many"))).toBe(
      `Vous pouvez sélectionner au plus ${new Intl.NumberFormat("fr").format(1000)} contacts à la fois.`,
    );
    expect(errorText(new IpcFailure("contact_book_full"))).toBe(
      `Le carnet d'adresses est plein : il ne peut pas contenir plus de ${new Intl.NumberFormat("fr").format(25000)} contacts, et rien n'a été ajouté. ` +
        "Supprimez les contacts dont vous n'avez plus besoin, ou importez un fichier plus petit, puis réessayez.",
    );
    expect(errorText(new IpcFailure("contact_name_looks_like_address", "display_name"))).toBe(
      "Un nom ne peut pas ressembler à une adresse e-mail : retirez « @ », « < », « > », les caractères qui leur ressemblent et « @ » écrit en toutes lettres (« (at) », « arobase »). " +
        "Saisissez par exemple « Alice Martin ».",
    );
  });

  it("un partage refusé par le serveur n'accuse pas le mot de passe", () => {
    expect(errorText(new IpcFailure("calendar_share_forbidden"))).toBe(
      "Le serveur refuse de partager cet agenda. S'il vous a été partagé, seul son propriétaire peut le partager.",
    );
  });

  it("explique les refus de l'agenda", () => {
    expect(errorText(new IpcFailure("invalid_input", "time_zone"))).toBe(
      "Valeur refusée : fuseau horaire.",
    );
    expect(errorText(new IpcFailure("invalid_input", "period"))).toBe(
      "Valeur refusée : période de l'agenda.",
    );
    expect(errorText(new IpcFailure("invalid_input", "calendar_name"))).toBe(
      "Valeur refusée : nom de l'agenda.",
    );
    expect(errorText(new IpcFailure("not_found", "calendar"))).toBe("Introuvable : agenda.");
    expect(errorText(new IpcFailure("invalid_input", "event_link"))).toBe(
      "Valeur refusée : lien de visio.",
    );
    expect(errorText(new IpcFailure("event_end_before_start"))).toBe(
      "La fin de l'événement est avant son début.",
    );
    expect(errorText(new IpcFailure("not_found", "event"))).toBe("Introuvable : événement.");
  });

  it("explique les refus des listes de diffusion", () => {
    expect(errorText(new IpcFailure("contact_list_no_name", "list_name"))).toBe(
      "Donnez un nom à la liste.",
    );
    expect(errorText(new IpcFailure("contact_list_duplicate_name", "list_name", "Famille"))).toBe(
      "Une autre liste porte déjà ce nom. (« Famille »)",
    );
    expect(errorText(new IpcFailure("contact_list_too_long", "list_description"))).toBe(
      "Texte trop long dans la liste : description de la liste.",
    );
    expect(errorText(new IpcFailure("contact_list_invalid", "list_name"))).toBe(
      "Valeur refusée dans la liste : nom de la liste.",
    );
    expect(errorText(new IpcFailure("contact_list_too_many_members"))).toBe(
      "Une liste compte au plus 100 membres.",
    );
    expect(errorText(new IpcFailure("contact_list_empty"))).toBe(
      "Cette liste n'a aucun membre : rien à ajouter.",
    );
    expect(errorText(new IpcFailure("contact_list_not_found"))).toBe("Cette liste n'existe plus.");
  });

  it("cite le détail technique tel quel, sans le traduire", () => {
    expect(errorText(new IpcFailure("open_failed", null, "No such file"))).toBe(
      "Ouverture impossible. (« No such file »)",
    );
  });

  it("suit la langue active", () => {
    setLocale("en", { reload: false });
    expect(errorText(new IpcFailure("invalid_input", "port"))).toBe("Value rejected: port.");
    expect(failureText("network")).toBe("server unreachable");
    expect(failureText("unresponsive")).toBe("server not responding");
  });

  it("coupures avant le chiffrement et pendant l'authentification : libellés propres", () => {
    expect(failureText("closed_before_encryption")).toBe("connexion coupée avant le chiffrement");
    expect(failureText("authentication_interrupted")).toBe(
      "connexion coupée pendant l'authentification",
    );
  });

  it("compte Google refusé : libellé du mot de passe d'application", () => {
    expect(failureText("google_app_password")).toBe("mot de passe d'application Google nécessaire");
  });

  it("une erreur inattendue n'expose pas son texte", () => {
    expect(errorText(new Error("pile interne"))).toBe("Erreur inattendue.");
  });

  it("traduit chaque code, champ et catégorie d'échec (liste vérifiée par le typage)", () => {
    const codes = {
      invalid_input: true,
      display_name_looks_like_address: true,
      not_found: true,
      no_valid_sender: true,
      download_failed: true,
      storage: true,
      secret_store: true,
      link_refused: true,
      executable_attachment: true,
      write_failed: true,
      open_failed: true,
      no_trash: true,
      no_archive: true,
      same_folder: true,
      folder_not_selectable: true,
      too_many_messages: true,
      pending_queue_full: true,
      no_recipient: true,
      too_many_recipients: true,
      invalid_subject: true,
      body_too_large: true,
      attachments_too_large: true,
      too_many_attachments: true,
      schedule_too_far: true,
      outbox_busy: true,
      folder_name_empty: true,
      folder_name_too_long: true,
      folder_name_invalid: true,
      folder_name_reserved: true,
      folder_name_delimiter: true,
      folder_exists: true,
      no_subfolders: true,
      folder_create_failed: true,
      folder_protected: true,
      folder_has_subfolders: true,
      folder_contains_special: true,
      folder_into_itself: true,
      folder_reserved_name: true,
      folder_rename_failed: true,
      folder_move_failed: true,
      folder_delete_failed: true,
      folder_outcome_unknown: true,
      update_failed: true,
      contact_no_address: true,
      contact_invalid: true,
      contact_too_long: true,
      contact_name_looks_like_address: true,
      contact_repeated_address: true,
      contact_duplicate_address: true,
      contact_not_found: true,
      contact_selection_too_many: true,
      contact_list_no_name: true,
      contact_list_invalid: true,
      contact_list_too_long: true,
      contact_list_duplicate_name: true,
      contact_list_too_many_members: true,
      contact_list_empty: true,
      contact_list_not_found: true,
      contact_book_full: true,
      contact_import_too_large: true,
      contact_import_too_many_cards: true,
      contact_import_unknown_format: true,
      contact_import_read_failed: true,
      contact_import_expired: true,
      contact_import_conflict: true,
      contact_export_empty: true,
      contact_export_too_large: true,
      contact_export_changed: true,
      contact_duplicates_too_many: true,
      contact_merge_too_large: true,
      contact_merge_conflict: true,
      label_refused: true,
      label_name_invalid: true,
      label_name_too_long: true,
      label_exists: true,
      label_too_many: true,
      label_name_reserved: true,
      label_rewrites_pending: true,
      card_dav_unauthorized: true,
      card_dav_unreachable: true,
      card_dav_certificate: true,
      card_dav_no_address_book: true,
      card_dav_too_large: true,
      card_dav_server_error: true,
      card_dav_not_configured: true,
      card_dav_sync_busy: true,
      calendar_exists: true,
      calendar_primary: true,
      calendar_import_too_large: true,
      calendar_import_too_many_events: true,
      calendar_import_unknown_format: true,
      calendar_import_read_failed: true,
      calendar_import_expired: true,
      calendar_import_no_events: true,
      calendar_import_not_an_agenda: true,
      calendar_import_conflict: true,
      event_end_before_start: true,
      event_series_read_only: true,
      event_occurrence_move: true,
      event_not_organizer: true,
      invitation_action_unavailable: true,
      calendar_no_primary: true,
      calendar_export_empty: true,
      calendar_export_too_large: true,
      calendar_read_only: true,
      calendar_already_subscribed: true,
      calendar_feed_unreachable: true,
      calendar_feed_certificate: true,
      calendar_feed_not_found: true,
      calendar_feed_refused: true,
      calendar_feed_server_error: true,
      calendar_feed_invalid: true,
      counter_not_pending: true,
      online_calendar_unauthorized: true,
      online_calendar_unreachable: true,
      online_calendar_certificate: true,
      online_calendar_not_found: true,
      online_calendar_too_large: true,
      online_calendar_server_error: true,
      online_calendar_not_linked: true,
      online_calendar_already_linked: true,
      online_calendar_search_expired: true,
      online_calendar_mail_password_unavailable: true,
      online_calendar_mail_password_oauth: true,
      calendar_share_not_online: true,
      calendar_share_not_owner: true,
      calendar_share_not_supported: true,
      calendar_share_own_address: true,
      calendar_share_too_many: true,
      calendar_share_unknown: true,
      calendar_share_no_password: true,
      calendar_share_refused: true,
      calendar_share_forbidden: true,
      calendar_share_unreachable: true,
      calendar_share_certificate: true,
      calendar_share_server_error: true,
      task_list_exists: true,
      task_list_default: true,
      task_list_export_empty: true,
      task_list_export_too_large: true,
      task_list_read_only: true,
      internal: true,
    } satisfies Record<ErrorCodeDto, true>;
    const fields = {
      address: true,
      display_name: true,
      host: true,
      port: true,
      username: true,
      servers: true,
      account: true,
      message: true,
      part: true,
      mailbox: true,
      role: true,
      cursor: true,
      conversation: true,
      folder: true,
      certificate: true,
      draft: true,
      attachment: true,
      outbox: true,
      query: true,
      settings: true,
      update: true,
      contact: true,
      contact_email: true,
      contact_phone: true,
      given_name: true,
      family_name: true,
      nickname: true,
      organization: true,
      notes: true,
      title: true,
      birthday: true,
      postal_address: true,
      website: true,
      contact_list: true,
      list_name: true,
      list_description: true,
      label: true,
      label_name: true,
      label_color: true,
      password: true,
      card_dav_server: true,
      card_dav_book: true,
      calendar: true,
      calendar_name: true,
      calendar_color: true,
      calendar_feed_url: true,
      period: true,
      time_zone: true,
      event: true,
      event_title: true,
      event_times: true,
      event_location: true,
      event_description: true,
      event_link: true,
      event_repeat: true,
      event_reminders: true,
      reminder: true,
      invitation_comment: true,
      online_calendar_server: true,
      online_calendar_choice: true,
      task_list: true,
      task_list_name: true,
      task: true,
      task_title: true,
      task_notes: true,
      task_due: true,
      task_reminders: true,
      task_repeat: true,
    } satisfies Record<FieldDto, true>;
    const kinds = {
      network: true,
      authentication: true,
      google_app_password: true,
      security: true,
      protocol: true,
      invalid_input: true,
      secret_store: true,
      storage: true,
      internal: true,
      microsoft_smtp_disabled: true,
      microsoft_imap_unavailable: true,
      reauth_required: true,
      oauth_cancelled: true,
      oauth_google_refused: true,
      oauth_mail_access: true,
      oauth_not_configured: true,
      oauth_wrong_account: true,
      oauth_offline_access: true,
      oauth: true,
      unresponsive: true,
      closed_before_encryption: true,
      authentication_interrupted: true,
    } satisfies Record<FailureKindDto, true>;
    const texts = (Object.keys(codes) as ErrorCodeDto[]).map((c) =>
      errorText(new IpcFailure(c, "address")),
    );
    for (const t of texts) {
      expect(t).toEqual(expect.any(String));
      expect(t).not.toBe("Erreur inattendue.");
    }
    expect(new Set(texts).size).toBe(texts.length);
    const labels = (Object.keys(fields) as FieldDto[]).map(fieldLabel);
    expect(new Set(labels).size).toBe(labels.length);
    expect(fieldLabel(null)).toBe("?");
    const failures = (Object.keys(kinds) as FailureKindDto[]).map(failureText);
    for (const t of failures) expect(t).toEqual(expect.any(String));
    expect(new Set(failures).size).toBe(failures.length);
  });
});
