<script lang="ts">
  // Certificat refusé : explication, empreinte, et confiance explicite
  // seulement si Rust l'autorise (jamais pour un certificat révoqué).
  import ShieldAlertIcon from "@lucide/svelte/icons/shield-alert";
  import { issueText } from "../lib/add-account.svelte";
  import { m } from "../lib/paraglide/messages.js";
  import type { CertificateProblemDto } from "../lib/ipc/api";

  interface Props {
    problem: CertificateProblemDto;
    onCancel: () => void;
    onTrust: () => void;
  }

  let { problem, onCancel, onTrust }: Props = $props();

  /** Confirmation renforcée exigée quand l'empreinte a changé. */
  let acknowledgeChange = $state(false);
</script>

<div class="warning" role="alertdialog" aria-labelledby="cert-title">
  <h3 id="cert-title">
    <ShieldAlertIcon size={18} aria-hidden="true" />
    {m.add_cert_title()}
  </h3>
  {#if problem.fingerprint_changed}
    <p class="danger">
      <strong>{m.add_cert_changed_label()}</strong>
      {m.add_cert_changed()}
    </p>
  {/if}
  <p>{issueText(problem.issue)}</p>
  {#if problem.name_mismatch}
    <p>{m.add_cert_name_mismatch()}</p>
  {/if}
  <dl>
    <dt>{m.add_cert_server()}</dt>
    <dd>{problem.host} ({problem.protocol.toUpperCase()})</dd>
    <dt>{m.add_cert_fingerprint()}</dt>
    <dd class="fingerprint">{problem.fingerprint}</dd>
  </dl>
  {#if problem.can_trust && problem.fingerprint_changed}
    <label class="acknowledge">
      <input type="checkbox" bind:checked={acknowledgeChange} />
      {m.add_cert_acknowledge()}
    </label>
  {/if}
  {#if problem.can_trust}
    <p>
      {m.add_cert_trust_advice()}
    </p>
  {:else}
    <p class="danger">{m.add_cert_cannot_trust()}</p>
  {/if}
  <div class="actions">
    <button class="btn" type="button" onclick={onCancel}>{m.common_cancel()}</button>
    {#if problem.can_trust}
      <button
        class="btn btn-danger"
        type="button"
        disabled={problem.fingerprint_changed && !acknowledgeChange}
        onclick={() => {
          acknowledgeChange = false;
          onTrust();
        }}
      >
        {m.add_cert_trust()}
      </button>
    {/if}
  </div>
</div>

<style>
  .warning h3 {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0 0 var(--space-3);
    color: var(--color-danger);
    font-size: var(--font-size-md);
  }

  .danger {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius);
    background: var(--color-danger-bg);
    color: var(--color-danger);
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-3);
  }

  dt {
    color: var(--color-text-muted);
  }

  dd {
    margin: 0;
  }

  .acknowledge {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    font-weight: var(--font-weight-medium);
  }

  .fingerprint {
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    word-break: break-all;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
</style>
