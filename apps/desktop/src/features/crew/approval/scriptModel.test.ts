import { describe, expect, it } from 'vitest';
import { diffHunks, scriptDiff, scriptLines } from './scriptModel';

describe('what changed in a script', () => {
  it('reads the daemon’s unified diff hunk by hunk', () => {
    const diff = [
      '@@ -1,4 +1,5 @@',
      ' #!/bin/sh',
      ' set -e',
      '-cargo test',
      '+cargo test --all',
      '+cargo clippy',
      ' echo done',
      '@@ -15 +16,0 @@',
      '-exit 0',
    ].join('\n');
    expect(diffHunks(diff)).toEqual([
      {
        oldStart: 1,
        oldLines: 4,
        newStart: 1,
        newLines: 5,
        lines: [
          ' #!/bin/sh',
          ' set -e',
          '-cargo test',
          '+cargo test --all',
          '+cargo clippy',
          ' echo done',
        ],
      },
      { oldStart: 15, oldLines: 1, newStart: 16, newLines: 0, lines: ['-exit 0'] },
    ]);
  });

  it('takes file headers before the hunks, and nothing that is not a diff', () => {
    expect(diffHunks('--- a/ci.sh\n+++ b/ci.sh\n@@ -0,0 +1 @@\n+echo\n')).toEqual([
      { oldStart: 0, oldLines: 0, newStart: 1, newLines: 1, lines: ['+echo'] },
    ]);
    expect(diffHunks('')).toBeNull();
    expect(diffHunks('--- a/ci.sh\n+++ b/ci.sh')).toBeNull();
    expect(diffHunks('echo hi\n@@ -1 +1 @@\n-a\n+b')).toBeNull();
  });

  it('numbers its lines as a change in the chat is numbered', () => {
    const diff = scriptDiff('ci.sh', '@@ -3,2 +3,2 @@\n set -e\n-cargo test\n+cargo test --all');
    expect(diff?.stats).toEqual({ added: 1, removed: 1 });
    expect(diff?.entries).toEqual([
      { kind: 'same', text: 'set -e', oldNumber: 3, newNumber: 3 },
      { kind: 'del', text: 'cargo test', oldNumber: 4, newNumber: null },
      { kind: 'add', text: 'cargo test --all', oldNumber: null, newNumber: 4 },
    ]);
    expect(scriptDiff('ci.sh', 'not a diff')).toBeNull();
  });
});

describe('a script’s text', () => {
  it('is its lines, the last line break ending one, with what cannot be seen named', () => {
    const lines = scriptLines('echo a\r\necho‮b\n');
    expect(lines).toHaveLength(2);
    expect(lines[0]?.map((part) => part.text).join('')).toBe('echo a');
    expect(lines[1]?.filter((part) => part.isHidden).map((part) => part.text)).toEqual([
      '⟨U+202E⟩',
    ]);
    expect(scriptLines('')).toEqual([[]]);
  });
});
