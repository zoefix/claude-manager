import { describe, expect, it } from 'vitest';
import type { CrewWorker, TeamMemberRef } from '@/ipc/types';
import {
  accountOf,
  hasEngines,
  hasSeveralProviders,
  isAccount,
  mayStandIn,
  plainName,
  providerOfWorker,
  runsInTerminal,
  sortOf,
  untoldAgent,
  untoldProvider,
  workerKey,
  workerOf,
} from './workers';

const CLAUDE: TeamMemberRef = { account: 'work' };
const CODEX: TeamMemberRef = { codex: 'work' };
const OTHER_CLAUDE: TeamMemberRef = { account: 'home' };
const OTHER_CODEX: TeamMemberRef = { codex: 'home' };
/** This computer's own Codex, and another program on it. */
const OWN_CODEX: TeamMemberRef = { agent: 'a1cx' };
const OWN_OTHER: TeamMemberRef = { agent: 'a2ag' };
/** One only a newer daemon knows, as the window passes it on. */
const LATER = { unknown: null } as unknown as TeamMemberRef;

const as = (worker: TeamMemberRef, kind: CrewWorker['kind']): CrewWorker => ({
  worker,
  name: workerKey(worker),
  kind,
  state: 'ready',
  running: [],
  isLive: true,
});
const workers = [
  as(CLAUDE, 'account'),
  as(CODEX, 'account'),
  as(OTHER_CLAUDE, 'account'),
  as(OTHER_CODEX, 'account'),
  as(OWN_CODEX, 'codex'),
  as(OWN_OTHER, 'antigravity'),
];

describe('who does a card’s work', () => {
  it.each<[string, TeamMemberRef, string, string | undefined, string | null]>([
    ['an account’s Claude', CLAUDE, 'account:work', 'work', 'claude'],
    ['the same account’s Codex', CODEX, 'account:work#codex', 'work', 'codex'],
    ['a program on this computer', OWN_CODEX, 'agent:a1cx', undefined, null],
    ['one this version does not know', LATER, 'unknown', undefined, null],
  ])('is %s', (_, worker, key, account, provider) => {
    expect(workerKey(worker)).toBe(key);
    expect(accountOf(worker)).toBe(account);
    expect(isAccount(worker)).toBe(account !== undefined);
    expect(providerOfWorker(worker)).toBe(provider);
  });

  it.each<[TeamMemberRef, string, string | undefined]>([
    [CLAUDE, 'Work', 'Claude'],
    [CLAUDE, 'Work · Claude', undefined],
    [CODEX, 'Work', 'Codex'],
    [CODEX, 'Work · Codex', undefined],
    [OWN_CODEX, 'Codex', undefined],
    [LATER, 'Work', undefined],
  ])('is said beside its name only where that does not tell: %o %s', (worker, name, said) => {
    expect(untoldAgent({ worker, name })).toBe(said);
  });

  it('goes by its account alone where a sentence says whose agent it is another way', () => {
    const named: [TeamMemberRef, string][] = [
      [CLAUDE, 'Work · Claude'],
      [CODEX, 'Work · Codex'],
      [CODEX, 'Work'],
      [CLAUDE, 'Work · Codex'],
      [OWN_CODEX, 'My · Codex'],
    ];
    // An account may be called so by the person: only its own agent's name is taken off.
    expect(named.map(([worker, name]) => plainName({ worker, name }))).toEqual([
      'Work',
      'Work',
      'Work',
      'Work · Codex',
      'My · Codex',
    ]);
  });

  it('has two sign-ins and a terminal only where that is the account’s Claude', () => {
    expect([CLAUDE, CODEX, OWN_CODEX, LATER].map((each) => hasEngines(each))).toEqual([
      true,
      false,
      false,
      false,
    ]);
    expect(runsInTerminal(CLAUDE)).toBe(true);
    expect(runsInTerminal(CODEX)).toBe(false);
  });

  it('is found among the workers by itself, not by its account', () => {
    expect(workerOf(workers, CLAUDE)).toBe(workers[0]);
    expect(workerOf(workers, CODEX)).toBe(workers[1]);
    expect(workerOf(workers, { codex: 'gone' })).toBeNull();
    expect(workerOf(undefined, CODEX)).toBeUndefined();
  });

  it('is of one sort only with those that take the same models', () => {
    const sort = (worker: TeamMemberRef) => {
      const found = workerOf(workers, worker);
      return found ? sortOf(found) : null;
    };
    expect(sort(CLAUDE)).toBe(sort(OTHER_CLAUDE));
    expect(sort(CODEX)).toBe(sort(OTHER_CODEX));
    expect(new Set([CLAUDE, CODEX, OWN_CODEX, OWN_OTHER].map(sort)).size).toBe(4);
  });
});

describe('whose agents a project’s cards or a list are', () => {
  const them = (...each: TeamMemberRef[]) => each.map((worker) => ({ worker }));

  it.each<[string, boolean, TeamMemberRef[]]>([
    ['both of one account', true, [CLAUDE, CODEX]],
    ['one of each, of two accounts', true, [CLAUDE, OTHER_CODEX]],
    ['Claude alone', false, [CLAUDE, OTHER_CLAUDE]],
    ['Codex alone', false, [CODEX, OTHER_CODEX]],
    ['Claude beside programs on this computer, its own Codex too', false, [CLAUDE, OWN_CODEX]],
    ['one this version does not know beside Claude', false, [CLAUDE, LATER]],
    ['nobody', false, []],
  ])('are of several providers, or not: %s', (_, are, workers) => {
    expect(hasSeveralProviders(them(...workers))).toBe(are);
  });

  it('is said in words only of one whose name does not tell', () => {
    // Its account has both, and either is called by whose it is; the other account has one.
    const list = them(CLAUDE, CODEX, OTHER_CLAUDE, OWN_CODEX);
    expect(list.map(({ worker }) => untoldProvider(worker, list))).toEqual([
      null,
      null,
      'claude',
      null,
    ]);
    const apart = them(CLAUDE, OTHER_CODEX);
    expect(apart.map(({ worker }) => untoldProvider(worker, apart))).toEqual(['claude', 'codex']);
  });

  it('is said of nobody where all are of one', () => {
    for (const list of [them(CLAUDE, OTHER_CLAUDE, OWN_CODEX), them(CODEX, OTHER_CODEX)]) {
      expect(list.map(({ worker }) => untoldProvider(worker, list))).toEqual(list.map(() => null));
    }
  });
});

describe('whom the app offers by itself where one cannot go on', () => {
  const offered = (worker: TeamMemberRef) =>
    workers.map((each) => each.worker).filter((other) => mayStandIn(other, worker, workers));

  it('is everyone for a Claude, and for a program that is no Codex', () => {
    expect(offered(CLAUDE)).toHaveLength(workers.length);
    expect(offered(OWN_OTHER)).toHaveLength(workers.length);
  });

  it('is no other Codex for an account’s, whichever it is', () => {
    expect(offered(CODEX)).toEqual([CLAUDE, CODEX, OTHER_CLAUDE, OWN_OTHER]);
  });

  it('is no account’s Codex for this computer’s own', () => {
    expect(offered(OWN_CODEX)).toEqual([CLAUDE, OTHER_CLAUDE, OWN_CODEX, OWN_OTHER]);
  });
});
