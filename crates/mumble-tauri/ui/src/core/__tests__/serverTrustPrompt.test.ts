/**
 * The store's half of trusting a server certificate: accepting stores the
 * fingerprint for exactly the server that presented it, and only then dials
 * again; cancelling stores nothing and dials nothing.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn() }));

import { useAppStore } from "../store";

const FINGERPRINT = Array(32).fill("AB").join(":");

function ask(kind: "unknown" | "changed") {
  useAppStore.setState({
    serverTrustPrompt: {
      host: "voice.example.org",
      port: 64738,
      username: "alice",
      certLabel: "main",
      problem:
        kind === "unknown"
          ? { kind, fingerprint: FINGERPRINT }
          : { kind, expected: Array(32).fill("00").join(":"), fingerprint: FINGERPRINT },
    },
  });
}

beforeEach(() => {
  invokeMock.mockReset();
  invokeMock.mockResolvedValue(null);
  useAppStore.setState({ serverTrustPrompt: null });
});

describe("server certificate trust prompt", () => {
  it.each(["unknown", "changed"] as const)(
    "stores the presented fingerprint (%s), then connects again",
    async (kind) => {
      ask(kind);

      await useAppStore.getState().trustServerAndReconnect();

      const commands = invokeMock.mock.calls.map(([command]) => command);
      expect(commands[0]).toBe("trust_server_certificate");
      expect(invokeMock.mock.calls[0][1]).toEqual({
        host: "voice.example.org",
        port: 64738,
        fingerprint: FINGERPRINT,
      });
      const connect = invokeMock.mock.calls.find(([command]) => command === "connect");
      expect(connect?.[1]).toMatchObject({
        host: "voice.example.org",
        port: 64738,
        username: "alice",
        certLabel: "main",
      });
      expect(commands.indexOf("connect")).toBeGreaterThan(0);
      expect(useAppStore.getState().serverTrustPrompt).toBeNull();
    },
  );

  it("does not connect when the fingerprint could not be stored", async () => {
    ask("unknown");
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "trust_server_certificate") throw new Error("disk full");
      return null;
    });

    await useAppStore.getState().trustServerAndReconnect();

    expect(invokeMock.mock.calls.some(([command]) => command === "connect")).toBe(false);
    expect(useAppStore.getState().error).toContain("disk full");
  });

  it("cancelling stores nothing and dials nothing", () => {
    ask("changed");

    useAppStore.getState().dismissServerTrustPrompt();

    expect(invokeMock).not.toHaveBeenCalled();
    expect(useAppStore.getState().serverTrustPrompt).toBeNull();
  });
});
