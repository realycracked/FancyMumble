import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ElectionStatus,
  GroupOverview,
  GroupSummary,
  HostingStatus,
} from "@core/features/group/groupTypes";
import { HOST_GUIDE_URL } from "@core/features/group/groupMessages";
import { withNebulaTheme } from "../../testTheme";
import { GroupSettings } from "./GroupSettings";

const MY_ID = "a1".repeat(32);
const FRIEND_ID = "b2".repeat(32);

let hosting: HostingStatus;
let overview: GroupOverview;
/** Every `invoke` the page made, with its arguments. */
const invoked: { cmd: string; args: Record<string, unknown> | undefined }[] = [];
/** The `group-status` handler the page registered. */
let statusListener: ((event: { payload: ElectionStatus }) => void) | null = null;

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => {
    invoked.push({ cmd, args });
    if (cmd === "hosting_status") return Promise.resolve(hosting);
    if (cmd === "group_overview") return Promise.resolve(overview);
    if (cmd === "group_export") return Promise.resolve(true);
    return Promise.resolve(null);
  },
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, handler: (event: { payload: ElectionStatus }) => void) => {
    if (event === "group-status") statusListener = handler;
    return Promise.resolve(() => {
      statusListener = null;
    });
  },
}));

const dialog = vi.hoisted(() => ({ open: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

const opener = vi.hoisted(() => ({ openUrl: vi.fn(() => Promise.resolve()) }));
vi.mock("@tauri-apps/plugin-opener", () => opener);

const prefs = vi.hoisted(() => ({
  getPreferences: vi.fn(() => Promise.resolve({ defaultUsername: "Zoé" } as Record<string, unknown>)),
  updatePreferences: vi.fn(() => Promise.resolve({})),
}));
vi.mock("@core/preferencesStorage", () => prefs);

const store = vi.hoisted(() => ({
  sessions: [] as { id: string; host: string; port: number; status: string }[],
  disconnectSession: vi.fn(() => Promise.resolve()),
}));
vi.mock("@core/store", () => ({ useAppStore: { getState: () => store } }));

const status = (phase: ElectionStatus["phase"], extra: Partial<ElectionStatus> = {}): ElectionStatus => ({
  phase,
  mode: null,
  waitMs: null,
  error: null,
  rank: 0,
  autoHost: true,
  ...extra,
});

const GROUP: GroupSummary = {
  name: "Les potes",
  hostname: "exemple.duckdns.org",
  hosts: [
    { name: "Zoé", certSha256: MY_ID },
    { name: "Malo", certSha256: FRIEND_ID },
  ],
  channels: [],
  serverCertSha256: "c3".repeat(32),
  hasDiscordWebhook: false,
};

const noHosting = (group: GroupSummary | null): HostingStatus => ({
  group,
  groupError: null,
  serverFound: true,
  hosting: false,
  mode: null,
  publishedIp: null,
  serverRunning: false,
  portMapped: false,
});

const commands = () => invoked.map((call) => call.cmd);
const call = (cmd: string) => invoked.find((entry) => entry.cmd === cmd);

beforeEach(() => {
  invoked.length = 0;
  statusListener = null;
  dialog.open.mockReset();
  opener.openUrl.mockClear();
  prefs.updatePreferences.mockClear();
  store.disconnectSession.mockClear();
  store.sessions = [];
  hosting = noHosting(null);
  overview = {
    status: status("no_group", { rank: null, autoHost: false }),
    joined: false,
    username: null,
    certLabel: "default",
    certSha256: MY_ID,
    rank: null,
  };
});

describe("GroupSettings without a group", () => {
  it("offers to create or import, and shows this computer's host ID", async () => {
    render(withNebulaTheme(<GroupSettings />));
    expect(await screen.findByRole("button", { name: "Create the group" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Choose the file" })).toBeTruthy();
    expect(screen.getByTestId("group-my-id").textContent).toBe(MY_ID);
  });

  it("imports a groupe.json, then joins it under the typed name", async () => {
    dialog.open.mockResolvedValue("/home/zoe/groupe.json");
    render(withNebulaTheme(<GroupSettings />));
    const button = await screen.findByRole("button", { name: "Choose the file" });
    await waitFor(() => expect((screen.getByLabelText("Your name") as HTMLInputElement).value).toBe("Zoé"));
    fireEvent.click(button);
    await waitFor(() => expect(commands()).toContain("group_join"));
    expect(call("group_import")?.args).toEqual({ path: "/home/zoe/groupe.json", replace: false });
    expect(call("group_join")?.args).toEqual({ username: "Zoé", certLabel: "default" });
  });

  it("creates a group with me first and a friend as backup, then offers the file", async () => {
    render(withNebulaTheme(<GroupSettings />));
    fireEvent.click(await screen.findByRole("button", { name: "Create the group" }));
    await waitFor(() => expect((screen.getByLabelText("Your name") as HTMLInputElement).value).toBe("Zoé"));

    fireEvent.change(screen.getByLabelText("Group name"), { target: { value: "Les potes" } });
    fireEvent.change(screen.getByLabelText("DuckDNS sub-domain"), { target: { value: "exemple" } });
    const token = screen.getByLabelText("DuckDNS token") as HTMLInputElement;
    expect(token.type).toBe("password");
    fireEvent.change(token, { target: { value: "00000000-0000-0000-0000-000000000000" } });
    fireEvent.click(screen.getByRole("button", { name: "Add a friend" }));
    fireEvent.change(screen.getByLabelText("Friend's name"), { target: { value: "Malo" } });
    fireEvent.change(screen.getByLabelText("Their host ID"), { target: { value: FRIEND_ID.toUpperCase() } });

    fireEvent.click(screen.getAllByRole("button", { name: "Create the group" }).at(-1) as HTMLElement);
    await waitFor(() => expect(commands()).toContain("group_join"));
    expect(call("group_create")?.args).toEqual({
      name: "Les potes",
      duckdnsDomain: "exemple",
      duckdnsToken: "00000000-0000-0000-0000-000000000000",
      hosts: [
        { name: "Zoé", certSha256: MY_ID },
        { name: "Malo", certSha256: FRIEND_ID },
      ],
      replace: false,
    });

    // The backend asks where to save: the page sends no path.
    fireEvent.click(await screen.findByRole("button", { name: "Save groupe.json" }));
    await waitFor(() => expect(call("group_export")?.args).toEqual({ filterName: "Group file" }));
    expect(await screen.findByText("groupe.json saved.")).toBeTruthy();
  });

  it("refuses an incomplete form without calling the backend", async () => {
    render(withNebulaTheme(<GroupSettings />));
    fireEvent.click(await screen.findByRole("button", { name: "Create the group" }));
    fireEvent.click(screen.getAllByRole("button", { name: "Create the group" }).at(-1) as HTMLElement);
    expect(await screen.findByText(/Fill in the group name/)).toBeTruthy();
    expect(commands()).not.toContain("group_create");
  });
});

describe("GroupSettings with a group", () => {
  beforeEach(() => {
    overview = {
      status: status("hosting", { mode: "internet" }),
      joined: true,
      username: "Zoé",
      certLabel: "default",
      certSha256: MY_ID,
      rank: 0,
    };
    hosting = { ...noHosting(GROUP), hosting: true, mode: "internet", serverRunning: true, portMapped: true };
  });

  it("shows the group, my role and the live status, never a secret", async () => {
    render(withNebulaTheme(<GroupSettings />));
    expect((await screen.findByTestId("group-name")).textContent).toBe("Les potes");
    expect(screen.getByText("exemple.duckdns.org")).toBeTruthy();
    expect(screen.getByText("Main host")).toBeTruthy();
    expect(screen.getByTestId("group-status").textContent).toBe("You are hosting — Internet mode");
    expect(screen.getAllByText(/•••••••• \(hidden\)/)).toHaveLength(2);

    statusListener?.({ payload: status("nobody") });
    await waitFor(() => expect(screen.getByTestId("group-status").textContent).toBe("Nobody is hosting yet"));
  });

  it("leaves its own server before stopping, so the stop is not a lost connection", async () => {
    store.sessions = [{ id: "s1", host: "127.0.0.1", port: 64738, status: "connected" }];
    render(withNebulaTheme(<GroupSettings />));
    fireEvent.click(await screen.findByRole("button", { name: "Stop hosting" }));
    await waitFor(() => expect(commands()).toContain("group_stop_hosting"));
    expect(store.disconnectSession).toHaveBeenCalledWith("s1");
  });

  it("turns automatic hosting off and runs the election again", async () => {
    render(withNebulaTheme(<GroupSettings />));
    const toggle = (await screen.findByLabelText("Host automatically")) as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    fireEvent.click(toggle);
    await waitFor(() => expect(commands()).toContain("group_election_restart"));
    expect(prefs.updatePreferences).toHaveBeenCalledWith({ groupAutoHost: false });
  });

  it("explains a failure and links the host guide", async () => {
    overview = {
      ...overview,
      status: status("nobody", { error: { code: "upnp_refused", detailCode: null, message: "x" } }),
    };
    hosting = noHosting(GROUP);
    render(withNebulaTheme(<GroupSettings />));
    expect(
      await screen.findByText("Your box refuses to open the port automatically: open port 64738 (TCP and UDP)."),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open the host guide" }));
    expect(opener.openUrl).toHaveBeenCalledWith(HOST_GUIDE_URL);
    fireEvent.click(screen.getByRole("button", { name: "Host now" }));
    await waitFor(() => expect(commands()).toContain("group_host_now"));
  });

  it("shows a member as such, with the switch off and locked", async () => {
    overview = { ...overview, rank: null, certSha256: "d4".repeat(32), status: status("other_host", { rank: null }) };
    hosting = noHosting(GROUP);
    render(withNebulaTheme(<GroupSettings />));
    expect(await screen.findByText("Member")).toBeTruthy();
    const toggle = screen.getByLabelText("Host automatically") as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    expect(toggle.disabled).toBe(true);
    expect(screen.getByTestId("group-status").textContent).toBe("Someone else is hosting");
    expect((screen.getByRole("button", { name: "Host now" }) as HTMLButtonElement).disabled).toBe(true);
  });
});
