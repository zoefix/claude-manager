import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import type { OpenConversation } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { closePreview, continueSession, previewSession, tabHolding } from './historyActions';
import type { SessionPreview } from './historyStore';
import { PreviewBar, SessionPreviewView } from './SessionPreview';

vi.mock('./historyActions', () => ({
  closePreview: vi.fn(),
  continueSession: vi.fn(),
  previewSession: vi.fn(),
  tabHolding: vi.fn(() => null),
}));

const TAB = 'tab';
const SESSION = { id: 'id', title: 'A past talk', prompt: 'First', updatedAt: Date.now() };

function preview(change: Partial<SessionPreview> = {}): SessionPreview {
  return {
    session: SESSION,
    requestId: 'r',
    state: 'ready',
    items: [{ kind: 'user', id: 'u', text: 'hello there', images: [] }],
    isPartial: false,
    ...change,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(tabHolding).mockReturnValue(null);
});

describe('SessionPreviewView', () => {
  it('shows the conversation with no live announcements', async () => {
    renderWithProviders(<SessionPreviewView tabId={TAB} preview={preview()} />);
    expect(await screen.findByText('hello there')).toBeInTheDocument();
    expect(screen.getByRole('log')).toHaveAttribute('aria-live', 'off');
  });

  it('says when only part of it is shown', async () => {
    renderWithProviders(<SessionPreviewView tabId={TAB} preview={preview({ isPartial: true })} />);
    expect(await screen.findByText('這段對話很長，這裡只顯示最近的部分。')).toBeInTheDocument();
  });

  it('holds its place while loading', async () => {
    renderWithProviders(<SessionPreviewView tabId={TAB} preview={preview({ state: 'loading' })} />);
    expect(await screen.findByRole('status', { name: '正在讀取對話' })).toBeInTheDocument();
  });

  it('offers another try after a failure', async () => {
    renderWithProviders(<SessionPreviewView tabId={TAB} preview={preview({ state: 'failed' })} />);
    await userEvent.click(await screen.findByRole('button', { name: '再試一次' }));
    expect(previewSession).toHaveBeenCalledWith(TAB, SESSION);
  });

  it('offers none for one that its agent has no more, of which nothing was kept here', async () => {
    const lost = preview({ state: 'failed', items: [], isMissing: true });
    renderWithProviders(<SessionPreviewView tabId={TAB} preview={lost} />);
    expect(await screen.findByText('這台電腦上沒有留下這段對話的內容。')).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});

describe('PreviewBar', () => {
  it('resumes only when its button is pressed', async () => {
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />);
    await userEvent.click(await screen.findByRole('button', { name: '繼續這段對話' }));
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, {});
  });

  it('takes its focus on the bar, so a stray Enter starts nothing', async () => {
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />);
    expect(await screen.findByRole('region', { name: 'A past talk' })).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    expect(continueSession).not.toHaveBeenCalled();
  });

  it('continues with the shortcut, and goes back with Esc', async () => {
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />);
    await screen.findByRole('button', { name: '繼續這段對話' });
    fireEvent.keyDown(window, { key: 'Enter', metaKey: true });
    await waitFor(() => expect(continueSession).toHaveBeenCalledTimes(1));
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(closePreview).toHaveBeenCalledWith(TAB);
  });

  it('cannot continue before the session has been read', async () => {
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview({ state: 'loading' })} />);
    expect(await screen.findByRole('button', { name: '繼續這段對話' })).toBeDisabled();
    fireEvent.keyDown(window, { key: 'Enter', ctrlKey: true });
    expect(continueSession).not.toHaveBeenCalled();
  });

  it('points to the tab that already has it', async () => {
    vi.mocked(tabHolding).mockReturnValue('other');
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />);
    await userEvent.click(await screen.findByRole('button', { name: '前往開著它的分頁' }));
    expect(screen.queryByRole('button', { name: '繼續這段對話' })).not.toBeInTheDocument();
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, {});
  });

  it('says up to when it is, where that is what this computer kept of it', async () => {
    const kept = preview({ keptUntil: new Date(2026, 11, 20, 9, 30).toISOString() });
    renderWithProviders(<PreviewBar tabId={TAB} preview={kept} />);
    const note = await screen.findByRole('status');
    expect(note).toHaveTextContent(/^看到的是留在這台電腦上的內容，到 .*9:30.* 為止$/);
    expect(screen.getByRole('button', { name: '繼續這段對話' })).toBeEnabled();
  });

  it('has nothing more to say of any other', async () => {
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />);
    await screen.findByRole('region', { name: 'A past talk' });
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });
});

describe('the bar of one that its agent has no more', () => {
  it('says so, and offers no way to go on, nor a shortcut to it', async () => {
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview({ isMissing: true })} />);
    const note = await screen.findByRole('status');
    expect(note).toHaveTextContent('Claude 那邊已經沒有這段對話的紀錄');
    const buttons = screen.getAllByRole('button').map((button) => button.textContent);
    expect(buttons).toEqual(['返回']);
    fireEvent.keyDown(window, { key: 'Enter', metaKey: true });
    expect(continueSession).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(closePreview).toHaveBeenCalledWith(TAB);
  });

  it('leads to the tab that has it open all the same', async () => {
    vi.mocked(tabHolding).mockReturnValue('other');
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview({ isMissing: true })} />);
    await userEvent.click(await screen.findByRole('button', { name: '前往開著它的分頁' }));
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, {});
  });
});

/** A daemon that says the session is open at `places`, or can't say at all. */
function openAt(places: OpenConversation[] | Error) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  const spy = vi.spyOn(connection.client, 'call').mockImplementation(((method, params) => {
    if (method !== 'conversations.inUse') return call(method, params);
    return places instanceof Error ? Promise.reject(places) : Promise.resolve(places);
  }) as DaemonClient['call']);
  return { connection, spy };
}

describe('continuing a session open somewhere else', () => {
  it('asks first, and forks it into a new conversation', async () => {
    const { connection } = openAt([{ instance: ids.personal, busy: false }]);
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await userEvent.click(await screen.findByRole('button', { name: '繼續這段對話' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '這段對話正在 Personal 使用中',
    });
    expect(continueSession).not.toHaveBeenCalled();
    const fork = within(dialog).getByRole('button', { name: '分岔成新的對話' });
    expect(fork).toHaveFocus();
    await userEvent.click(fork);
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, { fork: true });
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
  });

  it('names the account’s 桌面版 when the conversation is open there', async () => {
    const { connection } = openAt([{ instance: ids.personal, busy: false, desktop: true }]);
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await userEvent.click(await screen.findByRole('button', { name: '繼續這段對話' }));
    expect(
      await screen.findByRole('alertdialog', { name: '這段對話正在 Personal 的桌面版使用中' }),
    ).toBeInTheDocument();
  });

  it('says when Claude is replying there, and takes it over when asked', async () => {
    pretendPlatform('mac');
    const { connection } = openAt([{ busy: true }]);
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await screen.findByRole('button', { name: '繼續這段對話' });
    fireEvent.keyDown(window, { key: 'Enter', metaKey: true });
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Claude 正在這台 Mac 上回覆這段對話',
    });
    await userEvent.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, { takesOver: true });
  });

  it('names this PC on Windows', async () => {
    pretendPlatform('windows');
    const { connection } = openAt([{ busy: false }]);
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await userEvent.click(await screen.findByRole('button', { name: '繼續這段對話' }));
    expect(
      await screen.findByRole('alertdialog', { name: '這段對話正在這台電腦上使用中' }),
    ).toBeInTheDocument();
  });

  it('starts nothing when the person cancels', async () => {
    const { connection } = openAt([{ instance: ids.personal, busy: false }]);
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await userEvent.click(await screen.findByRole('button', { name: '繼續這段對話' }));
    const dialog = await screen.findByRole('alertdialog');
    await userEvent.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(continueSession).not.toHaveBeenCalled();
  });

  it('asks first when the check fails, and then does what the person says', async () => {
    const { connection } = openAt(new Error('the daemon is gone'));
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await userEvent.click(await screen.findByRole('button', { name: '繼續這段對話' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '還不能確定這段對話有沒有開在別處',
    });
    expect(continueSession).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole('button', { name: '在這裡也繼續' }));
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, { takesOver: true });
  });

  it('asks nothing for a session one of this app’s tabs holds', async () => {
    vi.mocked(tabHolding).mockReturnValue('other');
    const { connection, spy } = openAt([{ busy: true }]);
    renderWithProviders(<PreviewBar tabId={TAB} preview={preview()} />, { connection });
    await userEvent.click(await screen.findByRole('button', { name: '前往開著它的分頁' }));
    expect(continueSession).toHaveBeenCalledWith(TAB, SESSION, {});
    expect(spy).not.toHaveBeenCalledWith('conversations.inUse', expect.anything());
  });
});
