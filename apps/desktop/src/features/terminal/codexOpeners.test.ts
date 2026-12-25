// Whatever goes on from a conversation goes on with the same agent: the daemon keeps a conversation
// with Codex for Codex, and one taken up as Claude's would be refused.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { startFresh } from '@/features/claudeChat/accountSwitch/freshStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { useDraftStore } from '@/features/claudeChat/draft/draftStore';
import { moveToFolder } from '@/features/claudeChat/folder/folderMove';
import { continueSession } from '@/features/claudeChat/history/historyActions';
import { namedInList } from '@/features/claudeChat/provider';
import { startAnew } from '@/features/claudeChat/recovery/startAnew';
import { openWorktreeChat, resumeWorktree } from '@/features/claudeChat/worktree/worktreeActions';
import { launchInWorktree } from '@/features/claudeChat/worktree/worktreeLaunch';
import type { WorktreeRow } from '@/features/claudeChat/worktree/worktreeModel';
import { type OpenTools, openMany, stopOpening } from '@/features/sidebar/projectBulk/openRun';
import { rowProvider, rowSaid } from '@/features/sidebar/rowProvider';
import type { IndexedConversation, Provider } from '@/ipc/types';
import { forgetAllClosed, useClosedConversations } from './closedConversations';
import { duplicateConversation, resumeConversation } from './conversationActions';
import { closeTabByPerson, openTerminalTab } from './tabActions';
import { type TerminalTab, useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({
  disposeTerminal: vi.fn(),
  readTerminalTail: () => '',
  terminalSizeOf: () => null,
}));

const FOLDER = '/work/app';
const OTHER = '22222222-2222-4333-8444-555555555555';
const store = () => useTerminalStore.getState();

const ROW: WorktreeRow = {
  path: `${FOLDER}/.claude/worktrees/login`,
  name: 'login',
  branch: 'worktree-login',
  changes: 0,
  ahead: 0,
  lastActiveAt: null,
  session: OTHER,
  isBusy: false,
  isLocked: false,
};
const LAUNCH = { name: 'login', base: 'fresh', setsBase: false, isExisting: false } as const;
const DRAFT = { text: 'go on', images: [], files: [] };

/** A tab whose conversation ended, or runs, with `provider`. */
function openChat(provider: Provider | undefined, options: { isBlank?: boolean } = {}): string {
  const id = store().openTab(1, 'claude', FOLDER, {
    chat: true,
    ...(options.isBlank ? {} : { resume: OTHER }),
    ...(provider ? { provider } : {}),
  });
  store().updateTab(id, { phase: 'ready' });
  showChat(id, options.isBlank ? { sessionId: null } : {});
  return id;
}

afterEach(() => {
  store().closeAll();
  forgetAllClosed();
  useChatStore.setState({ chats: {}, viewers: {} });
  useDraftStore.setState({ drafts: {} });
});

const ANOTHER = '44444444-2222-4333-8444-555555555555';
const session = { id: ANOTHER, title: 'Title', prompt: 'First', updatedAt: 1 };

describe('a tab that goes on from another', () => {
  it.each<[string, (tab: string) => unknown, { isBlank?: boolean }?]>([
    ['takes its conversation up again', (tab) => resumeConversation(tab, OTHER)],
    ['takes up a copy of it', (tab) => duplicateConversation(tab, OTHER)],
    ['takes up another of its folder', (tab) => continueSession(tab, session)],
    ['starts afresh beside it', (tab) => startFresh(tab, 'what we did')],
    ['starts anew in its place', (tab) => startAnew(tab)],
    ['is in another folder', (tab) => moveToFolder(tab, '/work/other', null), { isBlank: true }],
    ['is in a worktree', (tab) => openWorktreeChat(tab, ROW)],
    ['starts a worktree', (tab) => launchInWorktree(tab, LAUNCH, DRAFT), { isBlank: true }],
  ])('is with the same agent when it %s', (_how, goOn, options) => {
    for (const provider of ['codex', undefined] as const) {
      const from = openChat(provider, options);
      const before = new Set(Object.keys(store().tabs));
      goOn(from);
      const opened = Object.values(store().tabs).filter(({ id }) => !before.has(id));
      expect(opened).toHaveLength(1);
      expect(opened[0]?.provider).toBe(provider);
      store().closeAll();
    }
  });

  it('is with the agent of the conversation it takes up in a worktree', () => {
    for (const provider of ['codex', undefined] as const) {
      for (const from of ['codex', undefined] as const) {
        const tab = openChat(from);
        resumeWorktree(tab, { ...ROW, session: ANOTHER, ...(provider ? { provider } : {}) });
        const [opened] = Object.values(store().tabs).filter(({ id }) => id !== tab);
        expect(opened).toMatchObject({ resume: ANOTHER });
        expect(opened?.provider).toBe(provider);
        store().closeAll();
      }
    }
  });

  it('is with the agent it is opened with, and a shell with none', () => {
    const tab = (id: string) => store().tabs[id] as TerminalTab;
    expect(tab(openTerminalTab(1, 'claude', FOLDER, { provider: 'codex' })).provider).toBe('codex');
    expect(tab(openTerminalTab(1, 'claude', FOLDER))).not.toHaveProperty('provider');
    const shell = tab(openTerminalTab(1, 'shell', FOLDER, { provider: 'codex' }));
    expect(shell).not.toHaveProperty('provider');
  });
});

describe('whose agent a row of the list is with', () => {
  const indexed = (provider?: Provider) =>
    ({ session: OTHER, ...(provider ? { provider } : {}) }) as IndexedConversation;

  it('is what its tab or the list says, Claude where neither names another', () => {
    const id = openChat('codex');
    expect(rowProvider({ tab: store().tabs[id] ?? null, indexed: null })).toBe('codex');
    expect(rowProvider({ tab: null, indexed: indexed('codex') })).toBe('codex');
    expect(rowProvider({ tab: null, indexed: indexed() })).toBe('claude');
    expect(rowProvider({ tab: null, indexed: null })).toBe('claude');
  });

  it('goes unsaid in the list for one this version does not know', () => {
    const row = { tab: null, indexed: indexed('unknown' as Provider) };
    expect(namedInList({ hasCodex: true }, rowSaid(row))).toBeNull();
    expect(rowProvider(row)).toBe('claude');
  });

  it('is kept of one the person closes, to open it again before the list has it', () => {
    const id = openChat('codex');
    showChat(id, { sessionId: OTHER });
    closeTabByPerson(id);
    const [closed] = useClosedConversations.getState()[1] ?? [];
    expect(closed).toEqual({ session: OTHER, cwd: FOLDER, provider: 'codex' });
    expect(rowProvider({ tab: null, indexed: null, provider: closed?.provider })).toBe('codex');
  });
});

describe('opening a folder’s conversations at once', () => {
  it('opens each with its own agent', async () => {
    const tools: OpenTools = {
      shortOf: async () => null,
      accountState: () => 'running',
      isSettingUp: () => false,
      troubleWith: () => null,
      onAccountChange: () => () => {},
    };
    const item = { title: 'One', path: FOLDER, tabId: null, takesOver: false };
    const subject = { instance: 'work', slot: 1, project: FOLDER, name: 'app' };
    const items = [
      { ...item, session: OTHER, provider: 'codex' as const },
      { ...item, session: ANOTHER },
    ];
    void openMany(subject, items, tools);
    await expect.poll(() => store().order[1]?.length).toBe(2);
    const opened = (store().order[1] ?? []).map((id) => store().tabs[id]);
    expect(opened.map((tab) => [tab?.resume, tab?.provider])).toEqual([
      [OTHER, 'codex'],
      [ANOTHER, undefined],
    ]);
    stopOpening('work');
  });
});
