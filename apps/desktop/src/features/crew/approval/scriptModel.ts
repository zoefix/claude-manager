// The script a command runs, as its approval card shows it: its lines with whatever a reader
// would not see named, and what changed since it was approved as the chat shows a change.
import type { PatchHunk } from '@/features/claudeChat/toolDetail';
import { type FileDiff, patchFileDiff } from '@/features/claudeChat/tools/diffModel';
import { type CommandPart, commandParts } from '../task/commandText';

const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

/** A unified diff's hunks; null when it has none, or holds what no diff does. */
export function diffHunks(diff: string): PatchHunk[] | null {
  const hunks: PatchHunk[] = [];
  let lines: string[] | null = null;
  for (const line of diff.replace(/\n$/, '').split('\n')) {
    const head = HUNK.exec(line);
    if (head) {
      lines = [];
      hunks.push({
        oldStart: Number(head[1]),
        oldLines: Number(head[2] ?? 1),
        newStart: Number(head[3]),
        newLines: Number(head[4] ?? 1),
        lines,
      });
    } else if (lines) {
      lines.push(line);
    } else if (!/^(?:---|\+\+\+|diff |index )/.test(line)) {
      return null;
    }
  }
  return hunks.length > 0 ? hunks : null;
}

/** What changed in the script at `path`, as the chat's diffs show it; null when unreadable. */
export function scriptDiff(path: string, diff: string): FileDiff | null {
  const hunks = diffHunks(diff);
  return hunks && patchFileDiff({ kind: 'patch', path, hunks, isNewFile: false, cutLines: 0 });
}

/** Its lines, each in pieces as a command's: the last line break ends a line, not starts one. */
export function scriptLines(text: string): CommandPart[][] {
  const lines = text.replace(/\r?\n$/, '').split(/\r?\n/);
  return lines.map((line) => commandParts(line));
}
