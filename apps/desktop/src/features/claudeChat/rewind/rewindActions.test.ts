import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, holdChatHost, hostClientOf } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { toastQueue } from '@/ui/Toast';
import { takeHandover } from '../branch/handover';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { logChatTab } from '../sessionLog';
import {
  openChatTab,
  type PlayedBridge,
  playBridge,
  settled,
} from '../worktree/worktreeTestBridge';
import {
  cancelRewind,
  finishRewind,
  type RewindPoint,
  rewind,
  rewindPointAfter,
  rewindPointAt,
} from './rewindActions';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
}));
vi.mock('../modelDialog', () => ({ dialogClosed: () => Promise.resolve() }));
vi.mock('../sessionLog', () => ({ logChatTab: vi.fn() }));

const COPY = '22222222-2222-4333-8444-555555555555';
const REF = '33333333-2222-4333-8444-555555555555';

const ITEMS: ChatItem[] = [
  { kind: 'user', id: 'user-1', text: 'fix the login', images: [], ref: REF },
  { kind: 'assistant', id: 'text-1', text: 'Done.' },
  { kind: 'user', id: 'user-2', text: 'and the tests', images: [] },
  { kind: 'assistant', id: 'text-2', text: 'Done too.' },
];
const POINT: RewindPoint = { promptId: 'user-1', ref: REF, text: 'fix the login' };
const BEFORE_YES: RewindPoint = { promptId: 'yes', ref: REF, text: '', isPlan: true };

let TAB = '';
let bridge: PlayedBridge;
const chat = () => useChatStore.getState().chats[TAB];
const tabs = () => useTerminalStore.getState().order[1] ?? [];

const typed = () => bridge.commands('send').map((action) => action.text);

function answerCopy() {
  return bridge.answer('copy_session', {
    type: 'session_copied',
    id: COPY,
    prompt: 'fix the login',
    images: 0,
  });
}

beforeEach(async () => {
  TAB = openChatTab({}, '/work/rewind');
  bridge = playBridge(TAB);
  await bridge.hello();
  await settled();
});

afterEach(async () => {
  for (const id of Object.keys(useTerminalStore.getState().tabs)) {
    takeHandover(id);
    forgetChat(id);
  }
  useTerminalStore.getState().closeAll();
  await settled();
  vi.mocked(logChatTab).mockClear();
  toastQueue.clear();
});

describe('rewind points', () => {
  it('are before the prompt itself, or before the next one after a reply', () => {
    expect(rewindPointAt(ITEMS, 'user-1')).toEqual(POINT);
    expect(rewindPointAt(ITEMS, 'text-1')).toBeNull();
    expect(rewindPointAfter(ITEMS, 'text-1')).toEqual({
      promptId: 'user-2',
      ref: undefined,
      text: 'and the tests',
    });
  });

  it('are before the yes to a plan, which leaves nothing to write again', () => {
    const items: ChatItem[] = [
      { kind: 'assistant', id: 'plan', text: '1. Do it' },
      {
        kind: 'notice',
        id: 'yes',
        code: 'codex_plan_go_ahead',
        detail: '',
        params: { ref: REF },
      },
      { kind: 'assistant', id: 'work', text: 'Done.' },
    ];
    expect(rewindPointAfter(items, 'plan')).toEqual(BEFORE_YES);
    expect(rewindPointAfter(items, 'work')).toBeNull();
  });

  it('give the last turn none: it is the present', () => {
    expect(rewindPointAfter(ITEMS, 'text-2')).toBeNull();
    expect(rewindPointAfter(ITEMS, 'missing')).toBeNull();
  });
});

describe('rewind', () => {
  it('rewinds the conversation alone as before: a copy up to the prompt takes the tab’s place', async () => {
    const done = rewind(TAB, POINT, 'conversation', { text: 'draft', images: [], files: [] });
    await vi.waitFor(() => expect(bridge.sent('copy_session')).toHaveLength(1));
    expect(bridge.sent('copy_session')[0]).toMatchObject({ at: REF, mode: 'before' });
    await answerCopy();
    expect(await done).toBe('done');
    expect(tabs()).not.toContain(TAB);
    const opened = tabs()[0] ?? '';
    expect(useTerminalStore.getState().tabs[opened]).toMatchObject({ resume: COPY });
    expect(takeHandover(opened)?.text).toBe('fix the login\n\ndraft');
    expect(typed()).toEqual([]);
  });

  it('plans again once back before the yes to a plan', async () => {
    const done = rewind(TAB, BEFORE_YES, 'conversation', null);
    await vi.waitFor(() => expect(bridge.sent('copy_session')).toHaveLength(1));
    expect(bridge.sent('copy_session')[0]).toMatchObject({ at: REF, mode: 'before' });
    await answerCopy();
    expect(await done).toBe('done');
    const opened = tabs()[0] ?? '';
    expect(useTerminalStore.getState().tabs[opened]).toMatchObject({ resume: COPY, mode: 'plan' });
  });

  it('hands the files to the terminal’s /rewind and shows it, touching nothing else', async () => {
    expect(await rewind(TAB, POINT, 'files', null)).toBe('handed_over');
    expect(typed()).toEqual(['/rewind']);
    expect(chat()?.pane).toBe('terminal');
    expect(chat()?.pendingRewind).toBeNull();
    expect(bridge.sent('copy_session')).toEqual([]);
  });

  it('hands the files over first for both, then offers the conversation once back', async () => {
    expect(await rewind(TAB, POINT, 'both', null)).toBe('handed_over');
    expect(chat()?.pendingRewind).toEqual(POINT);
    const done = finishRewind(TAB, null);
    expect(chat()?.pendingRewind ?? null).toBeNull();
    await vi.waitFor(() => expect(bridge.sent('copy_session')).toHaveLength(1));
    await answerCopy();
    expect(await done).toBe('done');
  });

  it('tells the log which of the ways back was taken', async () => {
    const asked = async (going: Promise<unknown>) => {
      await vi.waitFor(() => expect(bridge.waiting('copy_session')).toHaveLength(1));
      await bridge.answer('copy_session', { type: 'history_failed' });
      expect(await going).toBe('failed');
      const [, , fields] = vi.mocked(logChatTab).mock.calls.at(-1) ?? [];
      return fields;
    };
    expect(await asked(rewind(TAB, POINT, 'conversation', null, 'edit'))).toEqual({
      button: 'edit',
    });
    expect(await asked(rewind(TAB, POINT, 'conversation', null))).toEqual({ button: 'rewind' });
    await rewind(TAB, POINT, 'both', null);
    expect(await asked(finishRewind(TAB, null))).toEqual({ button: 'rewind_with_files' });
  });

  it('lets the person decline the conversation half', async () => {
    await rewind(TAB, POINT, 'both', null);
    cancelRewind(TAB);
    expect(chat()?.pendingRewind).toBeNull();
    expect(await finishRewind(TAB, null)).toBe('failed');
  });

  it('clears the offer once a new prompt is in the conversation', async () => {
    await rewind(TAB, POINT, 'both', null);
    bridge.event({ kind: 'user', text: 'something else' });
    expect(chat()?.pendingRewind).toBeNull();
  });

  it('needs the prompt’s place in the file for the conversation, never for the files', async () => {
    const unsaved = { ...POINT, ref: undefined };
    expect(await rewind(TAB, unsaved, 'conversation', null)).toBe('failed');
    expect(await rewind(TAB, unsaved, 'both', null)).toBe('failed');
    expect(typed()).toEqual([]);
    expect(await rewind(TAB, unsaved, 'files', null)).toBe('handed_over');
  });

  it('waits while Claude is busy', async () => {
    bridge.event({ kind: 'turn_start' });
    for (const kind of ['both', 'conversation', 'files'] as const) {
      expect(await rewind(TAB, POINT, kind, null)).toBe('busy');
    }
    expect(typed()).toEqual([]);
  });

  it('takes back only what the agent can', async () => {
    const [host, client] = [chatHostOf(TAB), hostClientOf(TAB)];
    if (!host || !client) throw new Error('the tab has no host');
    holdChatHost(TAB, { ...host, provider: 'codex' }, client);
    for (const kind of ['both', 'files'] as const) {
      expect(await rewind(TAB, POINT, kind, null)).toBe('failed');
    }
    expect(typed()).toEqual([]);
    expect(chat()?.pendingRewind).toBeNull();
  });

  it('stays in the chat view when the menu could not be opened', async () => {
    bridge.refuseCommands();
    expect(await rewind(TAB, POINT, 'both', null)).toBe('failed');
    expect(chat()?.pane).toBe('chat');
    expect(chat()?.pendingRewind).toBeNull();
  });
});
