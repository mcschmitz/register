// Takes the screenshots in docs/images/ from the browser preview and its made-up projects.
// Run with `pnpm --filter @register/desktop screenshots`; needs Playwright's Chromium
// (`pnpm --filter @register/desktop exec playwright install chromium`) and, to compress the
// images, `pngquant` on the PATH.

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import { createServer } from "vite";

const app = fileURLToPath(new URL("..", import.meta.url));
const out = fileURLToPath(new URL("../../../docs/images/", import.meta.url));
const icon = readFileSync(new URL("../public/icon.svg", import.meta.url), "utf8");

const register = "#/r/reg-harbour-lane";
const window = { width: 1280, height: 800 };

/** Each shot opens the preview afresh, so one shot's clicks never show in another. */
const shots = [
  {
    name: "hero",
    hash: register,
    act: async (page) => {
      // The sample register starts with an unfinished add; the first impression is a tidy list.
      await page.getByRole("link", { name: "Coastline Sketches" }).click();
      await page.getByRole("button", { name: "Cancel sharing" }).click();
      await page.getByRole("button", { name: "Stop sharing" }).click();
      await page.getByRole("link", { name: "Coastline Sketches" }).waitFor({ state: "detached" });
      await page.locator(".toasts").getByRole("button", { name: "Dismiss" }).click();
      await page.locator(".toasts").getByRole("button").waitFor({ state: "detached" });
      await page.getByRole("link", { name: "Midnight Drive" }).click();
      await page.getByText("Re-recorded the bridge vocals", { exact: true }).waitFor();
    },
    // Ends above the sample register's unreadable project, an error state for another page.
    clip: { x: 0, y: 0, width: 1280, height: 600 },
  },
  {
    name: "share",
    hash: `${register}/p/prj-2`,
    act: async (page) => {
      await page.getByRole("button", { name: "Share changes" }).first().click();
      await page.getByRole("textbox").last().fill("Harbour footage for the opening");
    },
    clip: "dialog",
  },
  {
    name: "progress",
    hash: register,
    act: async (page) => {
      await page.getByRole("button", { name: "Add project" }).click();
      for (const folder of ["Late Night Loops", "Choir Takes", "Café Interview"]) {
        await page.getByText(folder, { exact: true }).click();
      }
      await page.getByRole("button", { name: "Share 3 projects" }).click();
      await page.locator("dialog[open]").waitFor({ state: "detached" });
      await page.getByRole("link", { name: "Late Night Loops" }).click();
      // The time left appears once a transfer has run for 20 seconds.
      await page.getByText(/left$/).first().waitFor({ timeout: 60_000 });
    },
    clip: { x: 0, y: 56, width: 1280, height: 350 },
  },
  {
    name: "activity",
    query: "?others",
    hash: register,
    act: async (page) => {
      await page.getByText("Sam is also changing Midnight Drive").waitFor();
      await page.getByText("New versions").waitFor();
    },
    clip: { x: 0, y: 56, width: 1280, height: 556 },
  },
  {
    name: "restore",
    hash: `${register}/p/prj-5`,
    act: async (page) => {
      await page.getByRole("button", { name: "Restore" }).nth(2).click();
      await page.getByText("What changes in your folder").waitFor();
    },
    clip: "dialog",
  },
  {
    name: "clash",
    hash: `${register}/p/prj-3`,
    act: async (page) => {
      await page.getByRole("button", { name: "Get latest" }).first().click();
      await page.getByRole("button", { name: "Next: choose what to keep" }).click();
      await page.getByText("Keep both").waitFor();
    },
    clip: "dialog",
  },
  {
    name: "registers",
    hash: "#/",
    ready: "Your registers",
    viewport: { width: 760, height: 560 },
    // Ends below the second register, above the ones that cannot be opened.
    clip: { x: 0, y: 0, width: 760, height: 350 },
  },
  {
    name: "trash",
    hash: `${register}/trash/prj-7`,
    ready: "Put back",
    clip: { x: 0, y: 0, width: 1280, height: 384 },
  },
  { name: "backups", hash: `${register}/backups`, ready: "Unfinished downloads", clip: "main" },
  {
    name: "setup",
    hash: "#/create",
    ready: "What it costs",
    viewport: { width: 760, height: 1250 },
    clip: "main",
  },
  {
    name: "setup-amazon",
    hash: "#/create",
    act: async (page) => {
      await page.getByRole("radio", { name: /Amazon Web Services/ }).check();
      await page.getByText("Good to know").waitFor();
    },
    viewport: { width: 760, height: 1450 },
    clip: "main",
  },
  {
    name: "computers",
    query: "?amazon",
    hash: `${register}/settings`,
    ready: "Studio iMac",
    viewport: { width: 760, height: 1000 },
    clip: "#owner-computers",
  },
  {
    name: "invite",
    hash: `${register}/people`,
    act: async (page) => {
      await page.getByRole("button", { name: "Invite someone" }).click();
      await page.getByRole("textbox").first().fill("Robin");
      await page.getByRole("button", { name: "Make invite" }).click();
      await page.getByText("Invite for Robin").waitFor();
    },
    clip: "dialog",
  },
  {
    name: "join",
    hash: "#/join",
    act: async (page) => {
      await page.getByRole("textbox").first().fill("register1-made-up-sample-code-for-the-preview");
      await page.getByRole("button", { name: /check/i }).first().click();
      await page.getByRole("button", { name: "Choose folder…" }).click();
      await page.getByText("/Users/mia/Projects/Register").waitFor();
    },
    clip: "main",
  },
  {
    name: "own",
    hash: "#/open-own",
    act: async (page) => {
      await page
        .getByLabel("Setup code")
        .fill("register-setup1-made-up-sample-code-for-the-preview");
      await page.getByRole("button", { name: "Check the code" }).click();
      await page.getByRole("radio", { name: /Mia/ }).check();
      await page.getByRole("button", { name: "Choose folder…" }).click();
      await page.getByText("/Users/mia/Projects/Register").waitFor();
    },
    viewport: { width: 760, height: 1000 },
    clip: "main",
  },
];

async function take(browser, base, shot) {
  const context = await browser.newContext({
    viewport: shot.viewport ?? window,
    deviceScaleFactor: 2,
    colorScheme: "dark",
    locale: "en-US",
    timezoneId: "Europe/Berlin",
  });
  const page = await context.newPage();
  // A fixed clock keeps "since 4:42 PM" and the dates the same from one run to the next.
  await page.clock.install({ time: new Date("2026-12-10T17:30:00+01:00") });
  await page.goto(`${base}${shot.query ?? ""}${shot.hash}`);
  if (shot.ready) await page.getByText(shot.ready).first().waitFor();
  if (shot.act) await shot.act(page);
  await page.waitForTimeout(600);
  const path = `${out}${shot.name}.png`;
  if (typeof shot.clip === "string") {
    await page
      .locator(shot.clip === "dialog" ? "dialog[open]" : shot.clip)
      .first()
      .screenshot({ path });
  } else {
    await page.screenshot({ path, clip: shot.clip });
  }
  await context.close();
  return path;
}

async function linkPreview(browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 640 } });
  const hero = readFileSync(`${out}hero.png`).toString("base64");
  await page.setContent(`<!doctype html>
<style>
  body { margin: 0; width: 1280px; height: 640px; overflow: hidden; background: #141716;
    color: #e8ece9; font-family: Inter, system-ui, sans-serif; position: relative; }
  .text { position: absolute; left: 72px; top: 150px; width: 470px; }
  .mark { width: 96px; height: 96px; }
  h1 { font-size: 72px; margin: 28px 0 16px; letter-spacing: -1px; }
  p { font-size: 28px; line-height: 1.35; color: #b9c2bd; margin: 0; }
  img.shot { position: absolute; left: 600px; top: 109px; width: 900px; border-radius: 14px;
    border: 1px solid #2c3330; box-shadow: 0 20px 60px rgb(0 0 0 / 55%); }
</style>
<div class="text">
  <div class="mark">${icon.replace("<svg ", '<svg width="96" height="96" ')}</div>
  <h1>Register</h1>
  <p>Versions of shared project folders, kept in online storage you own.</p>
</div>
<img class="shot" src="data:image/png;base64,${hero}">`);
  const path = `${out}link-preview.png`;
  await page.screenshot({ path });
  await page.close();
  return path;
}

function compress(paths) {
  try {
    execFileSync("pngquant", [
      "--quality=70-95",
      "--speed=1",
      "--strip",
      "--force",
      "--ext=.png",
      ...paths,
    ]);
  } catch (error) {
    console.warn(`pngquant did not run (${error.message}); the images are not compressed.`);
  }
}

await mkdir(out, { recursive: true });
const server = await createServer({ root: app, server: { port: 1421, strictPort: false } });
await server.listen();
const base = server.resolvedUrls?.local[0];
if (!base) throw new Error("The preview did not start.");
const browser = await chromium.launch();
try {
  const only = process.argv.slice(2);
  const paths = [];
  for (const shot of shots.filter((s) => only.length === 0 || only.includes(s.name))) {
    paths.push(await take(browser, base, shot));
    console.log(`${shot.name}.png`);
  }
  if (only.length === 0 || only.includes("link-preview")) paths.push(await linkPreview(browser));
  compress(paths);
} finally {
  await browser.close();
  await server.close();
}
