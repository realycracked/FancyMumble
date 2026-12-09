/**
 * The default language says everything the source language says.
 *
 * A key missing from French is not an error at runtime - i18next quietly
 * answers in English - which is exactly why it needs a test: the client's
 * default language would otherwise drift into a mix of the two, one new
 * feature at a time, with nothing ever failing.
 *
 * Covers the catalogues the React client loads (`common/` and `nebula/`). The
 * flat `locales/<lang>/` tree beside them belongs to the minimal Qt client and
 * is not held to this.
 */

import { describe, expect, it } from "vitest";
import { DEFAULT_LANGUAGE, SOURCE_LANGUAGE } from "../i18n";

type Catalogue = Record<string, unknown>;

const FILES = import.meta.glob<Catalogue>(["./common/*/*.json", "./nebula/*/*.json"], {
  eager: true,
  import: "default",
});

/** Every leaf key of a catalogue, dotted. */
function leafKeys(node: Catalogue, prefix = ""): string[] {
  return Object.entries(node).flatMap(([key, value]) =>
    value !== null && typeof value === "object" && !Array.isArray(value)
      ? leafKeys(value as Catalogue, `${prefix}${key}.`)
      : [`${prefix}${key}`],
  );
}

const sourceFiles = Object.keys(FILES).filter((path) => path.split("/")[2] === SOURCE_LANGUAGE);

describe(`the ${DEFAULT_LANGUAGE} catalogue`, () => {
  it("has a source to be compared against", () => {
    // Guards the glob: zero files would make every case below pass vacuously.
    expect(sourceFiles.length).toBeGreaterThanOrEqual(15);
  });

  it.each(sourceFiles)("has every key of %s", (sourcePath) => {
    const [dot, group, , file] = sourcePath.split("/");
    const translated = FILES[[dot, group, DEFAULT_LANGUAGE, file].join("/")];
    expect(translated, `no ${DEFAULT_LANGUAGE} file for ${sourcePath}`).toBeDefined();

    const have = new Set(leafKeys(translated));
    const missing = leafKeys(FILES[sourcePath]).filter((key) => !have.has(key));
    expect(missing).toEqual([]);
  });
});
