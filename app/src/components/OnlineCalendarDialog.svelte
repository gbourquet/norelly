<script lang="ts">
  import { m } from "../lib/paraglide/messages.js";
  // Agenda en ligne d'un compte : adresse du serveur et identifiant
  // préremplis, « même mot de passe que pour le courrier » coché (absent
  // pour un compte connecté par son fournisseur), hôte à confirmer avant
  // de lui envoyer le mot de passe (deux boutons), choix des agendas
  // trouvés (tous cochés) ; une fois relié, état de la
  // dernière synchronisation, « Synchroniser maintenant » et « Délier ».
  import Modal from "./Modal.svelte";
  import type { OnlineCalendarState } from "../lib/online-calendar.svelte";
  import type {
    OnlineCalendarChoiceDto,
    OnlineCalendarFailureDto,
    OnlineCalendarReportDto,
  } from "../lib/ipc/api";
  import { longDate } from "../lib/format";

  interface Props {
    open: boolean;
    form: OnlineCalendarState;
    /** Compte visé, pour le titre. */
    address: string;
    onSynced: (report: OnlineCalendarReportDto | null) => void;
    onClose: () => void;
  }

  let { open, form, address, onSynced, onClose }: Props = $props();

  function failureText(failure: OnlineCalendarFailureDto): string {
    switch (failure) {
      case "unauthorized":
        return m.online_calendar_failure_unauthorized();
      case "network":
        return m.online_calendar_failure_network();
      case "certificate":
        return m.online_calendar_failure_certificate();
      case "not_found":
        return m.online_calendar_failure_not_found();
      case "too_large":
        return m.online_calendar_failure_too_large();
      case "server":
        return m.online_calendar_failure_server();
      case "storage":
        return m.online_calendar_failure_storage();
      case "keyring":
        return m.online_calendar_failure_keyring();
    }
  }

  async function link(): Promise<void> {
    if (await form.link(m.online_calendar_fallback_name(), m.online_calendar_list_fallback_name()))
      onSynced(null);
  }

  async function sync(): Promise<void> {
    const report = await form.sync();
    if (report !== null) onSynced(report);
  }

  const linkInfo = $derived(form.status?.link ?? null);
  const last = $derived(form.status?.last_sync ?? null);
  const syncing = $derived(form.busy || (form.status?.syncing ?? false));
</script>

<Modal
  {open}
  title={`${m.online_calendar_title()} — ${address}`}
  width="560px"
  {onClose}
  locked={form.busy}
>
  {#if linkInfo !== null}
    <p class="linked">
      {m.online_calendar_linked({
        count: linkInfo.calendars.length,
        username: linkInfo.username,
        server: linkInfo.server,
      })}
      {#if linkInfo.read_only.length > 0}
        <span class="skipped">
          {m.online_calendar_read_only_count({ count: linkInfo.read_only.length })}
        </span>
      {/if}
      {#if linkInfo.task_lists.length > 0}
        <span>{m.online_calendar_linked_lists({ count: linkInfo.task_lists.length })}</span>
      {/if}
      {#if linkInfo.read_only_task_lists.length > 0}
        <span class="skipped">
          {m.online_calendar_read_only_lists_count({
            count: linkInfo.read_only_task_lists.length,
          })}
        </span>
      {/if}
    </p>
    <p class="status" role="status">
      {#if syncing}
        {m.online_calendar_syncing()}
      {:else if last === null}
        {m.online_calendar_never()}
      {:else if last.report !== null}
        {m.online_calendar_last_ok({
          date: longDate(last.at),
          pulled: last.report.pulled,
          pushed: last.report.pushed,
        })}
        {#if last.report.skipped > 0}
          <span class="skipped">
            {m.online_calendar_last_skipped({ count: last.report.skipped })}
          </span>
        {/if}
      {:else if last.failure !== null}
        {m.online_calendar_last_failed({
          date: longDate(last.at),
          reason: failureText(last.failure),
        })}
      {/if}
    </p>
    <p class="note">{m.online_calendar_auto_note()}</p>
    <p class="note">{m.online_calendar_unlink_hint()}</p>
    {#if form.error}
      <p class="error" role="alert">{form.error}</p>
    {/if}
    <div class="actions">
      <button
        class="btn btn-danger"
        type="button"
        onclick={() => void form.unlink()}
        disabled={form.busy}>{m.online_calendar_unlink()}</button
      >
      <span class="spacer"></span>
      <button class="btn" type="button" onclick={onClose} disabled={form.busy}
        >{m.common_close()}</button
      >
      <button
        class="btn btn-primary"
        type="button"
        onclick={() => void sync()}
        disabled={form.busy}
      >
        {syncing ? m.online_calendar_syncing() : m.calendar_sync_online()}
      </button>
    </div>
  {:else}
    <p class="intro">{m.online_calendar_intro()}</p>
    <form
      onsubmit={(e) => {
        e.preventDefault();
        // Un hôte à confirmer attend l'un des deux boutons : jamais Entrée.
        if (form.hostToConfirm !== null) return;
        if (form.choices === null) void form.search();
        else void link();
      }}
    >
      <label class="field">
        <span>{m.online_calendar_server()}</span>
        <input
          class="input"
          type="text"
          inputmode="url"
          autocomplete="url"
          spellcheck="false"
          bind:value={form.server}
          oninput={() => form.edited()}
          aria-describedby="online-calendar-server-hint"
          disabled={form.busy}
        />
        <span id="online-calendar-server-hint" class="hint">{m.online_calendar_server_hint()}</span>
      </label>
      <label class="field">
        <span>{m.online_calendar_username()}</span>
        <input
          class="input"
          type="text"
          autocomplete="username"
          spellcheck="false"
          bind:value={form.username}
          oninput={() => form.edited()}
          disabled={form.busy}
        />
      </label>
      {#if !form.oauth}
        <label class="check">
          <input
            type="checkbox"
            bind:checked={form.sameAsMail}
            onchange={() => form.edited()}
            disabled={form.busy}
          />
          <span>{m.online_calendar_same_password()}</span>
        </label>
      {/if}
      {#if !form.sameAsMail}
        <label class="field">
          <span>{m.online_calendar_password()}</span>
          <input
            class="input"
            type="password"
            autocomplete="current-password"
            bind:value={form.password}
            oninput={() => form.edited()}
            aria-describedby="online-calendar-password-hint"
            disabled={form.busy}
          />
          <span id="online-calendar-password-hint" class="hint"
            >{m.online_calendar_password_hint()}</span
          >
        </label>
      {/if}
      {#snippet choiceRow(
        choice: OnlineCalendarChoiceDto,
        checked: boolean,
        toggle: () => void,
        unnamed: string,
      )}
        <label>
          <input type="checkbox" {checked} onchange={toggle} disabled={form.busy} />
          {#if choice.color !== null}
            <span class="swatch" style:background={choice.color.background} aria-hidden="true"
            ></span>
          {/if}
          <span class="text">
            <span class="name">{choice.name || unnamed}</span>
            {#if choice.default || !choice.writable}
              <span class="hint">
                {[
                  choice.default ? m.online_calendar_default() : null,
                  choice.writable ? null : m.online_calendar_read_only(),
                ]
                  .filter((t) => t !== null)
                  .join(" · ")}
              </span>
            {/if}
          </span>
        </label>
      {/snippet}
      {#if form.choices !== null && form.choices.length > 0}
        <fieldset class="choices">
          <legend>{m.online_calendar_choices()}</legend>
          {#each form.choices as choice (choice.url)}
            {@render choiceRow(
              choice,
              form.chosen.includes(choice.url),
              () => form.toggle(choice.url),
              m.online_calendar_unnamed(),
            )}
          {/each}
        </fieldset>
      {/if}
      {#if form.listChoices !== null && form.listChoices.length > 0}
        <fieldset class="choices">
          <legend>{m.online_calendar_list_choices()}</legend>
          {#each form.listChoices as choice (choice.url)}
            {@render choiceRow(
              choice,
              form.chosenLists.includes(choice.url),
              () => form.toggleList(choice.url),
              m.online_calendar_unnamed_list(),
            )}
          {/each}
        </fieldset>
      {/if}
      {#if form.hostToConfirm !== null}
        <p class="confirm" role="alert">
          {m.online_calendar_confirm_host({ host: form.hostToConfirm })}
        </p>
      {/if}
      {#if form.error}
        <p class="error" role="alert">{form.error}</p>
      {/if}
      <div class="actions">
        <button class="btn" type="button" onclick={onClose} disabled={form.busy}
          >{m.common_cancel()}</button
        >
        {#if form.hostToConfirm !== null}
          <button
            class="btn"
            type="button"
            onclick={() => void form.declineHost()}
            disabled={form.busy}>{m.online_calendar_confirm_host_decline()}</button
          >
          <button
            class="btn btn-primary"
            type="button"
            onclick={() => void form.confirmHost()}
            disabled={form.busy}
          >
            {form.busy ? m.online_calendar_searching() : m.online_calendar_confirm_host_send()}
          </button>
        {:else if form.choices === null}
          <button class="btn btn-primary" type="submit" disabled={!form.canSearch}>
            {form.busy ? m.online_calendar_searching() : m.online_calendar_search()}
          </button>
        {:else}
          <button class="btn btn-primary" type="submit" disabled={!form.canLink}>
            {form.busy ? m.online_calendar_syncing() : m.online_calendar_link()}
          </button>
        {/if}
      </div>
    </form>
  {/if}
</Modal>

<style>
  .intro,
  .linked,
  .status {
    margin: 0 0 var(--space-3);
  }

  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    cursor: pointer;
  }

  .choices {
    margin: 0;
    padding: var(--space-3);
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .choices legend {
    padding: 0 var(--space-1);
    font-weight: var(--font-weight-medium);
  }

  .choices label {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    cursor: pointer;
    min-width: 0;
  }

  .choices input {
    margin-top: 3px;
  }

  .swatch {
    flex: none;
    width: var(--space-3);
    height: var(--space-3);
    margin-top: var(--space-1);
    border-radius: var(--radius-sm);
  }

  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .hint,
  .note,
  .skipped {
    color: var(--color-text-muted);
  }

  .hint {
    font-size: var(--font-size-sm);
  }

  .skipped {
    display: block;
  }

  .note {
    margin: 0 0 var(--space-2);
  }

  .linked {
    overflow-wrap: anywhere;
  }

  /* Pied : les libellés ne se coupent jamais ; faute de place, les
     boutons passent à la ligne, l'action principale restant à droite. */
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-4);
  }

  .actions .btn {
    flex: none;
    justify-content: center;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  .error {
    color: var(--color-danger);
    margin: 0;
  }

  .confirm {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius);
    background: var(--color-warning-bg);
    color: var(--color-warning);
    overflow-wrap: anywhere;
  }
</style>
