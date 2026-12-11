import { describe, expect, it } from 'vitest';
import { postLines } from '@/features/claudeChat/crew/newsLines';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { DaemonEvent } from '@/ipc/types';
import { crewIds, goalIds, latestMockCrew } from '.';
import { threadIds } from './boardSamples';

function connect({ board = true } = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  if (board) latestMockCrew()?.showBoard();
  return { client: connection.client, events };
}

async function reason(call: Promise<unknown>): Promise<string | undefined> {
  const error = await call.then(
    () => null,
    (error: unknown) => error,
  );
  expect(error).toBeInstanceOf(DaemonError);
  return (error as DaemonError).apiError.params?.reason;
}

describe('the mock’s board (?crewBoard)', () => {
  it('shows every kind of post and every state of a thread', async () => {
    const { client } = connect();
    const board = await client.call('crew.board', { goal: goalIds.signIn });
    const kinds = new Set(board.threads.flatMap((thread) => thread.posts.map((post) => post.kind)));
    for (const kind of ['question', 'answer', 'warning', 'claim', 'decision', 'system'] as const) {
      expect(kinds).toContain(kind);
    }
    const states = new Set(board.threads.map((thread) => thread.state));
    for (const state of ['open', 'answered', 'with_lead', 'decided', 'closed'] as const) {
      expect(states).toContain(state);
    }
    const facts = new Set(
      board.threads.flatMap((thread) => thread.posts.map((post) => post.fact?.kind)),
    );
    for (const fact of ['merged', 'overlap', 'handoff', 'landed', 'review'] as const) {
      expect(facts).toContain(fact);
    }
    expect(board.decisions.map((post) => post.thread)).toEqual([threadIds.decided]);
    expect(board.budget).toEqual({ turns: 7, limit: 20, mode: 'on' });
    const braked = await client.call('crew.board', { goal: goalIds.scroll });
    expect(braked.budget.brakedUntil).toBeDefined();
  });

  it('writes its own posts as the daemon does, so the app words them', async () => {
    const { client } = connect();
    const board = await client.call('crew.board', { goal: goalIds.signIn });
    const own = board.threads
      .flatMap((thread) => thread.posts)
      .filter((post) => post.by.kind === 'system');
    expect(own.length).toBeGreaterThan(4);
    for (const post of own) expect(postLines(post.text).said, post.text).not.toBeNull();
  });

  it('filters by kind and by member', async () => {
    const { client } = connect();
    const warnings = await client.call('crew.board', {
      goal: goalIds.signIn,
      filter: { kind: 'warning' },
    });
    expect(warnings.threads.every((thread) => thread.kind === 'warning')).toBe(true);
    const docs = await client.call('crew.board', {
      goal: goalIds.signIn,
      filter: { member: crewIds.docs },
    });
    expect(docs.threads.map((thread) => thread.id)).toEqual([threadIds.cannotAnswer]);
  });

  it('lists a thread for the person in the inbox, and marks the tasks it concerns', async () => {
    const { client } = connect();
    const inbox = await client.call('crew.inbox', { project: crewIds.app });
    const thread = inbox.items.find((item) => item.kind === 'thread');
    expect(thread).toMatchObject({ id: threadIds.forYou, goal: goalIds.signIn, task: 't00004' });
    const { tasks } = await client.call('crew.tasks', { project: crewIds.app });
    const waiting = tasks.find((task) => task.id === 't00004');
    expect(waiting?.wait?.condition).toEqual({
      kind: 'answer',
      thread: threadIds.waited,
      from: 't00002',
    });
    expect(tasks.find((task) => task.id === 't00002')?.board).toEqual({ owed: 1, warnings: 1 });
  });

  it('takes the person’s posts, settles and wakes, and tells of each', async () => {
    const { client, events } = connect();
    const asked = await client.call('crew.boardPost', {
      goal: goalIds.signIn,
      kind: 'question',
      to: ['t00003'],
      text: '  401 還是 403？ ',
    });
    expect(asked.posts).toHaveLength(1);
    expect(asked.posts[0]).toMatchObject({
      kind: 'question',
      by: { kind: 'you' },
      text: '401 還是 403？',
    });
    expect(events.some((event) => event.event === 'crew.board')).toBe(true);
    const answered = await client.call('crew.boardPost', {
      goal: goalIds.signIn,
      thread: threadIds.forYou,
      kind: 'answer',
      text: '先做 GitHub。',
    });
    expect(answered.state).toBe('answered');
    expect(answered.isForYou).toBeUndefined();
    const decided = await client.call('crew.boardSettle', {
      thread: threadIds.tooLong,
      to: 'decided',
      text: '「記住我」先隱藏。',
    });
    expect(decided.state).toBe('decided');
    const board = await client.call('crew.board', { goal: goalIds.signIn });
    expect(board.decisions[0]?.thread).toBe(threadIds.tooLong);
    const passed = await client.call('crew.boardSettle', { thread: threadIds.warning, to: 'lead' });
    expect(passed).toMatchObject({ state: 'with_lead', passedUp: 'by_you' });
    const woken = await client.call('crew.boardWake', { thread: threadIds.cannotAnswer });
    expect(woken.canWake).toBeUndefined();
    const task = await client.call('crew.taskDetail', { task: 't00005' });
    expect(task.task.state).toBe('working');
  });

  it('refuses what the daemon refuses', async () => {
    const { client } = connect();
    const goal = goalIds.signIn;
    expect(await reason(client.call('crew.boardPost', { goal, kind: 'question', text: 'x' }))).toBe(
      'too_many',
    );
    expect(
      await reason(
        client.call('crew.boardPost', { goal, kind: 'warning', text: 'x'.repeat(2001) }),
      ),
    ).toBe('too_long');
    expect(await reason(client.call('crew.boardPost', { goal, kind: 'claim', text: 'x' }))).toBe(
      'not_yours',
    );
    expect(await reason(client.call('crew.boardPost', { goal, kind: 'answer', text: 'x' }))).toBe(
      'missing',
    );
    // A warning asks nothing: there is no question in it to answer.
    expect(
      await reason(
        client.call('crew.boardPost', {
          goal,
          thread: threadIds.warning,
          kind: 'answer',
          text: 'x',
        }),
      ),
    ).toBe('no_question');
    expect(
      await reason(client.call('crew.boardSettle', { thread: threadIds.claim, to: 'decided' })),
    ).toBe('empty');
    expect(await reason(client.call('crew.boardWake', { thread: threadIds.warning }))).toBe(
      'not_now',
    );
  });
});
