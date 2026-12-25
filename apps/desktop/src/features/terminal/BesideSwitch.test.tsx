import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { BesideSwitch } from './BesideSwitch';
import { goOnInTerminal } from './besideChat';
import { useTerminalStore } from './terminalStore';

const visibility = vi.hoisted(() => ({ isShown: true }));
vi.mock('@/features/claudeChat/kit/isShown', () => ({ isShown: () => visibility.isShown }));

const APP = '/Users/me/app';
const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const store = () => useTerminalStore.getState();
const shown = () => store().active[1];

function openChat(provider: Provider, chat: Partial<ChatState> = {}): string {
  const id = store().openTab(1, 'claude', APP, { chat: true, provider });
  store().updateTab(id, { phase: 'ready' });
  showChat(id, {
    sessionId: SESSION,
    items: [{ kind: 'user', id: 'said', text: 'hello', images: [] }],
    ...chat,
  });
  return id;
}

/** The switch of whichever tab is on screen, as in the card's bar. */
function Bar() {
  const tab = useTerminalStore((state) => state.tabs[state.active[1] ?? '']);
  return tab ? <BesideSwitch tab={tab} /> : null;
}

const toTerminal = () => screen.queryByRole('button', { name: '在終端機繼續' });
const toChat = () => screen.queryByRole('button', { name: '回到對話' });
/** Ctrl+` as the window hears it; false once a switch took it. */
const flip = () => fireEvent.keyDown(window, { code: 'Backquote', key: '`', ctrlKey: true });

beforeEach(() => {
  visibility.isShown = true;
});

afterEach(() => {
  store().closeAll();
  useChatStore.setState({ chats: {} });
});

describe('beside a chat whose agent has no terminal view', () => {
  it('goes to a terminal and back, by click and by Ctrl+`', async () => {
    const chat = openChat('codex');
    const { user, unmount } = renderWithProviders(<Bar />);
    await user.click(await screen.findByRole('button', { name: '在終端機繼續' }));
    const terminal = shown();
    expect(terminal).not.toBe(chat);
    expect(toTerminal()).toBeNull();
    await user.click(await screen.findByRole('button', { name: '回到對話' }));
    expect(shown()).toBe(chat);
    act(() => void expect(flip()).toBe(false));
    expect(shown()).toBe(terminal);
    act(() => void expect(flip()).toBe(false));
    expect(shown()).toBe(chat);
    unmount();
  });

  it('is not there until something was said', async () => {
    const chat = openChat('codex', { items: [], sessionId: null });
    const { unmount } = renderWithProviders(<Bar />);
    await act(async () => {});
    expect(toTerminal()).toBeNull();
    expect(flip()).toBe(true);
    act(() =>
      patchChat(chat, {
        sessionId: SESSION,
        items: [{ kind: 'user', id: 'said', text: 'hello', images: [] }],
      }),
    );
    expect(toTerminal()).not.toBeNull();
    unmount();
  });

  it('leaves the keys alone while it is out of sight', async () => {
    const chat = openChat('codex');
    const { unmount } = renderWithProviders(<Bar />);
    await screen.findByRole('button', { name: '在終端機繼續' });
    visibility.isShown = false;
    expect(flip()).toBe(true);
    expect(shown()).toBe(chat);
    unmount();
  });
});

describe('where nothing is beside', () => {
  it('is not there for a conversation that has its own terminal, nor for a shell', async () => {
    openChat('claude');
    const { unmount } = renderWithProviders(<Bar />);
    await act(async () => {});
    expect(toTerminal()).toBeNull();
    act(() => void store().openTab(1, 'shell', APP));
    expect(toTerminal()).toBeNull();
    expect(toChat()).toBeNull();
    expect(flip()).toBe(true);
    unmount();
  });
});

describe('the terminal of a conversation whose chat is closed', () => {
  it('still goes back to it', async () => {
    const chat = openChat('codex');
    goOnInTerminal(chat);
    const terminal = shown();
    store().closeTab(chat);
    const { user, unmount } = renderWithProviders(<Bar />);
    await user.click(await screen.findByRole('button', { name: '回到對話' }));
    const back = store().tabs[shown() ?? ''];
    expect(back).toMatchObject({ chat: true, provider: 'codex', resume: SESSION });
    expect(store().tabs[terminal ?? '']).toBeDefined();
    unmount();
  });
});
