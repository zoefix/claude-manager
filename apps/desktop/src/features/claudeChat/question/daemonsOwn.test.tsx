// The question the daemon itself puts in a conversation, whether two that answer each other go on:
// asked in the person's language by its codes, answered with the words it came with, which are
// all the daemon knows.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CardState, ItemBody } from '@/gen/proto';
import type { Language, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { useCardDraftStore } from '../cardDraft/cardDraftStore';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { iso, START_MS } from '../viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const CARD = 'own-exchanges-1';
const ASKED =
  'Claude 和 Codex 在「Login」里已经来回 10 次，中间没有人说话，所以先停下来了。要让它们继续吗？';
const GO_ON = '继续';
const AGAIN = '再让它们来回 10 次';
const STOP = '停在这里';
const STAYS = '还没送出的那一句先留着；你在其中一段里说了话，它们才会接着来回';
/** As the daemon gives them (`sub_sessions/exchange_card.rs`). */
const LINES = [
  {
    code: 'sub_session_exchanges',
    params: { count: 10, from: 'claude', to: 'codex', title: 'Login' },
    text: ASKED,
  },
  { code: 'sub_session_go_on', text: GO_ON },
  { code: 'sub_session_go_on_about', params: { count: 10 }, text: AGAIN },
  { code: 'sub_session_stop_here', text: STOP },
  { code: 'sub_session_stop_here_about', text: STAYS },
];
const FRAME = { cards: [{ card: `${CARD}/words`, input: LINES, canRemember: false }] };

const body = (state: CardState = { state: 'pending' }): ItemBody => ({
  kind: 'card',
  ask: {
    kind: 'question',
    questions: [
      {
        text: ASKED,
        options: [
          { label: GO_ON, description: AGAIN },
          { label: STOP, description: STAYS },
        ],
        isMulti: false,
      },
    ],
  },
  state,
});

async function asked(provider: Provider, item: ItemBody, language?: Language) {
  const tab = await openAgentTab(provider);
  tab.says((log) => log.add(CARD, item));
  const view = renderWithProviders(<ChatView tabId={tab.id} folder="work" />, { language });
  return { tab, ...view };
}

const answers = (tab: AgentTab) => tab.sent().filter(({ kind }) => kind === 'answer');
const answered = (label: string) => [
  { kind: 'answer', card: CARD, answer: { kind: 'question', answers: [{ labels: [label] }] } },
];

beforeEach(() => useCardDraftStore.setState({ drafts: {} }));
afterEach(closeAgentTabs);

describe('a question of the daemon’s own', () => {
  it.each(['claude', 'codex'] as const)(
    'is asked in the person’s language, and answered in its own words: with %s',
    async (provider) => {
      const { tab, user } = await asked(provider, body());
      tab.shows(FRAME);
      const card = within(await screen.findByRole('region', { name: 'Claude Manager 的問題' }));
      expect(card.getByText(/^Claude 和 Codex 在「Login」裡已經來回 10 次，/)).toBeInTheDocument();
      expect(card.getByText('再讓它們來回 10 次')).toBeInTheDocument();
      expect(card.getByText(/^還沒送出的那一句先留著；/)).toBeInTheDocument();
      expect(card.queryByText(GO_ON)).toBeNull();

      await user.click(card.getByRole('radio', { name: /^繼續/ }));
      await user.click(card.getByRole('button', { name: '送出' }));
      await waitFor(() => expect(answers(tab)).toEqual(answered(GO_ON)));
      // The row it leaves reads the same.
      expect(await screen.findByText('繼續')).toBeInTheDocument();
      expect(screen.queryByText(GO_ON)).toBeNull();
    },
  );

  it('reads so by the card alone, before the frame comes and once it was answered', async () => {
    const state: CardState = {
      state: 'answered',
      answer: { kind: 'question', answers: [{ labels: [STOP] }] },
      by: 'phone',
      at: iso(START_MS),
    };
    // The bindings leave the lines on the card out.
    const own = (item: ItemBody): ItemBody => Object.assign({ words: LINES }, item);
    const { tab } = await asked('claude', own(body()), 'en');
    expect(await screen.findByRole('radio', { name: /^Go on/ })).toBeInTheDocument();
    tab.says((log) => log.change(CARD, () => own(body(state))));
    expect(await screen.findByText('Stop here')).toBeInTheDocument();
    expect(screen.getByText(/^Claude and Codex have gone back and forth 10 times/)).toBeVisible();
  });

  it('is no other question: one of the agent’s with the same words stands as it came', async () => {
    const { tab } = await asked('codex', body());
    tab.shows({ cards: [] });
    const card = within(await screen.findByRole('region', { name: 'Codex 的問題' }));
    expect(card.getByText(ASKED)).toBeInTheDocument();
    expect(card.getByRole('radio', { name: new RegExp(`^${GO_ON}`) })).toBeInTheDocument();
  });
});
