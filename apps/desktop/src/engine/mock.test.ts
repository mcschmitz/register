import { afterEach, expect, it, vi } from "vitest";
import { MockEngine } from "./mock/MockEngine";

afterEach(() => vi.useRealTimers());

it("refuses owner setup for storage without setup instructions", async () => {
  const engine = new MockEngine({ delayScale: 0 });
  const owner = engine["registers"].find((r) => r.info.isOwner);
  if (!owner) throw new Error("the sample register is missing");
  owner.info.storage.provider = "azure";

  await expect(engine.ownerAccessSteps(owner.info.folder)).rejects.toMatchObject({
    kind: "unsupported",
  });
});

it("refuses to add a Google owner computer while keeping the others", async () => {
  const engine = new MockEngine({ delayScale: 0 });
  await expect(engine.openOwnedRegisterSetup("google", "add-one", null)).rejects.toMatchObject({
    kind: "unsupported",
  });
});

it("does not save a setup again when a forgotten check finishes", async () => {
  const engine = new MockEngine({ delayScale: 0 });
  const checking = engine.checkSetupCode("register-setup1-" + "x".repeat(20), "google");
  await engine.forgetSetupCode();
  await checking;
  await expect(
    engine.createRegister({
      name: "Band",
      myName: "Mia",
      folder: "/Band",
      trashRetention: "never",
    }),
  ).rejects.toMatchObject({ kind: "setup-code-invalid" });
});

it("keeps an earlier conflict copy and names the new one the next free number", async () => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-12-10T12:00:00Z") });
  const engine = new MockEngine({ delayScale: 0 });
  const project = engine["registers"].flatMap((r) => r.projects).find((p) => p.id === "prj-3");
  if (!project?.local) throw new Error("the sample project is missing or not downloaded");
  const earlier = { content: "earlier", size: 1 };
  project.local.files.set("Brand guide (conflict, Mia, 2026-12-10).indd", earlier);

  const preview = await engine.previewUpdate("reg-harbour-lane", "prj-3", {});
  expect(preview.conflicts[0]?.copy).toBe("Brand guide (conflict, Mia, 2026-12-10, 2).indd");

  await engine.update("reg-harbour-lane", "prj-3", 5, {}, () => {});
  const files = project.local.files;
  expect(files.get("Brand guide (conflict, Mia, 2026-12-10).indd")).toBe(earlier);
  expect(files.get("Brand guide (conflict, Mia, 2026-12-10, 2).indd")?.content).toBe("mine");
  expect(files.get("Brand guide.indd")?.content).toBe("5");
});
