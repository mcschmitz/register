import { describe, expect, it } from "vitest";
import type { Storage } from "./engine/registerTypes";
import { type StorageWords, describeStorage, summarizeStorage } from "./format";

function storageText({ before, name, after }: StorageWords): string {
  return `${before}${name ?? ""}${after}`;
}

const storage = (provider: Storage["provider"], host: string | null = null): Storage => ({
  provider,
  name: "studio-files",
  host,
});

describe("where a register is stored", () => {
  it("names each kind of storage in plain words, in a sentence and in a short line", () => {
    const cases: [Storage, string, string][] = [
      [
        storage("google"),
        "with Google Cloud, in the storage space “studio-files”",
        "Google Cloud · studio-files",
      ],
      [
        storage("amazon"),
        "with Amazon Web Services, in the storage space “studio-files”",
        "Amazon Web Services · studio-files",
      ],
      [
        storage("azure"),
        "with Microsoft Azure, in the storage space “studio-files”",
        "Microsoft Azure · studio-files",
      ],
      [
        storage("amazon", "files.example.com"),
        "at files.example.com, in the storage space “studio-files”",
        "files.example.com · studio-files",
      ],
    ];
    for (const [where, sentence, short] of cases) {
      expect(storageText(describeStorage(where, false))).toBe(sentence);
      expect(storageText(summarizeStorage(where, false))).toBe(short);
    }
  });

  it("says a trial register’s files stay on this computer, whatever its storage says", () => {
    const trial = storage("amazon", "local-folder.invalid");
    expect(storageText(describeStorage(trial, true))).toBe("in the trial folder on this computer");
    expect(storageText(summarizeStorage(trial, true))).toBe("Trial: files stay on this computer");
  });
});
