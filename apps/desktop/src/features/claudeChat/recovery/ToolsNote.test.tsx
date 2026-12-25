// A conversation that opened without Claude Manager's tools says so over the box, and how to get
// them.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { patchChat, showChat } from '../chatTestKit';
import { ToolsNote } from './ToolsNote';

let tab = '';
let dispose: (() => void) | null = null;

function open(language?: 'en') {
  showChat(tab, { lacksTools: true });
  dispose = renderWithProviders(<ToolsNote tabId={tab} />, { language }).unmount;
}

beforeEach(() => {
  tab = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
});

afterEach(() => {
  dispose?.();
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

describe('a conversation without its tools', () => {
  it('says so, and how to get them, for as long as it has none', async () => {
    open();
    const note = await screen.findByRole('status');
    expect(note).toHaveTextContent('電腦太忙，這段對話沒接上 Claude Manager 的工具。');
    expect(note).toHaveTextContent('關掉這段對話再打開，就會接上。');
    act(() => patchChat(tab, { lacksTools: false }));
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('says it in the person’s language', async () => {
    open('en');
    const note = await screen.findByRole('status');
    expect(note).toHaveTextContent('without Claude Manager’s tools');
    expect(note).toHaveTextContent('close this conversation and open it again');
  });
});
