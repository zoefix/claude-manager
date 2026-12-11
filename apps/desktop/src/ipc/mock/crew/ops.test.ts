import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { DaemonEvent } from '@/ipc/types';
import { crewIds, goalIds, latestMockCrew } from '.';

const project = crewIds.app;

function connect({ showcase = false } = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const events: DaemonEvent[] = [];
  connection.client.subscribe((event) => events.push(event));
  if (showcase) latestMockCrew()?.showOps();
  return { client: connection.client, events };
}

describe('the sample data as it is', () => {
  it('computes the inbox and a day from it', async () => {
    const { client } = connect();
    const inbox = await client.call('crew.inbox', { project });
    expect(inbox.items.map((item) => item.kind)).toEqual(['question', 'lineup']);
    const digest = await client.call('crew.digest', { project, day: 'today' });
    expect(digest.working.length).toBeGreaterThan(0);
    expect(digest.boss).toEqual(inbox.items);
  });

  it('lists a task changes and one file of them', async () => {
    const { client } = connect();
    const diff = await client.call('crew.taskDiff', { task: 't00002' });
    expect(diff.hunks).toEqual([]);
    const path = diff.files[0]?.path ?? '';
    const file = await client.call('crew.taskDiff', { task: 't00002', path });
    expect(file.hunks.length).toBeGreaterThan(0);
    for (const hunk of file.hunks) {
      const count = (...marks: string[]) =>
        hunk.lines.filter((line) => marks.includes(line.slice(0, 1))).length;
      expect([count(' ', '-'), count(' ', '+')]).toEqual([hunk.oldLines, hunk.newLines]);
    }
  });

  it('answers for each task of a batch on its own', async () => {
    const { client } = connect();
    const outcomes = await client.call('crew.batch', {
      tasks: ['t00002', 't00006'],
      action: 'continue',
    });
    expect(outcomes.map((outcome) => Boolean(outcome.error))).toEqual([true, true]);
    expect(outcomes.map((outcome) => outcome.reason)).toEqual(['not_now', 'not_now']);
    const stopped = await client.call('crew.batch', { tasks: ['t00005'], action: 'continue' });
    expect(stopped[0]?.task?.state).toBe('working');
  });
});

describe('every newer state', () => {
  it('shows waits, hand-ins, asks and a command to approve', async () => {
    const { client } = connect({ showcase: true });
    const { tasks } = await client.call('crew.tasks', { project });
    const reasons = new Set(tasks.flatMap((task) => (task.wait ? [task.wait.reason] : [])));
    for (const reason of ['hand_in', 'condition', 'quota', 'chats'] as const) {
      expect(reasons).toContain(reason);
    }
    const inbox = await client.call('crew.inbox', { project });
    expect(inbox.items.map((item) => item.kind)).toEqual(
      expect.arrayContaining(['approval', 'ask', 'report', 'chat_card']),
    );
    const detail = await client.call('crew.taskDetail', { task: 'th0005' });
    expect(detail.watches?.[0]?.state).toBe('pending');
    expect((await client.call('crew.machines', { project })).machines).toHaveLength(2);
  });

  it('lets go of what waited once a hand-in is marked merged', async () => {
    const { client, events } = connect({ showcase: true });
    const merged = await client.call('crew.handIn', { task: 'th0001', step: 'mark_merged' });
    expect(merged.state).toBe('closed');
    const waited = await client.call('crew.taskDetail', { task: 'th0004' });
    expect(waited.task.wait?.reason).toBe('seat');
    expect(events.map((event) => event.event)).toContain('crew.inbox');
  });

  it('refuses to remove work that is not merged until told so', async () => {
    const { client } = connect({ showcase: true });
    const { items } = await client.call('crew.worktrees', { project });
    const unknown = items.find((item) => item.state === 'unknown')?.path ?? '';
    await expect(
      client.call('crew.removeWorktree', { project, path: unknown }),
    ).rejects.toMatchObject({ apiError: { params: { reason: 'unmerged' } } });
    const left = await client.call('crew.removeWorktree', {
      project,
      path: unknown,
      unmerged: true,
    });
    expect(left.items.map((item) => item.path)).not.toContain(unknown);
  });

  it('clears the closed tasks’ worktrees that may go, and says why the rest stay', async () => {
    const { client } = connect({ showcase: true });
    await client.call('crew.handIn', { task: 'th0001', step: 'mark_merged' });
    const { items } = await client.call('crew.worktrees', { project });
    const merged = items.filter((item) => item.state === 'merged').map((item) => item.path);
    expect(merged.length).toBeGreaterThan(0);
    const kept = items.filter((item) => item.state === 'kept').map((item) => item.path);
    const cleared = await client.call('crew.clearClosedWorktrees', { project });
    expect(cleared.removed).toBe(merged.length);
    expect(cleared.kept.map((each) => [each.path, each.why])).toEqual(
      kept.map((path) => [path, 'kept']),
    );
    const left = cleared.worktrees.items.map((item) => item.path);
    for (const path of merged) expect(left).not.toContain(path);
  });

  it('sends a review back and takes an answer once', async () => {
    const { client } = connect({ showcase: true });
    const author = await client.call('crew.sendBack', { task: 'th0012' });
    expect([author.id, author.state]).toEqual(['t00006', 'working']);
    const answer = { goal: 'o1role', ask: 'k00001', answer: '附上' };
    const goal = await client.call('crew.answerAsk', answer);
    expect(goal.asks?.map((ask) => ask.id)).toEqual(['k00002']);
    await expect(client.call('crew.answerAsk', answer)).rejects.toMatchObject({
      apiError: { code: 'conflict' },
    });
  });

  it('puts an urgent question first and keeps what the person decided, found by its words', async () => {
    const { client } = connect({ showcase: true });
    const inbox = await client.call('crew.inbox', { project });
    expect(inbox.items[0]).toMatchObject({ kind: 'ask', id: 'k00001', urgency: 'high' });
    expect(inbox.items[0]?.due).toBeDefined();
    await client.call('crew.answerAsk', { goal: 'o1role', ask: 'k00001', answer: '附上' });
    await client.call('crew.dismissAsk', { goal: 'o1role', ask: 'k00002' });
    const found = await client.call('crew.decisions', { project, text: '登入裝置' });
    expect(found.decisions).toMatchObject([
      { id: 'k00001', answer: '附上', urgency: 'high', title: '登入頁改版並補測試' },
    ]);
    const ofGoal = await client.call('crew.decisions', { project, goal: 'o1role' });
    expect(ofGoal.decisions.map((each) => each.id)).toEqual(
      expect.arrayContaining(['k00001', 'k00002']),
    );
    expect(ofGoal.decisions.find((each) => each.id === 'k00002')?.answer).toBeUndefined();
    const first = await client.call('crew.decisions', { project, limit: 2 });
    expect(first.next).toBeDefined();
    const after = first.next ?? '';
    const second = await client.call('crew.decisions', { project, limit: 2, after });
    const ids = [...first.decisions, ...second.decisions].map((each) => each.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('tells of a goal a lead opened until the person names it', async () => {
    const { client } = connect({ showcase: true });
    const { items } = await client.call('crew.inbox', { project });
    expect(items.find((item) => item.kind === 'new_goal')).toMatchObject({
      key: 'new_goal:k00003',
      goal: 'o3sign',
      id: 'k00003',
      title: 'Windows 安裝程式簽章',
      text: '0.1.47 發布前檢查',
    });
    await expect(
      client.call('crew.updateGoal', { goal: 'o3sign', title: ' ' }),
    ).rejects.toMatchObject({ apiError: { params: { reason: 'empty' } } });
    const renamed = await client.call('crew.updateGoal', { goal: 'o3sign', title: ' 簽章 ' });
    expect([renamed.title, renamed.asks]).toEqual(['簽章', undefined]);
    const after = await client.call('crew.inbox', { project });
    expect(after.items.map((item) => item.kind)).not.toContain('new_goal');
  });
});

describe('a project’s settings', () => {
  it('keeps whether leads open goals, and how many may be open, within bounds', async () => {
    const { client } = connect();
    const changed = await client.call('crew.updateProject', {
      project,
      leadsOpenGoals: false,
      maxOpenGoals: 100,
    });
    expect([changed.leadsOpenGoals, changed.maxOpenGoals]).toEqual([false, 100]);
    const range = { field: 'maxOpenGoals', reason: 'range', limit: '100' };
    await expect(
      client.call('crew.updateProject', { project, maxOpenGoals: 101 }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request', params: range } });
    await expect(
      client.call('crew.updateProject', { project, maxOpenGoals: 0 }),
    ).rejects.toMatchObject({ apiError: { params: range } });
  });

  /** 09JFB2J1, SRPTGR5E. */
  it('keeps how often pilots hear news, from 0 to an hour', async () => {
    const { client } = connect();
    const atOnce = await client.call('crew.updateProject', { project, newsMinutes: 0 });
    expect(atOnce.newsMinutes).toBe(0);
    const hourly = await client.call('crew.updateProject', { project, newsMinutes: 60 });
    expect(hourly.newsMinutes).toBe(60);
    const range = { field: 'newsMinutes', reason: 'range', limit: '60' };
    await expect(
      client.call('crew.updateProject', { project, newsMinutes: 61 }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request', params: range } });
  });

  // 09JFB2J1: how many watches a goal's pilot keeps at once is the person's to set.
  it('keeps how many watches a pilot may keep within bounds', async () => {
    const { client } = connect();
    for (const maxWatches of [8, 128]) {
      const changed = await client.call('crew.updateProject', { project, maxWatches });
      expect(changed.maxWatches).toBe(maxWatches);
    }
    const range = { field: 'maxWatches', reason: 'range', limit: '128' };
    for (const maxWatches of [7, 129]) {
      await expect(
        client.call('crew.updateProject', { project, maxWatches }),
      ).rejects.toMatchObject({ apiError: { code: 'invalid_request', params: range } });
    }
  });
});

describe('a goal’s handover page', () => {
  it('is put together from what the goal keeps', async () => {
    const { client } = connect();
    const page = await client.call('crew.handover', { goal: goalIds.signIn });
    expect(page.tasks.length).toBeGreaterThan(0);
    for (const task of page.tasks) {
      expect([task.goal, task.state === 'closed']).toEqual([goalIds.signIn, false]);
    }
    const since = page.tasks.map((task) => task.since);
    expect(since).toEqual(since.toSorted().reverse());
    // The lead's own, the soonest due first; members' waits are on their tasks.
    expect(page.watches.map((watch) => watch.id)).toEqual(['w00004', 'w00002']);
    expect(page.jobs.map((job) => job.id)).toEqual(['j00001']);
    expect(page.notes.map((note) => note.by)).toEqual(['駕駛員', '備援駕駛員']);
    expect(page.planned).toMatchObject({ cause: 'nearly_full', isAsked: false, to: '備援駕駛員' });
    const today = new Date().toDateString();
    for (const merge of page.merged) expect(new Date(merge.at).toDateString()).toBe(today);
  });

  it('is empty for a goal with nothing to hand over', async () => {
    const { client } = connect();
    const page = await client.call('crew.handover', { goal: goalIds.scroll });
    const none = {
      tasks: [],
      watches: [],
      jobs: [],
      asks: [],
      answered: [],
      merged: [],
      notes: [],
    };
    expect(page).toMatchObject(none);
    expect(page.planned).toBeUndefined();
    await expect(client.call('crew.handover', { goal: 'onone1' })).rejects.toMatchObject({
      apiError: { code: 'not_found' },
    });
  });

  it('lists what the person answered or dismissed today, the latest first', async () => {
    const { client } = connect({ showcase: true });
    expect((await client.call('crew.handover', { goal: goalIds.signIn })).asks).toHaveLength(2);
    await client.call('crew.answerAsk', { goal: goalIds.signIn, ask: 'k00001', answer: '附上' });
    await client.call('crew.dismissAsk', { goal: goalIds.signIn, ask: 'k00002' });
    const page = await client.call('crew.handover', { goal: goalIds.signIn });
    expect(page.asks).toEqual([]);
    const [dismissed, answered] = page.answered;
    expect(dismissed).toMatchObject({ id: 'k00002', kind: 'report' });
    expect(dismissed).not.toHaveProperty('answer');
    expect(answered).toMatchObject({ id: 'k00001', kind: 'question', answer: '附上' });
  });
});
