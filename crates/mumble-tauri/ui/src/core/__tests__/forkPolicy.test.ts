/**
 * What this fork keeps off, whatever the preferences file says.
 *
 * The game overlay and Discord rich presence are locked off at build time
 * (see `constants/forkPolicy.ts`), and a preferences record can still ask for
 * them: one written by an upstream build, or edited by hand. `getPreferences`
 * is the one door every reader comes through, so that is where the stored
 * value has to stop - and `updatePreferences` must not let one back in.
 * `getPreferences` caches its first read, so every case loads the module
 * afresh.
 */

import { beforeEach, describe, expect, it, vi } from "vitest";
import type { GameOverlaySettings, UserPreferences } from "../types";

// In-memory store backing for the mock, same shape as the real store file.
let storeData: Record<string, unknown> = {};

vi.mock("@tauri-apps/plugin-store", () => ({
  load: vi.fn().mockImplementation(() =>
    Promise.resolve({
      get: vi.fn().mockImplementation((key: string) => Promise.resolve(storeData[key] ?? null)),
      set: vi.fn().mockImplementation((key: string, value: unknown) => {
        storeData[key] = value;
        return Promise.resolve();
      }),
    }),
  ),
}));

async function freshStorage() {
  vi.resetModules();
  return import("../preferencesStorage");
}

const STORED_OVERLAY: GameOverlaySettings = {
  mode: "always",
  corner: "bottomLeft",
  showLastMessage: false,
  hideFromCapture: false,
  rules: { "c:\\games\\thing.exe": "allow" },
  asked: ["c:\\games\\thing.exe"],
};

describe("the features this fork keeps off", () => {
  beforeEach(() => {
    storeData = {};
  });

  it("is built with the overlays and rich presence locked", async () => {
    const policy = await import("../constants/forkPolicy");
    expect(policy.GAME_OVERLAY_AVAILABLE).toBe(false);
    expect(policy.DRAW_OVERLAY_AVAILABLE).toBe(false);
    expect(policy.RICH_PRESENCE_AVAILABLE).toBe(false);
  });

  it("starts a new profile with both off", async () => {
    const prefs = await (await freshStorage()).getPreferences();
    expect(prefs.gameOverlay?.mode).toBe("off");
    expect(prefs.enableRichPresence).toBe(false);
  });

  it("ignores a stored overlay mode other than off, and keeps the rest of it", async () => {
    storeData.preferences = { uiDesign: "nebula", gameOverlay: STORED_OVERLAY };
    const prefs = await (await freshStorage()).getPreferences();
    expect(prefs.gameOverlay).toEqual({ ...STORED_OVERLAY, mode: "off" });
  });

  it("ignores a stored rich presence opt-in", async () => {
    storeData.preferences = { uiDesign: "nebula", enableRichPresence: true, richPresenceArtwork: true };
    const prefs = await (await freshStorage()).getPreferences();
    expect(prefs.enableRichPresence).toBe(false);
  });

  it("does not let an update switch either back on", async () => {
    const storage = await freshStorage();
    const updated = await storage.updatePreferences({
      enableRichPresence: true,
      gameOverlay: { ...STORED_OVERLAY, mode: "whileActive" },
    });

    expect(updated.enableRichPresence).toBe(false);
    expect(updated.gameOverlay?.mode).toBe("off");
    // What reached the file, which is also what the Rust side reads at launch.
    const onDisk = storeData.preferences as UserPreferences;
    expect(onDisk.enableRichPresence).toBe(false);
    expect(onDisk.gameOverlay?.mode).toBe("off");
    // And what the next reader gets from the cache.
    expect((await storage.getPreferences()).gameOverlay?.mode).toBe("off");
  });

  it("heals a stale record the first time anything is written", async () => {
    storeData.preferences = { uiDesign: "nebula", enableRichPresence: true, gameOverlay: STORED_OVERLAY };
    const storage = await freshStorage();
    await storage.updatePreferences({ hideEmptyChannels: true });

    const onDisk = storeData.preferences as UserPreferences;
    expect(onDisk.hideEmptyChannels).toBe(true);
    expect(onDisk.enableRichPresence).toBe(false);
    expect(onDisk.gameOverlay?.mode).toBe("off");
  });
});

describe("reconnecting after a dropped connection", () => {
  beforeEach(() => {
    storeData = {};
  });

  it("is on for a new profile", async () => {
    expect((await (await freshStorage()).getPreferences()).autoReconnect).toBe(true);
  });

  it("is on for a record written before the setting existed", async () => {
    storeData.preferences = { uiDesign: "nebula", hasCompletedSetup: true };
    expect((await (await freshStorage()).getPreferences()).autoReconnect).toBe(true);
  });

  it("stays off for someone who switched it off", async () => {
    storeData.preferences = { uiDesign: "nebula", autoReconnect: false };
    expect((await (await freshStorage()).getPreferences()).autoReconnect).toBe(false);
  });
});
