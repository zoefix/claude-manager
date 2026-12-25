// What a daemon says of a conversation with Codex beside what it says of any: the speeds of its
// models, its skills among the commands, and what was turned down.
import { describe, expect, it } from 'vitest';
import type { ChatDesktop, DesktopTask, ItemBody, ToolCall } from '@/gen/proto';
import { applyViewerInput } from './chatViewer';
import { projectDaemonChat } from './daemonProjection';
import { createDaemonChat } from './daemonState';
import { chatRef, DaemonLog } from './fixtures/daemonLog';
import { DESKTOP, WORDS } from './fixtures/desktopFrame';
import { activateView, INITIAL_VIEW } from './viewState';

const FAST = { id: 'priority', label: 'Fast', description: '1.5x speed, increased usage' };

function shown(log: DaemonLog, desktop: Partial<ChatDesktop> = {}) {
  const state = createDaemonChat(chatRef(), activateView(INITIAL_VIEW));
  const { viewer } = applyViewerInput(state.viewer, { kind: 'opened', opened: log.opened() });
  const frame = { ...DESKTOP, ...desktop };
  return projectDaemonChat(
    { ...state, viewer: applyViewerInput(viewer, { kind: 'desktop', desktop: frame }).viewer },
    WORDS,
  );
}

const call = (id: string, fields: Partial<ToolCall> = {}): ItemBody => ({
  kind: 'tool',
  call: id,
  name: 'Bash',
  category: 'command',
  group: 'g',
  state: 'stopped',
  isBlocked: false,
  ...fields,
});

describe('the speeds', () => {
  it('come with each model, beside the effort it goes at by itself', () => {
    const log = new DaemonLog();
    log.controls = {
      ...log.controls,
      models: [
        { id: 'gpt-5.5', label: 'GPT-5.5', defaultEffort: 'medium', tiers: [FAST] },
        { id: 'plain', label: 'Plain', tiers: [] },
      ],
    };
    expect(shown(log).modelChoices).toEqual([
      { value: 'gpt-5.5', name: 'GPT-5.5', defaultEffort: 'medium', tiers: [FAST] },
      { value: 'plain', name: 'Plain' },
    ]);
  });

  it('are none, at the standard one, until the daemon says otherwise', () => {
    const none = { tiers: [], tier: null, isSwitchingTier: false };
    expect(shown(new DaemonLog()).modes).toMatchObject(none);
    const modes = { ...DESKTOP.modes, tiers: [FAST], tier: 'priority', isSwitchingTier: true };
    expect(shown(new DaemonLog(), { modes }).modes).toMatchObject({
      tiers: [FAST],
      tier: 'priority',
      isSwitchingTier: true,
    });
  });

  it('go by their id where they have no name, and are none without one', () => {
    const tiers = [{ id: 'flex', label: '' }, { label: 'Nameless' }, 'priority', null];
    const modes = { ...DESKTOP.modes, tiers } as unknown as ChatDesktop['modes'];
    expect(shown(new DaemonLog(), { modes }).modes.tiers).toEqual([{ id: 'flex', label: 'flex' }]);
  });
});

it('tells a skill from a command', () => {
  const commands = [
    { name: 'compact', description: 'Make room' },
    { name: 'release-notes', description: 'Writes them', isSkill: true },
  ];
  expect(shown(new DaemonLog(), { commands }).commands).toEqual(commands);
});

it('knows what was turned down, of its own calls and of a subagent’s', () => {
  const log = new DaemonLog();
  log.add('call-1', call('a', { isRefused: true }));
  log.add('call-2', call('b'));
  const startedAt = '2026-12-01T08:00:00Z';
  const step = { tool: 'Bash', state: 'stopped' as const, output: '', startedAt, isBlocked: false };
  const task: DesktopTask = {
    id: 'agent-1',
    kind: 'agent',
    title: 'Look around',
    detail: '',
    command: '',
    state: 'done',
    isBackground: true,
    cliId: 'thread-1',
    steps: [
      { ...step, id: 's1', isRefused: true },
      { ...step, id: 's2' },
    ],
    stepCount: 2,
    summary: '',
    result: '',
    isHandedBack: false,
  };
  const chat = shown(log, { tasks: [task] });
  const [first, second] = chat.items;
  expect(first).toMatchObject({ kind: 'tool', isRefused: true });
  expect(second).not.toHaveProperty('isRefused');
  const [refused, stopped] = chat.tasks[0]?.steps ?? [];
  expect(refused).toMatchObject({ isRefused: true });
  expect(stopped).not.toHaveProperty('isRefused');
});

it('has the lines of a compaction and of Codex’s own warnings', () => {
  const log = new DaemonLog();
  log.add('notice-1', { kind: 'notice', code: 'codex_compacted', params: {} });
  const detail = 'The model has little room left.';
  log.add('notice-2', { kind: 'notice', code: 'codex_warning', params: { detail } });
  expect(shown(log).items).toMatchObject([
    { kind: 'notice', code: 'codex_compacted' },
    { kind: 'notice', code: 'codex_warning', detail },
  ]);
});
