import { describe, expect, it } from "vitest";
import { parseTrustError } from "./serverTrust";

const A = Array(32).fill("AB").join(":");
const B = Array(32).fill("CD").join(":");

describe("parseTrustError", () => {
  it("reads a first contact", () => {
    expect(parseTrustError(`CERT_UNKNOWN|${A}`)).toEqual({ kind: "unknown", fingerprint: A });
  });

  it("reads a changed fingerprint with both values", () => {
    expect(parseTrustError(`CERT_CHANGED|${A}|${B}`)).toEqual({
      kind: "changed",
      expected: A,
      fingerprint: B,
    });
  });

  it("upper-cases what it reads and tolerates surrounding whitespace", () => {
    expect(parseTrustError(`  CERT_UNKNOWN|${A.toLowerCase()}\n`)).toEqual({
      kind: "unknown",
      fingerprint: A,
    });
  });

  it("ignores every other error", () => {
    expect(parseTrustError("Connection failed: IO error: refused")).toBeNull();
    expect(parseTrustError("Wrong password")).toBeNull();
    expect(parseTrustError(undefined)).toBeNull();
    expect(parseTrustError(null)).toBeNull();
    expect(parseTrustError({ message: `CERT_UNKNOWN|${A}` })).toBeNull();
  });

  it("refuses a malformed fingerprint or a wrong number of fields", () => {
    expect(parseTrustError("CERT_UNKNOWN|not-a-fingerprint")).toBeNull();
    expect(parseTrustError(`CERT_UNKNOWN|${Array(31).fill("AB").join(":")}`)).toBeNull();
    expect(parseTrustError(`CERT_UNKNOWN|${A}|${B}`)).toBeNull();
    expect(parseTrustError(`CERT_CHANGED|${A}`)).toBeNull();
    expect(parseTrustError(`CERT_CHANGED|${A}|nope`)).toBeNull();
    // The backend never prefixes it; a prefixed string is some other message.
    expect(parseTrustError(`Connection failed: CERT_UNKNOWN|${A}`)).toBeNull();
  });
});
