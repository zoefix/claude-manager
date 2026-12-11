import { screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { enableVoice, type FakeVoice, fakeVoice, resetVoice } from '@/features/voice/voiceTestKit';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Composer } from './Composer';
import { actAsViewer, showChat } from './chatTestKit';
import { forgetDraft, readDraft, setDraftText } from './draft/draftStore';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));
vi.mock('./chatActions', () => ({
  stopTurn: vi.fn(),
  refreshUsage: vi.fn(),
  showChatPane: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
}));
vi.mock('./worktree/worktreeLaunch', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeLaunch')>()),
  worktreeToStart: vi.fn(async () => null),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

const TAB = 'voice-tab';
let voice: FakeVoice;

async function mount(isEnabled: boolean) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (isEnabled) await enableVoice(connection);
  const view = renderWithProviders(<Composer tabId={TAB} />, { connection });
  await screen.findByRole('textbox');
  return view;
}

describe('Composer voice input', () => {
  beforeEach(() => {
    actAsViewer();
    showChat(TAB, { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' });
    forgetDraft(TAB);
    voice = fakeVoice();
  });

  afterEach(() => {
    resetVoice();
    forgetDraft(TAB);
  });

  it('has no microphone while voice input is off', async () => {
    await mount(false);
    await screen.findByRole('button', { name: '傳送' });
    expect(screen.queryByRole('button', { name: '語音輸入' })).toBeNull();
  });

  it('puts the microphone between the text and Send', async () => {
    await mount(true);
    const mic = await screen.findByRole('button', { name: '語音輸入' });
    const field = screen.getByRole('textbox');
    const send = screen.getByRole('button', { name: '傳送' });
    expect(field.compareDocumentPosition(mic) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(mic.compareDocumentPosition(send) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('fills the tab’s draft at the caret without sending it', async () => {
    setDraftText(TAB, 'Context: the login page');
    const { user } = await mount(true);
    await user.click(await screen.findByRole('button', { name: '語音輸入' }));
    expect(voice.bridge.toggle).toHaveBeenCalledWith(TAB);
    voice.state({ session: 's', phase: 'recording', target: 'composer', tab: TAB });
    voice.insert({ session: 's', text: 'Goal\n- fix the redirect', tab: TAB });
    await waitFor(() =>
      expect(readDraft(TAB).text).toBe('Context: the login page\nGoal\n- fix the redirect'),
    );
    const field = screen.getByRole<HTMLTextAreaElement>('textbox');
    await waitFor(() => expect(field.selectionStart).toBe(field.value.length));
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });
});
