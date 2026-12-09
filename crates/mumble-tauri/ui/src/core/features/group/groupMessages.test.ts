import { describe, expect, it } from "vitest";
import enSettings from "../../locales/nebula/en/settings.json";
import frSettings from "../../locales/nebula/fr/settings.json";
import {
  HOST_GUIDE_URL,
  asGroupError,
  autoHostEnabled,
  errorText,
  normalizeHostId,
  roleText,
  statusText,
} from "./groupMessages";
import type { ElectionPhase, ElectionStatus } from "./groupTypes";

/** Resolve a dotted `group.…` key in a catalogue. */
function lookup(catalogue: Record<string, unknown>, key: string): string | undefined {
  let node: unknown = catalogue;
  for (const part of key.split(".")) {
    if (node === null || typeof node !== "object") return undefined;
    node = (node as Record<string, unknown>)[part];
  }
  return typeof node === "string" ? node : undefined;
}

const fr = (key: string) => lookup(frSettings as Record<string, unknown>, key);
const en = (key: string) => lookup(enSettings as Record<string, unknown>, key);

const status = (phase: ElectionPhase, extra: Partial<ElectionStatus> = {}): ElectionStatus => ({
  phase,
  mode: null,
  waitMs: null,
  error: null,
  rank: 0,
  autoHost: true,
  ...extra,
});

/** Every code the backend can answer with (`HostingError`, `CommandError`, the group commands). */
const BACKEND_CODES = [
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
];

/** `GroupError::code`, behind `group_invalid` / `config_invalid`. */
const FILE_CODES = [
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
];

describe("errorText", () => {
  it("gives every backend code a sentence in French and in English", () => {
    for (const code of BACKEND_CODES) {
      const { key } = errorText({ code });
      expect(key, code).not.toBe("group.errors.unknown");
      expect(fr(key), code).toBeTruthy();
      expect(en(key), code).toBeTruthy();
    }
    for (const detailCode of FILE_CODES) {
      for (const code of ["group_invalid", "config_invalid"]) {
        const { key } = errorText({ code, detailCode });
        expect(key).toBe(`group.fileErrors.${detailCode}`);
        expect(fr(key), detailCode).toBeTruthy();
        expect(en(key), detailCode).toBeTruthy();
      }
    }
  });

  it("says the required sentences word for word", () => {
    expect(fr(errorText({ code: "password_missing" }).key)).toBe(
      "Impossible d'héberger : le groupe n'a pas de mot de passe.",
    );
    expect(fr(errorText({ code: "server_not_found" }).key)).toBe(
      "Le serveur Mumble officiel n'est pas installé sur ce PC. Installe-le une fois (voir le guide de l'hôte).",
    );
    for (const code of ["upnp_unavailable", "upnp_refused"]) {
      expect(fr(errorText({ code }).key)).toBe(
        "Ta box refuse l'ouverture automatique : ouvre le port 64738 (TCP et UDP).",
      );
    }
    expect(fr(errorText({ code: "shared_ip", detailCode: "cgnat" }).key)).toBe(
      "Ta connexion ne peut pas héberger (adresse IP partagée). Chez Free : demande une IP full-stack dans ton espace abonné. Sinon : Tailscale.",
    );
  });

  it("points at the host guide where the guide helps", () => {
    for (const code of ["server_not_found", "upnp_unavailable", "upnp_refused", "shared_ip"]) {
      expect(errorText({ code }).showGuide, code).toBe(true);
    }
    expect(errorText({ code: "duckdns_rejected" }).showGuide).toBe(false);
    expect(HOST_GUIDE_URL).toBe("https://github.com/realycracked/FancyMumble/blob/v1/deploiement/GUIDE-HOTE.md");
  });

  it("falls back on a generic sentence that names the code", () => {
    expect(errorText({ code: "quelque_chose" })).toEqual({
      key: "group.errors.unknown",
      params: { code: "quelque_chose" },
    });
    expect(errorText({ code: "group_invalid", detailCode: "inconnu" }).key).toBe("group.errors.group_invalid");
  });

  it("reads whatever a command rejected with", () => {
    expect(asGroupError({ code: "shared_ip", detailCode: "cgnat", message: "x" })).toEqual({
      code: "shared_ip",
      detailCode: "cgnat",
      message: "x",
    });
    expect(asGroupError("dialog closed")).toEqual({ code: "unknown", detailCode: null, message: "dialog closed" });
  });
});

describe("roleText", () => {
  it("names the role from the rank", () => {
    expect(fr(roleText(0).key)).toBe("Hôte principal");
    expect(roleText(2)).toEqual({ key: "group.role.backup", params: { rank: 2 } });
    expect(fr(roleText(2).key)).toBe("Secours n°{{rank}}");
    expect(fr(roleText(null).key)).toBe("Membre");
  });
});

describe("statusText", () => {
  it("says the required status lines word for word", () => {
    expect(fr(statusText(status("hosting", { mode: "internet" })).key)).toBe(
      "C'est toi qui héberges — mode Internet",
    );
    expect(fr(statusText(status("hosting", { mode: "tailscale" })).key)).toBe(
      "C'est toi qui héberges — mode Tailscale : seuls les potes qui ont Tailscale pourront se connecter",
    );
    expect(fr(statusText(status("other_host")).key)).toBe("Quelqu'un d'autre héberge");
    const manual = statusText(status("hosting", { mode: "manual_port" }));
    expect(fr(manual.key)).toContain("Si tu l'as ouvert à la main");
    expect(manual.tone).toBe("warn");
    expect(manual.showGuide).toBe(true);
    expect(fr(statusText(status("nobody")).key)).toBe("Personne n'héberge pour l'instant");
  });

  it("has a line for every phase, and counts a backup's wait in seconds", () => {
    const phases: ElectionPhase[] = [
      "idle",
      "no_group",
      "needs_join",
      "probing",
      "waiting",
      "starting",
      "hosting",
      "other_host",
      "nobody",
    ];
    for (const phase of phases) {
      const { key } = statusText(status(phase));
      expect(fr(key), phase).toBeTruthy();
      expect(en(key), phase).toBeTruthy();
    }
    expect(statusText(status("waiting", { waitMs: 6500 })).params).toEqual({ seconds: 7 });
    expect(statusText(status("hosting", { mode: "tailscale" })).tone).toBe("warn");
  });
});

describe("autoHostEnabled", () => {
  it("is on by default for the hosts of the list and never for a member", () => {
    expect(autoHostEnabled(undefined, 0)).toBe(true);
    expect(autoHostEnabled(undefined, 3)).toBe(true);
    expect(autoHostEnabled(false, 0)).toBe(false);
    expect(autoHostEnabled(true, null)).toBe(false);
    expect(autoHostEnabled(undefined, null)).toBe(false);
  });
});

describe("normalizeHostId", () => {
  it("accepts a pasted host ID, colons and case included", () => {
    const id = "ab".repeat(32);
    expect(normalizeHostId(` ${id.toUpperCase()} `)).toBe(id);
    expect(normalizeHostId(id.match(/../g)?.join(":") ?? "")).toBe(id);
    expect(normalizeHostId("abc")).toBeNull();
    expect(normalizeHostId("zz".repeat(32))).toBeNull();
  });
});
