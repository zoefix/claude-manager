import { describe, expect, it } from 'vitest';
import {
  canDo,
  canSyncConversations,
  copiesConversations,
  defaultProvider,
  forksWhileBusy,
  hasTerminal,
  isReadAnytime,
  makesWorktrees,
  namedInLimits,
  namedInList,
  offersDesktopApp,
  offersOtherAccounts,
  type ProvidersOfAccount,
  providerName,
  providerOf,
  providersOf,
  readsQuotaWhenAsked,
  resumeCommand,
  rewindsOf,
  type SaidProvider,
  saidName,
  saidProviders,
} from './provider';

const CLAUDE = { provider: 'claude', name: 'Claude', terminal: true };
const CODEX = { provider: 'codex', name: 'Codex', terminal: false };

const answers = (said: SaidProvider) => ({
  provider: providerOf(said),
  name: providerName(said),
  terminal: hasTerminal(said),
});

describe('whose agent a conversation is with', () => {
  it('is Claude where nothing says so', () => {
    expect(answers(undefined)).toEqual(CLAUDE);
    expect(answers(null)).toEqual(CLAUDE);
    expect(answers('claude')).toEqual(CLAUDE);
  });

  it('is Codex where the daemon says it', () => {
    expect(answers('codex')).toEqual(CODEX);
  });

  it('is Claude for one this version does not know', () => {
    expect(answers('unknown')).toEqual(CLAUDE);
    for (const word of ['later', '', 'Codex', 'constructor']) {
      expect(answers(word as SaidProvider), word).toEqual(CLAUDE);
    }
  });
});

describe('what takes a conversation up in a terminal', () => {
  it('is its own program’s command', () => {
    expect(resumeCommand('codex', 'some-session')).toEqual(['codex', 'resume', 'some-session']);
    for (const said of ['claude', undefined, 'unknown'] as const) {
      expect(resumeCommand(said, 'some-session')).toEqual(['claude', '--resume', 'some-session']);
    }
    expect(resumeCommand('codex')).toEqual(['codex', 'resume']);
  });
});

describe('the quota of whose agent it is', () => {
  it('is read for whoever asks only of Codex, which Claude Code tells by itself', () => {
    expect(readsQuotaWhenAsked('codex')).toBe(true);
    expect(readsQuotaWhenAsked(undefined)).toBe(false);
  });

  it('is never got round by this app with another account’s Codex', () => {
    expect(offersOtherAccounts('codex')).toBe(false);
    expect(offersOtherAccounts(undefined)).toBe(true);
  });
});

describe('the name of the one that is said', () => {
  it('is nobody’s where none is, or one this version does not know', () => {
    expect((['codex', 'claude'] as const).map(saidName)).toEqual(['Codex', 'Claude']);
    for (const said of [undefined, null, 'unknown', 'later', 'constructor']) {
      expect(saidName(said as SaidProvider), String(said)).toBeNull();
    }
  });
});

describe('a new conversation in a worktree', () => {
  it('is had with each, and only Claude’s program makes the worktree itself', () => {
    expect(canDo('claude', 'worktree')).toBe(true);
    expect(canDo('codex', 'worktree')).toBe(true);
    expect(makesWorktrees('claude')).toBe(true);
    expect(makesWorktrees('codex')).toBe(false);
  });
});

describe('what can be done with a past conversation', () => {
  it.each(['claude', 'codex'] as const)('is branched and deleted with %s', (provider) => {
    expect(canDo(provider, 'branch')).toBe(true);
    expect(canDo(provider, 'delete')).toBe(true);
  });

  it('is what each agent has', () => {
    const answers = (said: SaidProvider) => ({
      goesBack: rewindsOf(said),
      isCopiedByIt: copiesConversations(said),
      isForkedWhileBusy: forksWhileBusy(said),
      isReadAnytime: isReadAnytime(said),
    });
    expect(answers('claude')).toEqual({
      goesBack: ['both', 'conversation', 'files'],
      isCopiedByIt: false,
      isForkedWhileBusy: false,
      isReadAnytime: false,
    });
    expect(answers('codex')).toEqual({
      goesBack: ['conversation'],
      isCopiedByIt: true,
      isForkedWhileBusy: true,
      isReadAnytime: true,
    });
  });
});

describe('what an account has by its agents', () => {
  const claudes = { offersDesktopApp: true, canSyncConversations: true };

  it.each<[string, ProvidersOfAccount, object]>([
    ['nothing said', {}, { has: ['claude'], first: 'claude', ...claudes }],
    ['Claude alone', { hasClaude: true }, { has: ['claude'], first: 'claude', ...claudes }],
    [
      'both',
      { hasClaude: true, hasCodex: true },
      { has: ['claude', 'codex'], first: 'claude', ...claudes },
    ],
    [
      'Codex alone',
      { hasClaude: false, hasCodex: true },
      { has: ['codex'], first: 'codex', offersDesktopApp: false, canSyncConversations: false },
    ],
  ])('is told of one with %s', (_, account, told) => {
    expect({
      has: providersOf(account),
      first: defaultProvider(account),
      offersDesktopApp: offersDesktopApp(account),
      canSyncConversations: canSyncConversations(account),
    }).toEqual(told);
    // What is said of them in a request is read as the same ones.
    expect(providersOf(saidProviders(providersOf(account)))).toEqual(providersOf(account));
  });
});

describe('whom a row in an account’s list names', () => {
  const BOTH = { hasClaude: true, hasCodex: true };

  it.each<[string, ProvidersOfAccount, SaidProvider, string | null]>([
    ['Codex, where the account has both', BOTH, 'codex', 'codex'],
    ['Claude there too, which goes unsaid elsewhere', BOTH, undefined, 'claude'],
    ['nobody for one it does not know there', BOTH, 'unknown', null],
    ['nobody for a word that is no agent there', BOTH, 'constructor' as SaidProvider, null],
    ['nobody where the account has Claude alone', { hasClaude: true }, 'codex', null],
    ['nobody where it says nothing of either', {}, 'codex', null],
    ['nobody where it has Codex alone', { hasClaude: false, hasCodex: true }, 'codex', null],
  ])('is %s', (_, account, said, named) => {
    expect(namedInList(account, said)).toBe(named);
  });
});

describe('whose a used-up limit is said to be', () => {
  it.each<[string, ProvidersOfAccount, SaidProvider, string | null]>([
    ['nobody’s where the account has Claude alone', { hasClaude: true }, undefined, null],
    ['nobody’s where it says nothing of either', {}, 'claude', null],
    ['Claude’s where the account has both', { hasCodex: true }, undefined, 'claude'],
    ['Codex’s there', { hasCodex: true }, 'codex', 'codex'],
    ['Codex’s where it has Codex alone', { hasClaude: false, hasCodex: true }, 'codex', 'codex'],
  ])('is %s', (_, account, said, named) => {
    expect(namedInLimits(account, said)).toBe(named);
  });
});
