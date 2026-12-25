import { describe, expect, it } from 'vitest';
import type { ChatDesktop, DesktopTask, ItemBody } from '@/gen/proto';
import { applyViewerInput } from './chatViewer';
import { projectDaemonChat } from './daemonProjection';
import { createDaemonChat, type DaemonChatState } from './daemonState';
import { chatRef, DaemonLog, iso, START_MS } from './fixtures/daemonLog';
import { DESKTOP, WORDS } from './fixtures/desktopFrame';
import { outcomeOf } from './toDesktopState';
import { activateView, INITIAL_VIEW } from './viewState';

const REF = 'e2b1c0de-0000-4000-8000-000000000001';

function opened(log: DaemonLog): DaemonChatState {
  const state = createDaemonChat(chatRef(), activateView(INITIAL_VIEW));
  return {
    ...state,
    viewer: applyViewerInput(state.viewer, { kind: 'opened', opened: log.opened() }).viewer,
  };
}

function framed(state: DaemonChatState, desktop: Partial<ChatDesktop>): DaemonChatState {
  const frame = { ...DESKTOP, ...desktop };
  return {
    ...state,
    viewer: applyViewerInput(state.viewer, { kind: 'desktop', desktop: frame }).viewer,
  };
}

function shown(log: DaemonLog, desktop?: Partial<ChatDesktop>) {
  const state = opened(log);
  return projectDaemonChat(desktop ? framed(state, desktop) : state, WORDS);
}

const user = (fields: Partial<Extract<ItemBody, { kind: 'user' }>> = {}): ItemBody => ({
  kind: 'user',
  text: 'fix it',
  images: [],
  fromQueue: false,
  ...fields,
});

const editCard: ItemBody = {
  kind: 'card',
  ask: { kind: 'permission', tool: 'Edit', subject: 'auth.rs', options: [], detail: 'auth.rs' },
  state: { state: 'pending' },
};

describe('the fields the contract carries for the desktop', () => {
  it('leave what needs them off while a daemon does not send them', () => {
    const log = new DaemonLog();
    log.add('user-1', user());
    log.add('summary-2', { kind: 'turnEnd', reason: 'done', files: [] });
    const chat = shown(log, {});
    expect(chat.cli).toBeNull();
    expect(chat.items[0]).not.toHaveProperty('ref');
    expect(chat.items[1]).toMatchObject({ kind: 'turn_summary', costUsd: null });
    expect(chat.pickedModel).toBeNull();
  });

  it('are used once the daemon sends them', () => {
    const log = new DaemonLog();
    log.controls = { ...log.controls, pickedModel: 'opus[1m]' };
    log.status = { ...log.status, isUnseen: true };
    log.add('user-1', user({ ref: REF }));
    log.add('summary-2', { kind: 'turnEnd', reason: 'done', files: [], costUsd: 0.42 });
    const chat = shown(log, { cli: '2.1.330' });
    expect(chat.cli).toBe('2.1.330');
    expect(chat.items[0]).toMatchObject({ kind: 'user', ref: REF });
    expect(chat.items[1]).toMatchObject({ costUsd: 0.42 });
    expect(chat.pickedModel).toBe('opus[1m]');
    expect(chat.hasUnseenEnd).toBe(true);
  });

  it('mark what sub-sessions reported back, which reads as no message of the person’s', () => {
    const log = new DaemonLog();
    log.add(
      'user-1',
      user({ text: '[Sub-session update]\n\n"Docs" finished a turn.', isReport: true }),
    );
    log.add('user-2', user());
    const [report, said] = shown(log).items;
    expect(report).toMatchObject({ kind: 'user', isReport: true });
    expect(said).not.toHaveProperty('isReport');
  });

  it('take "not seen" from the daemon, shared by every viewer, over the viewer’s own guess', () => {
    const log = new DaemonLog();
    const state = opened(log);
    log.add('summary-1', { kind: 'turnEnd', reason: 'done', files: [] });
    const ended = applyViewerInput(state.viewer, { kind: 'events', batch: log.batch() }).viewer;
    // Seen live, the turn's end is not seen yet here.
    expect(projectDaemonChat({ ...state, viewer: ended }, WORDS).hasUnseenEnd).toBe(true);
    // Another viewer saw it: the daemon says so.
    log.setStatus({ ...log.status, isUnseen: false });
    const seen = applyViewerInput(ended, { kind: 'events', batch: log.batch() }).viewer;
    expect(projectDaemonChat({ ...state, viewer: seen }, WORDS).hasUnseenEnd).toBe(false);
  });
});

describe('a permission card’s own input', () => {
  const input = { file_path: '/work/auth.rs', old_string: 'a', new_string: 'b' };

  it('is made again from the card’s words until the desktop’s frame brings it, then drawn as given', () => {
    const log = new DaemonLog();
    log.add('request-3', editCard);
    const state = opened(log);
    const before = projectDaemonChat(state, WORDS).items[0];
    expect(before).toMatchObject({ kind: 'request', canRemember: false });
    expect(before).not.toMatchObject({ input });
    const after = projectDaemonChat(
      framed(state, { cards: [{ card: 'request-3', input, canRemember: true }] }),
      WORDS,
    ).items[0];
    // Edit's own input: the card draws its diff.
    expect(after).toMatchObject({ kind: 'request', input, canRemember: true });
  });

  it('belongs to its own card alone', () => {
    const log = new DaemonLog();
    log.add('request-3', editCard);
    const chat = shown(log, { cards: [{ card: 'request-9', input, canRemember: true }] });
    expect(chat.items[0]).not.toMatchObject({ input });
  });
});

describe('a sub-session’s start card', () => {
  const ask = { kind: 'subSession', title: 'Docs', prompt: 'Write them' } as const;
  const answered = (isStarted: boolean) =>
    ({
      state: 'answered',
      answer: { kind: 'subSession', isStarted },
      by: 'unknown',
      at: iso(START_MS),
    }) as const;

  it('says where it starts, and in a worktree or not', () => {
    const log = new DaemonLog();
    log.add('request-1', {
      kind: 'card',
      ask: { ...ask, folder: '/work/docs', isWorktree: true },
      state: { state: 'pending' },
    });
    expect(shown(log).items[0]).toMatchObject({
      request: 'session',
      state: 'pending',
      input: { title: 'Docs', prompt: 'Write them', folder: '/work/docs', worktree: true },
    });
  });

  it('reads as on its way once nobody is asked any more, before anything came of it', () => {
    const log = new DaemonLog();
    log.add('request-1', { kind: 'card', ask, state: answered(true) });
    const [item] = shown(log).items;
    expect(item).toMatchObject({ request: 'session', state: 'allowed', input: { title: 'Docs' } });
    expect(item).not.toHaveProperty('input.session');
    expect(item).not.toHaveProperty('input.refusal');
  });

  it('reads as started once it names its session, and as refused or skipped without one', () => {
    const session = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
    const log = new DaemonLog();
    log.add('request-1', { kind: 'card', ask: { ...ask, session }, state: answered(true) });
    log.add('request-2', {
      kind: 'card',
      ask: { ...ask, refusal: 'limit' },
      state: answered(true),
    });
    log.add('request-3', { kind: 'card', ask, state: answered(false) });
    log.add('request-4', {
      kind: 'card',
      ask: { ...ask, refusal: 'quota' as never },
      state: answered(false),
    });
    log.add('request-5', {
      kind: 'card',
      ask: { ...ask, refusal: 'chatLimit', limit: 32 },
      state: answered(true),
    });
    expect(shown(log).items).toMatchObject([
      { state: 'allowed', input: { session } },
      { state: 'denied', input: { refusal: 'limit' } },
      { state: 'denied', input: { title: 'Docs' } },
      { state: 'denied', input: { refusal: 'unknown' } },
      { state: 'denied', input: { refusal: 'chatLimit', limit: 32 } },
    ]);
    expect(shown(log).items[2]).not.toHaveProperty('input.refusal');
  });
});

describe('a card’s answer', () => {
  it('reads as its label when the daemon knows only the words', () => {
    const log = new DaemonLog();
    log.add('request-3', {
      ...editCard,
      state: {
        state: 'answered',
        answer: { kind: 'permission', decision: 'allow' },
        by: 'unknown',
        at: iso(START_MS),
        label: 'Yes, and don’t ask again for Edit',
      },
    } as ItemBody);
    expect(shown(log).items[0]).toMatchObject({
      state: 'allowed',
      summary: 'Yes, and don’t ask again for Edit',
    });
  });

  it('keeps what the person wants changed in a plan, and nothing where they said nothing', () => {
    const log = new DaemonLog();
    for (const note of [' split step 2 ', '']) {
      log.add(`request-${note.length}`, {
        kind: 'card',
        // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
        ask: { kind: 'planReview', plan: '1. first step', then: ['auto'] },
        state: {
          state: 'answered',
          answer: { kind: 'plan', decision: { kind: 'keepPlanning', note } },
          by: 'phone',
          at: iso(START_MS),
        },
      });
    }
    expect(shown(log).items).toMatchObject([
      { request: 'plan', state: 'denied', summary: 'split step 2' },
      { request: 'plan', state: 'denied', summary: '' },
    ]);
  });

  it('reads a question skipped whole as skipped', () => {
    const log = new DaemonLog();
    log.add('request-4', {
      kind: 'card',
      ask: {
        kind: 'question',
        questions: [{ text: 'Which?', options: [{ label: 'A' }, { label: 'B' }], isMulti: false }],
      },
      state: {
        state: 'answered',
        answer: { kind: 'question', answers: [], isSkipped: true },
        by: 'desktop',
        at: iso(START_MS),
      },
    });
    expect(shown(log).items[0]).toMatchObject({
      request: 'question',
      state: 'denied',
      summary: '',
    });
  });
});

describe('times, worktrees and models the daemon says', () => {
  it('shows how long a call and a thinking block took, even from a snapshot', () => {
    const log = new DaemonLog();
    log.at(START_MS).add('think-1', {
      kind: 'thinking',
      text: 'hmm',
      isStreaming: false,
      endedAt: iso(START_MS + 4000),
    });
    log.add('toolu_1', {
      kind: 'tool',
      call: 'toolu_1',
      name: 'Bash',
      category: 'command',
      group: 'g',
      state: 'done',
      isBlocked: false,
      output: 'ok',
      endedAt: iso(START_MS + 2500),
    });
    const [thought, call] = shown(log).items;
    expect(thought).toMatchObject({
      kind: 'thinking',
      startedAt: START_MS,
      endedAt: START_MS + 4000,
    });
    expect(call).toMatchObject({ kind: 'tool', startedAt: START_MS, endedAt: START_MS + 2500 });
  });

  it('says what a new worktree started from, and only for one it created', () => {
    const log = new DaemonLog();
    const row = { name: 'feat', branch: 'worktree-feat', base: 'fresh', defaultBranch: 'main' };
    log.add('worktree-start', { kind: 'worktree', change: 'created', ...row } as ItemBody);
    log.add('worktree-2', { kind: 'worktree', change: 'entered', ...row } as ItemBody);
    const [created, entered] = shown(log).items;
    expect(created).toMatchObject({ base: 'fresh', defaultBranch: 'main' });
    expect(entered).toMatchObject({ base: null, defaultBranch: null });
  });

  it('keeps the CLI’s own model list, what it says of each, and the efforts of the one in use', () => {
    const log = new DaemonLog();
    const efforts = ['low', 'high', 'ultra'];
    log.controls = {
      ...log.controls,
      models: [
        {
          id: 'opus',
          label: 'Opus 6',
          description: 'For complex work',
          model: 'claude-opus-6',
          efforts,
          hasFast: true,
        },
        { id: 'claude-opus-5-6', label: 'claude-opus-5-6', efforts: [], isOlder: true },
      ],
      efforts,
      effort: 'ultra',
    };
    const chat = shown(log);
    expect(chat.modelChoices).toEqual([
      {
        value: 'opus',
        name: 'Opus 6',
        description: 'For complex work',
        model: 'claude-opus-6',
        efforts,
        hasFast: true,
      },
      { value: 'claude-opus-5-6', name: 'Opus 5.6', efforts: [], isOlder: true },
    ]);
    expect(chat).toMatchObject({ efforts, effort: 'ultra' });
  });
});

describe('what only the desktop’s frame says', () => {
  it('starts the chat over at once after `/clear`, until the next conversation is named', () => {
    const log = new DaemonLog();
    log.add('user-1', user());
    const state = opened(log);
    expect(projectDaemonChat(state, WORDS).items).toHaveLength(1);
    const clearing = projectDaemonChat(framed(state, { isClearing: true }), WORDS);
    expect(clearing).toMatchObject({ items: [], title: null, isRunning: false, suggestion: null });
  });

  it('shows a stop asked elsewhere, and when a subagent’s calls ended', () => {
    const task: DesktopTask = {
      id: 'agent-1',
      kind: 'agent',
      title: 'Explore',
      detail: '',
      command: '',
      state: 'running',
      isBackground: true,
      cliId: 'a1',
      steps: [
        {
          id: 's1',
          tool: 'Read',
          state: 'done',
          output: '',
          startedAt: iso(START_MS),
          isBlocked: false,
          endedAt: iso(START_MS + 300),
        },
      ],
      stepCount: 1,
      summary: '',
      result: '',
      isHandedBack: false,
      isStopping: true,
    };
    const chat = shown(new DaemonLog(), { tasks: [task] });
    expect(chat.tasks[0]).toMatchObject({ isStopping: true });
    expect(chat.tasks[0]?.steps[0]).toMatchObject({ startedAt: START_MS, endedAt: START_MS + 300 });
  });

  it('says what became of a desktop command, by its key', () => {
    const frame = {
      ...DESKTOP,
      outcomes: [
        { key: 'fast-1', action: 'setFast', result: 'failed', reason: 'Fast mode needs credits.' },
        { key: 'style-1', action: 'setOutputStyle', result: 'done' },
      ],
    } as ChatDesktop;
    expect(outcomeOf(frame, 'fast-1')).toEqual({
      result: 'failed',
      reason: 'Fast mode needs credits.',
    });
    expect(outcomeOf(frame, 'style-1')).toEqual({ result: 'done', reason: null });
    expect(outcomeOf(frame, 'other')).toBeNull();
    expect(outcomeOf(null, 'fast-1')).toBeNull();
  });
});
