<script lang="ts">
  // Serveur en clair : connexion non chiffrée acceptée seulement par un
  // choix explicite ; « Modifier » est l'action proposée en premier.
  import LockOpenIcon from "@lucide/svelte/icons/lock-open";
  import { m } from "../lib/paraglide/messages.js";
  import type { EndpointDto } from "../lib/ipc/api";

  interface Props {
    endpoint: EndpointDto;
    onEdit: () => void;
    onAllow: () => void;
  }

  let { endpoint, onEdit, onAllow }: Props = $props();
</script>

<div class="warning" role="alertdialog" aria-labelledby="plain-title">
  <h3 id="plain-title">
    <LockOpenIcon size={18} aria-hidden="true" />
    {m.add_plain_title()}
  </h3>
  <p class="danger">
    {m.add_plain_warning({ host: endpoint.host, port: endpoint.port })}
  </p>
  <p>{m.add_plain_starttls()}</p>
  <div class="actions">
    <button class="btn btn-primary" type="button" onclick={onEdit}>{m.add_plain_edit()}</button>
    <button class="btn btn-danger" type="button" onclick={onAllow}>
      {m.add_plain_allow()}
    </button>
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

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
</style>
