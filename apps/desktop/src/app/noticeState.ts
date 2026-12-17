import type { Activity } from "../engine/projectTypes";
import type { RegisterId } from "../engine/registerTypes";
import type { EngineEvent, Notice } from "../engine/types";
import { formatClock } from "../format";

export interface ShownNotice {
  id: number;
  register: RegisterId;
  notice: Notice;
}

const MOST_SHOWN = 4;

/** The notices to show after `event`; `id` names a notice it adds. A warning goes once the
 * person's changes are gone or nobody else is working on the project anymore, a newer version
 * of a project replaces what was shown about an older one, and a clicked system notification
 * has told what it shows about its project. */
export function nextNotices(shown: ShownNotice[], event: EngineEvent, id: number): ShownNotice[] {
  if (event.type === "show") {
    const { register, project } = event.target;
    if (project === null) return shown;
    return shown.flatMap((n) =>
      n.register === register ? withoutProject([n], n.id, project) : [n],
    );
  }
  if (event.type === "notice") {
    const { register, notice } = event;
    const kept = shown.flatMap((old): ShownNotice[] => {
      if (old.register !== register) return [old];
      if (notice.kind === "both-changing") {
        const same = old.notice.kind === "both-changing" && old.notice.project === notice.project;
        return same ? [] : [old];
      }
      if (old.notice.kind !== "new-versions") return [old];
      const newer = new Set(notice.versions.map((v) => v.project));
      const versions = old.notice.versions.filter((v) => !newer.has(v.project));
      return versions.length > 0 ? [{ ...old, notice: { ...old.notice, versions } }] : [];
    });
    return [...kept, { id, register, notice }].slice(-MOST_SHOWN);
  }
  if (event.type !== "activity") return shown;
  const update = event.update;
  let over: string[] = [];
  if (update.type === "local-changes" && !update.hasChanges) over = [update.project];
  if (update.type === "polled") {
    over = update.activityChanged.filter((a) => a.others.length === 0).map((a) => a.project);
  }
  if (over.length === 0) return shown;
  return shown.filter(
    ({ register, notice }) =>
      register !== event.register ||
      notice.kind !== "both-changing" ||
      !over.includes(notice.project),
  );
}

/** Notice `id` without what it says about `project`; gone when nothing is left. */
export function withoutProject(shown: ShownNotice[], id: number, project: string): ShownNotice[] {
  return shown.flatMap((n): ShownNotice[] => {
    if (n.id !== id) return [n];
    if (n.notice.kind === "both-changing") return n.notice.project === project ? [] : [n];
    const versions = n.notice.versions.filter((v) => v.project !== project);
    return versions.length > 0 ? [{ ...n, notice: { ...n.notice, versions } }] : [];
  });
}

function listed(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

/** The person's name, or their own other computer. */
export function who(activity: Activity, first: boolean): string {
  if (!activity.elsewhere) return activity.member.name;
  return first ? "Your other computer" : "your other computer";
}

/** What the window says when the person started changing a project others are changing. */
export function bothChangingText(name: string, others: Activity[]) {
  const names = listed(others.map((o, index) => who(o, index === 0)));
  const since = others.map(
    (o, index) =>
      `${who(o, index === 0)}${index === 0 ? " has been working on it" : ""} since ${formatClock(o.since)}`,
  );
  return {
    title: `${names} ${others.length === 1 ? "is" : "are"} also changing ${name}`,
    body:
      others.length === 1
        ? `${listed(since)}. You’re both changing it now: whoever shares second will be asked what to keep.`
        : `${listed(since)}. You’re all changing it now: whoever shares later will be asked what to keep.`,
  };
}
