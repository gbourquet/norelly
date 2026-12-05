// Fichiers de tâches : bilan d'un import (événements et tâches d'un même
// fichier) et export d'une liste dans un fichier .ics choisi dans le
// sélecteur d'enregistrement du système. Rust prépare, borne et écrit le
// fichier ; l'interface ne fait que montrer le bilan ou le refus.

import type { Api, CalendarImportOutcomeDto, TaskListDto } from "./ipc/api";
import { errorText } from "./errors";
import { m } from "./paraglide/messages.js";

export type TaskExportApi = Pick<Api, "exportTaskList">;

/** Bilan d'un import : événements, tâches, ou les deux. */
export function importNotice(outcome: CalendarImportOutcomeDto): string {
  const parts: string[] = [];
  if (outcome.calendar !== null) {
    parts.push(
      m.calendar_import_notice({ added: outcome.counts.added, updated: outcome.counts.updated }),
    );
  }
  if (outcome.tasks !== null) {
    parts.push(
      m.calendar_import_tasks_notice({
        added: outcome.tasks.added,
        updated: outcome.tasks.updated,
      }),
    );
  }
  return parts.join(" ");
}

/** Exporte la liste `list` entière ; rend le bilan, le texte du refus, ou
 * `null` si l'utilisateur annule. */
export async function exportTaskList(
  api: TaskExportApi,
  list: TaskListDto,
): Promise<string | null> {
  try {
    const outcome = await api.exportTaskList(
      list.id,
      m.tasks_export_pick_title({ name: list.name }),
      m.tasks_export_filter(),
    );
    if (outcome === null) return null;
    return m.tasks_export_notice({
      name: list.name,
      file: outcome.file_name,
      count: outcome.tasks,
    });
  } catch (e) {
    return errorText(e);
  }
}
