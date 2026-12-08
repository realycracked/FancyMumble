import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import type { NotificationSoundSettings, NotificationEvent, VoiceState, UserEntry } from "@core/types";
import { DEFAULT_NOTIFICATION_SOUNDS, findSoundUrl } from "./sounds";
import { EVT_CALENDAR_REMINDER } from "@core/features/chat/calendar/types";
import { useAppStore } from "@core/store";

/**
 * How long after our own mute cue a deafen is taken to be what caused it.
 *
 * Deafening mutes as well, and the two reach this hook separately: the mute
 * at once, from the local voice state, and the deafen a server round trip
 * later, on our own user entry. Within this window the deafen cue replaces
 * the mute cue instead of landing on top of it.
 */
const DEAFEN_SUPERSEDES_MUTE_MS = 1000;

function playSound(url: string, volume: number): HTMLAudioElement | null {
  if (!url) return null;
  const audio = new Audio(url);
  audio.volume = volume;
  audio.play().catch(() => {});
  return audio;
}

/**
 * Play the sound configured for `event`, if any.
 *
 * Returns the element that is playing, or `null` when nothing was played, so
 * a caller can cut a cue short when a later event makes it redundant.
 *
 * An event the stored settings have never heard of - they were saved before
 * the event existed - uses its default, which is also what the settings
 * screens show for it.
 */
export function playSoundForEvent(
  settings: NotificationSoundSettings,
  event: NotificationEvent,
): HTMLAudioElement | null {
  if (!settings.masterEnabled) return null;
  const cfg = settings.events[event] ?? DEFAULT_NOTIFICATION_SOUNDS.events[event];
  if (!cfg.enabled || cfg.sound === "none") return null;
  return playSound(findSoundUrl(cfg.sound), cfg.volume);
}

export function useNotificationSounds(settings: NotificationSoundSettings) {
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  const prevUserCountRef = useRef<number | null>(null);
  const prevTalkingCountRef = useRef<number>(0);
  const prevChannelUsersRef = useRef<Set<number> | null>(null);
  const prevChannelRef = useRef<number | null>(null);
  const prevVoiceStateRef = useRef<VoiceState | null>(null);
  /** Whether we were deafened at the last look; `null` until our own user
   *  entry has been seen once, so the state we connect in is not announced. */
  const prevSelfDeafRef = useRef<boolean | null>(null);
  /** The mute cue still in the air, and when it started. */
  const lastMuteCueRef = useRef<{ audio: HTMLAudioElement; at: number } | null>(null);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [];

    unlisteners.push(
      listen("new-message", () => {
        playSoundForEvent(settingsRef.current, "chatMessage");
      }),
    );

    unlisteners.push(
      listen("new-dm", () => {
        playSoundForEvent(settingsRef.current, "directMessage");
      }),
    );

    unlisteners.push(
      listen("webrtc-signal", (event) => {
        const { signal_type } = event.payload as { signal_type: number };
        // signal_type 0 = START
        if (signal_type === 0) {
          playSoundForEvent(settingsRef.current, "streamStart");
        }
      }),
    );

    // Self-mention notification (dispatched from MessageItem when a
    // newly-rendered message contains an @-mention targeting the user).
    const onSelfMention = () => {
      playSoundForEvent(settingsRef.current, "mention");
    };
    globalThis.addEventListener("fancy:self-mention", onSelfMention);

    // Calendar reminder (dispatched by useCalendarReminders when a meeting is
    // about to start); reuses the mention sound as the notification cue.
    const onCalendarReminder = () => {
      playSoundForEvent(settingsRef.current, "mention");
    };
    globalThis.addEventListener(EVT_CALENDAR_REMINDER, onCalendarReminder);

    return () => {
      globalThis.removeEventListener("fancy:self-mention", onSelfMention);
      globalThis.removeEventListener(EVT_CALENDAR_REMINDER, onCalendarReminder);
      for (const p of unlisteners) {
        p.then((f) => f());
      }
    };
  }, []);

  // User join/leave (server-wide), channel join/leave, voice activity, self-mute
  useEffect(() => {
    // Cached scalar slices used to fast-bail on unrelated state updates.
    // The Zustand store fires its subscriber on every state mutation
    // (including audio packets and chat messages), so without these checks
    // we would walk `state.users` and rebuild a Set on every UDP frame.
    let lastUsersRef: readonly UserEntry[] | null = null;
    let lastTalkingRef: ReadonlySet<number> | null = null;
    let lastVoiceState: VoiceState | null = null;
    let lastChannel: number | null = null;
    let lastOwnSession: number | null | undefined = undefined;
    let lastActiveServerId: string | null = null;

    const resetPerServerRefs = () => {
      prevUserCountRef.current = null;
      prevChannelUsersRef.current = null;
      prevChannelRef.current = null;
      prevSelfDeafRef.current = null;
    };

    /** Stop the mute cue a deafen has just made redundant. */
    const silenceRecentMuteCue = () => {
      const cue = lastMuteCueRef.current;
      lastMuteCueRef.current = null;
      if (cue && Date.now() - cue.at <= DEAFEN_SUPERSEDES_MUTE_MS) cue.audio.pause();
    };

    /** Announce a change of our own deafen flag; the first sighting is silent. */
    const noteSelfDeaf = (deafened: boolean) => {
      const previous = prevSelfDeafRef.current;
      prevSelfDeafRef.current = deafened;
      if (previous === null || previous === deafened) return;
      const cue = playSoundForEvent(settingsRef.current, "selfDeafened");
      // Only a deafen cue that actually played replaces the mute cue: with the
      // deafen event switched off, the mute cue is the only feedback there is.
      if (cue && deafened) silenceRecentMuteCue();
    };

    const unsub = useAppStore.subscribe((state) => {
      // When the active server changes, reset all per-server counters so
      // the first snapshot from the new server does not trigger spurious
      // join/leave/channel sounds.
      if (state.activeServerId !== lastActiveServerId) {
        lastActiveServerId = state.activeServerId;
        resetPerServerRefs();
        // Also reset cached refs so we don't compare stale slices.
        lastUsersRef = null;
        lastTalkingRef = null;
        lastVoiceState = null;
        lastChannel = null;
        lastOwnSession = undefined;
        return;
      }

      const usersChanged = state.users !== lastUsersRef;
      const talkingChanged = state.talkingSessions !== lastTalkingRef;
      const voiceChanged = state.voiceState !== lastVoiceState;
      const channelChanged = state.currentChannel !== lastChannel;
      const ownChanged = state.ownSession !== lastOwnSession;

      if (!usersChanged && !talkingChanged && !voiceChanged && !channelChanged && !ownChanged) {
        return;
      }

      // When `ownSession` changes (server switch / late post-connect ownSession
      // arrival), the snapshots used by the user-join detectors were built
      // while filtering out a different session id.  Swapping that filter
      // would otherwise look like a user joining/leaving.  Silently rebuild
      // the snapshots and skip sound emission this tick.
      if (ownChanged && lastOwnSession !== undefined) {
        lastUsersRef = state.users;
        lastTalkingRef = state.talkingSessions;
        lastVoiceState = state.voiceState;
        lastChannel = state.currentChannel;
        lastOwnSession = state.ownSession;
        resetPerServerRefs();
        return;
      }

      lastUsersRef = state.users;
      lastTalkingRef = state.talkingSessions;
      lastVoiceState = state.voiceState;
      lastChannel = state.currentChannel;
      lastOwnSession = state.ownSession;

      // A connect is not a burst of joins.  `ServerSync` emits
      // `current-channel-changed` right after `server-connected`, and that
      // listener is synchronous while the connected handler awaits its store
      // reads - so `currentChannel` lands first (against an empty user list),
      // the user list lands next, and `ownSession` only arrives at the end of
      // the post-connect chain.  Until `ownSession` is known we cannot filter
      // ourselves out, so the arriving list read as a server-wide join *and* a
      // channel join: two sounds on every connect (the same sound twice on the
      // defaults, which give both events "Pop"), even when alone on the server.
      // Stay silent until we are identified, and clear the snapshots so the
      // first identified tick re-seeds them.  `ownSession` gates the whole
      // between-sessions window too: a disconnect resets the store to INITIAL.
      const identified = state.ownSession !== null;
      if (!identified) {
        resetPerServerRefs();
      }

      // Server-wide user join/leave (own session excluded so connecting doesn't trigger it)
      if (identified && (usersChanged || ownChanged)) {
        const userCount = state.users.reduce((acc, u) => (u.session !== state.ownSession ? acc + 1 : acc), 0);
        const prev = prevUserCountRef.current;
        if (prev === null) {
          prevUserCountRef.current = userCount;
        } else if (userCount > prev) {
          playSoundForEvent(settingsRef.current, "userJoin");
          prevUserCountRef.current = userCount;
        } else if (userCount < prev) {
          playSoundForEvent(settingsRef.current, "userLeave");
          prevUserCountRef.current = userCount;
        }
      }

      // Channel-specific user join/leave
      const myChannel = state.currentChannel;
      const mySession = state.ownSession;
      if (identified && myChannel !== null && (usersChanged || channelChanged || ownChanged)) {
        const channelUsers = new Set<number>();
        for (const u of state.users) {
          if (u.channel_id === myChannel && u.session !== mySession) {
            channelUsers.add(u.session);
          }
        }
        const prevSet = prevChannelUsersRef.current;
        const prevChannel = prevChannelRef.current;
        // Only compare against the same channel - skip when we ourselves changed channel
        // to avoid false join/leave sounds for the other users in the old/new channels.
        if (prevSet !== null && prevChannel === myChannel) {
          for (const session of channelUsers) {
            if (!prevSet.has(session)) {
              playSoundForEvent(settingsRef.current, "userJoinChannel");
              break;
            }
          }
          for (const session of prevSet) {
            if (!channelUsers.has(session)) {
              playSoundForEvent(settingsRef.current, "userLeaveChannel");
              break;
            }
          }
        }
        prevChannelUsersRef.current = channelUsers;
        prevChannelRef.current = myChannel;
      }

      // Voice activity
      if (talkingChanged) {
        const talkingCount = state.talkingSessions.size;
        if (talkingCount > prevTalkingCountRef.current) {
          playSoundForEvent(settingsRef.current, "voiceActivity");
        }
        prevTalkingCountRef.current = talkingCount;
      }

      // Self-mute detection
      if (voiceChanged) {
        const vs = state.voiceState;
        if (prevVoiceStateRef.current !== null && vs !== prevVoiceStateRef.current) {
          if (vs === "muted" || (prevVoiceStateRef.current === "muted" && vs === "active")) {
            const cue = playSoundForEvent(settingsRef.current, "selfMuted");
            lastMuteCueRef.current = cue && vs === "muted" ? { audio: cue, at: Date.now() } : null;
          }
        }
        prevVoiceStateRef.current = vs;
      }

      // Self-deafen detection. Read off our own user entry rather than the
      // voice state: deafening is confirmed by the server, and `voiceState`
      // has no value for it (a deafened client simply reads as muted).
      if (identified && (usersChanged || ownChanged)) {
        const own = state.users.find((u) => u.session === state.ownSession);
        if (own) noteSelfDeaf(own.self_deaf);
      }
    });
    return unsub;
  }, []);
}
