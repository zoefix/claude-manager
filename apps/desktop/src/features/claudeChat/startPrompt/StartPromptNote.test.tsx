import { act, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Language, TerminalPrompt } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const QUESTION: TerminalPrompt = { title: 'Is this a project you created or one you trust?' };
/** What nobody could read. */
const UNREAD: TerminalPrompt = { title: '' };

const ask = (tab: AgentTab, prompt: TerminalPrompt) =>
  tab.says((log) =>
    log.setStatus({ state: 'needsAnswer', need: { kind: 'terminal', reason: 'dialog', prompt } }),
  );

async function open(language: Language = 'zh-TW') {
  const tab = await openAgentTab('claude');
  const rendered = renderWithProviders(<ChatView tabId={tab.id} folder="work" />, { language });
  const box = await screen.findByRole('textbox');
  return { ...rendered, tab, box };
}

/** The note, by its own button; the box under it has buttons and lines of its own. */
function note(action: string): HTMLElement {
  return screen.getByRole('button', { name: action }).parentElement as HTMLElement;
}

afterEach(closeAgentTabs);

describe('a chat whose conversation waits in its terminal before it begins', () => {
  it.each([
    [QUESTION, 'Claude Code 停在終端機裡，等你選要不要信任這個資料夾。', '到終端機裡選'],
    [UNREAD, 'Claude Code 停在終端機裡，還沒有開始。', '打開終端機看看'],
  ])(
    'says so over the box, which stays as it was, and leads there: %j',
    async (prompt, words, action) => {
      const { user, tab, box, unmount } = await open();
      await user.type(box, 'Fix the login');
      expect(screen.queryByRole('button', { name: action })).toBeNull();
      ask(tab, prompt);
      expect(within(note(action)).getByRole('status')).toHaveTextContent(words);
      expect(box).toHaveFocus();
      expect(box).toHaveValue('Fix the login');
      await user.click(screen.getByRole('button', { name: action }));
      expect(tab.chat().pane).toBe('terminal');
      act(() => tab.says((log) => log.setStatus({ state: 'idle' }, ['need'])));
      expect(tab.chat().pane).toBe('chat');
      expect(screen.queryByRole('button', { name: action })).toBeNull();
      unmount();
    },
  );

  it.each([
    ['zh-CN', '等你选要不要信任这个文件夹', '去终端里选', '还没有开始', '打开终端看看'],
    [
      'en',
      'choose whether to trust this folder',
      'Choose in the terminal',
      'hasn’t started yet',
      'Open the terminal',
    ],
    [
      'ja',
      'このフォルダを信頼するかどうかを選んでください',
      'ターミナルで選ぶ',
      'まだ始まっていません',
      'ターミナルを開く',
    ],
  ] as const)('says it in %s', async (language, asked, choose, stays, look) => {
    const { tab, unmount } = await open(language);
    ask(tab, QUESTION);
    expect(note(choose)).toHaveTextContent('Claude Code');
    expect(note(choose)).toHaveTextContent(asked);
    ask(tab, UNREAD);
    expect(note(look)).toHaveTextContent(stays);
    expect(screen.queryByRole('button', { name: choose })).toBeNull();
    unmount();
  });
});
