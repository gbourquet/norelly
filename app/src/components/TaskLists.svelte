<script lang="ts" generics="C">
  // Listes de tâches du panneau de navigation : « Mes tâches » d'abord,
  // puis les autres, chacune avec son nombre de tâches à faire et son
  // menu « ⋯ » (renommer, exporter ; supprimer, sauf la liste par
  // défaut), puis « Nouvelle liste ».
  import { DropdownMenu } from "bits-ui";
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import PencilIcon from "@lucide/svelte/icons/pencil";
  import DownloadIcon from "@lucide/svelte/icons/download";
  import TrashIcon from "@lucide/svelte/icons/trash-2";
  import PlusIcon from "@lucide/svelte/icons/plus";
  import LockIcon from "@lucide/svelte/icons/lock";
  import { m } from "../lib/paraglide/messages.js";
  import type { TaskListDto } from "../lib/ipc/api";
  import type { CommandRegistry } from "../lib/commands/registry";
  import { RegistryWatch } from "../lib/commands/watch.svelte";
  import { describeCommand } from "../lib/commands/describe";
  import type { TasksState } from "../lib/tasks.svelte";

  interface Props {
    tasks: TasksState;
    registry: CommandRegistry<C>;
    context: C;
    onRename: (list: TaskListDto) => void;
    onDelete: (list: TaskListDto) => void;
    /** Exporte la liste dans un fichier .ics. */
    onExport: (list: TaskListDto) => void;
  }

  let { tasks, registry, context, onRename, onDelete, onExport }: Props = $props();

  // Le registre n'est pas réactif : relecture à chaque modification.
  const watch = new RegistryWatch(() => registry);
  const newList = $derived.by(() => {
    void watch.version;
    return describeCommand(registry, "tasks.new-list", context, m.tasks_new_list());
  });
</script>

<section class="task-lists" aria-labelledby="task-lists-title">
  <h2 id="task-lists-title">{m.tasks_lists()}</h2>
  <ul>
    {#each tasks.lists as list (list.id)}
      {@const menuLabel = m.tasks_list_menu({ name: list.name })}
      {@const current = list.id === tasks.selectedId}
      <li class:current>
        <button
          class="pick"
          type="button"
          aria-current={current ? "true" : undefined}
          onclick={() => void tasks.select(list.id)}
        >
          <span class="name">{list.name}</span>
          {#if list.read_only}
            {@const readOnly = m.tasks_list_read_only()}
            <span class="badge" role="img" title={readOnly} aria-label={readOnly}>
              <LockIcon size={14} aria-hidden="true" />
            </span>
          {/if}
          {#if list.open > 0}
            <span class="count" aria-label={m.tasks_open_count({ count: list.open })}
              >{list.open}</span
            >
          {/if}
        </button>
        <DropdownMenu.Root>
          <DropdownMenu.Trigger>
            {#snippet child({ props })}
              <button
                {...props}
                class="btn btn-ghost icon list-menu"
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
              <DropdownMenu.Item class="menu-item" onSelect={() => onRename(list)}>
                <PencilIcon size={16} aria-hidden="true" />
                <span class="menu-label">{m.tasks_rename_list()}</span>
              </DropdownMenu.Item>
              <DropdownMenu.Item class="menu-item" onSelect={() => onExport(list)}>
                <DownloadIcon size={16} aria-hidden="true" />
                <span class="menu-label">{m.tasks_export_list()}</span>
              </DropdownMenu.Item>
              {#if !list.default}
                <DropdownMenu.Separator class="menu-separator" />
                <DropdownMenu.Item class="menu-item" onSelect={() => onDelete(list)}>
                  <TrashIcon size={16} aria-hidden="true" />
                  <span class="menu-label">{m.tasks_delete_list()}</span>
                </DropdownMenu.Item>
              {/if}
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
      </li>
    {/each}
  </ul>
  {#if newList !== null}
    <button
      class="btn btn-ghost new"
      type="button"
      title={newList.tooltip}
      disabled={!newList.enabled}
      onclick={() => void registry.execute("tasks.new-list", context)}
    >
      <PlusIcon size={16} aria-hidden="true" />
      <span>{newList.label}</span>
    </button>
  {/if}
</section>

<style>
  .badge {
    display: inline-flex;
    flex: none;
    color: var(--color-text-muted);
  }

  .task-lists {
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
    align-items: center;
    gap: var(--space-1);
    border-radius: var(--radius-sm);
  }

  li:hover {
    background: var(--color-hover);
  }

  li.current {
    background: var(--color-selected);
  }

  .pick {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    padding: var(--space-1);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .pick:focus-visible {
    outline: 2px solid var(--color-focus);
    outline-offset: -2px;
  }

  li.current .pick {
    font-weight: var(--font-weight-bold);
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .count {
    flex: none;
    color: var(--color-text-muted);
    font-size: var(--font-size-sm);
  }

  /* « ⋯ » toujours visible, discret, comme celui d'un agenda. */
  .list-menu {
    flex: none;
    color: var(--color-text-muted);
  }

  li:hover .list-menu,
  .list-menu[aria-expanded="true"] {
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
    text-align: left;
  }
</style>
