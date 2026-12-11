// The daemon's limits (`crates/cm-proto/src/crew.rs`), checked here first so the person hears of
// them while typing.
export const MAX_NAME_CHARS = 32;
export const MAX_NOTE_CHARS = 400;
export const MAX_MEMBERS = 64;
export const MAX_SEATS = 256;
export const MAX_FOLDERS = 16;
export const MAX_CAPACITIES = 16;
export const MAX_HANDBOOK_BYTES = 32 * 1024;
export const MAX_MONOGRAM_CHARS = 2;
export const MAX_TEMPLATE_PARTS = 12;
export const MAX_TEMPLATE_CHARS = 40;
export const MAX_HANDBOOK_SECTIONS = 16;
export const MAX_COMMAND_CHARS = 1000;
export const MAX_MEMBER_COMMANDS = 32;
export const MAX_READ_FOLDERS = 16;
export const MAX_READ_FOLDER_CHARS = 1024;
export const MAX_SPARE_WORKTREES = 3;
/** Open goals at which leads open no more, unless the person sets another number up to the most. */
export const DEFAULT_OPEN_GOALS = 12;
export const MAX_OPEN_GOALS = 100;
/**
 * Minutes apart that pilots hear news that can wait, unless the person sets another number up to
 * the most; 0 tells each as it comes. Questions wait two minutes at most.
 */
export const DEFAULT_NEWS_MINUTES = 5;
export const MAX_NEWS_MINUTES = 60;
export const MOST_ASKS_MINUTES = 2;
/** Watches each goal's pilot keeps at once (`crew_waits.rs`), unless the person sets another. */
export const DEFAULT_LEAD_WATCHES = 32;
export const MIN_LEAD_WATCHES = 8;
export const MAX_LEAD_WATCHES = 128;
/** Longest goal title (`crates/cm-daemon/src/crew/goals.rs`). */
export const MAX_GOAL_TITLE_CHARS = 80;

const encoder = new TextEncoder();

export function byteLength(text: string): number {
  return encoder.encode(text).length;
}

/** Characters as a person counts them: 「資」 and an emoji are one each. */
export function charLength(text: string): number {
  return Array.from(text).length;
}
