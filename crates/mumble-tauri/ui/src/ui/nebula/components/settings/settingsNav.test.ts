import { describe, expect, it } from "vitest";
import { GAME_OVERLAY_AVAILABLE } from "@core/constants/forkPolicy";
import { SETTINGS_NAV, visibleSettingsPages, type SettingsNavContext } from "./SettingsNav";

const NOTHING: SettingsNavContext = {
  accountSupported: false,
  onboardingSupported: false,
  hasPlugins: false,
  desktop: true,
};

const ids = (context: SettingsNavContext) => visibleSettingsPages(context).map((entry) => entry.id);

describe("visibleSettingsPages", () => {
  it("always offers the pages that need nothing from the server", () => {
    // These edit local state or this machine's audio, so they are meaningful
    // even disconnected - hiding them would leave the screen nearly empty.
    expect(ids(NOTHING)).toEqual([
      "profile",
      "group",
      "voice",
      "personalize",
      "notifications",
      "privacy",
      "localization",
      "shortcuts",
      // The overlay page exists only in a build that has an overlay.
      ...(GAME_OVERLAY_AVAILABLE ? ["overlay"] : []),
      "identities",
      "advanced",
    ]);
  });

  it("never offers the game overlay in a build that keeps it off", () => {
    // This fork locks the overlay off; nothing a server or session says may
    // bring its settings page back.
    expect(GAME_OVERLAY_AVAILABLE).toBe(false);
    for (const context of [
      NOTHING,
      { accountSupported: true, onboardingSupported: true, hasPlugins: true, desktop: true },
      { ...NOTHING, desktop: false },
    ]) {
      expect(ids(context)).not.toContain("overlay");
    }
  });

  it("hides Account until the session is registered on a server that supports it", () => {
    expect(ids(NOTHING)).not.toContain("account");
    expect(ids({ ...NOTHING, accountSupported: true })).toContain("account");
  });

  it("hides Channels & roles on a server too old to answer onboarding", () => {
    expect(ids(NOTHING)).not.toContain("channels-roles");
    expect(ids({ ...NOTHING, onboardingSupported: true })).toContain("channels-roles");
  });

  it("hides the hotkeys and the game overlay on a phone, which has neither", () => {
    expect(ids({ ...NOTHING, desktop: false })).not.toContain("shortcuts");
    // Nor « Groupe »: a phone does not host.
    expect(ids({ ...NOTHING, desktop: false })).not.toContain("group");
    expect(ids({ ...NOTHING, desktop: false })).not.toContain("overlay");
  });

  it("hides Plugins when the server advertises none", () => {
    expect(ids(NOTHING)).not.toContain("plugins");
    expect(ids({ ...NOTHING, hasPlugins: true })).toContain("plugins");
  });

  it("keeps Profile first and Advanced last however the gates fall", () => {
    // Order is Standard's: identity first, and the page that can break things
    // last. A gated page appearing must not disturb either end.
    for (const context of [
      NOTHING,
      { ...NOTHING, accountSupported: true },
      { accountSupported: true, onboardingSupported: true, hasPlugins: true, desktop: true },
      { ...NOTHING, desktop: false },
    ]) {
      const visible = ids(context);
      expect(visible[0]).toBe("profile");
      expect(visible.at(-1)).toBe("advanced");
    }
  });

  it("gates every page through `available`, so none can be shown by accident", () => {
    const gated = SETTINGS_NAV.filter((entry) => entry.available !== undefined).map((e) => e.id);
    expect(gated).toEqual(["group", "account", "shortcuts", "overlay", "channels-roles", "plugins"]);
  });
});
