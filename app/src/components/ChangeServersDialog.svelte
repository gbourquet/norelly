<script lang="ts">
  // Serveurs d'un compte à mot de passe (voir lib/change-servers.svelte.ts).
  import LoaderIcon from "@lucide/svelte/icons/loader-circle";
  import CertificateWarning from "./CertificateWarning.svelte";
  import Modal from "./Modal.svelte";
  import PlaintextWarning from "./PlaintextWarning.svelte";
  import ServerFields from "./ServerFields.svelte";
  import { ChangeServersForm, type ChangeServersApi } from "../lib/change-servers.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { AccountDto } from "../lib/ipc/api";

  interface Props {
    open: boolean;
    api: ChangeServersApi;
    account: AccountDto | null;
    onClose: () => void;
    onChanged: (account: AccountDto) => void;
  }

  let { open, api, account, onClose, onChanged }: Props = $props();

  /** Formulaire neuf à chaque ouverture, prérempli des serveurs du compte. */
  const form = $derived(open && account !== null ? new ChangeServersForm(api, account) : null);

  async function done(changed: Promise<boolean>): Promise<void> {
    if ((await changed) && form?.changed) onChanged(form.changed);
  }
</script>

<Modal {open} title={m.servers_title()} {onClose} locked={form?.busy ?? false} width="560px">
  {#if form && account}
    {#if form.message}
      <p class="message" role="alert">{form.message}</p>
    {/if}
    {#if form.step === "certificate" && form.certificate}
      <CertificateWarning
        problem={form.certificate}
        onCancel={() => form.decline()}
        onTrust={() => void done(form.trustCertificate())}
      />
    {:else if form.step === "plaintext" && form.plaintextEndpoint}
      <PlaintextWarning
        endpoint={form.plaintextEndpoint}
        onEdit={() => form.decline()}
        onAllow={() => void done(form.allowPlaintext())}
      />
    {:else}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          void done(form.submit());
        }}
      >
        <p class="explanation">{m.servers_explanation({ address: account.address })}</p>
        <ServerFields
          legend={m.add_imap_legend()}
          idPrefix="imap"
          bind:server={form.imap}
          disabled={form.busy}
        />
        <ServerFields
          legend={m.add_smtp_legend()}
          idPrefix="smtp"
          bind:server={form.smtp}
          disabled={form.busy}
        />
        {#if form.busy}
          <p class="testing" role="status">
            <LoaderIcon size={14} class="spin" aria-hidden="true" />
            {m.servers_testing()}
          </p>
        {/if}
        <div class="actions">
          <button class="btn" type="button" onclick={onClose} disabled={form.busy}>
            {m.common_cancel()}
          </button>
          <button class="btn btn-primary" type="submit" disabled={form.busy}>
            {m.servers_save()}
          </button>
        </div>
      </form>
    {/if}
  {/if}
</Modal>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .explanation {
    margin: 0 0 var(--space-1);
  }

  .testing {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    color: var(--color-text-muted);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }

  .message {
    margin: 0 0 var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius);
    background: var(--color-warning-bg);
    color: var(--color-warning);
  }
</style>
