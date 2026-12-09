/**
 * Turning the group's codes into what the « Groupe » screen says.
 *
 * Kept apart from the screen and free of React and i18next, so the mapping -
 * which code gets which sentence, which ones point at the host guide - can be
 * tested on its own. The functions return translation keys in the
 * `nebulaSettings` namespace; the screen translates them.
 */
import type { ElectionStatus, GroupCommandError } from "./groupTypes";

/** The host's step-by-step guide (open the port on Livebox / Freebox, Tailscale, the server). */
export const HOST_GUIDE_URL = "https://github.com/realycracked/FancyMumble/blob/v1/deploiement/GUIDE-HOTE.md";

/** Codes the hosting commands and the election can fail with, each with its own sentence. */
const ERROR_CODES = new Set([
  "password_missing",
  "server_not_found",
  "port_in_use",
  "server_start_failed",
  "server_exited",
  "io_error",
  "upnp_unavailable",
  "upnp_refused",
  "upnp_port_taken",
  "local_ip_unknown",
  "external_ip_unknown",
  "shared_ip",
  "duckdns_rejected",
  "duckdns_failed",
  "stop_incomplete",
  "group_missing",
  "group_exists",
  "hosting_active",
  "hosting_unavailable",
  "app_data_unavailable",
  "username_invalid",
  "identity_invalid",
  "identity_unavailable",
  "saved_server_failed",
  "trust_store_failed",
  "export_path_invalid",
]);

/** What can be wrong with a group file (`GroupError::code`). */
const GROUP_FILE_CODES = new Set([
  "version_unsupported",
  "name_invalid",
  "duckdns_domain_invalid",
  "duckdns_token_invalid",
  "password_missing",
  "password_too_short",
  "password_invalid",
  "certificate_invalid",
  "key_invalid",
  "hosts_empty",
  "hosts_too_many",
  "host_invalid",
  "host_duplicate",
  "channel_invalid",
  "webhook_invalid",
  "file_too_large",
  "file_malformed",
  "io_error",
  "cert_generation_failed",
]);

/** Failures the host guide explains how to get past. */
const GUIDE_CODES = new Set([
  "server_not_found",
  "server_start_failed",
  "server_exited",
  "upnp_unavailable",
  "upnp_refused",
  "upnp_port_taken",
  "external_ip_unknown",
  "shared_ip",
]);

/** Codes that share another's sentence. */
const SAME_AS: Readonly<Record<string, string>> = {
  // "No UPnP on the box" and "the box said no" call for the same thing.
  upnp_unavailable: "upnp_refused",
};

/** A sentence to show: its key, what it interpolates, and whether to offer the host guide. */
export interface GroupText {
  key: string;
  params?: Record<string, string | number>;
  showGuide?: boolean;
}

/** Whatever a command rejected with, as a group error. */
export function asGroupError(reason: unknown): GroupCommandError {
  if (reason && typeof reason === "object" && typeof (reason as { code?: unknown }).code === "string") {
    const { code, detailCode, message } = reason as GroupCommandError;
    return { code, detailCode: detailCode ?? null, message: typeof message === "string" ? message : undefined };
  }
  return { code: "unknown", detailCode: null, message: String(reason) };
}

/** The sentence for an error. */
export function errorText(error: GroupCommandError): GroupText {
  const { code, detailCode } = error;
  // A group file that is not valid says which field is wrong, which is
  // what the user can act on - from the create form as much as from an import.
  if (code === "group_invalid" || code === "config_invalid") {
    if (detailCode && GROUP_FILE_CODES.has(detailCode)) return { key: `group.fileErrors.${detailCode}` };
    return { key: "group.errors.group_invalid" };
  }
  if (ERROR_CODES.has(code)) {
    return { key: `group.errors.${SAME_AS[code] ?? code}`, showGuide: GUIDE_CODES.has(code) };
  }
  return { key: "group.errors.unknown", params: { code } };
}

/** This member's role, from their rank in the host list. */
export function roleText(rank: number | null): GroupText {
  if (rank === null) return { key: "group.role.member" };
  if (rank === 0) return { key: "group.role.primary" };
  return { key: "group.role.backup", params: { rank } };
}

/** How the status line looks. */
export type StatusTone = "info" | "ok" | "warn";

/** The live status line. */
export function statusText(status: ElectionStatus): GroupText & { tone: StatusTone } {
  switch (status.phase) {
    case "hosting":
      if (status.mode === "tailscale") return { key: "group.status.hosting_tailscale", tone: "warn" };
      if (status.mode === "manual_port") {
        return { key: "group.status.hosting_manual_port", tone: "warn", showGuide: true };
      }
      return { key: "group.status.hosting_internet", tone: "ok" };
    case "other_host":
      return { key: "group.status.other_host", tone: "ok" };
    case "nobody":
      return { key: "group.status.nobody", tone: "warn" };
    case "waiting":
      return {
        key: "group.status.waiting",
        params: { seconds: Math.max(1, Math.ceil((status.waitMs ?? 0) / 1000)) },
        tone: "info",
      };
    default:
      return { key: `group.status.${status.phase}`, tone: "info" };
  }
}

/**
 * Whether « Héberger automatiquement » is on.
 *
 * On by default for the hosts of the list; a member who is not in it never
 * hosts automatically, whatever the switch says.
 */
export function autoHostEnabled(preference: boolean | undefined, rank: number | null): boolean {
  return rank !== null && (preference ?? true);
}

/** A host ID as the host list writes it: 64 lowercase hex digits. */
export function normalizeHostId(input: string): string | null {
  const id = input.replace(/[\s:]/g, "").toLowerCase();
  return /^[0-9a-f]{64}$/.test(id) ? id : null;
}
