<script lang="ts">
  // Agendas du panneau de navigation : couleur, nom, compte. Lecture
  // seule : leur gestion (afficher, masquer, renommer, couleur) viendra
  // s'ajouter ici.
  import { m } from "../lib/paraglide/messages.js";
  import type { AccountDto, CalendarDto } from "../lib/ipc/api";

  interface Props {
    calendars: CalendarDto[];
    accounts: AccountDto[];
  }

  let { calendars, accounts }: Props = $props();

  function ownerOf(calendar: CalendarDto): string | null {
    const owner = calendar.owner;
    if (owner.kind !== "account") return null;
    return accounts.find((a) => a.id === owner.account)?.address ?? null;
  }
</script>

{#if calendars.length > 0}
  <section class="calendars">
    <h2>{m.calendar_list()}</h2>
    <ul>
      {#each calendars as calendar (calendar.id)}
        {@const owner = ownerOf(calendar)}
        <li class:hidden={!calendar.visible}>
          <span class="swatch" style:background={calendar.color.background} aria-hidden="true"
          ></span>
          <span class="name">
            {calendar.name}
            {#if owner !== null}<span class="owner">{owner}</span>{/if}
            {#if !calendar.visible}<span class="owner">({m.calendar_hidden()})</span>{/if}
          </span>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .calendars {
    padding: 0 var(--space-2);
  }

  h2 {
    margin: var(--space-2) 0 var(--space-1);
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-bold);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-1) 0;
  }

  li.hidden {
    color: var(--color-text-muted);
  }

  .swatch {
    flex: none;
    width: 12px;
    height: 12px;
    margin-top: 3px;
    border-radius: var(--radius-sm);
  }

  .name {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .owner {
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
  }
</style>
