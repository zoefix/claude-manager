// What a tab shows while its terminal asks something before the conversation begins.
import { act } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { TerminalPrompt } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { readDraft, setDraftText } from '../draft/draftStore';
import { closeAgentTabs, FOLDER, openAgentTab } from './agentTabKit';
import { followStartPrompt, startPromptSeen } from './daemonFollow';
import { daemonRecordOf } from './daemonRecord';
import { createDaemonChat } from './daemonState';
import { feedViewer, putDaemonChat } from './daemonStore';
import { chatRef, DaemonLog } from './fixtures/daemonLog';
import { activateView, INITIAL_VIEW } from './viewState';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const QUESTION: TerminalPrompt = {
  title: 'Is this a project you created or one you trust?',
  options: [
    { number: 1, text: 'No, exit', isSelected: true },
    { number: 2, text: 'Yes, I trust this folder' },
  ],
};
/** What nobody could read. */
const UNREAD: TerminalPrompt = { title: '' };

const asks = (prompt: TerminalPrompt) => (log: DaemonLog) =>
  log.setStatus({ state: 'needsAnswer', need: { kind: 'terminal', reason: 'dialog', prompt } });
const goesOn = (log: DaemonLog) => log.setStatus({ state: 'idle' }, ['need']);
const showPane = (tabId: string, pane: 'chat' | 'terminal') =>
  act(() => useChatStore.getState().showPane(tabId, pane));

afterEach(() => {
  closeAgentTabs();
  useTerminalStore.getState().closeAll();
});

describe('a conversation whose terminal asks something before it begins', () => {
  it.each([QUESTION, UNREAD])(
    'leaves the person in the chat they may be typing in, and back in it once answered: %j',
    async (prompt) => {
      const tab = await openAgentTab('claude');
      setDraftText(tab.id, 'half a sentence');
      tab.says(asks(prompt));
      expect(tab.chat()).toMatchObject({ startPrompt: prompt, phase: 'active', pane: 'chat' });
      showPane(tab.id, 'terminal');
      expect(tab.chat().pane).toBe('terminal');
      showPane(tab.id, 'chat');
      expect(tab.chat().pane).toBe('chat');
      showPane(tab.id, 'terminal');
      // Said once more, as when the choice moved, it changes nothing.
      tab.says(asks(prompt));
      expect(tab.chat().pane).toBe('terminal');
      tab.says(goesOn);
      expect(tab.chat()).toMatchObject({ startPrompt: null, phase: 'active', pane: 'chat' });
      expect(readDraft(tab.id).text).toBe('half a sentence');
    },
  );

  it('shows the terminal in a tab that is not in front, until it is answered', async () => {
    const tab = await openAgentTab('claude');
    const { slot } = useTerminalStore.getState().tabs[tab.id] ?? { slot: 0 };
    useTerminalStore.getState().openTab(slot, 'shell', FOLDER);
    tab.says(asks(QUESTION));
    expect(tab.chat()).toMatchObject({ startPrompt: QUESTION, pane: 'terminal' });
    tab.says(goesOn);
    expect(tab.chat().pane).toBe('chat');
  });

  it('opens on the terminal where it is asked already, and never on a chat before that', async () => {
    const panes = new Set<string>();
    const stop = useChatStore.subscribe(({ chats }) => {
      for (const { startPrompt, pane } of Object.values(chats)) if (startPrompt) panes.add(pane);
    });
    const tab = await openAgentTab('claude', {}, asks(QUESTION));
    stop();
    expect(tab.chat()).toMatchObject({ phase: 'active', pane: 'terminal' });
    expect([...panes]).toEqual(['terminal']);
    tab.says(goesOn);
    expect(tab.chat().pane).toBe('chat');
  });

  it('stays in the terminal the person had chosen before', async () => {
    const tab = await openAgentTab('claude');
    showPane(tab.id, 'terminal');
    tab.says(asks(QUESTION));
    tab.says(goesOn);
    expect(tab.chat().pane).toBe('terminal');
  });

  it('is not kept as the pane the person chose', async () => {
    const tab = await openAgentTab('claude', {}, asks(QUESTION));
    expect(daemonRecordOf(tab.id, tab.chat()).pane).toBeNull();
    tab.says(goesOn);
    expect(daemonRecordOf(tab.id, tab.chat()).pane).toBe('chat');
  });

  it('leaves one that is no tab’s to the view it has', () => {
    const key = 'crew-goal-1';
    const log = new DaemonLog();
    asks(UNREAD)(log);
    putDaemonChat(key, createDaemonChat(chatRef(), activateView(INITIAL_VIEW)));
    const was = startPromptSeen(key);
    feedViewer(key, { kind: 'opened', opened: log.opened() });
    followStartPrompt(key, was);
    const chat = useChatStore.getState().chats[key];
    expect(chat).toMatchObject({ startPrompt: UNREAD, phase: 'active', pane: 'chat' });
  });
});
