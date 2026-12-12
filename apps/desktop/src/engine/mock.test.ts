import { afterEach, expect, it, vi } from "vitest";
import { MockEngine } from "./mock";

afterEach(() => vi.useRealTimers());

it("keeps an earlier conflict copy and names the new one the next free number", async () => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-12-10T12:00:00Z") });
  const engine = new MockEngine({ delayScale: 0 });
  type Project = { id: string; local: { files: Map<string, { content: string; size: number }> } };
  const { registers } = engine as unknown as { registers: { projects: Project[] }[] };
  const project = registers.flatMap((r) => r.projects).find((p) => p.id === "prj-3");
  if (!project) throw new Error("the sample project is missing");
  const mine = project.local.files.get("Brand guide.indd");
  const earlier = { content: "earlier", size: 1 };
  project.local.files.set("Brand guide (conflict, Mia, 2026-12-10).indd", earlier);

  const preview = await engine.previewUpdate("reg-harbour-lane", "prj-3", {});
  expect(preview.conflicts[0]?.copy).toBe("Brand guide (conflict, Mia, 2026-12-10, 2).indd");

  await engine.update("reg-harbour-lane", "prj-3", 5, {}, () => {});
  const { files } = project.local;
  expect(files.get("Brand guide (conflict, Mia, 2026-12-10).indd")).toBe(earlier);
  expect(files.get("Brand guide (conflict, Mia, 2026-12-10, 2).indd")).toBe(mine);
  expect(files.get("Brand guide.indd")).not.toBe(mine);
});
