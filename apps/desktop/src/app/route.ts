import { useSyncExternalStore } from "react";

export type Route =
  | { screen: "registers" }
  | { screen: "create" }
  | { screen: "join" }
  | { screen: "open-own" }
  | { screen: "owner-access"; folder: string }
  | { screen: "join-again"; folder: string }
  | { screen: "register"; registerId: string; projectId?: string }
  | { screen: "trash"; registerId: string; projectId?: string }
  | { screen: "backups"; registerId: string }
  | { screen: "people"; registerId: string }
  | { screen: "settings"; registerId: string };

function parseRoute(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  const [first, registerId, third, projectId] = parts;
  if (first === "create") return { screen: "create" };
  if (first === "join") return { screen: "join" };
  if (first === "open-own") return { screen: "open-own" };
  if (first === "owner-access" && registerId) return { screen: "owner-access", folder: registerId };
  if (first === "join-again" && registerId) return { screen: "join-again", folder: registerId };
  if (first === "r" && registerId) {
    if (third === "trash") {
      return { screen: "trash", registerId, projectId: parts[3] };
    }
    if (third === "backups" || third === "people" || third === "settings") {
      return { screen: third, registerId };
    }
    return { screen: "register", registerId, projectId: third === "p" ? projectId : undefined };
  }
  return { screen: "registers" };
}

export function href(route: Route): string {
  const e = encodeURIComponent;
  switch (route.screen) {
    case "registers":
      return "#/";
    case "create":
    case "join":
    case "open-own":
      return `#/${route.screen}`;
    case "owner-access":
    case "join-again":
      return `#/${route.screen}/${e(route.folder)}`;
    case "register":
      return route.projectId
        ? `#/r/${e(route.registerId)}/p/${e(route.projectId)}`
        : `#/r/${e(route.registerId)}`;
    case "backups":
    case "people":
    case "settings":
      return `#/r/${e(route.registerId)}/${route.screen}`;
    case "trash":
      return route.projectId
        ? `#/r/${e(route.registerId)}/trash/${e(route.projectId)}`
        : `#/r/${e(route.registerId)}/trash`;
  }
}

export function navigate(route: Route) {
  window.location.hash = href(route);
}

function subscribe(onChange: () => void) {
  window.addEventListener("hashchange", onChange);
  return () => {
    window.removeEventListener("hashchange", onChange);
  };
}

export function useRoute(): Route {
  const hash = useSyncExternalStore(subscribe, () => window.location.hash);
  return parseRoute(hash);
}
