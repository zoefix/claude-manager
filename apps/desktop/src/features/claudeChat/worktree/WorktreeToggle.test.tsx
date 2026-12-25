import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { pretendPlatform } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { focusMessageBox } from '../kit/messageBox';
import { type FooterPanel, PromptFooter } from '../PromptFooter';
import { WorktreeNote } from './WorktreeNote';
import {
  addToIgnore,
  dismissLaunchError,
  refreshRepo,
  setWorktreeBase,
  setWorktreeSwitch,
  skipIgnore,
} from './worktreeActions';
import { useCanStartInWorktree, useIsStartingWorktree } from './worktreeLaunch';
import type { RepoInfo, WorktreeLaunch, WorktreeRow } from './worktreeModel';
import { useWorktreePrefs } from './worktreePrefs';
import { type TabWorktrees, useWorktreeStore } from './worktreeStore';

// The actions write to the tab's state the way the real ones do, and nothing goes to a bridge.
vi.mock('./worktreeActions', async () => {
  const { useWorktreeStore: store } = await import('./worktreeStore');
  const change = (tabId: string, patch: Partial<TabWorktrees>) =>
    store.getState().update(tabId, (worktrees) => ({ ...worktrees, ...patch }));
  return {
    addToIgnore: vi.fn(async () => true),
    dismissLaunchError: vi.fn(),
    refreshRepo: vi.fn(),
    refreshSessionWorktree: vi.fn(async () => {}),
    setWorktreeBase: vi.fn((tabId: string, base: TabWorktrees['base']) => change(tabId, { base })),
    setWorktreeName: vi.fn((tabId: string, name: string) => change(tabId, { name })),
    setWorktreeSwitch: vi.fn((tabId: string, isOn: boolean) => change(tabId, { isOn })),
    skipIgnore: vi.fn(),
  };
});
vi.mock('./worktreeLaunch', async (original) => ({
  ...(await original<typeof import('./worktreeLaunch')>()),
  useCanStartInWorktree: vi.fn(() => true),
  useIsStartingWorktree: vi.fn(() => false),
}));
vi.mock('../kit/messageBox', () => ({ focusMessageBox: vi.fn() }));
vi.mock('../chatActions', () => ({
  refreshContext: vi.fn(),
  refreshUsage: vi.fn(),
}));
vi.mock('../modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));
vi.mock('../ultracodeControl', () => ({ switchUltracode: vi.fn() }));

const TAB = 'tab';
const FOLDER = '/Users/me/Developer/app';
const READY: RepoInfo = {
  state: 'ready',
  root: FOLDER,
  branch: 'feature/login-timeout',
  head: '6ab2677',
  defaultBranch: 'main',
  isIgnored: true,
};
const HINT = '在獨立的 worktree 裡進行這段對話，不動到主要資料夾的檔案';

function terminalTab(change: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: TAB,
    slot: 1,
    kind: 'claude',
    cwd: FOLDER,
    chat: true,
    title: 'app',
    phase: 'ready',
    exitCode: null,
    endedByStop: false,
    error: null,
    ...change,
  };
}

function listed(name: string): WorktreeRow {
  return {
    path: `${FOLDER}/.claude/worktrees/${name}`,
    name,
    branch: `worktree-${name}`,
    changes: null,
    ahead: null,
    lastActiveAt: null,
    session: null,
    isBusy: false,
    isLocked: false,
  };
}

const seed = (patch: Partial<TabWorktrees>) =>
  act(() => useWorktreeStore.getState().update(TAB, (worktrees) => ({ ...worktrees, ...patch })));

/** The note over the message box and the row under it, as the Composer lays them out. */
function Row() {
  const [panel, setPanel] = useState<FooterPanel>(null);
  return (
    <>
      <WorktreeNote tabId={TAB} />
      <PromptFooter tabId={TAB} panel={panel} onPanelChange={setPanel} readDraft={() => null} />
    </>
  );
}

/** Renders the row and waits for it: the providers draw their first page a moment later. */
async function row() {
  const rendered = renderWithProviders(<Row />);
  await screen.findByRole('button', { name: /手動核准/ });
  return rendered;
}

// Hidden: an open popover keeps the rest of the page from screen readers.
const checkbox = () => screen.getByRole('checkbox', { name: 'Worktree', hidden: true });
/** What the pointer is told on hovering the checkbox; its own input says nothing. */
const pointerHint = () =>
  checkbox().closest('[title]:not([title=""])')?.getAttribute('title') ?? null;
const settingsButton = () => screen.queryByRole('button', { name: 'Worktree 設定' });
const settings = () => screen.findByRole('dialog', { name: 'Worktree 設定' });
const nameField = () => screen.getByRole('textbox', { name: 'Worktree 名稱' });

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(useCanStartInWorktree).mockReturnValue(true);
  vi.mocked(useIsStartingWorktree).mockReturnValue(false);
  useTerminalStore.setState({ tabs: { [TAB]: terminalTab() } });
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat' } } });
  useWorktreePrefs.setState({ folders: {}, askedRoots: [] });
});

afterEach(() => {
  toastQueue.clear();
  useWorktreeStore.getState().remove(TAB);
  useTerminalStore.setState({ tabs: {} });
  useChatStore.setState({ chats: {} });
});

describe('the Worktree checkbox', () => {
  it('turns on where the folder is a repository, and opens its settings on the name', async () => {
    seed({ repo: READY, repoState: 'ready' });
    const { user } = await row();
    expect(checkbox()).not.toBeChecked();
    expect(checkbox()).not.toHaveAttribute('aria-readonly');
    expect(settingsButton()).toBeNull();

    await user.click(checkbox());
    expect(setWorktreeSwitch).toHaveBeenCalledWith(TAB, true);
    expect(checkbox()).toBeChecked();
    // The name is what comes next.
    await settings();
    await waitFor(() => expect(nameField()).toHaveFocus());
  });

  it.each([
    ['not_repository', '這個資料夾不是 git 儲存庫'],
    ['no_commits', '這個儲存庫還沒有任何 commit'],
    ['no_git', '這個帳號的沙箱沒有安裝 git'],
  ] as const)('reads off and says why when the folder is %s', async (state, reason) => {
    // Remembered on: unavailable, it still reads off.
    seed({ repo: { ...READY, state, root: null }, repoState: 'ready', isOn: true });
    const { user } = await row();
    expect(checkbox()).toHaveAttribute('aria-readonly', 'true');
    expect(checkbox()).not.toBeChecked();
    expect(checkbox()).toHaveAccessibleDescription(reason);
    expect(pointerHint()).toBe(reason);
    expect(settingsButton()).toBeNull();

    await user.click(checkbox());
    expect(setWorktreeSwitch).not.toHaveBeenCalled();
    expect(checkbox()).not.toBeChecked();
  });

  it('says over the box that git could not be read, and asks again on request', async () => {
    seed({ repo: null, repoState: 'failed', isOn: true });
    const { user } = await row();
    expect(checkbox()).toHaveAttribute('aria-readonly', 'true');
    expect(checkbox()).not.toBeChecked();
    expect(checkbox()).toHaveAccessibleDescription('讀不到這個資料夾的 git 資訊');

    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(refreshRepo).toHaveBeenCalledWith(TAB);
    expect(focusMessageBox).toHaveBeenCalledWith(TAB);
  });

  it('shows what is remembered, with nothing to explain, while git has yet to answer', async () => {
    seed({ repo: null, repoState: 'loading', isOn: true });
    await row();
    expect(checkbox()).toHaveAttribute('aria-readonly', 'true');
    expect(checkbox()).toBeChecked();
    expect(checkbox()).not.toHaveAccessibleDescription();
    expect(screen.queryByText(/git/)).toBeNull();
  });

  it('says quietly that git is still being read when it takes a while', async () => {
    seed({ repo: null, repoState: 'loading', isOn: true });
    await row();
    expect(screen.queryByRole('status')).toBeNull();
    const note = await screen.findByRole('status', {}, { timeout: 3000 });
    expect(note).toHaveTextContent('正在讀取這個資料夾的 git 資訊…');
    expect(pointerHint()).toBe('正在讀取這個資料夾的 git 資訊…');
    // Git answered: the note gives way to the checkbox.
    seed({ repo: READY, repoState: 'ready' });
    await waitFor(() => expect(screen.queryByRole('status')).toBeNull());
    expect(checkbox()).not.toHaveAttribute('aria-readonly');
  });

  it('starts as it was last left for the folder, its settings closed', async () => {
    useWorktreePrefs.getState().rememberSwitch(FOLDER, true);
    act(() => useWorktreeStore.getState().begin(TAB, FOLDER));
    seed({ repo: READY, repoState: 'ready' });
    await row();
    expect(checkbox()).toBeChecked();
    expect(settingsButton()).toBeInTheDocument();
    // Opening the page opens nothing: only the person's own check does.
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('explains itself to the pointer and to the keyboard', async () => {
    seed({ repo: READY, repoState: 'ready' });
    const { user } = await row();
    expect(pointerHint()).toBe(HINT);
    await user.tab();
    act(() => checkbox().focus());
    expect(await screen.findByRole('tooltip')).toHaveTextContent(HINT);
  });

  it('turned off, takes its settings away', async () => {
    seed({ repo: READY, repoState: 'ready', isOn: true });
    const { user } = await row();
    expect(settingsButton()).toBeInTheDocument();
    await user.click(checkbox());
    expect(setWorktreeSwitch).toHaveBeenCalledWith(TAB, false);
    expect(settingsButton()).toBeNull();
  });
});

describe('the worktree settings', () => {
  beforeEach(() => seed({ repo: READY, repoState: 'ready', isOn: true }));

  async function opened() {
    const rendered = await row();
    const button = settingsButton();
    if (!button) throw new Error('no settings button');
    await rendered.user.click(button);
    return { ...rendered, dialog: await settings() };
  }

  it('previews the branch, and says when the name is a worktree already there', async () => {
    seed({ rows: [listed('fix-login')] });
    const { user } = await opened();
    const field = nameField();
    expect(field).toHaveAttribute('placeholder', '留空就自動命名');
    expect(screen.getByText('分支會叫 worktree- 加上自動取的名稱')).toBeInTheDocument();

    await user.type(field, ' try-cache ');
    expect(screen.getByText('分支會叫 worktree-try-cache')).toBeInTheDocument();

    await user.clear(field);
    await user.type(field, 'fix-login');
    expect(screen.getByText('已經有這個 worktree，會直接開啟它')).toBeInTheDocument();
    expect(field).not.toHaveAttribute('aria-invalid');
  });

  it.each([
    ['my feature', '只能用英文字母、數字、「.」、「_」與「-」，以字母或數字開頭，最多 64 個字元'],
    ['a'.repeat(65), '只能用英文字母、數字、「.」、「_」與「-」，以字母或數字開頭，最多 64 個字元'],
    ['fix..login', '不能有連續的「.」，也不能以「.」或「.lock」結尾'],
    ['fix.lock', '不能有連續的「.」，也不能以「.」或「.lock」結尾'],
  ])('tells what is wrong with "%s" once the field is left', async (typed, problem) => {
    const { user } = await opened();
    const field = nameField();
    await user.type(field, typed);
    // Not while it is still being typed.
    expect(screen.queryByText(problem)).toBeNull();
    expect(field).not.toHaveAttribute('aria-invalid');

    await user.tab();
    const error = screen.getByText(problem);
    expect(error).toHaveAttribute('data-tone', 'danger');
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(field.getAttribute('aria-describedby')?.split(' ')).toContain(error.id);
    // In the preview's place, not beside it.
    expect(screen.queryByText(/分支會叫/)).toBeNull();

    // Closed, the row still shows that something is wrong.
    await user.click(document.body);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(settingsButton()).toHaveAttribute('data-invalid', 'true');
  });

  it('opens on the name and says what is wrong when a send was refused', async () => {
    await row();
    seed({ name: '-nope' });
    expect(screen.queryByRole('dialog')).toBeNull();

    seed({ nameFocus: 1 });
    await settings();
    await waitFor(() => expect(nameField()).toHaveFocus());
    expect(screen.getByText(/只能用英文字母/)).toBeInTheDocument();
    expect(nameField()).toHaveAttribute('aria-invalid', 'true');
  });

  it('closes on Enter and hands the keyboard to the message box, but not while composing', async () => {
    const { user } = await opened();
    const field = nameField();
    await waitFor(() => expect(field).toHaveFocus());
    // The Enter that confirms a Chinese candidate stays in the field.
    fireEvent.keyDown(field, { key: 'Enter', isComposing: true });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(focusMessageBox).toHaveBeenCalledWith(TAB));
  });

  it('offers where to start from, with the branches it means', async () => {
    const { user, dialog } = await opened();
    await user.click(within(dialog).getByRole('button', { name: '從 main 開始' }));
    const menu = await screen.findByRole('menu');
    expect(menu).toHaveAttribute('aria-label', '起點');
    const fresh = within(menu).getByRole('menuitemradio', { name: /從 main 開始/ });
    expect(fresh).toHaveAttribute('aria-checked', 'true');
    expect(fresh).toHaveTextContent('遠端的預設分支，Claude Code 的預設');
    const head = within(menu).getByRole('menuitemradio', { name: /從目前的分支開始/ });
    expect(head).toHaveTextContent('feature/login-timeout，包含還沒推送的 commit');

    await user.click(head);
    expect(setWorktreeBase).toHaveBeenCalledWith(TAB, 'head');
    expect(
      await within(dialog).findByRole('button', { name: '從目前的分支開始' }),
    ).toBeInTheDocument();
  });

  it('calls that nobody’s default where it is this app that makes the worktree', async () => {
    const { user, dialog } = await opened();
    act(() => useTerminalStore.setState({ tabs: { [TAB]: terminalTab({ provider: 'codex' }) } }));
    await user.click(within(dialog).getByRole('button', { name: '從 main 開始' }));
    const menu = await screen.findByRole('menu');
    const fresh = within(menu).getByRole('menuitemradio', { name: /從 main 開始/ });
    expect(fresh).toHaveTextContent('遠端的預設分支');
    expect(menu).not.toHaveTextContent('Claude Code');
  });

  it('names the default start in general terms when the repository has no remote', async () => {
    seed({ repo: { ...READY, defaultBranch: null, branch: null } });
    const { user, dialog } = await opened();
    await user.click(within(dialog).getByRole('button', { name: '從預設起點開始' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).getByRole('menuitemradio', { name: /從預設起點開始/ })).toHaveTextContent(
      '遠端的預設分支；沒有遠端時是目前的分支',
    );
    expect(within(menu).getByRole('menuitemradio', { name: /從目前的分支開始/ })).toHaveTextContent(
      '6ab2677，包含還沒推送的 commit',
    );
  });

  it('reminds once that worktrees are not ignored, takes either answer, and keeps the name in reach', async () => {
    seed({ repo: { ...READY, isIgnored: false } });
    const { user, dialog } = await opened();
    expect(within(dialog).getByText(/還沒有被 git 忽略/)).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '加入忽略清單' }));
    expect(addToIgnore).toHaveBeenCalledWith(TAB);
    expect(
      await screen.findByText('已把「.claude/worktrees/」加入 .git/info/exclude'),
    ).toBeInTheDocument();
    expect(nameField()).toHaveFocus();

    vi.mocked(addToIgnore).mockResolvedValueOnce(false);
    await user.click(within(dialog).getByRole('button', { name: '加入忽略清單' }));
    expect(await screen.findByText('無法寫入 .git/info/exclude')).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '不用了' }));
    expect(skipIgnore).toHaveBeenCalledWith(TAB);
  });

  it('keeps the reminder to itself where the worktrees are ignored', async () => {
    const { dialog } = await opened();
    expect(within(dialog).queryByText(/還沒有被 git 忽略/)).toBeNull();
  });

  it('is one of the row’s panels: opening another closes it', async () => {
    pretendPlatform('mac');
    await opened();
    fireEvent.keyDown(document.activeElement ?? document.body, pressChord('⇧⌘M'));
    expect(await screen.findByRole('menu')).toHaveAttribute('aria-label', '權限模式');
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Worktree 設定', hidden: true })).toBeNull(),
    );
  });
});

describe('the note over the message box', () => {
  it('tells why the worktree was not made, until dismissed', async () => {
    seed({
      repo: READY,
      repoState: 'ready',
      isOn: true,
      name: 'fix-login',
      launchError: { reason: 'fatal: invalid reference: origin/main' },
    });
    const { user } = await row();
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('無法建立 worktree：fatal: invalid reference: origin/main');
    expect(checkbox()).toBeChecked();

    await user.click(within(alert).getByRole('button', { name: '關閉這則說明' }));
    expect(dismissLaunchError).toHaveBeenCalledWith(TAB);
    expect(focusMessageBox).toHaveBeenCalledWith(TAB);
  });

  it('says so when Claude Code gave no reason', async () => {
    seed({ repo: READY, repoState: 'ready', isOn: true, launchError: { reason: '' } });
    await row();
    expect(screen.getByRole('alert')).toHaveTextContent(
      '無法建立 worktree，Claude Code 沒有說明原因。',
    );
  });

  it('tells what kept this app from making it, and the way on', async () => {
    const error = apiError('worktree_failed', 'hidden', { reason: 'taken' });
    seed({ repo: READY, repoState: 'ready', isOn: true, launchError: { error } });
    await row();
    expect(screen.getByRole('alert')).toHaveTextContent(
      '沒能在 worktree 裡開始。已經有這個名稱的資料夾，或者另一段對話正在建立它。請換一個名稱，或者稍後再試。',
    );
  });

  it('says nothing while all is well', async () => {
    seed({ repo: READY, repoState: 'ready', isOn: true });
    await row();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByRole('button', { name: '再試一次' })).toBeNull();
  });
});

describe('a tab that can no longer start in a worktree', () => {
  beforeEach(() => {
    vi.mocked(useCanStartInWorktree).mockReturnValue(false);
    seed({ repo: READY, repoState: 'ready', isOn: true });
  });

  it('has no checkbox and no settings', async () => {
    await row();
    expect(screen.queryByRole('checkbox')).toBeNull();
    expect(settingsButton()).toBeNull();
  });

  it('names the worktree the conversation runs in, with its panel', async () => {
    useChatStore.setState({
      chats: {
        [TAB]: {
          ...INITIAL_CHAT,
          phase: 'active',
          worktree: {
            path: `${FOLDER}/.claude/worktrees/fix-login`,
            name: 'fix-login',
            branch: 'worktree-fix-login',
            isManaged: true,
            changes: 0,
            insertions: 0,
            deletions: 0,
            ahead: 0,
          },
        },
      },
    });
    const { user } = await row();
    await user.click(screen.getByRole('button', { name: 'Worktree fix-login' }));
    expect(await screen.findByRole('dialog', { name: 'Worktree fix-login' })).toHaveTextContent(
      'worktree-fix-login',
    );
  });

  it('names the worktree it was launched in before the session says so', async () => {
    const launch: WorktreeLaunch = {
      name: 'fix-login',
      base: 'fresh',
      setsBase: false,
      isExisting: false,
    };
    useTerminalStore.setState({ tabs: { [TAB]: terminalTab({ worktree: launch }) } });
    await row();
    expect(screen.getByText('這段對話在 worktree fix-login 裡')).toBeInTheDocument();
  });

  it('says the worktree is being made while its draft is on the way', async () => {
    vi.mocked(useIsStartingWorktree).mockReturnValue(true);
    await row();
    expect(screen.getByRole('status')).toHaveTextContent('正在建立 worktree…');
  });
});
