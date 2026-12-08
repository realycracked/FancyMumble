/**
 * What this fork keeps switched off, whatever the user or a stored preference
 * says.
 *
 * The fork is used next to games protected by kernel-level anti-cheat, so the
 * rule is that the client never draws over another application and never looks
 * at one. Each flag mirrors the constant of the same name in the Rust backend
 * (`crates/mumble-tauri/src/constants.rs`), which is what actually enforces
 * it: the backend refuses the calls, and the flags here only keep the
 * interface from offering a setting that could not work. Flip both sides
 * together.
 *
 * Typed `boolean` rather than left to infer `false`, so code guarded by a flag
 * keeps type-checking as live code and re-enabling one is a one-word change.
 */

/** The game overlay: a widget window drawn over a game, driven by a task that
 *  probes the foreground process to decide what is a game. */
export const GAME_OVERLAY_AVAILABLE: boolean = false;

/** The desktop drawing overlay: a transparent always-on-top window pinned over
 *  the monitor or window being shared - which is the game, when a game is what
 *  is shared. Viewer drawings still show inside the client's own stream view. */
export const DRAW_OVERLAY_AVAILABLE: boolean = false;

/** Discord Rich Presence: hosting Discord's IPC endpoint to read what other
 *  processes on this machine say they are playing. */
export const RICH_PRESENCE_AVAILABLE: boolean = false;
