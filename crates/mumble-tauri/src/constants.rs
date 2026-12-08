//! Cross-client integration constants, generated at build time from the
//! `config/constants.json` (single source of truth shared with the
//! minimal `qt6ui` client and the React UI). See `build.rs`
//! (`generate_shared_constants`) - edit `config/constants.json`, not this module.
//!
//! The one hand-written part is the fork policy at the bottom: compile-time
//! switches that keep this fork from drawing over, or looking at, anything
//! outside its own windows. They are not in `constants.json` because they are
//! policy for this client alone, not values shared with the other clients.
#![allow(
    dead_code,
    reason = "the generated module carries every shared constant; each client consumes its own subset"
)]

include!(concat!(env!("OUT_DIR"), "/fancy_constants.rs"));

/// Whether the game overlay may be switched on in this build.
///
/// `false` in this fork: it is used next to games protected by kernel-level
/// anti-cheat, where a window composited over the game and a task probing the
/// foreground process are both unwelcome however harmless they are. With it
/// off, `game_overlay_configure` refuses every mode but "off" and the detector
/// task is never spawned. The code stays in place so the fork keeps merging
/// cleanly with upstream; flipping this to `true` restores upstream behaviour.
pub const GAME_OVERLAY_AVAILABLE: bool = false;

/// Whether the drawing overlay - a transparent, always-on-top, click-through
/// window pinned over the shared monitor or window - may be opened.
///
/// `false` in this fork for the same reason as [`GAME_OVERLAY_AVAILABLE`]: when
/// a game is what is being shared, that window sits on top of the game. Viewer
/// drawings are still shown inside the client's own screen-share view.
pub const DRAW_OVERLAY_AVAILABLE: bool = false;

/// Whether the Discord Rich Presence listener may be started.
///
/// `false` in this fork: the listener hosts Discord's IPC endpoint to read what
/// other processes on the machine say they are playing, which is observing the
/// game. With it off the listener is never started, whatever the stored
/// preference says.
pub const RICH_PRESENCE_AVAILABLE: bool = false;
