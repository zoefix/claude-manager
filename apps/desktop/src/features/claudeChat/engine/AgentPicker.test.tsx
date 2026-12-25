// Choosing between an account's agents under a new conversation's box: there with two of them,
// open until the first message, and what is already in the box goes along.
import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { MockCodexCase, MockCodexSignInEnd } from '@/ipc/mock/codex/cases';
import type { InstanceId, Provider } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { addItems, patchChat, showChat } from '../chatTestKit';
import {
  addDraftFiles,
  addDraftImages,
  readDraft,
  setDraftText,
  useDraftStore,
} from '../draft/draftStore';
import { forgetFolderPrefs } from '../prefs/folderPrefs';
import { providerToStart } from '../prefs/startProvider';
import { AgentPicker } from './AgentPicker';

const SLOT = 2;
const FOLDER = '/work';
const BOTH = { id: ids.personal, hasCodex: true };
const PICTURE = {
  id: 'picture',
  ext: 'png',
  preview: 'blob:picture',
  file: new Blob(['x'], { type: 'image/png' }),
} as const;
const NOTES = { id: 'notes', name: 'notes.txt', file: new Blob(['x']) } as const;
const IN_WORKTREE = { name: 'fix', base: 'fresh', setsBase: false, isExisting: false } as const;

let tab = '';
let dispose: (() => void) | null = null;

function Picker() {
  const [isOpen, setOpen] = useState(false);
  return <AgentPicker tabId={tab} isOpen={isOpen} onOpenChange={setOpen} />;
}

/** A new conversation in account 2, whose Codex stands as `which`. */
function open(which: MockCodexCase, provider?: Provider, signInEnds: MockCodexSignInEnd = 'done') {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(SLOT, which);
  connection.scenarios.codex.signInEnds(signInEnds);
  tab = terminal().openTab(SLOT, 'claude', FOLDER, {
    chat: true,
    ...(provider ? { provider } : {}),
  });
  showChat(tab);
  const view = renderWithProviders(<Picker />, { connection });
  dispose = view.unmount;
  return view;
}

const terminal = () => useTerminalStore.getState();
const tabs = () => terminal().order[SLOT] ?? [];
const control = (name: string) => screen.findByRole('button', { name: `程式助手：${name}` });
const row = (name: string) => screen.findByRole('menuitemradio', { name });
const keptFor = (account: { id: InstanceId; hasCodex: boolean }) =>
  providerToStart(account, FOLDER);

beforeEach(() => {
  toastQueue.clear();
  URL.revokeObjectURL = vi.fn();
  terminal().openTab(SLOT, 'shell', '/before');
});

afterEach(() => {
  dispose?.();
  dispose = null;
  terminal().closeAll();
  useChatStore.setState({ chats: {}, viewers: {} });
  useDraftStore.setState({ drafts: {} });
  forgetFolderPrefs();
});

describe('whom a new conversation is with', () => {
  it('is not there to choose in an account with one', async () => {
    const { queryClient } = open('none');
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('is one of the two, with who is signed in to each', async () => {
    const { user } = open('signedIn');
    await user.click(await control('Claude'));
    expect(await screen.findByRole('menu')).toHaveAttribute('aria-label', '程式助手');
    expect(await row('Claude')).toBeChecked();
    expect(await row('Claude')).toHaveAccessibleDescription('hello@example.net');
    expect(await row('Codex')).not.toBeChecked();
    expect(await row('Codex')).toHaveAccessibleDescription('dev@example.org');
  });

  it('goes on with the other in the same place, with what is in the box', async () => {
    const { user } = open('signedIn');
    const after = terminal().openTab(SLOT, 'shell', '/after');
    act(() => {
      terminal().activateTab(SLOT, tab);
      setDraftText(tab, 'Look into this');
      addDraftFiles(tab, [NOTES]);
    });
    await user.click(await control('Claude'));
    await user.click(await row('Codex'));
    expect(tabs()).toHaveLength(3);
    const opened = tabs()[1] ?? '';
    expect(opened).not.toBe(tab);
    expect(terminal().tabs[opened]).toMatchObject({
      kind: 'claude',
      chat: true,
      cwd: FOLDER,
      provider: 'codex',
    });
    expect(tabs()[2]).toBe(after);
    expect(terminal().active[SLOT]).toBe(opened);
    expect(readDraft(opened)).toMatchObject({ text: 'Look into this', files: [NOTES] });
    expect(readDraft(tab).text).toBe('');
  });

  it.each([
    { from: 'Claude', to: 'Codex', provider: undefined },
    { from: 'Codex', to: 'Claude', provider: 'codex' },
  ] as const)('takes the photos in the box along, from $from to $to', async (which) => {
    const { user } = open('signedIn', which.provider);
    act(() => {
      setDraftText(tab, 'Look into this');
      addDraftImages(tab, [PICTURE]);
    });
    await user.click(await control(which.from));
    await user.click(await row(which.to));
    const opened = terminal().active[SLOT] ?? '';
    expect(opened).not.toBe(tab);
    expect(readDraft(opened)).toMatchObject({ text: 'Look into this', images: [PICTURE] });
    expect(toastQueue.visibleToasts).toEqual([]);
  });

  it('is what the folder’s next conversation starts with, until the person goes back', async () => {
    const { user } = open('signedIn');
    expect(keptFor(BOTH)).toBe('claude');
    await user.click(await control('Claude'));
    await user.click(await row('Codex'));
    expect(keptFor(BOTH)).toBe('codex');
    expect(keptFor({ ...BOTH, id: ids.work })).toBe('claude');
    // Taken out of the account, it is no longer one to start with.
    expect(keptFor({ ...BOTH, hasCodex: false })).toBe('claude');
    dispose?.();

    const again = open('signedIn', 'codex');
    await again.user.click(await control('Codex'));
    await again.user.click(await row('Claude'));
    expect(keptFor(BOTH)).toBe('claude');
    expect(terminal().tabs[tab]).toBeUndefined();
    const opened = terminal().active[SLOT] ?? '';
    expect(terminal().tabs[opened]).toMatchObject({ kind: 'claude', cwd: FOLDER });
    expect(terminal().tabs[opened]).not.toHaveProperty('provider');
  });

  it('stays as it is when the same one is pressed again', async () => {
    const { user } = open('signedIn');
    const before = tabs();
    await user.click(await control('Claude'));
    await user.click(await row('Claude'));
    expect(tabs()).toEqual(before);
  });
});

describe('once the conversation started', () => {
  const said = () => screen.findByRole('img', { name: '程式助手：Claude' });

  it('is only said, with how to talk to the other', async () => {
    const { user } = open('signedIn');
    await control('Claude');
    act(() => addItems(tab, { kind: 'user', id: 'user-1', text: 'hello', images: [] }));
    const label = await said();
    expect(screen.queryByRole('button')).toBeNull();
    await user.tab();
    expect(label).toHaveFocus();
    await waitFor(() =>
      expect(label).toHaveAccessibleDescription(
        'Claude這段對話會一直用 Claude。要用 Codex，請新增對話。',
      ),
    );
  });

  /** Tabs that open as part of something already: what sets them apart is there from the start. */
  const become = (patch: Partial<TerminalTab>) =>
    useTerminalStore.setState((state) => ({
      tabs: { ...state.tabs, [tab]: { ...(state.tabs[tab] as TerminalTab), ...patch } },
    }));

  it.each<[string, () => void]>([
    ['takes one up', () => become({ resume: 'session' })],
    ['was opened by another', () => become({ parent: 'session' })],
    ['starts in a worktree', () => become({ worktree: IN_WORKTREE })],
    ['is at work', () => patchChat(tab, { isRunning: true })],
  ])('is only said in a tab that %s', async (_what, change) => {
    open('signedIn');
    await control('Claude');
    act(change);
    expect(await said()).toBeVisible();
    expect(screen.queryByRole('button')).toBeNull();
  });
});

describe('an agent that is not ready', () => {
  it('has the person sign in first, and goes on with it after', async () => {
    const { user } = open('signedOut');
    act(() => setDraftText(tab, 'Look into this'));
    await user.click(await control('Claude'));
    expect(await row('Codex')).toHaveAccessibleDescription('尚未登入');
    await user.click(await row('Codex'));
    expect(terminal().tabs[tab]).toBeDefined();
    const sheet = await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' });
    expect(await within(sheet).findByText('登入好了')).toBeVisible();
    await waitFor(() => expect(terminal().tabs[tab]).toBeUndefined(), { timeout: 3000 });
    const opened = terminal().active[SLOT] ?? '';
    expect(terminal().tabs[opened]?.provider).toBe('codex');
    expect(readDraft(opened).text).toBe('Look into this');
  });

  it('stays with the one it has when nobody signs in', async () => {
    const { user } = open('ended', undefined, 'waits');
    await user.click(await control('Claude'));
    expect(await row('Codex')).toHaveAccessibleDescription('需要重新登入');
    await user.click(await row('Codex'));
    const sheet = await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' });
    await user.click(await within(sheet).findByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(terminal().tabs[tab]).toBeDefined();
    expect(keptFor(BOTH)).toBe('claude');
  });

  it.each([
    ['waiting', '正在準備安裝', 'off'],
    ['installing', '正在安裝', 'off'],
    ['installFailed', 'Codex 沒有裝好', 'warn'],
    ['settingsBroken', 'Codex 沒有啟動成功', 'warn'],
    ['serverFailed', 'Codex 沒有啟動成功', 'warn'],
  ] as const)(
    'goes to the settings, which say more, and keeps the words here: %s',
    async (which, words, tone) => {
      const { user } = open(which);
      act(() => setDraftText(tab, 'Look into this'));
      const before = tabs();
      await user.click(await control('Claude'));
      const codex = await row('Codex');
      expect(codex).toHaveAccessibleDescription(words);
      expect(codex.querySelector('[data-tone]')).toHaveAttribute('data-tone', tone);
      await user.click(codex);
      expect(await screen.findByRole('dialog', { name: /Personal/ })).toBeVisible();
      expect(tabs()).toEqual(before);
      expect(readDraft(tab).text).toBe('Look into this');
      expect(keptFor(BOTH)).toBe('claude');
    },
  );
});
