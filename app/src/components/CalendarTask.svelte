<script lang="ts">
  // Une tâche dans l'agenda (jour, semaine, mois, planning) : une case à
  // cocher et son titre, qui ouvre la tâche ; l'heure de l'échéance si
  // elle en a une. Bordure pointillée et icône de liste : on ne la
  // confond pas avec un événement. Le titre est affiché échappé.
  import ListTodoIcon from "@lucide/svelte/icons/list-todo";
  import { m } from "../lib/paraglide/messages.js";
  import type { CalendarTaskDto } from "../lib/ipc/api";
  import { formatTime } from "../lib/calendar-format";

  interface Props {
    task: CalendarTaskDto;
    locale: string;
    /** Montre l'heure de l'échéance (sauf échéance sans heure). */
    showTime?: boolean;
    onToggle: (task: CalendarTaskDto) => void;
    onOpen: (task: CalendarTaskDto) => void;
  }

  let { task, locale, showTime = true, onToggle, onOpen }: Props = $props();

  const title = $derived(task.title.trim() || m.calendar_no_title());
  const checkLabel = $derived(task.done ? m.tasks_uncheck({ title }) : m.tasks_check({ title }));
  const time = $derived(task.all_day ? "" : formatTime(task.due, locale));
  const openLabel = $derived(
    time === "" ? m.calendar_task_open({ title }) : m.calendar_task_open_at({ title, time }),
  );
</script>

<span class="task" class:done={task.done}>
  <input
    class="check"
    type="checkbox"
    checked={task.done}
    title={checkLabel}
    aria-label={checkLabel}
    onchange={() => onToggle(task)}
  />
  <button
    class="open"
    type="button"
    title={openLabel}
    aria-label={openLabel}
    onclick={() => onOpen(task)}
  >
    <ListTodoIcon size={12} aria-hidden="true" />
    {#if showTime && time !== ""}<span class="time">{time}</span>{/if}
    <span class="title">{title}</span>
  </button>
</span>

<style>
  .task {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    width: 100%;
    height: 100%;
    padding: 0 var(--space-1);
    border: var(--border-width) dashed var(--color-border-strong);
    border-radius: var(--radius-sm);
    background: var(--color-surface-raised);
    color: var(--color-text);
    font-size: var(--font-size-xs);
    box-sizing: border-box;
  }

  .task:hover {
    background: var(--color-hover);
  }

  .check {
    flex: none;
    margin: 0;
    cursor: pointer;
  }

  .open {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    cursor: pointer;
  }

  .open :global(svg) {
    flex: none;
    color: var(--color-text-muted);
  }

  .time {
    flex: none;
    color: var(--color-text-muted);
  }

  .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .done .title {
    color: var(--color-text-muted);
    text-decoration: line-through;
  }
</style>
