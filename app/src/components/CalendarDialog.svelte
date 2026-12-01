<script lang="ts">
  // Dialogue d'un agenda : nouveau (propriétaire au choix : cet ordinateur
  // ou un compte) ou existant (nom et couleur). Rust revalide le nom, la
  // couleur et le compte.
  import Modal from "./Modal.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { AccountDto, CalendarOwnerDto } from "../lib/ipc/api";
  import { CALENDAR_COLORS, ownerKey, type CalendarManager } from "../lib/calendar-manage.svelte";

  interface Props {
    open: boolean;
    accounts: AccountDto[];
    manager: CalendarManager;
    onClose: () => void;
  }

  let { open, accounts, manager, onClose }: Props = $props();

  const form = $derived(manager.form);

  const owners = $derived<{ owner: CalendarOwnerDto; label: string }[]>([
    { owner: { kind: "this_computer" }, label: m.calendar_primary_this_computer() },
    ...accounts.map((a) => ({
      owner: { kind: "account", account: a.id } as CalendarOwnerDto,
      label: a.address,
    })),
  ]);

  async function submit(): Promise<void> {
    if (await manager.save()) onClose();
  }
</script>

<Modal
  open={open && form !== null}
  title={form?.mode === "edit" ? m.calendar_dialog_edit() : m.calendar_dialog_new()}
  {onClose}
  locked={form?.busy ?? false}
>
  {#if form !== null}
    <form
      class="calendar-form"
      onsubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <label class="field">
        <span>{m.calendar_field_name()}</span>
        <!-- svelte-ignore a11y_autofocus -->
        <input
          class="input"
          type="text"
          bind:value={form.name}
          maxlength="100"
          autofocus
          disabled={form.busy}
        />
      </label>
      {#if form.mode === "new"}
        <label class="field">
          <span>{m.calendar_field_owner()}</span>
          <select
            class="input"
            value={ownerKey(form.owner)}
            disabled={form.busy}
            onchange={(e) => {
              const key = e.currentTarget.value;
              const chosen = owners.find((o) => ownerKey(o.owner) === key);
              if (chosen) form.owner = chosen.owner;
            }}
          >
            {#each owners as o (ownerKey(o.owner))}
              <option value={ownerKey(o.owner)}>{o.label}</option>
            {/each}
          </select>
        </label>
      {/if}
      <fieldset class="field colors">
        <legend>{m.calendar_field_color()}</legend>
        <div class="swatches">
          {#each CALENDAR_COLORS as color (color.hex)}
            <label class="swatch" title={color.label()} style:--swatch={color.hex}>
              <input
                type="radio"
                name="calendar-color"
                value={color.hex}
                aria-label={color.label()}
                bind:group={form.color}
                disabled={form.busy}
              />
            </label>
          {/each}
        </div>
      </fieldset>
      {#if form.error}
        <p class="error" role="alert">{form.error}</p>
      {/if}
      <div class="actions">
        <button class="btn" type="button" onclick={onClose} disabled={form.busy}
          >{m.common_cancel()}</button
        >
        <button class="btn btn-primary" type="submit" disabled={!form.canSubmit}>
          {#if form.busy}
            {m.calendar_saving()}
          {:else if form.mode === "edit"}
            {m.calendar_save()}
          {:else}
            {m.calendar_create()}
          {/if}
        </button>
      </div>
    </form>
  {/if}
</Modal>

<style>
  .calendar-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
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

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }
</style>
