import { describe, expect, it, vi } from "vitest";
import { followConnectRequest, type ConnectDeps } from "./useGroupAutoConnect";
import type { GroupConnectRequest } from "./groupTypes";

vi.mock("@tauri-apps/api/core", () => ({ invoke: () => Promise.resolve(null) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const GROUP = "exemple.duckdns.org";

const request = (local: boolean): GroupConnectRequest => ({
  host: local ? "127.0.0.1" : GROUP,
  port: 64738,
  groupHost: GROUP,
  local,
  username: "Zoé",
  certLabel: "default",
});

function fakeDeps(
  state: { status: string; pendingConnect: { host: string; port: number } | null },
  saved: string | null = "MotDePasseExemple123",
) {
  const calls: unknown[][] = [];
  const lookups: unknown[][] = [];
  const deps: ConnectDeps = {
    status: () => state,
    connect: (...args) => {
      calls.push(args);
      return Promise.resolve();
    },
    findPassword: (...args) => {
      lookups.push(args);
      return Promise.resolve(saved);
    },
  };
  return { deps, calls, lookups };
}

describe("followConnectRequest", () => {
  it("dials the group's address and lets the store find its saved password", async () => {
    const { deps, calls, lookups } = fakeDeps({ status: "disconnected", pendingConnect: null });
    await followConnectRequest(request(false), deps);
    expect(calls).toEqual([[GROUP, 64738, "Zoé", "default", undefined]]);
    expect(lookups).toEqual([]);
  });

  it("dials its own server with the password saved under the group's address", async () => {
    const { deps, calls, lookups } = fakeDeps({ status: "connected", pendingConnect: { host: GROUP, port: 64738 } });
    await followConnectRequest(request(true), deps);
    expect(lookups).toEqual([[GROUP, 64738, "Zoé"]]);
    expect(calls).toEqual([["127.0.0.1", 64738, "Zoé", "default", "MotDePasseExemple123"]]);
  });

  it("does not dial a server the store is already joining or on", async () => {
    for (const status of ["connecting", "connected"]) {
      const { deps, calls } = fakeDeps({ status, pendingConnect: { host: "EXEMPLE.duckdns.org", port: 64738 } });
      await followConnectRequest(request(false), deps);
      expect(calls, status).toEqual([]);
    }
  });

  it("dials now when the store is only waiting to retry the same server", async () => {
    const { deps, calls } = fakeDeps({ status: "disconnected", pendingConnect: { host: GROUP, port: 64738 } });
    await followConnectRequest(request(false), deps);
    expect(calls).toHaveLength(1);
  });

  it("still dials its own server when no password is saved (the store will ask)", async () => {
    const { deps, calls } = fakeDeps({ status: "disconnected", pendingConnect: null }, null);
    await followConnectRequest(request(true), deps);
    expect(calls).toEqual([["127.0.0.1", 64738, "Zoé", "default", null]]);
  });
});
