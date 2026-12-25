import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { renderWithProviders } from '@/test/renderWithProviders';
import { showChat } from './chatTestKit';
import { FixedControls } from './FixedControls';
import { PromptFooter } from './PromptFooter';

vi.mock('./chatActions', () => ({
  refreshContext: vi.fn(),
  refreshUsage: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));
vi.mock('./ultracodeControl', () => ({ switchUltracode: vi.fn() }));

const TAB = 'tab-fixed';
const TIDY = { id: 'p1', slug: 'tidy', name: 'Tidy' };

function footer() {
  return renderWithProviders(
    <PromptFooter tabId={TAB} panel={null} onPanelChange={() => {}} readDraft={() => null} />,
  );
}

beforeEach(() => {
  showChat(TAB, { model: 'claude-sonnet-5-5', effort: 'medium', mode: 'default' });
});

afterEach(() => releaseChatHost(TAB));

it('shows the model, effort and mode of a plugin’s conversation as they are, none to change', async () => {
  holdChatHost(
    TAB,
    liveHost({ id: TAB }, { engine: 'daemon', record: { madeFor: 'plugin', plugin: TIDY } }),
    fakeClient().client,
  );
  footer();
  expect(await screen.findByRole('img', { name: '權限模式：手動核准' })).toBeInTheDocument();
  expect(screen.getByRole('img', { name: '模型：Sonnet 5.5 Medium' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /手動核准/ })).toBeNull();
  expect(screen.queryByRole('button', { name: /Sonnet 5\.5/ })).toBeNull();
});

it('says what its marks stand for where the row has no room for the words', async () => {
  const { user } = renderWithProviders(<FixedControls tabId={TAB} isModelFolded isModeFolded />);
  const hintOf = async (name: string) => {
    const control = await screen.findByRole('img', { name });
    await user.tab();
    act(() => control.focus());
    await waitFor(() => expect(control).toHaveAttribute('aria-describedby'));
    return document.getElementById(control.getAttribute('aria-describedby') ?? '')?.textContent;
  };
  expect(await hintOf('模型：Sonnet 5.5 Medium')).toContain('模型 · Sonnet 5.5 Medium');
  expect(await hintOf('權限模式：手動核准')).toContain('權限模式 · 手動核准');
});

it('leaves the mode out until the CLI’s own is known', async () => {
  showChat(TAB, { model: 'claude-sonnet-5-5', effort: 'medium', isModeKnown: false });
  holdChatHost(
    TAB,
    liveHost({ id: TAB }, { engine: 'daemon', record: { madeFor: 'plugin', plugin: TIDY } }),
    fakeClient().client,
  );
  footer();
  expect(await screen.findByRole('img', { name: '模型：Sonnet 5.5 Medium' })).toBeInTheDocument();
  expect(screen.queryByRole('img', { name: /權限模式：/ })).toBeNull();
});

it.each([
  ['the person’s own', { v: 1, tab: { id: TAB, order: 0, title: 'app' } }],
  ['one a phone started', { madeFor: 'phone' }],
  [
    'one a tab took up from a phone',
    { v: 1, tab: { id: TAB, order: 0, title: 'app' }, origin: 'phone' },
  ],
  ['a crew member’s', { madeFor: 'team', team: 'gab123', goal: 'oab123', task: 'tab123' }],
])('keeps the pickers in %s conversation, as before', async (_, record) => {
  holdChatHost(TAB, liveHost({ id: TAB }, { engine: 'daemon', record }), fakeClient().client);
  footer();
  expect(await screen.findByRole('button', { name: /手動核准/ })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: /Sonnet 5\.5/ })).toBeInTheDocument();
  expect(screen.queryByRole('img', { name: /權限模式：/ })).toBeNull();
});
