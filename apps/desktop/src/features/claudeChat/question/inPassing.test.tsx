// What an agent asks and works on without an answer to: its card over the box, what goes on as if
// it were not there, and what comes of it.
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CardAsk, CardState, Question, QueuedMessage } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { useCardDraftStore } from '../cardDraft/cardDraftStore';
import { closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { iso, START_MS } from '../viewer/fixtures/daemonLog';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const ASKED = 'asked';
const NOTE = 'Codex 沒有停下來等你，想好了再回答就行。';
const AWAITING = '等待你的回應';

const COLOUR: Question = {
  text: 'Which colour?',
  options: [{ label: 'Blue' }, { label: 'Red' }],
  isMulti: false,
};
const NAME: Question = { text: 'What is it called?', options: [], isMulti: false };
const COMMAND: CardAsk = {
  kind: 'permission',
  tool: 'Bash',
  subject: 'npm test',
  options: [],
  detail: 'npm test',
};

const inPassing = (...questions: Question[]): CardAsk => ({
  kind: 'question',
  questions,
  isInPassing: true,
});

/** A turn of Codex's runs, and has asked `ask`. */
async function asked(ask: CardAsk, queue: QueuedMessage[] = []) {
  const tab = await openAgentTab('codex');
  tab.says((log) => {
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS) });
    log.add(ASKED, { kind: 'card', ask, state: { state: 'pending' } });
    log.setQueue(queue);
  });
  const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  const card = await screen.findByRole('region', { name: 'Codex 的問題' });
  return { tab, user, card };
}

const answers = (...given: object[]) => ({
  kind: 'answer',
  card: ASKED,
  answer: { kind: 'question', answers: given },
});
const box = () => screen.getByRole('textbox', { name: /訊息/ });

beforeEach(() => useCardDraftStore.setState({ drafts: {} }));
afterEach(closeAgentTabs);

it('says that nobody waits for an answer, and the turn does not wait either', async () => {
  const { tab, card } = await asked(inPassing(COLOUR));
  expect(card).toHaveTextContent(NOTE);
  expect(screen.queryByText(AWAITING)).toBeNull();

  const held: CardAsk = { kind: 'question', questions: [NAME] };
  tab.says((log) => log.add('held', { kind: 'card', ask: held, state: { state: 'pending' } }));
  const [first, second] = await screen.findAllByRole('region', { name: 'Codex 的問題' });
  expect(first).toHaveTextContent(NAME.text);
  expect(first).not.toHaveTextContent(NOTE);
  expect(second).toHaveTextContent(NOTE);
  expect(screen.getByText(AWAITING)).toBeInTheDocument();
});

it('comes behind what the turn waits for, which has the keys', async () => {
  const { tab, card } = await asked(inPassing(COLOUR));
  tab.says((log) => log.add('ask-2', { kind: 'card', ask: COMMAND, state: { state: 'pending' } }));
  expect(within(card).getByText('第 2 個，共 2 個')).toBeInTheDocument();
  fireEvent.keyDown(window, { key: 'Enter', metaKey: true });
  const allowed = { kind: 'permission', decision: 'allow' };
  await waitFor(() =>
    expect(tab.sent()).toEqual([{ kind: 'answer', card: 'ask-2', answer: allowed }]),
  );
});

describe('an answer', () => {
  it('is written at once where there is nothing to pick', async () => {
    const { tab, user, card } = await asked(inPassing(COLOUR, NAME));
    const send = within(card).getByRole('button', { name: '送出' });
    await user.click(within(card).getByRole('radio', { name: 'Red' }));
    expect(send).toBeDisabled();
    const field = within(card).getByRole('textbox', { name: `「${NAME.text}」的答案` });
    await user.type(field, 'Ada{Enter}');
    const given = answers({ labels: ['Red'] }, { labels: [], other: 'Ada' });
    await waitFor(() => expect(tab.sent()).toEqual([given]));
    // Taken from here on, whatever the turn does.
    expect(screen.queryByRole('region', { name: 'Codex 的問題' })).toBeNull();
    expect(screen.getByText('Red、Ada')).toBeInTheDocument();
  });

  it('is one of its options as well, however few there are', async () => {
    const { tab, user, card } = await asked(
      inPassing({ ...COLOUR, options: [{ label: 'Go on' }] }),
    );
    await user.click(within(card).getByRole('radio', { name: 'Go on' }));
    await user.click(within(card).getByRole('button', { name: '送出' }));
    await waitFor(() => expect(tab.sent()).toEqual([answers({ labels: ['Go on'] })]));
  });

  it('given elsewhere is shown whole: what was picked, and what was added to it', async () => {
    const { tab } = await asked(inPassing(COLOUR));
    const state: CardState = {
      state: 'answered',
      answer: { kind: 'question', answers: [{ labels: ['Red'], other: 'but darker' }] },
      by: 'unknown',
      at: iso(START_MS),
    };
    tab.says((log) =>
      log.change(ASKED, (body) => (body.kind === 'card' ? { ...body, state } : body)),
    );
    expect(await screen.findByText('Red, but darker')).toBeInTheDocument();
  });

  it('did not get through: the card is there again, with what was written', async () => {
    const { tab, user, card } = await asked(inPassing(NAME));
    tab.fake.answer('chat.command', () => {
      throw new Error('the queue is full');
    });
    await user.type(within(card).getByRole('textbox'), 'Ada{Enter}');
    const again = await screen.findByRole('region', { name: 'Codex 的問題' });
    expect(within(again).getByRole('textbox')).toHaveValue('Ada');
  });
});

describe('the keys', () => {
  const waiting: QueuedMessage = {
    id: 'queued-1',
    key: 'send-1',
    text: 'then test it',
    images: [],
    isFailed: false,
  };

  it('send what waits from the empty box until the card is answered', async () => {
    const { tab, user, card } = await asked(inPassing(COLOUR), [waiting]);
    const sendNow = () => tab.sent().filter(({ kind }) => kind !== 'answer');
    box().focus();
    fireEvent.keyDown(box(), { key: 'Enter', metaKey: true });
    await waitFor(() => expect(sendNow()).toHaveLength(1));

    await user.click(within(card).getByRole('radio', { name: 'Blue' }));
    fireEvent.keyDown(box(), { key: 'Enter', metaKey: true });
    await waitFor(() => expect(tab.sent()).toContainEqual(answers({ labels: ['Blue'] })));
    expect(sendNow()).toHaveLength(1);
  });

  it('only leave the field on Esc, with what was written kept', async () => {
    const { user, card } = await asked(inPassing(NAME));
    const field = within(card).getByRole('textbox');
    await user.type(field, 'Ad');
    // Marked handled: the tab would take it as its own, and stop the turn.
    expect(fireEvent.keyDown(field, { key: 'Escape' })).toBe(false);
    expect(field).not.toHaveFocus();
    expect(field).toHaveValue('Ad');
  });
});

it('is a word like any other once the person has gone on without it', async () => {
  const { tab } = await asked(inPassing(COLOUR));
  const text = 'Which colour?\n- Blue\n- Red';
  tab.says((log) => log.change(ASKED, () => ({ kind: 'assistant', text, isStreaming: false })));
  expect(screen.queryByRole('region', { name: 'Codex 的問題' })).toBeNull();
  expect(screen.getByText('Which colour?')).toBeInTheDocument();
  expect(screen.getAllByRole('listitem').map((item) => item.textContent)).toEqual(['Blue', 'Red']);
});
