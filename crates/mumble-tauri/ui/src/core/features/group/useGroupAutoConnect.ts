/**
 * The page's half of the election: dial what it asks for.
 *
 * The backend decides who hosts (`commands/group/election.rs`) and parks the
 * connection to make; this hook collects it and dials through the store's own
 * `connect`, so the saved password, the certificate check and the automatic
 * reconnect all work exactly as for any saved server. Nothing here retries:
 * a lost connection is the store's to redial and the backend's to re-elect.
 */
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { findSavedPassword } from "@core/serverStorage";
import { useAppStore } from "@core/store";
import { isMobile } from "@core/utils/platform";
import { GROUP_CONNECT_EVENT, type GroupConnectRequest } from "./groupTypes";

/** What following a request needs from the app, so it can be tested without one. */
export interface ConnectDeps {
  status: () => { status: string; pendingConnect: { host: string; port: number } | null };
  connect: (
    host: string,
    port: number,
    username: string,
    certLabel: string | null,
    password: string | null | undefined,
  ) => Promise<void>;
  findPassword: (host: string, port: number, username: string) => Promise<string | null>;
}

// Every binding is read at call time, not at import: the runtime that imports
// this is mounted in tests that stub these modules only partly.
const appDeps: ConnectDeps = {
  status: () => useAppStore.getState(),
  connect: (host, port, username, certLabel, password) =>
    useAppStore.getState().connect(host, port, username, certLabel, password),
  findPassword: (host, port, username) => findSavedPassword(host, port, username),
};

/**
 * Dial `request`, unless the store is already on its way there.
 *
 * Its own server is dialled as `127.0.0.1`, an address nothing is saved
 * under, so the group's password is looked up under the group's address and
 * handed over explicitly. The group's address itself needs no help: the
 * store finds the password saved for it.
 */
export async function followConnectRequest(
  request: GroupConnectRequest,
  deps: ConnectDeps = appDeps,
): Promise<void> {
  const { status, pendingConnect } = deps.status();
  const sameTarget =
    pendingConnect !== null &&
    pendingConnect.port === request.port &&
    pendingConnect.host.toLowerCase() === request.host.toLowerCase();
  if (sameTarget && status !== "disconnected") return;
  const password = request.local
    ? await deps.findPassword(request.groupHost, request.port, request.username).catch(() => null)
    : undefined;
  await deps.connect(request.host, request.port, request.username, request.certLabel, password);
}

/** Collect and follow the election's connection requests. Desktop only, like hosting. */
export function useGroupAutoConnect(): void {
  useEffect(() => {
    if (isMobile) return;
    let disposed = false;
    const collect = () => {
      void invoke<GroupConnectRequest | null>("group_take_connect_request")
        .then((request) => (request && !disposed ? followConnectRequest(request) : undefined))
        .catch(() => undefined);
    };
    const unlisten = listen(GROUP_CONNECT_EVENT, collect);
    // A request parked before anything listened (the election starts with the
    // app, before the page) is collected once the listener is up.
    void unlisten.then(collect).catch(() => undefined);
    return () => {
      disposed = true;
      void unlisten.then((off) => off()).catch(() => undefined);
    };
  }, []);
}
