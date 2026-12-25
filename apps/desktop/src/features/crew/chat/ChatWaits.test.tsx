// A card that waits in a conversation without a tab, as the crew shows it over its box.
import { act, renderHook, screen, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatWaits, useIsAsking } from './ChatWaits';
import { showPane, useChatPane } from './chatPane';

const CHAT = 'crew-task-1';
const GUEST = '/mnt/cm-host/c/Users/me/app';
const HOST = 'C:\\Users\\me\\app';

/** What either agent asks of a folder: Codex in the daemon's line, Claude in its own option. */
const CARD: ChatItem = {
  kind: 'request',
  id: 'card-1',
  request: 'permission',
  tool: 'Bash',
  input: { command: 'ls' },
  words: [
    {
      code: 'codex_card_opens_folder',
      params: { folder: GUEST },
      text: `允许之后，它在这次对话里还能直接改「${GUEST}」里的任何文件。`,
      place: 'said',
    },
  ],
  suggestions: [{ type: 'addDirectories', directories: [GUEST], destination: 'session' }],
  canRemember: true,
  state: 'pending',
  summary: '',
};

afterEach(() => {
  vi.restoreAllMocks();
  useChatStore.setState({ chats: {} });
});

const drawn = async () => {
  showChat(CHAT, { items: [CARD] });
  renderWithProviders(<ChatWaits chatKey={CHAT} />);
  return screen.findByRole('region');
};

it('puts the card the work waits for before what was asked in passing', async () => {
  const asked: ChatItem = {
    ...CARD,
    id: 'asked-1',
    request: 'question',
    input: { questions: [{ question: 'Which colour?', options: [] }] },
    words: [],
    suggestions: [],
    isInPassing: true,
  };
  showChat(CHAT, { items: [asked, CARD] });
  renderWithProviders(<ChatWaits chatKey={CHAT} />);
  const [first, second] = await screen.findAllByRole('region');
  expect(first).toHaveTextContent('第 1 個，共 2 個');
  expect(first).toHaveTextContent('ls');
  expect(second).toHaveTextContent('Which colour?');
});

it.each([
  ['', 'Claude Code 停在終端機裡，還沒有開始。', '打開終端機看看'],
  ['Trust this folder?', '等你選要不要信任這個資料夾。', '到終端機裡選'],
])(
  'says that it stays in its terminal before it begins, and leads there: %j',
  async (title, words, action) => {
    showChat(CHAT, { startPrompt: { title } });
    const { result: isAsking } = renderHook(() => useIsAsking(CHAT));
    const { result: pane } = renderHook(() => useChatPane(CHAT));
    expect(isAsking.current).toBe(true);
    const { user } = renderWithProviders(<ChatWaits chatKey={CHAT} />);
    const banner = await screen.findByRole('status');
    expect(banner).toHaveTextContent(words);
    await user.click(within(banner).getByRole('button', { name: action }));
    expect(pane.current).toBe('terminal');
    act(() => {
      showPane(CHAT, 'chat');
      patchChat(CHAT, { startPrompt: null });
    });
    expect(screen.queryByRole('status')).toBeNull();
    expect(isAsking.current).toBe(false);
  },
);

it('names a folder as Windows does, with no tab to say where it is', async () => {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0');
  const card = await drawn();
  expect(card).toHaveTextContent(`還能直接修改「${HOST}」裡的任何檔案`);
  expect(
    within(card).getByRole('button', { name: `允許，並讓 Claude 存取 ${HOST}` }),
  ).toBeVisible();
  expect(card).not.toHaveTextContent(GUEST);
});

it('names it as it came on the Mac', async () => {
  const card = await drawn();
  expect(card).toHaveTextContent(`還能直接修改「${GUEST}」裡的任何檔案`);
  expect(
    within(card).getByRole('button', { name: `允許，並讓 Claude 存取 ${GUEST}` }),
  ).toBeVisible();
});
