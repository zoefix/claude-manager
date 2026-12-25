// Whose program is still on its way into the account's Linux, or does not start there: each
// conversation goes by its own agent's, and never by the other's.
import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { CodexSetup, InstanceStatus, SetupState } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { agentTrouble, installingWords, isAgentComing } from './agentInstall';

const NO_NETWORK = apiError('codex_not_installed', 'the download failed');
const SIGNED_IN = { kind: 'signedIn', isKey: false } as const;

function statusWith(setup: SetupState, codex?: CodexSetup): InstanceStatus {
  const { codex: _before, ...status } = sampleInstance('personal').status;
  return { ...status, setup, ...(codex ? { codex: { setup: codex, signIn: SIGNED_IN } } : {}) };
}

describe('the program of an agent', () => {
  it.each<[string, SetupState, boolean]>([
    ['has yet to begin', { kind: 'pending' }, true],
    ['goes on', { kind: 'running', step: 'claudeCode' }, true],
    ['went wrong, to be tried again', { kind: 'failed', error: NO_NETWORK }, true],
    ['is done', { kind: 'done' }, false],
  ])('is waited for by those with Claude while the set-up %s', (_, setup, isComing) => {
    const status = statusWith(setup, { kind: 'ready' });
    expect(isAgentComing('claude', status)).toBe(isComing);
    expect(agentTrouble('claude', status)).toBeNull();
    expect(isAgentComing('codex', status)).toBe(false);
  });

  it.each<[CodexSetup['kind'], CodexSetup, boolean]>([
    ['waiting', { kind: 'waiting' }, true],
    ['installing', { kind: 'installing', percent: 40 }, true],
    ['ready', { kind: 'ready' }, false],
    ['unknown', { kind: 'unknown' }, false],
    ['failed', { kind: 'failed', error: NO_NETWORK }, false],
  ])('is waited for by those with Codex while its own install says %s', (kind, codex, isComing) => {
    const status = statusWith({ kind: 'done' }, codex);
    expect(isAgentComing('codex', status)).toBe(isComing);
    expect(agentTrouble('codex', status)).toEqual(kind === 'failed' ? NO_NETWORK : null);
    expect(isAgentComing('claude', status)).toBe(false);
  });

  it('is there for all that is known where the account says nothing of it', () => {
    const status = statusWith({ kind: 'done' });
    expect(isAgentComing('codex', status)).toBe(false);
    expect(agentTrouble('codex', status)).toBeNull();
  });
});

const t = ((key: string, values: object) => `${key} ${JSON.stringify(values)}`) as TFunction;
const installing = statusWith({ kind: 'done' }, { kind: 'installing', percent: 42 });
const continues = { provider: 'codex', session: 's', folder: '/work' } as const;

describe('what a tab waits for while Codex is being installed', () => {
  it('is said in a chat with Codex, and in a terminal such a chat goes on in', () => {
    for (const tab of [{ provider: 'codex' as const }, { continues }]) {
      expect(installingWords(t, tab, installing)).toBe(
        'codex.chat.installingPercent {"name":"Codex","percent":42}',
      );
    }
  });

  it('is nothing for a shell and for Claude, or once it is installed', () => {
    expect(installingWords(t, {}, installing)).toBeNull();
    expect(installingWords(t, { provider: 'claude' }, installing)).toBeNull();
    const ready = statusWith({ kind: 'done' }, { kind: 'ready' });
    expect(installingWords(t, { continues }, ready)).toBeNull();
  });
});
