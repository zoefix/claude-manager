import { describe, expect, it } from 'vitest';
import type { ConversationNode } from '../sidebarTree';
import {
  ASK_ABOVE,
  type AskFacts,
  type Candidate,
  candidatesIn,
  chosenFrom,
  closingOrder,
  conversationsIn,
  countBulk,
  needsAsking,
  type OpenFacts,
  type OpenPlan,
  type OpenRow,
  openIn,
  othersOpen,
  stillAmong,
} from './bulkRules';
import { conversation, RUNS, shell, tabOf, withCodex } from './bulkTestKit';

const facts = (patch: Partial<OpenFacts> = {}): OpenFacts => ({
  sessionOf: (node) => node.session,
  isHeld: () => false,
  isOutOfReach: () => false,
  ...patch,
});
const keys = (candidates: readonly Candidate[]) => candidates.map(({ node }) => node.key);
const many = (count: number): Candidate[] =>
  Array.from({ length: count }, (_, index) => ({
    node: conversation(`c${index}`),
    session: `c${index}`,
  }));
const elsewhere = (one: Candidate): OpenPlan['elsewhere'][number] => ({
  ...one,
  places: [{} as OpenPlan['elsewhere'][number]['places'][number]],
});

describe('the conversations of a folder', () => {
  it('are all of them, sub-sessions after the one they came from, and no shell', () => {
    const nested = conversation('child', { children: [conversation('grandchild')] });
    const roots = [
      conversation('first', { children: [nested] }),
      shell('sh'),
      conversation('last'),
    ];
    expect(conversationsIn({ roots }).map(({ key }) => key)).toEqual([
      'first',
      'child',
      'grandchild',
      'last',
    ]);
  });
});

describe('those of them with one agent', () => {
  const roots = [
    conversation('claude', { children: [conversation('codex-under-it', { indexed: withCodex })] }),
    conversation('codex-open', { tab: tabOf('t1', 'ready', { provider: 'codex' }) }),
    conversation('claude-open', { tab: tabOf('t2') }),
    conversation('codex', { indexed: withCodex }),
    shell('sh'),
  ];

  it('are its own alone, whoever they stand under', () => {
    const keysOf = (nodes: readonly { key: string }[]) => nodes.map(({ key }) => key);
    expect(keysOf(conversationsIn({ roots }, 'codex'))).toEqual([
      'codex-under-it',
      'codex-open',
      'codex',
    ]);
    expect(keysOf(conversationsIn({ roots }, 'claude'))).toEqual(['claude', 'claude-open']);
    expect(keysOf(openIn({ roots }, 'codex'))).toEqual(['codex-open']);
  });

  it('are counted apart, and together make up all there are', () => {
    const count = (...agent: ['claude' | 'codex'] | []) => countBulk({ roots }, facts(), ...agent);
    expect(count('claude')).toEqual({ openable: 1, closable: 1, running: 1 });
    expect(count('codex')).toEqual({ openable: 2, closable: 1, running: 1 });
    expect(count()).toEqual({ openable: 3, closable: 2, running: 2 });
  });
});

describe('opening all of them', () => {
  it('takes up what is not open yet, ended ones among them', () => {
    const nodes = [
      conversation('closed'),
      conversation('running', { tab: tabOf('t1', 'ready') }),
      conversation('starting', { tab: tabOf('t2', 'connecting') }),
      conversation('ended', { tab: tabOf('t3', 'exited') }),
      conversation('broken', { tab: tabOf('t4', 'failed') }),
    ];
    expect(keys(candidatesIn(nodes, facts()))).toEqual(['closed', 'ended', 'broken']);
  });

  it('leaves out what no tab can take up, and what another row holds already', () => {
    const nodes = [
      conversation('linux', { isLinuxOnly: true }),
      conversation('tab:new', { session: null, tab: tabOf('t1', 'exited') }),
      conversation('held'),
      conversation('gone'),
      conversation('twice'),
      conversation('twice-again', { session: 'twice' }),
    ];
    const known = facts({
      isHeld: (session) => session === 'held',
      isOutOfReach: (_node, session) => session === 'gone',
    });
    expect(keys(candidatesIn(nodes, known))).toEqual(['twice']);
  });

  it('counts a phone’s conversation as running, not as one to open', () => {
    const roots: ConversationNode[] = [
      conversation('phone', { indexed: RUNS }),
      conversation('idle'),
      conversation('here', { tab: tabOf('t1') }),
      conversation('ended', { tab: tabOf('t2', 'exited') }),
    ];
    expect(countBulk({ roots }, facts())).toEqual({ openable: 2, closable: 2, running: 2 });
  });
});

describe('asking before they open', () => {
  const quiet: AskFacts = { needsStart: false, isBesideDesktop: false };
  const plan = (free: number, taken = 0): OpenPlan => ({
    free: many(free),
    elsewhere: many(taken).map(elsewhere),
  });

  it('starts at more than five', () => {
    expect(needsAsking(plan(ASK_ABOVE), quiet)).toBe(false);
    expect(needsAsking(plan(ASK_ABOVE + 1), quiet)).toBe(true);
  });

  it('comes for fewer too when there is something else to say', () => {
    expect(needsAsking(plan(1, 1), quiet)).toBe(true);
    expect(needsAsking(plan(1), { ...quiet, needsStart: true })).toBe(true);
    expect(needsAsking(plan(1), { ...quiet, isBesideDesktop: true })).toBe(true);
  });

  it('opens those open elsewhere only when they are taken over, in the list’s order', () => {
    const [first, second, third] = many(3) as [Candidate, Candidate, Candidate];
    const mixed: OpenPlan = { free: [first, third], elsewhere: [elsewhere(second)] };
    const all = [first, second, third];
    expect(keys(chosenFrom(all, mixed, false))).toEqual(['c0', 'c2']);
    expect(
      chosenFrom(all, mixed, true).map(({ session, takesOver }) => [session, takesOver]),
    ).toEqual([
      ['c0', false],
      ['c1', true],
      ['c2', false],
    ]);
  });
});

describe('closing all of them', () => {
  it('goes down the list, each after those under it', () => {
    const grandchild = conversation('grandchild', { tab: tabOf('t3') });
    const child = conversation('child', { tab: tabOf('t2'), children: [grandchild] });
    const roots = [
      conversation('parent', { tab: tabOf('t1'), children: [child] }),
      conversation('closed'),
      shell('sh'),
      conversation('other', { tab: tabOf('t4') }),
    ];
    const rows = openIn({ roots });
    expect(closingOrder(rows)).toEqual(['t3', 't2', 't1', 't4']);
    expect(closingOrder(rows.slice(1))).toEqual(['t3', 't2', 't4']);
  });

  it('is about the ones counted when it was asked, whatever became of them since', () => {
    const row = (key: string, tab: string) => conversation(key, { tab: tabOf(tab) }) as OpenRow;
    const counted = [row('s1', 't1'), row('tab:t2', 't2'), row('s3', 't3')];
    // Something was said in the second, the third was taken up again; the first is closed.
    const now = [row('s2', 't2'), row('s3', 't9'), row('s4', 't4'), row('tab:t5', 't5')];
    expect(stillAmong(now, counted).map(({ key }) => key)).toEqual(['s2', 's3']);
  });

  it('but one is about every other tab, a shell’s too, and spares what is under that one', () => {
    const grandchild = conversation('grandchild', { tab: tabOf('t3') });
    const child = conversation('child', { children: [grandchild] });
    const kept = conversation('kept', { tab: tabOf('t1'), children: [child] });
    const other = conversation('other', { tab: tabOf('t4', 'exited') });
    const project = { path: '/Users/me/Developer/app', isLinuxOnly: false, updatedAt: 0 };
    const tree = {
      pinned: [conversation('pinned', { tab: tabOf('t5') })],
      projects: [
        { ...project, key: 'app', roots: [kept, conversation('closed'), other] },
        { ...project, key: 'api', roots: [shell('sh')] },
      ],
    };
    const others = (keep: string) => othersOpen(tree, keep).map(({ tab }) => tab.id);
    expect(others('t1')).toEqual(['t5', 't4', 'sh']);
    expect(others('sh')).toEqual(['t5', 't1', 't3', 't4']);
    // The one to stay is gone by then: closing them all would take what took its place along.
    expect(others('t9')).toEqual([]);
  });
});
