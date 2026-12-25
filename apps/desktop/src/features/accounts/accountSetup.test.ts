import { describe, expect, it } from 'vitest';
import type { CodexSetup, InstanceStatus, SetupState } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { accountSetup } from './accountSetup';

const error = { code: 'internal', message: 'no room' } as const;
const notInstalled = { code: 'codex_not_installed', message: 'the download failed' } as const;
const notStarted = { code: 'codex_server_failed', message: 'it ended' } as const;

const status = (setup?: SetupState, codex?: CodexSetup): InstanceStatus => ({
  ...sampleInstance('work').status,
  setup,
  codex: codex && { setup: codex, signIn: { kind: 'unread' } },
});

const CLAUDE = {};
const BOTH = { hasClaude: true, hasCodex: true };
const CODEX = { hasClaude: false, hasCodex: true };

describe('what is left of an account’s first-time setup', () => {
  it.each([
    [undefined, null],
    [{ kind: 'done' }, null],
    [{ kind: 'pending' }, { provider: 'claude', error: null }],
    [
      { kind: 'running', step: 'claudeCode' },
      { provider: 'claude', error: null },
    ],
    [
      { kind: 'failed', error },
      { provider: 'claude', error },
    ],
  ] as const)('ends with Claude Code where there is Claude (%j)', (setup, left) => {
    expect(accountSetup(CLAUDE, status(setup))).toEqual(left);
    // A Codex beside it comes in its own time, and keeps nobody from using the account.
    expect(accountSetup(BOTH, status(setup, { kind: 'waiting' }))).toEqual(left);
    expect(accountSetup(BOTH, status(setup, { kind: 'installing', percent: 3 }))).toEqual(left);
  });

  it.each([
    [{ kind: 'pending' }, { kind: 'waiting' }, { error: null }],
    [{ kind: 'running', step: 'packages' }, { kind: 'waiting' }, { error: null }],
    [{ kind: 'failed', error }, { kind: 'waiting' }, { error }],
    [{ kind: 'done' }, { kind: 'waiting' }, { error: null }],
    [{ kind: 'done' }, { kind: 'installing' }, { error: null, percent: undefined }],
    [{ kind: 'done' }, { kind: 'installing', percent: 42 }, { error: null, percent: 42 }],
    [{ kind: 'done' }, { kind: 'failed', error: notInstalled }, { error: notInstalled }],
  ] as const)('ends with Codex where that is all there is (%j, %j)', (setup, codex, left) => {
    expect(accountSetup(CODEX, status(setup, codex))).toEqual({ provider: 'codex', ...left });
  });

  it.each([{ kind: 'ready' }, { kind: 'unknown' }, { kind: 'failed', error: notStarted }] as const)(
    'is nothing once Codex is there, started or not (%j)',
    (codex) => {
      expect(accountSetup(CODEX, status({ kind: 'done' }, codex))).toBeNull();
      expect(accountSetup(CODEX, status(undefined, codex))).toBeNull();
    },
  );
});
