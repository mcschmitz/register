import type { Member } from "../memberTypes";
import {
  type FileState,
  type Files,
  type MockProject,
  type MockRegister,
  type VersionRecord,
  daysAgo,
  file,
  hoursAgo,
  minutesAgo,
  version,
} from "./model";
import { latestVersion, versionFiles } from "./rules";

/** A Live set and `count - 1` samples adding up to `bytes`. */
function sized(name: string, count: number, bytes: number, content: string): Files {
  const files: Files = new Map([[`${name}.als`, file(2_000_000, content)]]);
  for (let index = 1; index < count; index++) {
    files.set(
      `Samples/Take ${index}.wav`,
      file(Math.round((bytes - 2_000_000) / (count - 1)), content),
    );
  }
  return files;
}

let projectCounter = 0;

export function project(
  name: string,
  versions: VersionRecord[],
  local: "latest" | "none" | { base: number; edit?: (files: Files) => void } = "latest",
  extra: Partial<MockProject> = {},
): MockProject {
  const p: MockProject = {
    id: `prj-${++projectCounter}`,
    name,
    versions,
    local: null,
    activity: [],
    ...extra,
  };
  if (local !== "none") {
    const base = local === "latest" ? latestVersion(p).number : local.base;
    const files = new Map(versionFiles(p, base));
    if (local !== "latest") local.edit?.(files);
    p.local = { base, files };
  }
  return p;
}

/** Builds each version from the previous one by applying `edits`. */
export function history(
  steps: [Member, string, string, Record<string, FileState | null>, Partial<VersionRecord>?][],
): VersionRecord[] {
  const versions: VersionRecord[] = [];
  let files: Files = new Map();
  steps.forEach(([author, createdAt, message, edits, extra], index) => {
    files = new Map(files);
    for (const [path, f] of Object.entries(edits)) {
      if (f) files.set(path, f);
      else files.delete(path);
    }
    versions.push(version(index + 1, author, createdAt, message, files, extra));
  });
  return versions;
}

export const ME: Member = { id: "mem-mia", name: "Mia" };
export const ALEX: Member = { id: "mem-alex", name: "Alex" };
export const SAM: Member = { id: "mem-sam", name: "Sam" };
const JO: Member = { id: "mem-jo", name: "Jo" };
const LENA: Member = { id: "mem-lena", name: "Lena" };

export function demoRegisters(): MockRegister[] {
  projectCounter = 0;
  const midnight = history([
    [
      ME,
      daysAgo(21),
      "First sketch",
      {
        "Midnight Drive.als": file(2_100_000, "1"),
        "Samples/Imported/Kick 808.wav": file(1_200_000, "1"),
        "Samples/Imported/Rhodes loop.wav": file(14_600_000, "1"),
      },
    ],
    [
      ALEX,
      daysAgo(18),
      "Bass line and drums",
      {
        "Midnight Drive.als": file(2_400_000, "2"),
        "Samples/Recorded/Bass DI.wav": file(48_300_000, "2"),
      },
    ],
    [
      SAM,
      daysAgo(12),
      "Guide vocals",
      {
        "Midnight Drive.als": file(2_600_000, "3"),
        "Samples/Recorded/Vocals take 1.wav": file(52_000_000, "3"),
        "Samples/Recorded/Vocals take 2.wav": file(51_200_000, "3"),
      },
    ],
    [
      ME,
      daysAgo(9),
      "Arrangement for the second chorus",
      {
        "Midnight Drive.als": file(2_700_000, "4"),
      },
    ],
    [
      JO,
      daysAgo(6),
      "Synth pads, removed the old Rhodes loop",
      {
        "Midnight Drive.als": file(2_900_000, "5"),
        "Samples/Imported/Rhodes loop.wav": null,
        "Samples/Processed/Freeze/Pad freeze.wav": file(36_500_000, "5"),
      },
    ],
    [
      ME,
      daysAgo(2),
      "Tightened the drums",
      {
        "Midnight Drive.als": file(2_950_000, "6"),
      },
    ],
    [
      ALEX,
      hoursAgo(1.2),
      "Re-recorded the bridge vocals",
      {
        "Midnight Drive.als": file(3_100_000, "7"),
        "Samples/Recorded/Vocals bridge.wav": file(44_800_000, "7"),
        "Samples/Recorded/Vocals take 2.wav": null,
      },
    ],
  ]);

  const ferry = history([
    [
      SAM,
      daysAgo(30),
      "Assembly of the interviews",
      {
        "Ferry Documentary.prproj": file(18_000_000, "1"),
        "Footage/Interview Ruth.mov": file(1_400_000_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(14),
      "Trimmed the opening",
      {
        "Ferry Documentary.prproj": file(18_600_000, "2"),
      },
    ],
    [
      SAM,
      daysAgo(3),
      "Music and a new ending",
      {
        "Ferry Documentary.prproj": file(19_100_000, "3"),
        "Audio/Ending theme.wav": file(26_000_000, "3"),
      },
    ],
  ]);

  const glasshouse = history([
    [
      JO,
      daysAgo(40),
      "Logo sketches",
      {
        "Brand guide.indd": file(6_500_000, "1"),
        "Logo/Glasshouse logo.ai": file(3_200_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(33),
      "Colours and type",
      {
        "Brand guide.indd": file(7_900_000, "2"),
        "Swatches/Glasshouse.ase": file(12_000, "2"),
      },
    ],
    [
      ALEX,
      daysAgo(20),
      "Photos from the shop",
      {
        "Brand guide.indd": file(8_200_000, "3"),
        "Photos/Shop front.jpg": file(18_000_000, "3"),
        "Photos/Counter.jpg": file(18_200_000, "3"),
      },
    ],
    [
      JO,
      daysAgo(11),
      "Packaging mockups",
      {
        "Brand guide.indd": file(8_500_000, "4"),
        "Mockups/Paper bag.psd": file(61_000_000, "4"),
      },
    ],
    [
      JO,
      hoursAgo(4),
      "Print-ready guide with the new bag",
      {
        "Brand guide.indd": file(8_550_000, "5"),
        "Exports/Brand guide print.pdf": file(30_200_000, "5"),
      },
    ],
  ]);

  const northern = history([
    [ALEX, daysAgo(90), "First rough cut", { "Northern Lights.drp": file(900_000, "1") }],
    [
      ALEX,
      daysAgo(88),
      "Reordered the night scenes",
      { "Northern Lights.drp": file(1_100_000, "2") },
    ],
    [
      ME,
      daysAgo(80),
      "Voice-over draft",
      {
        "Northern Lights.drp": file(1_300_000, "3"),
        "Audio/Voice-over draft.wav": file(47_000_000, "3"),
      },
    ],
    [
      SAM,
      daysAgo(64),
      "Time-lapse from the ridge",
      {
        "Northern Lights.drp": file(1_700_000, "4"),
        "Footage/Ridge time-lapse.mov": file(410_000_000, "4"),
      },
    ],
    [JO, daysAgo(50), "Tried a faster pace", { "Northern Lights.drp": file(1_750_000, "5") }],
    [
      ME,
      daysAgo(49),
      "Back to version 4",
      { "Northern Lights.drp": file(1_700_000, "4") },
      {
        restoredFrom: 4,
      },
    ],
    [
      ALEX,
      daysAgo(30),
      "Final voice-over",
      {
        "Northern Lights.drp": file(1_900_000, "7"),
        "Audio/Voice-over final.wav": file(56_000_000, "7"),
        "Audio/Voice-over draft.wav": null,
      },
    ],
    [
      JO,
      daysAgo(8),
      "Colour grade for the festival",
      {
        "Northern Lights.drp": file(1_950_000, "8"),
        "Exports/Northern Lights festival.mov": file(88_000_000, "8"),
      },
    ],
  ]);

  const velvet = history([
    [
      ME,
      daysAgo(5),
      "Piano idea",
      {
        "Velvet Hour.als": file(800_000, "1"),
        "Samples/Recorded/Piano.wav": file(32_000_000, "1"),
      },
    ],
    [
      ALEX,
      daysAgo(4),
      "Brushes on the snare",
      {
        "Velvet Hour.als": file(950_000, "2"),
        "Samples/Recorded/Brushes.wav": file(29_000_000, "2"),
      },
    ],
  ]);

  const posters = history([
    [
      JO,
      daysAgo(60),
      "Print files for the festival posters",
      {
        "Poster series.indd": file(3_400_000, "1"),
        "Print/01 Harbour.tif": file(980_000_000, "1"),
        "Print/02 Lighthouse.tif": file(1_100_000_000, "1"),
        "Print/03 Ferris Wheel.tif": file(1_050_000_000, "1"),
        "Print/04 Last Ferry.tif": file(1_090_000_000, "1"),
      },
    ],
    [
      JO,
      daysAgo(45),
      "Brighter blues on the lighthouse",
      {
        "Print/02 Lighthouse.tif": file(1_100_000_000, "2"),
      },
    ],
  ]);

  const oldSite = history([
    [
      SAM,
      daysAgo(200),
      "Home page ideas",
      {
        "Website.sketch": file(1_200_000, "1"),
        "Images/Hero photo.jpg": file(65_000_000, "1"),
      },
    ],
    [JO, daysAgo(3), "Moved to the trash", {}, { deleted: true, files: new Map() }],
  ]);

  const studio: MockRegister = {
    info: {
      id: "reg-harbour-lane",
      name: "Harbour Lane Studio",
      folder: "/Users/mia/Projects/Harbour Lane Studio",
      me: ME,
      isOwner: true,
      storage: { provider: "google", name: "register-harbour-lane-k3x9", host: null },
    },
    unreadable: [
      {
        id: "prj-from-the-future",
        latest: 4,
        reason: "version 4 of the project was shared by a newer version of Register",
      },
    ],
    backups: [
      {
        id: "2026-11-28T18-04-11.512Z",
        createdAt: daysAgo(11),
        folder:
          "/Users/mia/Projects/Harbour Lane Studio/.register/backups/2026-11-28T18-04-11.512Z",
        files: ["Glasshouse Rebrand/Brand guide.indd", "Glasshouse Rebrand/Photos/Window.jpg"],
        sizeBytes: 14_200_000,
      },
    ],
    staged: [
      {
        project: "prj-6",
        sizeBytes: 640_000_000,
        folder: "/Users/mia/Projects/Harbour Lane Studio/.register/staging/prj-6",
      },
    ],
    projects: [
      project(
        "Midnight Drive",
        midnight,
        { base: 6 },
        {
          activity: [{ member: SAM, since: minutesAgo(48), elsewhere: false }],
        },
      ),
      project(
        "Ferry Documentary",
        ferry,
        {
          base: 3,
          edit: (files) => {
            files.set("Ferry Documentary.prproj", file(19_400_000, "mine"));
            files.set("Footage/Harbour at dawn.mov", file(227_000_000, "mine"));
          },
        },
        { loseNextShareTo: SAM },
      ),
      project("Glasshouse Rebrand", glasshouse, {
        base: 4,
        edit: (files) => {
          files.set("Brand guide.indd", file(8_600_000, "mine"));
          files.set("Photos/Window display.jpg", file(9_800_000, "mine"));
        },
      }),
      project(
        "Velvet Hour",
        velvet,
        {
          base: 2,
          edit: (files) => {
            files.set("Velvet Hour.als", file(1_000_000, "mine"));
            files.set("Samples/Recorded/Upright bass.wav", file(27_300_000, "mine"));
            files.delete("Samples/Recorded/Brushes.wav");
          },
        },
        {
          warnings: [
            {
              kind: "sample_outside_project",
              set: "Velvet Hour.als",
              sample: "/Users/mia/Music/Ableton/User Library/Samples/Vinyl crackle.wav",
              pack: null,
            },
            {
              kind: "sample_outside_project",
              set: "Velvet Hour.als",
              sample: "Drum Booth/Kits/Brush Kit.adg",
              pack: "Drum Booth",
            },
          ],
        },
      ),
      project("Northern Lights", northern, "latest", {
        activity: [{ member: ALEX, since: hoursAgo(2.5), elsewhere: false }],
        unreadable: [5],
      }),
      project("Festival Posters", posters, "none"),
      project("Old Website Mockups", oldSite, { base: 1 }),
    ],
    members: [ALEX, SAM, JO],
    trashDays: 30,
    adding: [
      {
        id: "prj-coastline",
        message: "First version",
        stored: 260_000_000,
        cancelled: false,
        folder: {
          name: "Coastline Sketches",
          fileCount: 64,
          sizeBytes: 610_000_000,
          files: sized("Coastline Sketches", 64, 610_000_000, "k"),
        },
      },
    ],
    newFolders: [
      {
        name: "Late Night Loops",
        fileCount: 142,
        sizeBytes: 901_000_000,
        files: sized("Late Night Loops", 142, 901_000_000, "l"),
      },
      {
        name: "Harbour Field Recordings",
        fileCount: 38,
        sizeBytes: 344_000_000,
        dropsConnection: true,
        files: sized("Harbour Field Recordings", 38, 344_000_000, "h"),
      },
      {
        name: "Choir Takes",
        fileCount: 21,
        sizeBytes: 158_000_000,
        files: sized("Choir Takes", 21, 158_000_000, "q"),
      },
      {
        name: "Untitled Idea 12",
        fileCount: 3,
        sizeBytes: 41_600_000,
        warnings: [
          {
            kind: "sample_missing",
            set: "Untitled Idea 12.als",
            sample: "Samples/Recorded/Hum 2.wav",
          },
        ],
        files: new Map([
          ["Untitled Idea 12.als", file(700_000, "n")],
          ["Samples/Recorded/Hum.wav", file(12_400_000, "n")],
          ["Samples/Recorded/Guitar idea.wav", file(28_500_000, "n")],
        ]),
      },
      {
        name: "Café Interview",
        fileCount: 3,
        sizeBytes: 1_312_000_000,
        files: new Map([
          ["Café Interview.prproj", file(12_000_000, "c")],
          ["Footage/Camera A.mov", file(820_000_000, "c")],
          ["Footage/Camera B.mov", file(480_000_000, "c")],
        ]),
      },
      {
        name: "Moodboard for May",
        fileCount: 6,
        sizeBytes: 98_300_000,
        files: new Map([
          ["Moodboard.psd", file(41_000_000, "s")],
          ["References", { size: 0, content: "s", problem: "link" }],
          ["Exports/Banner.psd", { size: 24_400_000, content: "s", problem: "still-being-saved" }],
          ["Photos/Beach.jpg", file(8_000_000, "s")],
          ["Photos/beach.jpg", file(8_000_000, "t")],
          ["Photos/Sunset: final?.jpg", file(16_900_000, "s")],
        ]),
      },
    ],
  };

  const film = history([
    [
      LENA,
      daysAgo(10),
      "Assembly cut",
      {
        "Reel 1.drp": file(2_200_000, "1"),
        "Footage/Reel 1 proxies.mov": file(740_000_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(7),
      "Titles and the opening shot",
      {
        "Reel 1.drp": file(2_500_000, "2"),
        "Graphics/Title card.png": file(6_400_000, "2"),
      },
    ],
  ]);

  const shortFilm: MockRegister = {
    info: {
      id: "reg-film",
      name: "Lena’s Short Film",
      folder: "/Users/mia/Projects/Lena Short Film",
      me: ME,
      isOwner: false,
      storage: { provider: "amazon", name: "lena-short-film", host: null },
    },
    unreadable: [],
    backups: [],
    staged: [],
    projects: [
      project("Reel 1", film),
      project(
        "Reel 2",
        film.slice(0, 1).map((v) => ({ ...v })),
      ),
    ],
    newFolders: [],
    adding: [],
    members: [],
    trashDays: 60,
  };

  return [studio, shortFilm];
}

export const COMPUTER_NAME = "Mia’s MacBook Pro";
