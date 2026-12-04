<script lang="ts">
  // Aperçu d'un import d'agenda : fichier lu, agenda de destination
  // (existant, ou nouvel agenda : nom, propriétaire, couleur) de ses
  // événements, liste de destination de ses tâches (« Mes tâches »
  // d'office), ce que l'import va faire de chacun (chiffres décidés par
  // Rust), puis confirmation. Le nom du fichier est affiché échappé.
  // Les parties sans objet (fichier sans événement, ou sans tâche) ne
  // sont pas montrées.
  import CalendarPlusIcon from "@lucide/svelte/icons/calendar-plus";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
  import ListPlusIcon from "@lucide/svelte/icons/list-plus";
  import Modal from "./Modal.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { AccountDto, CalendarDto, CalendarImportOutcomeDto } from "../lib/ipc/api";
  import type { CalendarImportState } from "../lib/calendar-import.svelte";
  import { CALENDAR_COLORS, groupCalendars, ownerKey } from "../lib/calendar-manage.svelte";

  interface Props {
    open: boolean;
    form: CalendarImportState;
    calendars: CalendarDto[];
    accounts: AccountDto[];
    onImported: (outcome: CalendarImportOutcomeDto) => void;
    onClose: () => void;
  }

  let { open, form, calendars, accounts, onImported, onClose }: Props = $props();

  const preview = $derived(form.preview);
  const counts = $derived(form.counts);
  const taskCounts = $derived(form.taskCounts);
  const groups = $derived(groupCalendars(calendars, accounts));
  const owners = $derived([
    {
      key: "this_computer",
      owner: { kind: "this_computer" } as const,
      label: m.calendar_primary_this_computer(),
    },
    ...accounts.map((a) => ({
      key: `account:${a.id}`,
      owner: { kind: "account", account: a.id } as const,
      label: a.address,
    })),
  ]);

  async function confirm(): Promise<void> {
    const outcome = await form.confirm();
    if (outcome !== null) onImported(outcome);
  }
</script>

<Modal {open} title={m.calendar_import_title()} width="520px" {onClose} locked={form.busy}>
  {#if preview !== null}
    <form
      class="import-form"
      onsubmit={(e) => {
        e.preventDefault();
        void confirm();
      }}
    >
      <p class="file">
        {#if form.hasEvents || preview.tasks === null}
          {m.calendar_import_file({ name: preview.file_name, count: preview.events })}
        {:else}
          {preview.file_name}
        {/if}
        {#if preview.tasks !== null}
          <br />{m.calendar_import_tasks_file({ count: preview.tasks.tasks })}
        {/if}
      </p>
      {#if form.hasEvents}
        <label class="field">
          <span>{m.calendar_import_destination()}</span>
          <select
            class="input"
            value={String(form.target)}
            disabled={form.busy}
            onchange={(e) => {
              const value = e.currentTarget.value;
              form.target = value === "new" ? "new" : Number(value);
            }}
          >
            {#each groups as group (ownerKey(group.owner))}
              <optgroup label={group.title ?? m.calendar_primary_this_computer()}>
                {#each group.calendars as calendar (calendar.id)}
                  <option value={String(calendar.id)}>{calendar.name}</option>
                {/each}
              </optgroup>
            {/each}
            <option value="new">{m.calendar_import_new_calendar()}</option>
          </select>
        </label>
        {#if form.target === "new"}
          <label class="field">
            <span>{m.calendar_field_name()}</span>
            <input
              class="input"
              type="text"
              bind:value={form.newName}
              maxlength="100"
              disabled={form.busy}
            />
          </label>
          {#if accounts.length > 0}
            <label class="field">
              <span>{m.calendar_field_owner()}</span>
              <select
                class="input"
                value={ownerKey(form.newOwner)}
                disabled={form.busy}
                onchange={(e) => {
                  const chosen = owners.find((o) => o.key === e.currentTarget.value);
                  if (chosen) form.newOwner = chosen.owner;
                }}
              >
                {#each owners as o (o.key)}
                  <option value={o.key}>{o.label}</option>
                {/each}
              </select>
            </label>
          {/if}
          <fieldset class="field">
            <legend>{m.calendar_field_color()}</legend>
            <div class="swatches">
              {#each CALENDAR_COLORS as color (color.hex)}
                <label class="swatch" title={color.label()} style:--swatch={color.hex}>
                  <input
                    type="radio"
                    name="import-calendar-color"
                    value={color.hex}
                    aria-label={color.label()}
                    bind:group={form.newColor}
                    disabled={form.busy}
                  />
                </label>
              {/each}
            </div>
          </fieldset>
        {/if}
      {/if}
      {#if counts !== null}
        <section aria-label={m.calendar_import_summary()}>
          <ul class="summary">
            <li>
              <CalendarPlusIcon size={16} aria-hidden="true" />
              <span>{m.calendar_import_added({ count: counts.added })}</span>
            </li>
            {#if counts.updated > 0}
              <li>
                <RefreshCwIcon size={16} aria-hidden="true" />
                <span>{m.calendar_import_updated({ count: counts.updated })}</span>
              </li>
            {/if}
            {#if counts.ignored > 0}
              <li>
                <CopyIcon size={16} aria-hidden="true" />
                <span>{m.calendar_import_ignored({ count: counts.ignored })}</span>
              </li>
            {/if}
            {#if preview.invalid > 0}
              <li class="warning">
                <TriangleAlertIcon size={16} aria-hidden="true" />
                <span>{m.calendar_import_invalid({ count: preview.invalid })}</span>
              </li>
            {/if}
          </ul>
          {#if counts.updated > 0 && form.updatedTitles.length > 0}
            <div class="changed">
              <p>{m.calendar_import_updated_titles()}</p>
              <ul>
                {#each form.updatedTitles as title, i (i)}
                  <li>{title}</li>
                {/each}
              </ul>
            </div>
          {/if}
        </section>
      {/if}
      {#if form.taskLists.length > 0 && preview.tasks !== null}
        <label class="field">
          <span>{m.calendar_import_tasks_destination()}</span>
          <select
            class="input"
            value={String(form.taskList)}
            disabled={form.busy}
            onchange={(e) => {
              form.taskList = Number(e.currentTarget.value);
            }}
          >
            {#each form.taskLists as list (list.list)}
              <option value={String(list.list)}>{list.name}</option>
            {/each}
          </select>
        </label>
        {#if taskCounts !== null}
          <section aria-label={m.calendar_import_tasks_summary()}>
            <ul class="summary">
              <li>
                <ListPlusIcon size={16} aria-hidden="true" />
                <span>{m.calendar_import_tasks_added({ count: taskCounts.added })}</span>
              </li>
              {#if taskCounts.updated > 0}
                <li>
                  <RefreshCwIcon size={16} aria-hidden="true" />
                  <span>{m.calendar_import_tasks_updated({ count: taskCounts.updated })}</span>
                </li>
              {/if}
              {#if taskCounts.ignored > 0}
                <li>
                  <CopyIcon size={16} aria-hidden="true" />
                  <span>{m.calendar_import_tasks_ignored({ count: taskCounts.ignored })}</span>
                </li>
              {/if}
              {#if preview.tasks.invalid > 0}
                <li class="warning">
                  <TriangleAlertIcon size={16} aria-hidden="true" />
                  <span>{m.calendar_import_tasks_invalid({ count: preview.tasks.invalid })}</span>
                </li>
              {/if}
            </ul>
          </section>
        {/if}
      {/if}
      {#if form.nothingToImport}
        <p class="note" role="status">{m.calendar_import_nothing()}</p>
      {/if}
      {#if form.error}
        <p class="error" role="alert">{form.error}</p>
      {/if}
      <div class="actions">
        <button class="btn" type="button" onclick={onClose} disabled={form.busy}
          >{m.common_cancel()}</button
        >
        <button class="btn btn-primary" type="submit" disabled={!form.canImport}>
          {form.busy ? m.calendar_import_busy() : m.calendar_import_confirm()}
        </button>
      </div>
    </form>
  {/if}
</Modal>

<style>
  .import-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .file {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-bottom: var(--space-1);
    padding: 0;
  }

  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .swatch {
    display: block;
    cursor: pointer;
  }

  /* Pastille de la couleur ; la couleur choisie est cerclée. */
  .swatch input {
    display: block;
    width: 28px;
    height: 28px;
    margin: 0;
    border: 2px solid var(--color-bg);
    border-radius: 50%;
    background: var(--swatch);
    box-shadow: 0 0 0 1px var(--color-border-strong);
    appearance: none;
    cursor: pointer;
  }

  .swatch input:checked {
    box-shadow: 0 0 0 2px var(--color-text);
  }

  .swatch input:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 3px;
  }

  .summary {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .summary li {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .warning {
    color: var(--color-warning);
  }

  /* Événements de l'agenda que l'import modifierait (titres échappés). */
  .changed {
    margin-top: var(--space-2);
    color: var(--color-text-muted);
  }

  .changed p {
    margin: 0;
  }

  .changed ul {
    margin: var(--space-1) 0 0;
    padding-left: var(--space-4);
  }

  .changed li {
    overflow-wrap: anywhere;
  }

  .note {
    margin: 0;
    color: var(--color-text-muted);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }
</style>
