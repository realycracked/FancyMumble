/**
 * Trust on first use for server certificates, frontend half.
 *
 * The backend refuses a server whose TLS certificate is unknown, or not the one
 * the user agreed to before, and reports why in the rejection reason (see
 * `mumble_protocol::transport::server_trust`):
 *
 *   CERT_UNKNOWN|<fingerprint>             first contact with this server
 *   CERT_CHANGED|<expected>|<fingerprint>  the stored fingerprint no longer matches
 *
 * A fingerprint is a SHA-256 digest written as 32 hexadecimal bytes separated
 * by colons. Anything else is not a trust problem and is left to the ordinary
 * error handling.
 */
export type TrustProblem =
  { kind: "unknown"; fingerprint: string } | { kind: "changed"; expected: string; fingerprint: string };

/** A server certificate the user is being asked to trust. */
export interface ServerTrustPrompt {
  readonly host: string;
  readonly port: number;
  /** Who to dial as again once the certificate is trusted. */
  readonly username: string;
  readonly certLabel: string | null;
  readonly problem: TrustProblem;
}

const FINGERPRINT = /^(?:[0-9A-F]{2}:){31}[0-9A-F]{2}$/i;

/** Read a trust problem out of a connection error, or `null` if it is not one. */
export function parseTrustError(error: unknown): TrustProblem | null {
  if (typeof error !== "string") return null;
  const parts = error.trim().split("|");

  if (parts[0] === "CERT_UNKNOWN" && parts.length === 2 && FINGERPRINT.test(parts[1])) {
    return { kind: "unknown", fingerprint: parts[1].toUpperCase() };
  }
  if (
    parts[0] === "CERT_CHANGED" &&
    parts.length === 3 &&
    FINGERPRINT.test(parts[1]) &&
    FINGERPRINT.test(parts[2])
  ) {
    return { kind: "changed", expected: parts[1].toUpperCase(), fingerprint: parts[2].toUpperCase() };
  }
  return null;
}
