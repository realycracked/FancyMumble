/**
 * What the backend's « Groupe » commands send (`commands/hosting.rs` and
 * `commands/group/`). None of it carries a secret: the DuckDNS token, the
 * server password and the server key never reach the page through these.
 */

/** A failed group/hosting command: `code` is stable, `message` is English detail for logs. */
export interface GroupCommandError {
  code: string;
  /** The more precise code underneath (a `groupe.json` field, the kind of shared address). */
  detailCode?: string | null;
  message?: string;
}

/** One member allowed to host, as the host list names them. */
export interface GroupHost {
  name: string;
  /** SHA-256 of their client certificate, 64 lowercase hex digits. */
  certSha256: string;
}

/** The group, without its secrets. */
export interface GroupSummary {
  name: string;
  /** `<sous-domaine>.duckdns.org`. */
  hostname: string;
  hosts: GroupHost[];
  channels: string[];
  serverCertSha256: string | null;
  hasDiscordWebhook: boolean;
}

/** `manual_port`: the box did not open the port by UPnP; hosting goes on in case it was forwarded by hand. */
export type HostingMode = "internet" | "tailscale" | "manual_port";

/** `hosting_status`. */
export interface HostingStatus {
  group: GroupSummary | null;
  groupError: GroupCommandError | null;
  serverFound: boolean;
  hosting: boolean;
  mode: HostingMode | null;
  publishedIp: string | null;
  serverRunning: boolean;
  portMapped: boolean;
}

export type ElectionPhase =
  | "idle"
  | "no_group"
  | "needs_join"
  | "probing"
  | "waiting"
  | "starting"
  | "hosting"
  | "other_host"
  | "nobody";

/** Where the election stands (`group-status` event, `group_overview`). */
export interface ElectionStatus {
  phase: ElectionPhase;
  mode: HostingMode | null;
  waitMs: number | null;
  error: GroupCommandError | null;
  rank: number | null;
  autoHost: boolean;
}

/** `group_overview`: this app's place in the group. */
export interface GroupOverview {
  status: ElectionStatus;
  joined: boolean;
  username: string | null;
  certLabel: string | null;
  /** What goes in a host list for this computer. */
  certSha256: string | null;
  /** Rank in the host list (0 = primary host), null if not a host. */
  rank: number | null;
}

/** A connection the election asks the page to make. No password: it is saved under `groupHost`. */
export interface GroupConnectRequest {
  host: string;
  port: number;
  groupHost: string;
  /** This computer's own server (`127.0.0.1`). */
  local: boolean;
  username: string;
  certLabel: string | null;
}

/** Events the backend emits. */
export const GROUP_STATUS_EVENT = "group-status";
export const GROUP_CONNECT_EVENT = "group-connect-request";
