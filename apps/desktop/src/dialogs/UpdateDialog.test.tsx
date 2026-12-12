import { render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ConflictChoices } from "./UpdateDialog";

it("describes keeping the remaining file when one person removed it", () => {
  const shared = { theirs: { id: "jo", name: "Jo" }, choice: "keep-both", copy: null } as const;
  render(
    <ConflictChoices
      conflicts={[
        { ...shared, path: "Beat.wav", mineModifiedAt: null, theirsSizeBytes: 120 },
        {
          ...shared,
          path: "Bass.wav",
          mineModifiedAt: "2026-12-10T12:00:00Z",
          theirsSizeBytes: null,
        },
      ]}
      choices={{}}
      onChange={vi.fn()}
    />,
  );
  const beat = within(screen.getByRole("group", { name: "Beat.wav" }));
  const bass = within(screen.getByRole("group", { name: "Bass.wav" }));
  expect(beat.getByRole("radio", { name: /Keep both.*comes back as “Beat.wav”/ })).toBeChecked();
  expect(bass.getByRole("radio", { name: /Keep both.*keeps the name “Bass.wav”/ })).toBeChecked();
});
