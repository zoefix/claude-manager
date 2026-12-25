// A question whose answer is a secret: its field, where the answer goes from it, and that nothing
// of it is left here, neither on the screen nor in what the window keeps.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CardState, Question } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { useCardDraftStore } from '../cardDraft/cardDraftStore';
import { useChatStore } from '../chatStore';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { iso, START_MS } from '../viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const ASKED = 'asked';
const SECRET = 'open sesame';
const NOTE = '你輸入的內容不會顯示在對話裡，但 Codex 會收到，並留在它自己的記錄裡。';

const TOKEN: Question = { text: 'Which token?', options: [], isMulti: false, isSecret: true };
const COLOUR: Question = {
  text: 'Which colour?',
  options: [{ label: 'Blue' }, { label: 'Red' }],
  isMulti: false,
};

const show = (tab: AgentTab) => renderWithProviders(<ChatView tabId={tab.id} folder="work" />).user;
const card = () => screen.findByRole('region', { name: 'Codex 的問題' });
const fieldOf = (question: Question) => screen.getByLabelText(`「${question.text}」的答案`);

/** Codex waits for the answers to `questions`. */
async function asked(...questions: Question[]) {
  const tab = await openAgentTab('codex');
  tab.says((log) =>
    log.add(ASKED, {
      kind: 'card',
      ask: { kind: 'question', questions },
      state: { state: 'pending' },
    }),
  );
  const user = show(tab);
  await card();
  return { tab, user };
}

const answers = (...given: object[]) => ({
  kind: 'answer',
  card: ASKED,
  answer: { kind: 'question', answers: given },
});

/** All that the window holds of the conversation, and of what was typed in it. */
const held = (tab: AgentTab) => {
  const { chats, viewers } = useChatStore.getState();
  return JSON.stringify([chats[tab.id], viewers[tab.id], useCardDraftStore.getState()]);
};

beforeEach(() => useCardDraftStore.setState({ drafts: {} }));
afterEach(closeAgentTabs);

describe('its field', () => {
  it('hides what is typed until the person looks, and says where it goes', async () => {
    const { user } = await asked(TOKEN);
    const field = fieldOf(TOKEN);
    expect(field).toHaveAttribute('type', 'password');
    expect(field).toHaveAttribute('autocomplete', 'off');
    expect(field).toHaveAccessibleDescription(NOTE);

    await user.type(field, 'open');
    await user.click(screen.getByRole('button', { name: '顯示答案' }));
    expect(field).toHaveAttribute('type', 'text');
    // The keyboard is still in it.
    await user.keyboard(' sesame');
    expect(field).toHaveValue(SECRET);
    await user.click(screen.getByRole('button', { name: '隱藏答案' }));
    expect(field).toHaveAttribute('type', 'password');
  });

  it('is the only one that is hidden', async () => {
    const { user } = await asked({ ...TOKEN, options: [{ label: 'None' }] }, COLOUR);
    expect(screen.queryByText(NOTE)).toBeNull();
    const [secret, plain] = screen.getAllByRole('radio', { name: '其他' }) as [
      HTMLElement,
      HTMLElement,
    ];
    await user.click(plain);
    const colour = screen.getByLabelText(`「${COLOUR.text}」的其他答案`);
    expect(colour).not.toHaveAttribute('type', 'password');
    expect(screen.queryByText(NOTE)).toBeNull();
    await user.click(secret);
    const token = screen.getByLabelText(`「${TOKEN.text}」的其他答案`);
    expect(token).toHaveAttribute('type', 'password');
    expect(token).toHaveAccessibleDescription(NOTE);
  });
});

describe('its answer', () => {
  it('goes as it was typed, and is left nowhere here', async () => {
    const { tab, user } = await asked(COLOUR, TOKEN);
    await user.click(screen.getByRole('radio', { name: 'Red' }));
    await user.type(fieldOf(TOKEN), SECRET);
    expect(held(tab)).toContain('Red');
    expect(held(tab)).not.toContain(SECRET);

    await user.keyboard('{Enter}');
    await waitFor(() =>
      expect(tab.sent()).toEqual([answers({ labels: ['Red'] }, { labels: [], other: SECRET })]),
    );
    expect(screen.getByText('Red、已回答')).toBeInTheDocument();
    expect(held(tab)).not.toContain(SECRET);
    expect(document.body.innerHTML).not.toContain(SECRET);
  });

  it('is not said either where one of its options was picked', async () => {
    const { tab, user } = await asked({ ...TOKEN, options: [{ label: 'None' }] });
    await user.click(screen.getByRole('radio', { name: 'None' }));
    await user.click(screen.getByRole('button', { name: '送出' }));
    await waitFor(() => expect(tab.sent()).toEqual([answers({ labels: ['None'] })]));
    expect(screen.getByText('已回答')).toBeInTheDocument();
    expect(screen.queryByText('None')).toBeNull();
  });

  it('is only known to have been given, as the daemon tells it', async () => {
    const { tab } = await asked(TOKEN, COLOUR);
    const state: CardState = {
      state: 'answered',
      answer: { kind: 'question', answers: [{ labels: [] }, { labels: ['Blue'] }] },
      by: 'desktop',
      at: iso(START_MS),
    };
    tab.says((log) =>
      log.change(ASKED, (body) => (body.kind === 'card' ? { ...body, state } : body)),
    );
    expect(await screen.findByText('已回答、Blue')).toBeInTheDocument();
  });

  it('did not get through: the card is there again, and only the secret is typed again', async () => {
    const { tab, user } = await asked(COLOUR, TOKEN);
    tab.fake.answer('chat.command', () => {
      throw new Error('no connection');
    });
    await user.click(screen.getByRole('radio', { name: 'Red' }));
    await user.type(fieldOf(TOKEN), `${SECRET}{Enter}`);
    const again = await card();
    await waitFor(() => expect(within(again).getByRole('radio', { name: 'Red' })).toBeChecked());
    expect(fieldOf(TOKEN)).toHaveValue('');
    expect(within(again).getByRole('button', { name: '送出' })).toBeDisabled();
  });
});

it('is gone with the card when the person looks at another tab, and the rest is not', async () => {
  const tab = await openAgentTab('codex');
  tab.says((log) =>
    log.add(ASKED, {
      kind: 'card',
      ask: { kind: 'question', questions: [COLOUR, TOKEN] },
      state: { state: 'pending' },
    }),
  );
  const { user, unmount } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  await card();
  await user.click(screen.getByRole('radio', { name: 'Red' }));
  await user.type(fieldOf(TOKEN), SECRET);
  unmount();
  show(tab);
  await card();
  expect(screen.getByRole('radio', { name: 'Red' })).toBeChecked();
  expect(fieldOf(TOKEN)).toHaveValue('');
});
