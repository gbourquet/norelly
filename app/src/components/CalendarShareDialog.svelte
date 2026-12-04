<script lang="ts">
  // Fenêtre « Partager « agenda » » : inviter une personne par son
  // adresse mail avec un droit (consulter ou modifier), voir qui a accès
  // (relu sur le serveur) et retirer un accès. Rust revalide l'adresse et
  // ne retire que ce que le serveur liste.
  import Modal from "./Modal.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { ShareAccessDto, ShareStatusDto, ShareeDto } from "../lib/ipc/api";
  import type { CalendarSharing } from "../lib/calendar-sharing.svelte";

  interface Props {
    sharing: CalendarSharing;
  }

  let { sharing }: Props = $props();

  const dialog = $derived(sharing.dialog);

  function accessText(access: ShareAccessDto): string {
    return access === "read_write" ? m.calendar_share_read_write() : m.calendar_share_read();
  }

  function statusText(status: ShareStatusDto): string {
    switch (status) {
      case "accepted":
        return m.calendar_share_status_accepted();
      case "pending":
        return m.calendar_share_status_pending();
      case "declined":
        return m.calendar_share_status_declined();
      case "invalid":
        return m.calendar_share_status_invalid();
    }
  }

  function who(sharee: ShareeDto): string {
    return sharee.name !== "" ? sharee.name : (sharee.address ?? sharee.id);
  }

  // Libellé de « Retirer » : le nom seul ne dit pas sans ambiguïté qui
  // perd l'accès, l'adresse l'accompagne quand elle est connue.
  function removeLabel(sharee: ShareeDto): string {
    return sharee.name !== "" && sharee.address
      ? m.calendar_share_remove_named_label({ name: sharee.name, address: sharee.address })
      : m.calendar_share_remove_label({ name: who(sharee) });
  }
</script>

<Modal
  open={dialog !== null}
  title={m.calendar_share_title({ name: dialog?.name ?? "" })}
  width="520px"
  onClose={() => sharing.close()}
  locked={dialog?.busy ?? false}
>
  {#if dialog !== null}
    <p class="intro">{m.calendar_share_intro()}</p>
    <form
      class="invite"
      onsubmit={(e) => {
        e.preventDefault();
        void sharing.invite();
      }}
    >
      <label class="field address">
        <span>{m.calendar_share_address()}</span>
        <!-- svelte-ignore a11y_autofocus -->
        <input
          class="input"
          type="email"
          autocomplete="email"
          maxlength="320"
          autofocus
          bind:value={dialog.address}
          disabled={dialog.busy}
        />
      </label>
      <label class="field">
        <span>{m.calendar_share_access()}</span>
        <select class="input" bind:value={dialog.access} disabled={dialog.busy}>
          <option value="read">{m.calendar_share_read()}</option>
          <option value="read_write">{m.calendar_share_read_write()}</option>
        </select>
      </label>
      <button class="btn btn-primary" type="submit" disabled={!dialog.canInvite}>
        {dialog.busy ? m.calendar_share_inviting() : m.calendar_share_invite()}
      </button>
    </form>
    {#if dialog.error}
      <p class="error" role="alert">{dialog.error}</p>
    {/if}
    <h3>{m.calendar_share_people()}</h3>
    {#if dialog.loading}
      <p class="muted" aria-live="polite">{m.calendar_share_loading()}</p>
    {:else if dialog.sharees.length === 0}
      <p class="muted">{m.calendar_share_nobody()}</p>
    {:else}
      <ul class="sharees">
        {#each dialog.sharees as sharee (sharee.id)}
          <li>
            <div class="who">
              <span class="name">{who(sharee)}</span>
              {#if sharee.name !== "" && sharee.address}
                <span class="muted">{sharee.address}</span>
              {/if}
              <span class="muted">{accessText(sharee.access)} · {statusText(sharee.status)}</span>
            </div>
            <button
              class="btn"
              type="button"
              disabled={dialog.busy}
              title={removeLabel(sharee)}
              aria-label={removeLabel(sharee)}
              onclick={() => void sharing.remove(sharee.id)}>{m.calendar_share_remove()}</button
            >
          </li>
        {/each}
      </ul>
      {#if dialog.omitted > 0}
        <p class="muted">{m.calendar_share_omitted({ count: dialog.omitted })}</p>
      {/if}
    {/if}
    <div class="actions">
      <button class="btn" type="button" onclick={() => sharing.close()} disabled={dialog.busy}
        >{m.common_close()}</button
      >
    </div>
  {/if}
</Modal>

<style>
  .intro {
    margin: 0 0 var(--space-3);
    color: var(--color-text-muted);
  }

  /* Ligne d'invitation : champs et bouton alignés par le bas, à la même
     hauteur, donc libellés sur la même ligne de base ; faute de place,
     le bouton puis le droit passent à la ligne. */
  .invite {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-2);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .field.address {
    flex: 1 1 12rem;
  }

  .invite .input,
  .invite .btn {
    height: var(--space-8);
    margin: 0;
  }

  .invite .btn,
  .sharees .btn {
    flex: none;
    white-space: nowrap;
  }

  h3 {
    margin: var(--space-4) 0 var(--space-2);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-bold);
  }

  .sharees {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .sharees li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: var(--space-2) 0;
    border-top: 1px solid var(--color-border);
  }

  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .name {
    overflow-wrap: anywhere;
  }

  .muted {
    margin: 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }

  .error {
    margin: var(--space-2) 0 0;
    color: var(--color-danger);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    margin-top: var(--space-4);
  }
</style>
