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
/** Longest post on the board (`crew_board.rs`). */
export const MAX_CREW_POST_CHARS = 2000;
/** Files a project adds to the board's own that never count as a change. */
export const MAX_CREW_BOARD_IGNORED = 32;
/** The board's own: lock files and the like (`DEFAULT_CREW_BOARD_IGNORED`). */
export const DEFAULT_CREW_BOARD_IGNORED: readonly string[] = [
  'Cargo.lock',
  'pnpm-lock.yaml',
  'package-lock.json',
  'yarn.lock',
  'bun.lockb',
  'go.sum',
  'Gemfile.lock',
  'poetry.lock',
  'uv.lock',
  'composer.lock',
];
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
