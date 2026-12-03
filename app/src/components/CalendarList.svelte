<script lang="ts" generics="C">
  // Agendas du panneau de navigation, groupés par propriétaire (« Sur cet
  // ordinateur », puis chaque compte) : case pour afficher ou masquer,
  // couleur, nom, menu « ⋯ » (renommer, couleur, exporter, supprimer ;
  // pas de suppression pour un agenda principal), puis « Nouvel agenda ».
  import { DropdownMenu } from "bits-ui";
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import PencilIcon from "@lucide/svelte/icons/pencil";
  import PaletteIcon from "@lucide/svelte/icons/palette";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import DownloadIcon from "@lucide/svelte/icons/download";
  import { m } from "../lib/paraglide/messages.js";
  import type { AccountDto, CalendarDto } from "../lib/ipc/api";
  import type { CommandRegistry } from "../lib/commands/registry";
  import { RegistryWatch } from "../lib/commands/watch.svelte";
  import { describeCommand } from "../lib/commands/describe";
  import { calendarListActions } from "../lib/visible-actions";
  import { groupCalendars, type CalendarManager } from "../lib/calendar-manage.svelte";

  interface Props {
    calendars: CalendarDto[];
    accounts: AccountDto[];
    manager: CalendarManager;
    registry: CommandRegistry<C>;
    context: C;
    /** Renommer ou changer la couleur : dialogue de l'agenda. */
    onEdit: (calendar: CalendarDto) => void;
    /** Supprimer : confirmation avec le nombre d'événements. */
    onDelete: (calendar: CalendarDto) => void;
  }

  let { calendars, accounts, manager, registry, context, onEdit, onDelete }: Props = $props();

  const groups = $derived(groupCalendars(calendars, accounts));
  const actions = calendarListActions();

  // Le registre n'est pas réactif : relecture à chaque modification.
  const watch = new RegistryWatch(() => registry);

  function describe(id: string, label?: string) {
    void watch.version;
    return describeCommand(registry, id, context, label);
  }
</script>

<section class="calendars" aria-labelledby="calendar-list-title">
  <h2 id="calendar-list-title">{m.calendar_list()}</h2>
  {#each groups as group (group.title ?? "")}
    <h3 class="owner">{group.title ?? m.calendar_primary_this_computer()}</h3>
    <ul>
      {#each group.calendars as calendar (calendar.id)}
        {@const menuLabel = m.calendar_menu({ name: calendar.name })}
        <li class:hidden={!calendar.visible}>
          <label class="toggle" title={m.calendar_show({ name: calendar.name })}>
            <input
              type="checkbox"
              checked={calendar.visible}
              aria-label={m.calendar_show({ name: calendar.name })}
              style:--swatch={calendar.color.background}
              style:--swatch-text={calendar.color.text}
              onchange={() => void manager.toggle(calendar)}
            />
            <span class="name">{calendar.name}</span>
          </label>
          <DropdownMenu.Root>
            <DropdownMenu.Trigger>
              {#snippet child({ props })}
                <button
                  {...props}
                  class="btn btn-ghost icon calendar-menu"
                  type="button"
                  title={menuLabel}
                  aria-label={menuLabel}
                >
                  <EllipsisIcon size={16} aria-hidden="true" />
                </button>
              {/snippet}
            </DropdownMenu.Trigger>
            <DropdownMenu.Portal>
              <DropdownMenu.Content class="menu" aria-label={menuLabel} align="end" sideOffset={4}>
                <DropdownMenu.Item class="menu-item" onSelect={() => onEdit(calendar)}>
                  <PencilIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.calendar_rename()}</span>
                </DropdownMenu.Item>
                <DropdownMenu.Item class="menu-item" onSelect={() => onEdit(calendar)}>
                  <PaletteIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.calendar_recolor()}</span>
                </DropdownMenu.Item>
                <DropdownMenu.Item
                  class="menu-item"
                  onSelect={() => void manager.exportCalendar(calendar)}
                >
                  <DownloadIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.calendar_export()}</span>
                </DropdownMenu.Item>
                {#if !calendar.primary}
                  <DropdownMenu.Separator class="menu-separator" />
                  <DropdownMenu.Item class="menu-item" onSelect={() => onDelete(calendar)}>
                    <TrashIcon size={16} aria-hidden="true" />
                    <span class="menu-label">{m.calendar_delete()}</span>
                  </DropdownMenu.Item>
                {/if}
              </DropdownMenu.Content>
            </DropdownMenu.Portal>
          </DropdownMenu.Root>
        </li>
      {/each}
    </ul>
  {/each}
  {#if manager.error}
    <p class="error" role="alert">{manager.error}</p>
  {/if}
  {#if manager.notice}
    <p class="notice" role="status">{manager.notice}</p>
  {/if}
  {#each actions as action (action.command)}
    {@const d = describe(action.command, action.label?.())}
    <button
      class="btn btn-ghost new"
      type="button"
      title={d?.tooltip}
      disabled={!d?.enabled}
      onclick={() => void registry.execute(action.command, context)}
    >
      <action.icon size={16} aria-hidden="true" />
      <span>{d?.label}</span>
    </button>
  {/each}
</section>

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

  h3.owner {
    margin: var(--space-2) 0 0;
    overflow: hidden;
    color: var(--color-text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-normal);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    border-radius: var(--radius-sm);
  }

  li:hover {
    background: var(--color-hover);
  }

  li.hidden .name {
    color: var(--color-text-muted);
  }

  .toggle {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    padding: var(--space-1) var(--space-1);
    cursor: pointer;
  }

  /* Case à la couleur de l'agenda : pleine si affiché, cerclée sinon. */
  .toggle input {
    display: grid;
    flex: none;
    place-content: center;
    width: 16px;
    height: 16px;
    margin: 0;
    border: 2px solid var(--swatch);
    border-radius: var(--radius-sm);
    background: transparent;
    appearance: none;
    cursor: pointer;
  }

  .toggle input:checked {
    background: var(--swatch);
  }

  .toggle input:checked::after {
    width: 4px;
    height: 8px;
    margin-top: -2px;
    border: solid var(--swatch-text);
    border-width: 0 2px 2px 0;
    content: "";
    transform: rotate(45deg);
  }

  .toggle input:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: 2px;
  }

  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  /* « ⋯ » toujours visible, discret, comme celui d'un compte. */
  .calendar-menu {
    flex: none;
    color: var(--color-text-muted);
  }

  li:hover .calendar-menu,
  .calendar-menu[aria-expanded="true"] {
    color: var(--color-text);
  }

  .new {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    margin-top: var(--space-1);
    padding: var(--space-1);
    justify-content: flex-start;
  }

  .error {
    margin: var(--space-1) 0;
    color: var(--color-danger);
    font-size: var(--font-size-sm);
  }

  .notice {
    margin: var(--space-1) 0;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
</style>
