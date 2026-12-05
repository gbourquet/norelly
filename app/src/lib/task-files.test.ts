import { describe, expect, it, vi } from "vitest";
import type { TaskListDto } from "./ipc/api";
import { IpcFailure } from "./errors";
import { exportTaskList, importNotice } from "./task-files";

const list: TaskListDto = {
  id: 4,
  name: "Courses",
  default: false,
  open: 2,
  done: 1,
  read_only: false,
};

describe("bilan d'un import", () => {
  it("événements seuls, tâches seules, ou les deux", () => {
    const counts = { added: 2, updated: 1, ignored: 0 };
    expect(importNotice({ calendar: 1, counts, task_list: null, tasks: null })).toBe(
      "2 événement(s) ajouté(s), 1 mis à jour.",
    );
    expect(
      importNotice({
        calendar: null,
        counts: { added: 0, updated: 0, ignored: 0 },
        task_list: 9,
        tasks: { added: 3, updated: 0, ignored: 1 },
      }),
    ).toBe("3 tâche(s) ajoutée(s), 0 mise(s) à jour.");
    expect(
      importNotice({
        calendar: 1,
        counts,
        task_list: 9,
        tasks: { added: 3, updated: 0, ignored: 1 },
      }),
    ).toBe("2 événement(s) ajouté(s), 1 mis à jour. 3 tâche(s) ajoutée(s), 0 mise(s) à jour.");
  });
});

describe("export d'une liste de tâches", () => {
  it("ouvre le sélecteur nommé d'après la liste et rend le bilan", async () => {
    const api = {
      exportTaskList: vi.fn(async () => ({ tasks: 3, file_name: "Courses.ics" })),
    };
    expect(await exportTaskList(api, list)).toBe(
      "Liste « Courses » exportée dans « Courses.ics » (3 tâche(s)).",
    );
    expect(api.exportTaskList).toHaveBeenCalledWith(
      4,
      "Exporter la liste « Courses »",
      "Fichiers de tâches (.ics)",
    );
  });

  it("annulé : rien à dire ; refus : son texte", async () => {
    const cancelled = { exportTaskList: vi.fn(async () => null) };
    expect(await exportTaskList(cancelled, list)).toBeNull();
    const refused = {
      exportTaskList: vi.fn(async () => {
        throw new IpcFailure("task_list_export_empty");
      }),
    };
    expect(await exportTaskList(refused, list)).toBe("Cette liste n'a aucune tâche à exporter.");
  });
});
