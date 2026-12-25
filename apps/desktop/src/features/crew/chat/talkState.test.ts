import { beforeAll, describe, expect, it } from 'vitest';
import { type ChatViewer, createViewer } from '@/features/claudeChat/viewer/chatViewer';
import { chatRef, IDLE, iso, START_MS } from '@/features/claudeChat/viewer/fixtures/daemonLog';
import { DESKTOP } from '@/features/claudeChat/viewer/fixtures/desktopFrame';
import { i18n } from '@/i18n';
import type { CrewCounts, CrewGoal, Provider } from '@/ipc/types';
import { chatReadinessOf } from './queueModel';
import { talkState } from './talkState';

const NOTHING: CrewCounts = {
  needsYou: 0,
  working: 0,
  waiting: 0,
  forLead: 0,
  closed: 0,
  landed: 0,
  unlanded: 0,
  unmerged: 0,
};

const { pluginVersion, ...NO_HELLO } = DESKTOP.org;

/** The conversation as its snapshot shows it once it is open, before any plugin said hello. */
function open(provider: Provider, patch: Partial<ChatViewer> = {}): ChatViewer {
  const desktop = { ...DESKTOP, org: NO_HELLO };
  return { ...createViewer(chatRef()), provider, epoch: 'e1', desktop, ...patch };
}

/** The chip's words beside a goal, with what this window holds of its conversation. */
function chip(goal: Partial<CrewGoal>, viewer?: ChatViewer): string {
  const whole = { state: 'running', chat: chatRef(), counts: NOTHING, ...goal } as CrewGoal;
  return i18n.t(`crew.lead.state.${talkState(whole, false, chatReadinessOf(viewer))}`);
}

const talks = { status: { ...IDLE, state: 'replying', turnStartedAt: iso(START_MS) } } as const;
const queue: ChatViewer['queue'] = [
  { id: 'q1', key: 'lead-1', text: '修好登入', images: [], isFailed: false },
];

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('the chip beside a goal that Codex leads', () => {
  it('says that it starts until its account has the conversation open', () => {
    expect(chip({ state: 'starting' })).toBe('準備中');
    expect(chip({ state: 'starting' }, open('codex'))).toBe('準備中');
    expect(chip({ state: 'starting' }, open('codex', { queue }))).toBe('準備中');
  });

  it('says that it is under way while it talks', () => {
    expect(chip({}, open('codex', talks))).toBe('進行中');
  });

  it('says so too while it waits for its members, though no plugin says hello', () => {
    const counts = { ...NOTHING, working: 1 };
    expect(chip({ counts }, open('codex'))).toBe('進行中');
    // News of its tasks is held back a while.
    expect(chip({ counts }, open('codex', { queue }))).toBe('進行中');
    expect(chip({ counts })).toBe('進行中');
  });

  it('says that it is done once its work is where it goes and it rests', () => {
    const goal = {
      state: 'idle',
      counts: { ...NOTHING, closed: 1, landed: 1 },
      landing: { state: 'landed' },
    } as Partial<CrewGoal>;
    expect(chip(goal, open('codex'))).toBe('已完成');
    expect(chip({ ...goal, landing: undefined }, open('codex'))).toBe('待命');
  });
});

describe('the chip beside a goal that Claude leads', () => {
  it('says that it starts until the plugin in Claude Code says hello', () => {
    expect(chip({}, open('claude'))).toBe('準備中');
    expect(chip({}, open('claude', { desktop: null, queue }))).toBe('準備中');
    expect(chip({}, open('claude', { desktop: DESKTOP }))).toBe('進行中');
    expect(chip({}, open('claude', talks))).toBe('進行中');
    expect(pluginVersion).toBeDefined();
  });
});
