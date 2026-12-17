import { describe, expect, it } from "vitest";
import type { Activity } from "../engine/projectTypes";
import type { ActivityUpdate, EngineEvent, Notice, SharedVersion } from "../engine/types";
import { bothChangingText, nextNotices, withoutProject, type ShownNotice } from "./noticeState";

const register = "reg-band";
const sam: Activity = {
  member: { id: "mem-sam", name: "Sam" },
  since: "2026-12-09T18:00:00Z",
  elsewhere: false,
};

function notice(notice: Notice): EngineEvent {
  return { type: "notice", register, notice };
}

function activity(update: ActivityUpdate): EngineEvent {
  return { type: "activity", register, update };
}

function warning(project: string, others = [sam]): EngineEvent {
  return notice({ kind: "both-changing", project, name: project, others });
}

function version(project: string, number: number): SharedVersion {
  const author = { id: "mem-alex", name: "Alex" };
  return { project, name: project, number, author, message: "", deleted: false };
}

function after(...events: EngineEvent[]): ShownNotice[] {
  return events.reduce<ShownNotice[]>((shown, event, id) => nextNotices(shown, event, id), []);
}

describe("notices", () => {
  it("shows a warning about a project in place of an earlier one", () => {
    const shown = after(warning("song"), warning("beat"), warning("song"));
    expect(shown.map((n) => n.id)).toEqual([1, 2]);
  });

  it("drops a warning once the person’s changes are gone", () => {
    const gone = activity({
      type: "local-changes",
      project: "song",
      hasChanges: false,
      others: [sam],
    });
    expect(after(warning("song"), gone)).toEqual([]);
  });

  it("drops a warning once nobody else is working on the project", () => {
    const polled = activity({
      type: "polled",
      latestChanged: [],
      newerVersions: [],
      activityChanged: [{ project: "song", others: [] }],
    });
    expect(after(warning("song"), polled)).toEqual([]);
  });

  it("shows a newer version of a project in place of the older one", () => {
    const shown = after(
      notice({ kind: "new-versions", versions: [version("song", 2), version("beat", 4)] }),
      notice({ kind: "new-versions", versions: [version("song", 3)] }),
    );
    expect(shown.map((n) => n.notice)).toEqual([
      { kind: "new-versions", versions: [version("beat", 4)] },
      { kind: "new-versions", versions: [version("song", 3)] },
    ]);
  });

  it("keeps the four latest", () => {
    const shown = after(...["a", "b", "c", "d", "e"].map((project) => warning(project)));
    expect(shown.map((n) => n.id)).toEqual([1, 2, 3, 4]);
  });

  it("forgets a version once the person followed it", () => {
    const shown = after(
      notice({ kind: "new-versions", versions: [version("song", 2), version("beat", 4)] }),
    );
    const [first] = shown;
    expect(withoutProject(shown, first?.id ?? -1, "song").map((n) => n.notice)).toEqual([
      { kind: "new-versions", versions: [version("beat", 4)] },
    ]);
  });

  it("forgets what a clicked system notification was about", () => {
    const clicked: EngineEvent = { type: "show", target: { register, project: "song" } };
    expect(after(warning("song"), warning("beat"), clicked).map((n) => n.id)).toEqual([1]);
  });

  it("calls the person’s own other computer by that name", () => {
    const mine: Activity = { ...sam, member: { id: "mem-mia", name: "Mia" }, elsewhere: true };
    const text = bothChangingText("Song", [mine, sam]);
    expect(text.title).toBe("Your other computer and Sam are also changing Song");
    expect(text.body).not.toContain("Mia");
  });
});
