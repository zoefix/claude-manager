// The files a project adds to those that never count as a task's change on the board (lock files
// and what programs generate), checked as the person types the way the daemon checks them again:
// relative to the repository, never outside it, each once, at most 32.
import {
  charLength,
  DEFAULT_CREW_BOARD_IGNORED,
  MAX_CREW_BOARD_IGNORED,
} from '../lineup/model/limits';

/** The daemon's (`crew/directory/settings.rs`). */
export const MAX_IGNORED_CHARS = 200;

export type IgnoredProblem = 'absolute' | 'parent' | 'taken' | 'builtIn' | 'full' | 'tooLong';

/** As kept: without the spaces around it and a leading `./`. */
export function normalIgnored(path: string): string {
  return path.trim().replace(/^(\.\/)+/, '');
}

/** What keeps `path` off the list; null when it may go on. */
export function ignoredProblem(path: string, list: readonly string[]): IgnoredProblem | null {
  const kept = normalIgnored(path);
  if (kept === '') return null;
  if (/^([/\\~]|[A-Za-z]:)/.test(kept)) return 'absolute';
  if (kept.split(/[/\\]/).includes('..')) return 'parent';
  if (charLength(kept) > MAX_IGNORED_CHARS) return 'tooLong';
  if (DEFAULT_CREW_BOARD_IGNORED.includes(kept)) return 'builtIn';
  if (list.includes(kept)) return 'taken';
  if (list.length >= MAX_CREW_BOARD_IGNORED) return 'full';
  return null;
}
