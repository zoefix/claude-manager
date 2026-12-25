import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { promptExcerpt, RewindMenu } from './RewindMenu';
import { type RewindPoint, rewind } from './rewindActions';

vi.mock('./rewindActions', async (original) => ({
  ...(await original<typeof import('./rewindActions')>()),
  rewind: vi.fn(async () => 'handed_over'),
}));

const TAB = 'tab';
const LONG =
  '把登入逾時從三十秒改成五分鐘，並且更新所有相關的測試與文件說明，順便檢查設定檔裡的預設值是否一致';
const POINT: RewindPoint = { promptId: 'p1', ref: 'r1', text: LONG };
const DRAFT = { text: 'draft', images: [], files: [] };

function menu(point: RewindPoint = POINT, canCopySession = true, tabId = TAB) {
  const onWorking = vi.fn();
  const rendered = renderWithProviders(
    <RewindMenu
      tabId={tabId}
      point={point}
      canCopySession={canCopySession}
      placement="bottom start"
      isDisabled={false}
      readDraft={() => DRAFT}
      onWorking={onWorking}
    />,
  );
  return { ...rendered, onWorking };
}

async function open(user: ReturnType<typeof menu>['user']) {
  await user.click(await screen.findByRole('button', { name: '倒回到這裡' }));
  return screen.findByRole('menu');
}

beforeEach(() => {
  vi.mocked(rewind).mockClear();
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
});
afterEach(() => toastQueue.clear());

describe('the rewind menu', () => {
  it('offers the three kinds with what each does, and the limit as its description', async () => {
    const { user } = menu();
    const list = await open(user);
    expect(
      within(list)
        .getAllByRole('menuitem')
        .map((item) => item.textContent),
    ).toEqual([
      '對話與檔案先到終端機還原檔案，再回來倒回對話；原本的對話會留在列表上',
      '只有對話檔案維持現狀，原本的對話會留在列表上',
      '只有檔案到終端機還原，對話維持現狀',
    ]);
    expect(list).toHaveAccessibleDescription(
      '只會還原 Claude 用編輯工具改過的檔案；只由指令（例如 rm、mv、sed）改動的檔案不會還原。',
    );
  });

  it('says why the conversation cannot go back yet, and leaves the files', async () => {
    const { user } = menu({ ...POINT, ref: undefined });
    const list = await open(user);
    const [both, conversation, files] = within(list).getAllByRole('menuitem');
    expect(both).toHaveAttribute('aria-disabled', 'true');
    expect(conversation).toHaveAttribute('aria-disabled', 'true');
    expect(conversation).toHaveTextContent('這則訊息還沒寫入紀錄，稍候才能倒回對話');
    expect(files).not.toHaveAttribute('aria-disabled');
  });

  it('hands files over to the terminal after saying how, naming the prompt', async () => {
    const { user, onWorking } = menu();
    const list = await open(user);
    await user.click(within(list).getByRole('menuitem', { name: /^只有檔案/ }));
    const dialog = await screen.findByRole('alertdialog', { name: '到終端機還原檔案' });
    expect(dialog).toHaveTextContent(`請選「${promptExcerpt(LONG)}」這一則，再選 Restore code`);
    expect(rewind).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '到終端機' }));
    expect(rewind).toHaveBeenCalledExactlyOnceWith(TAB, POINT, 'files', null);
    await waitFor(() => expect(onWorking).toHaveBeenLastCalledWith(false));
  });

  it('hands both over the same way, and goes nowhere on cancel', async () => {
    const { user } = menu();
    let list = await open(user);
    await user.click(within(list).getByRole('menuitem', { name: /^對話與檔案/ }));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(rewind).not.toHaveBeenCalled();

    list = await open(user);
    await user.click(within(list).getByRole('menuitem', { name: /^對話與檔案/ }));
    await user.click(await screen.findByRole('button', { name: '到終端機' }));
    expect(rewind).toHaveBeenCalledWith(TAB, POINT, 'both', null);
  });

  it('says so when the terminal’s menu could not be opened', async () => {
    vi.mocked(rewind).mockResolvedValueOnce('failed');
    const { user } = menu();
    const list = await open(user);
    await user.click(within(list).getByRole('menuitem', { name: /^只有檔案/ }));
    await user.click(await screen.findByRole('button', { name: '到終端機' }));
    expect(
      await screen.findByText('沒辦法開啟 /rewind 選單，請到終端機確認畫面狀態。'),
    ).toBeInTheDocument();
  });

  it('says the conversation could not be copied when that failed', async () => {
    vi.mocked(rewind).mockResolvedValueOnce('failed');
    const { user } = menu();
    const list = await open(user);
    await user.click(within(list).getByRole('menuitem', { name: /^只有對話/ }));
    expect(await screen.findByText('沒辦法從這則訊息分出對話')).toBeInTheDocument();
    expect(rewind).toHaveBeenCalledWith(TAB, POINT, 'conversation', DRAFT);
  });
});

describe('the rewind menu of an agent whose files cannot go back', () => {
  let tab = '';

  beforeEach(() => {
    const store = useTerminalStore.getState();
    tab = store.openTab(1, 'claude', '/work', { chat: true, provider: 'codex' });
    useChatStore.setState({ chats: { [tab]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
  });
  afterEach(() => useTerminalStore.getState().closeAll());

  it('offers the conversation alone, and says that files stay', async () => {
    const { user } = menu(POINT, true, tab);
    const list = await open(user);
    const items = within(list).getAllByRole('menuitem');
    expect(items.map((item) => item.textContent)).toEqual([
      '對話下一則訊息會放回輸入框，原本的對話會留在列表上',
    ]);
    expect(list).toHaveAccessibleDescription('檔案不會跟著倒回：在這之後改過的檔案維持現狀。');
    await user.click(items[0] as HTMLElement);
    expect(rewind).toHaveBeenCalledExactlyOnceWith(tab, POINT, 'conversation', DRAFT);
  });

  it('says of a plan that it waits for a yes again, as no message goes back to the box', async () => {
    const { user } = menu({ ...POINT, text: '', isPlan: true }, true, tab);
    const [only] = within(await open(user)).getAllByRole('menuitem');
    expect(only).toHaveTextContent('對話計畫會重新等你核准，原本的對話會留在列表上');
  });

  it('says why it has to wait for a message not in the record yet', async () => {
    const { user } = menu({ ...POINT, ref: undefined }, true, tab);
    const [only] = within(await open(user)).getAllByRole('menuitem');
    expect(only).toHaveAttribute('aria-disabled', 'true');
    expect(only).toHaveTextContent('這則訊息還沒寫入紀錄，稍候才能倒回對話');
  });
});

describe('the prompt as the terminal’s menu shows it', () => {
  it('is its first 40 characters on one line', () => {
    expect(promptExcerpt('fix\n  the   login')).toBe('fix the login');
    expect(Array.from(promptExcerpt(LONG))).toHaveLength(41);
    expect(promptExcerpt(LONG).endsWith('…')).toBe(true);
    expect(promptExcerpt('😀'.repeat(41))).toBe(`${'😀'.repeat(40)}…`);
    expect(promptExcerpt('  ')).toBe('…');
  });
});
