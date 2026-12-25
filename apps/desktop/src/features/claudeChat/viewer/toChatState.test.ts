import { describe, expect, it } from 'vitest';
import type { CardAnswer, CardAsk, CardState, ChatDesktop, ItemBody } from '@/gen/proto';
import { isBusy } from '../chatModel';
import { applyViewerInput, type ChatViewer, createViewer } from './chatViewer';
import { DaemonLog, iso, START_MS } from './fixtures/daemonLog';
import { DESKTOP, WORDS } from './fixtures/desktopFrame';
import { noticeBody, toolBody, userBody } from './fixtures/messages';
import { toChatState } from './toChatState';
import { activateView, INITIAL_VIEW, noteSentImage } from './viewState';

const VIEW = activateView(INITIAL_VIEW, '2.1.330');

function viewerOf(log: DaemonLog, desktop?: Partial<ChatDesktop>): ChatViewer {
  const viewer = applyViewerInput(createViewer(log.chat), {
    kind: 'opened',
    opened: log.opened(),
  }).viewer;
  return desktop
    ? applyViewerInput(viewer, { kind: 'desktop', desktop: { ...DESKTOP, ...desktop } }).viewer
    : viewer;
}

const shown = (log: DaemonLog, desktop?: Partial<ChatDesktop>, view = VIEW) =>
  toChatState(viewerOf(log, desktop), view, WORDS);

const card = (ask: CardAsk, state: CardState): ItemBody => ({ kind: 'card', ask, state });
const permissionAsk: CardAsk = {
  kind: 'permission',
  tool: 'Bash',
  subject: 'ls',
  options: [{ index: 2, kind: 'mode', scope: 'session', subjects: ['auto'] }],
  detail: 'ls',
};
const answered = (answer: CardAnswer): CardState => ({
  state: 'answered',
  answer,
  by: 'phone',
  at: iso(START_MS),
});

describe('the permission mode', () => {
  it('is known only once the controls name one', () => {
    const log = new DaemonLog();
    log.setControls({}, ['mode']);
    expect(shown(log)).toMatchObject({ mode: 'default', isModeKnown: false });
    log.setControls({ mode: 'auto' });
    expect(shown(log)).toMatchObject({ mode: 'auto', isModeKnown: true });
  });

  it('is not shown as manual approval where Claude does not ask', () => {
    const log = new DaemonLog();
    log.setControls({ mode: 'dontAsk' });
    expect(shown(log)).toMatchObject({ mode: 'dontAsk', isModeKnown: true });
  });
});

describe('the rows', () => {
  it('shows an item it cannot draw by its plain text, and leaves one without any out', () => {
    const log = new DaemonLog();
    log.add('poll-1', { kind: 'unknown' }, 'Poll: Lunch?');
    log.add('poll-2', { kind: 'unknown' });
    log.add('notice-3', noticeBody('quota_low', { percent: '90' }), 'You have used 90%.');
    log.add('notice-4', noticeBody('quota_low'));
    expect(shown(log).items).toEqual([
      { kind: 'command', id: 'poll-1', name: '', text: 'Poll: Lunch?' },
      { kind: 'command', id: 'notice-3', name: '', text: 'You have used 90%.' },
    ]);
  });

  it('says what a turn left running, that one was cut off, and which message started none', () => {
    const log = new DaemonLog();
    log.add('notice-1', noticeBody('turn_stopped', { tasks: '2' }));
    log.add('notice-2', noticeBody('turn_interrupted'));
    log.add('notice-3', noticeBody('turn_not_started', { detail: 'fix the login' }));
    expect(shown(log).items).toEqual([
      { kind: 'notice', id: 'notice-1', code: 'turn_stopped', detail: '2' },
      { kind: 'notice', id: 'notice-2', code: 'turn_interrupted', detail: '' },
      { kind: 'notice', id: 'notice-3', code: 'turn_not_started', detail: 'fix the login' },
    ]);
  });

  it('shows the thumbnails of photos this window did not send, and leaves out one without', () => {
    const log = new DaemonLog();
    log.add('user-1', {
      kind: 'user',
      text: 'from the phone',
      images: [
        { id: 'a', mediaType: 'image/jpeg', bytes: 9, thumbnail: 'AAAA' },
        { id: 'b', mediaType: 'image/png', bytes: 9 },
        { id: 'c', mediaType: 'image/png', bytes: 9 },
      ],
      fromQueue: false,
    });
    const file = new Blob([]);
    const view = noteSentImage(VIEW, 'c', { preview: 'blob:c', file, ext: 'png' });
    expect(shown(log, undefined, view).items[0]).toMatchObject({
      images: ['data:image/jpeg;base64,AAAA', 'blob:c'],
    });
  });

  it('words a card’s answer from whoever gave it', () => {
    const log = new DaemonLog();
    log.add(
      'request-1',
      card(permissionAsk, answered({ kind: 'permission', decision: 'allow', option: 2 })),
    );
    log.add(
      'request-2',
      card(permissionAsk, answered({ kind: 'permission', decision: 'allow', option: 5 })),
    );
    log.add('request-3', card(permissionAsk, answered({ kind: 'unknown' })));
    log.add('request-4', card(permissionAsk, { state: 'unknown' }));
    log.add('request-5', card(permissionAsk, answered({ kind: 'terminal' })));
    const requests = shown(log).items.map((item) =>
      item.kind === 'request' ? [item.state, item.summary] : null,
    );
    expect(requests).toEqual([
      ['allowed', 'mode session: auto'],
      ['allowed', ''],
      ['cancelled', ''],
      ['cancelled', ''],
      ['moved', ''],
    ]);
  });

  it('says a permission’s detail is not all there when the engine cut it', () => {
    const log = new DaemonLog();
    const ask = { ...permissionAsk, detail: 'cat <<EOF', detailTotal: 40_000 };
    log.add('request-1', card(ask, { state: 'pending' }));
    expect(shown(log).items[0]).toMatchObject({ input: { truncated: 'cat <<EOF' } });
  });

  it('draws a sub-session’s card as the app’s, and leaves a card of another kind to its text', () => {
    const log = new DaemonLog();
    log.add(
      'request-1',
      card({ kind: 'subSession', title: 'Docs', prompt: 'Write them' }, { state: 'pending' }),
    );
    log.add('request-2', card({ kind: 'unknown' }, { state: 'pending' }), 'Claude asks something');
    expect(shown(log).items).toMatchObject([
      { kind: 'request', request: 'session', input: { title: 'Docs', prompt: 'Write them' } },
      { kind: 'command', text: 'Claude asks something' },
    ]);
  });

  it('puts a call in the tasks panel when the desktop has its task, as a launch does', () => {
    const log = new DaemonLog();
    log.add('b1', toolBody('b1', 'Bash', 'command', { command: 'make' }, 'make'));
    const task = {
      id: 'b1',
      kind: 'shell' as const,
      title: 'make',
      detail: '',
      command: 'make',
      state: 'running' as const,
      isBackground: true,
      steps: [],
      stepCount: 0,
      summary: '',
      result: '',
      isHandedBack: false,
    };
    const viewer = viewerOf(log, {});
    const before = toChatState(viewer, VIEW, WORDS).items[0];
    expect(before).not.toHaveProperty('isTask');
    const moved = applyViewerInput(viewer, {
      kind: 'desktop',
      desktop: { ...DESKTOP, tasks: [task] },
    }).viewer;
    expect(toChatState(moved, VIEW, WORDS).items[0]).toMatchObject({ isTask: true });
  });

  it('keeps the rows that did not change as they were', () => {
    const log = new DaemonLog();
    log.add('user-1', userBody('one'));
    log.add('a', toolBody('a', 'Read', 'read', { file_path: '/a' }, 'a'));
    const viewer = viewerOf(log, {});
    const first = toChatState(viewer, VIEW, WORDS);
    log.add('user-2', userBody('two'));
    const next = applyViewerInput(viewer, { kind: 'events', batch: log.batch() }).viewer;
    const second = toChatState(next, VIEW, WORDS);
    expect(second.items[0]).toBe(first.items[0]);
    expect(second.items[1]).toBe(first.items[1]);
    expect(second.items).toHaveLength(3);
  });
});

describe('what did not change', () => {
  it('stays the same object, so the views that read it do not draw again', () => {
    const log = new DaemonLog();
    log.add('user-1', userBody('one'));
    log.queue = [{ id: 'q', key: 'k', text: 'later', images: [], isFailed: false }];
    const viewer = viewerOf(log, { tasks: [] });
    const first = toChatState(viewer, VIEW, WORDS);
    const framed = applyViewerInput(viewer, {
      kind: 'desktop',
      desktop: { ...DESKTOP, streamChars: 9 },
    }).viewer;
    const second = toChatState(framed, VIEW, WORDS);
    expect(second.streamChars).toBe(9);
    for (const field of ['items', 'waiting', 'modelChoices', 'efforts'] as const) {
      expect(second[field], field).toBe(first[field]);
    }
    expect(toChatState(framed, VIEW, WORDS).tasks).toBe(second.tasks);
  });
});

describe('the rest of the state', () => {
  it('tells a turn running from one on its way and from a conversation that ended', () => {
    const log = new DaemonLog();
    log.status = { state: 'replying', isLive: true, turnTokens: 0 };
    expect(shown(log)).toMatchObject({ isRunning: false, awaitingTurn: true });
    log.status = {
      state: 'needsApproval',
      isLive: true,
      turnTokens: 3,
      turnStartedAt: iso(START_MS),
    };
    expect(shown(log)).toMatchObject({
      isRunning: true,
      awaitingTurn: false,
      turnStartedAt: START_MS,
    });
    log.status = { state: 'finished', isLive: false, turnTokens: 3, turnStartedAt: iso(START_MS) };
    expect(shown(log)).toMatchObject({
      isRunning: false,
      awaitingTurn: false,
      turnStartedAt: null,
    });
  });

  it('counts a compaction as work of its own, until the status says that nothing goes on', () => {
    const log = new DaemonLog();
    const desktop = { compactingSince: iso(START_MS) };
    log.status = { state: 'replying', isLive: true, turnTokens: 0 };
    const alone = shown(log, desktop);
    expect(alone).toMatchObject({
      isRunning: false,
      awaitingTurn: false,
      compactingSince: START_MS,
    });
    expect(isBusy(alone)).toBe(true);
    // The desktop's state comes a moment after the status.
    log.status = { state: 'idle', isLive: true, turnTokens: 0 };
    expect(isBusy(shown(log, desktop))).toBe(false);
  });

  it('names the used-up limit messages wait for, and the one that ended a turn', () => {
    const log = new DaemonLog();
    const resetsAt = iso(START_MS);
    const limit = { window: 'five_hour', resetsAt: START_MS };
    expect(shown(log, {}).usageLimit).toBeNull();
    expect(shown(log, { usageLimit: { window: 'five_hour', resetsAt } }).usageLimit).toEqual(limit);
    log.add('notice-1', {
      kind: 'notice',
      code: 'turn_error',
      params: { detail: 'limit words', kind: 'usage_limit', window: 'five_hour', resetsAt },
    });
    log.add('notice-2', { kind: 'notice', code: 'turn_error', params: { detail: 'other words' } });
    const [ended, other] = shown(log).items;
    expect(ended).toEqual({
      kind: 'notice',
      id: 'notice-1',
      code: 'turn_error',
      detail: 'limit words',
      limit,
    });
    expect(other).not.toHaveProperty('limit');
  });

  it('says what a menu of the CLI’s own that holds the terminal shows, while it does', () => {
    const log = new DaemonLog();
    const prompt = {
      title: 'Select model',
      options: [{ number: 1, text: 'Default (recommended)', isSelected: true }],
    };
    log.status = {
      state: 'needsAnswer',
      need: { kind: 'terminal', reason: 'menu', prompt },
      isLive: true,
      turnTokens: 0,
    };
    expect(shown(log)).toMatchObject({ terminalMenu: true, terminalPrompt: prompt });
    log.status = {
      state: 'needsAnswer',
      need: { kind: 'terminal', reason: 'permission' },
      isLive: true,
      turnTokens: 0,
    };
    expect(shown(log)).toMatchObject({ terminalMenu: false, terminalPrompt: null });
  });

  it('says what the CLI asks before it begins, over which its terminal shows only meanwhile', () => {
    const log = new DaemonLog();
    const prompt = {
      title: 'Is this a project you created or one you trust?',
      options: [
        { number: 1, text: 'Yes, I trust this folder', isSelected: true },
        { number: 2, text: 'No, exit' },
      ],
    };
    const dialog = { kind: 'terminal', reason: 'dialog' } as const;
    log.status = {
      state: 'needsAnswer',
      need: { ...dialog, prompt },
      isLive: true,
      turnTokens: 0,
    };
    const atStart = { ...VIEW, isAtStart: true };
    const asked = { startPrompt: prompt, phase: 'active', terminalMenu: false };
    expect(shown(log)).toMatchObject({ ...asked, pane: 'chat' });
    expect(shown(log, undefined, atStart)).toMatchObject({ ...asked, pane: 'terminal' });
    const open = { startPrompt: null, phase: 'active', pane: 'chat' };
    log.status = { state: 'idle', isLive: true, turnTokens: 0 };
    expect(shown(log, undefined, atStart)).toMatchObject(open);
    // Any other dialog waits there with the conversation under way.
    log.status = { state: 'needsAnswer', need: dialog, isLive: true, turnTokens: 0 };
    expect(shown(log, undefined, atStart)).toMatchObject(open);
    // One that nobody could read has no title, and holds it all the same.
    log.status = { ...log.status, need: { ...dialog, prompt: { title: '' } } };
    expect(shown(log)).toMatchObject({ startPrompt: { title: '' }, phase: 'active' });
  });

  it('offers a list of ids alone by their names, and reads a mode it does not know as asking', () => {
    const log = new DaemonLog();
    log.controls = {
      ...log.controls,
      models: [
        { id: 'opus', label: 'opus' },
        { id: 'claude-haiku-5-5', label: 'claude-haiku-5-5' },
      ],
      mode: 'unknown',
    };
    expect(shown(log)).toMatchObject({
      modelChoices: [
        { value: 'opus', name: 'Opus' },
        { value: 'claude-haiku-5-5', name: 'Haiku 5.5' },
      ],
      mode: 'default',
    });
  });

  it('reads the desktop’s words it has none for as the nearest it has', () => {
    const log = new DaemonLog();
    const state = shown(log, {
      attention: { reason: 'dialog', message: 'Trust this folder?' },
      mcpServers: [{ name: 'x', status: 'unknown', error: '' }],
      plan: [{ content: 'Later', status: 'unknown' }],
      baseRef: 'unknown',
      org: {
        usesPluginDir: false,
        tier: 'unknown',
        marketplace: 'current',
        hasSkippedPrompt: false,
      },
      tasks: [{ id: 't', kind: 'unknown', state: 'unknown' } as never],
    });
    expect(state.attention).toEqual({ reason: 'question', message: 'Trust this folder?' });
    expect(state.mcpServers).toEqual([
      { name: 'x', status: 'pending', source: null, tools: null, error: '' },
    ]);
    expect(state.plan).toEqual([{ content: 'Later', status: 'pending' }]);
    expect(state.baseRef).toBeNull();
    expect(state.org).toMatchObject({ usesPluginDir: false, tier: null, marketplace: 'current' });
    expect(state.tasks[0]).toMatchObject({ kind: 'other', state: 'stopped', steps: [] });
  });

  it('keeps a dismissed suggestion hidden, and the attention while the terminal is shown', () => {
    const log = new DaemonLog();
    const desktop = {
      suggestion: 'Run it',
      attention: { reason: 'question' as const, message: 'Pick' },
    };
    const view = { ...VIEW, dismissedSuggestion: 'Run it', pane: 'terminal' as const };
    expect(shown(log, desktop, view)).toMatchObject({ suggestion: null, attention: null });
    expect(shown(log, { ...desktop, suggestion: 'Run more' }, view).suggestion).toBe('Run more');
  });

  it('starts the app’s own counter of rows after the rows it holds', () => {
    const log = new DaemonLog();
    log.add('user-4', userBody('a'));
    log.add('notice-9', noticeBody('turn_stopped'));
    log.add('text-t-12', { kind: 'assistant', text: 'x', isStreaming: false });
    expect(shown(log).nextId).toBe(10);
  });

  it('never throws on a desktop frame of any shape', () => {
    const log = new DaemonLog();
    const viewer = viewerOf(log);
    for (const frame of [
      {},
      { chat: log.chat, tasks: 'x', usage: 5, modes: [] },
      { chat: log.chat, plan: [null] },
    ]) {
      const fed = applyViewerInput(viewer, {
        kind: 'desktop',
        desktop: { ...frame, chat: log.chat } as never,
      }).viewer;
      expect(() => toChatState(fed, VIEW, WORDS)).not.toThrow();
    }
  });
});
