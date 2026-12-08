/**
 * The language a profile starts in, and what a missing string falls back to.
 *
 * Two different questions that one i18next option (`fallbackLng`) would answer
 * with the same value, which is why they are tested apart: a profile that has
 * never chosen a language opens in French, while a key French does not have
 * still resolves to English, the only catalogue that is complete.
 *
 * The i18n module initialises once per file, from whatever `localStorage`
 * holds at import time - here, nothing - so the first-run case is the import
 * itself and the stored-choice cases ask the detector directly.
 */

import { beforeAll, describe, expect, it, vi } from "vitest";
import frSettings from "../locales/common/fr/settings.json";
import enSettings from "../locales/common/en/settings.json";

localStorage.removeItem("mumble-language");
const { default: i18n, BUILT_IN_LANGUAGES, DEFAULT_LANGUAGE, LANGUAGE_STORAGE_KEY, SOURCE_LANGUAGE } =
  await import("./index");

/** The detector as the app configured it. */
const detect = () => i18n.services.languageDetector.detect() as string[];

/** `t` without the catalogue's key typing, for keys that exist only here. */
const looseT = i18n.t.bind(i18n) as unknown as (key: string) => string;

describe("the language a profile starts in", () => {
  beforeAll(async () => {
    await vi.waitFor(() => expect(i18n.isInitialized).toBe(true));
    await i18n.loadNamespaces(["settings"]);
  });

  it("is French when nothing has been chosen", () => {
    expect(DEFAULT_LANGUAGE).toBe("fr");
    expect(i18n.language).toBe("fr");
    expect(i18n.t("settings:tabs.privacy")).toBe(frSettings.tabs.privacy);
  });

  it("does not follow the browser's language", () => {
    // jsdom reports en-US; a default that still listened to it would have
    // opened this profile in English.
    expect(navigator.language.startsWith("en")).toBe(true);
    expect(i18n.language).toBe("fr");
  });

  it("keeps every built-in language selectable, and remembers the choice", async () => {
    expect([...BUILT_IN_LANGUAGES].sort()).toEqual(["de", "en", "fr", "zh"]);
    try {
      for (const language of BUILT_IN_LANGUAGES) {
        await i18n.changeLanguage(language);
        expect(i18n.language).toBe(language);
        expect(localStorage.getItem(LANGUAGE_STORAGE_KEY)).toBe(language);
        // A stored choice outranks the default at the next launch.
        expect(detect()[0]).toBe(language);
      }
      await i18n.changeLanguage("en");
      expect(i18n.t("settings:tabs.privacy")).toBe(enSettings.tabs.privacy);
    } finally {
      await i18n.changeLanguage(DEFAULT_LANGUAGE);
    }
  });

  it("answers the default again once the stored choice is gone", () => {
    localStorage.removeItem(LANGUAGE_STORAGE_KEY);
    expect(detect()).toEqual([DEFAULT_LANGUAGE]);
  });

  it("falls back to English, not French, for a string a language lacks", async () => {
    expect(SOURCE_LANGUAGE).toBe("en");
    i18n.addResource("en", "settings", "forkTestOnly.onlyInEnglish", "only in English");
    expect(looseT("settings:forkTestOnly.onlyInEnglish")).toBe("only in English");

    i18n.addResource("fr", "settings", "forkTestOnly.onlyInFrench", "seulement en français");
    try {
      await i18n.changeLanguage("de");
      expect(looseT("settings:forkTestOnly.onlyInEnglish")).toBe("only in English");
      // Returned as the bare key: German does not borrow from French.
      expect(looseT("settings:forkTestOnly.onlyInFrench")).toBe("forkTestOnly.onlyInFrench");
    } finally {
      await i18n.changeLanguage(DEFAULT_LANGUAGE);
    }
  });
});
