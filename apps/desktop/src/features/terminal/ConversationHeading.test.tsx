import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { SessionWorktree } from '@/features/claudeChat/worktree/worktreeModel';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { SessionKind } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ConversationHeading } from './ConversationHeading';
import { useTerminalStore } from './terminalStore';

const FOLDER = '/Users/me/Developer/app';

function Heading({ tabId }: { tabId: string }) {
  const tab = useTerminalStore((state) => state.tabs[tabId]);
  return tab ? <ConversationHeading id="heading" tab={tab} /> : null;
}

function show(
  options: {
    kind?: SessionKind;
    cwd?: string;
    title?: string | null;
    worktree?: SessionWorktree;
    connection?: MockConnection;
  } = {},
) {
  const { kind = 'claude', cwd = FOLDER, title = '修正登入錯誤', worktree, connection } = options;
  const tabId = useTerminalStore.getState().openTab(1, kind, cwd);
  if (kind === 'claude') {
    const chat = { ...INITIAL_CHAT, phase: 'active' as const, title, worktree: worktree ?? null };
    useChatStore.setState({ chats: { [tabId]: chat } });
  }
  return renderWithProviders(<Heading tabId={tabId} />, { connection });
}

/** Where the conversation works, beside its heading: the element with the folder's full path. */
function place(name: string): HTMLElement {
  const element = screen.getByText(name).closest<HTMLElement>('.place');
  expect(element).not.toBeNull();
  return element as HTMLElement;
}

afterEach(() => {
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
});

describe('the conversation’s heading', () => {
  it('names the conversation, then where it works, beside the heading rather than in it', async () => {
    const { unmount } = show();
    const heading = await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    const where = place('app');
    expect(heading).not.toContainElement(where);
    expect(where).toHaveAttribute('title', '~/Developer/app');
    expect(where.querySelector('svg.lucide-folder')).toHaveAttribute('aria-hidden', 'true');
    unmount();
  });

  it('puts the title and the place on one wrapping line, so the place can go whole', async () => {
    const { unmount } = show();
    const heading = await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    expect(heading).toHaveClass('title');
    const line = heading.parentElement;
    expect(line).toHaveClass('heading');
    // Its icon and name go together: the place is one item of the line, right after the title.
    const where = place('app');
    expect(heading.nextElementSibling).toBe(where);
    expect(where.parentElement).toBe(line);
    expect(screen.getByText('app')).toHaveClass('placeName');
    expect(where.children).toHaveLength(2);
    unmount();
  });

  it('shows a worktree’s name with a branch', async () => {
    const worktree = {
      path: `${FOLDER}/.claude/worktrees/fix-login`,
      name: 'fix-login',
      branch: 'worktree-fix-login',
      isManaged: true,
    } as SessionWorktree;
    const { unmount } = show({ worktree });
    await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    expect(place('fix-login').querySelector('svg.lucide-git-branch')).not.toBeNull();
    unmount();
  });

  it('says “This computer” with a laptop for a conversation that needs no project', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const folder = await connection.client.call('folder.workspace', {
      instance: sampleInstance('work').instance.id,
    });
    const { unmount } = show({ cwd: folder.path, connection });
    await screen.findByRole('heading', { level: 2, name: '修正登入錯誤' });
    expect((await screen.findByText('這臺電腦')).closest('.place')).not.toBeNull();
    expect(place('這臺電腦').querySelector('svg.lucide-laptop')).not.toBeNull();
    unmount();
  });

  it('is named by its folder until it has a title, with no place beside it', async () => {
    const { unmount } = show({ title: null });
    expect(await screen.findByRole('heading', { level: 2, name: 'app' })).toBeInTheDocument();
    expect(document.querySelector('.place')).toBeNull();
    unmount();
  });

  it('names a shell by its folder, saying it is a shell to a screen reader only', async () => {
    const { unmount } = show({ kind: 'shell' });
    const heading = await screen.findByRole('heading', { level: 2, name: 'Shell，app' });
    expect(heading).toHaveTextContent(/^Shell，app$/);
    expect(screen.getByText('Shell，')).toHaveClass('visually-hidden');
    expect(document.querySelector('.place')).toBeNull();
    unmount();
  });
});
