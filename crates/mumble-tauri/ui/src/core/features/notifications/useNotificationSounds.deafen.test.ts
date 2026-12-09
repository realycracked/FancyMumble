/**
 * The cue for deafening and undeafening ourselves.
 *
 * Deafening is not a voice state of its own: the backend reports a deafened
 * client as "muted", and the deafen itself arrives a server round trip later
 * on our own user entry. So the hook reads it from there - and, because a
 * deafen from an open microphone therefore reaches it as a mute *and then* a
 * deafen, it has to keep the two from sounding on top of each other.
 */

import { describe, it, expect, vi, beforeEach } from "vitest";
import { renderHook, act } from "@testing-library/react";
import type { NotificationSoundSettings, UserEntry } from "@core/types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(undefined) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  createChannel: vi.fn().mockResolvedValue(undefined),
  Importance: { Default: 3 },
  Visibility: { Public: 1 },
}));
vi.mock("@tauri-apps/plugin-store", () => ({
  load: vi.fn().mockResolvedValue({
    get: vi.fn().mockResolvedValue(null),
    set: vi.fn().mockResolvedValue(undefined),
  }),
}));

import { useAppStore } from "@core/store";
import { useNotificationSounds } from "@core/features/notifications/useNotificationSounds";
import { DEFAULT_NOTIFICATION_SOUNDS, NOTIFICATION_EVENT_KEYS } from "@core/features/notifications/sounds";

/** Every event shares one file, so the volume is what identifies the event. */
const played: string[] = [];
const paused: string[] = [];
const eventByVolume = new Map<number, string>();

class FakeAudio {
  volume = 1;
  constructor(public url: string) {}
  private get event() {
    return eventByVolume.get(this.volume) ?? `unknown(${this.volume})`;
  }
  play() {
    played.push(this.event);
    return Promise.resolve();
  }
  pause() {
    paused.push(this.event);
  }
}

type Events = NotificationSoundSettings["events"];

function probeSettings(patch: (events: Events) => void = () => undefined): NotificationSoundSettings {
  const events = { ...DEFAULT_NOTIFICATION_SOUNDS.events };
  eventByVolume.clear();
  NOTIFICATION_EVENT_KEYS.forEach((key, i) => {
    const volume = 0.01 * (i + 1);
    eventByVolume.set(volume, key);
    events[key] = { enabled: true, sound: "univ-036", volume };
  });
  patch(events);
  return { masterEnabled: true, events };
}

function makeUser(session: number, name: string, selfDeaf = false): UserEntry {
  return {
    session,
    name,
    channel_id: 7,
    user_id: null,
    texture: null,
    texture_size: 0,
    comment: null,
    self_mute: selfDeaf,
    self_deaf: selfDeaf,
    mute: false,
    deaf: false,
    suppress: false,
    priority_speaker: false,
    recording: false,
    hash: null,
  } as unknown as UserEntry;
}

const ME = 5;
const me = (selfDeaf = false) => makeUser(ME, "me", selfDeaf);
const alice = (selfDeaf = false) => makeUser(11, "alice", selfDeaf);

const setStore = (patch: object) =>
  act(() => {
    useAppStore.setState(patch as never);
  });

/** Bring the hook to a settled, identified session holding `users`. */
function connectWith(users: UserEntry[], voiceState: "active" | "muted" = "active") {
  setStore({ activeServerId: "srv1" });
  setStore({ status: "connected", currentChannel: 7, users, ownSession: ME, voiceState });
  // The debounced refresh that follows every connect: same users, new array.
  setStore({ users: users.map((u) => ({ ...u })) });
}

beforeEach(() => {
  played.length = 0;
  paused.length = 0;
  (globalThis as unknown as { Audio: typeof Audio }).Audio = FakeAudio as unknown as typeof Audio;
  useAppStore.setState({
    activeServerId: null,
    ownSession: null,
    currentChannel: null,
    users: [],
    status: "disconnected",
    talkingSessions: new Set(),
    voiceState: "inactive",
  } as never);
});

describe("useNotificationSounds - deafening ourselves", () => {
  it("lists the event with the others, on by default and with a sound", () => {
    expect(NOTIFICATION_EVENT_KEYS).toContain("selfDeafened");
    const cfg = DEFAULT_NOTIFICATION_SOUNDS.events.selfDeafened;
    expect(cfg.enabled).toBe(true);
    expect(cfg.sound).not.toBe("none");
    // Told apart from the mute cue by ear.
    expect(cfg.sound).not.toBe(DEFAULT_NOTIFICATION_SOUNDS.events.selfMuted.sound);
  });

  it("says nothing about the state we connect in", () => {
    renderHook(() => useNotificationSounds(probeSettings()));
    connectWith([me(true), alice()], "muted");
    expect(played).toEqual([]);
  });

  it("plays when we deafen and again when we undeafen", () => {
    renderHook(() => useNotificationSounds(probeSettings()));
    connectWith([me(), alice()], "muted");

    setStore({ users: [me(true), alice()] });
    expect(played).toEqual(["selfDeafened"]);

    setStore({ users: [me(false), alice()] });
    expect(played).toEqual(["selfDeafened", "selfDeafened"]);
  });

  it("ignores somebody else deafening", () => {
    renderHook(() => useNotificationSounds(probeSettings()));
    connectWith([me(), alice()]);
    setStore({ users: [me(), alice(true)] });
    expect(played).toEqual([]);
  });

  it("replaces the mute cue when the deafen is what muted us", () => {
    renderHook(() => useNotificationSounds(probeSettings()));
    connectWith([me(), alice()], "active");

    // Deafening from an open microphone: the mute lands first, locally...
    setStore({ voiceState: "muted" });
    expect(played).toEqual(["selfMuted"]);
    expect(paused).toEqual([]);

    // ...and the server's confirmation of the deafen follows.
    setStore({ users: [me(true), alice()] });
    expect(played).toEqual(["selfMuted", "selfDeafened"]);
    expect(paused).toEqual(["selfMuted"]);
  });

  it("leaves the mute cue alone when the deafen cue is switched off", () => {
    // With no deafen cue to replace it, the mute cue is the only feedback.
    renderHook(() =>
      useNotificationSounds(
        probeSettings((events) => {
          events.selfDeafened = { ...events.selfDeafened, enabled: false };
        }),
      ),
    );
    connectWith([me(), alice()], "active");
    setStore({ voiceState: "muted" });
    setStore({ users: [me(true), alice()] });
    expect(played).toEqual(["selfMuted"]);
    expect(paused).toEqual([]);
  });

  it("uses the default for settings saved before the event existed", () => {
    const stored = probeSettings((events) => {
      delete (events as Partial<Events>).selfDeafened;
    });
    renderHook(() => useNotificationSounds(stored));
    connectWith([me(), alice()], "muted");
    setStore({ users: [me(true), alice()] });
    // Not the probe volume: the default entry is what was played.
    expect(played).toEqual([`unknown(${DEFAULT_NOTIFICATION_SOUNDS.events.selfDeafened.volume})`]);
  });
});
