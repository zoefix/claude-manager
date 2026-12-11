// The task list under the transcript is the running turn's own: however a turn ends, it goes with
// it, and only a turn that writes a list (TodoWrite, the plugin's plan tool) shows one again.
// TodoWrite leaves no row: the plugin reports only the list, in the desktop's state.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import type { ChatItem, NoticeCode } from './chatModel';
import { useChatStore } from './chatStore';
import { addItems, patchChat, showChat } from './chatTestKit';
import type { PlanItem } from './protocol';

const TAB = 'tab';

const PLAN: PlanItem[] = [
  { content: 'Read the form', status: 'in_progress' },
  { content: 'Check email', status: 'pending' },
  { content: 'Write tests', status: 'pending' },
];

/** The transcript as the chat view draws it: running while the store says a turn runs. */
function Live() {
  const isRunning = useChatStore((state) => state.chats[TAB]?.isRunning === true);
  return (
    <ChatTranscript tabId={TAB} isRunning={isRunning} isAwaiting={false} onShowTerminal={noop} />
  );
}

function noop() {}

let turn = 0;

/** A prompt goes out and its turn starts, as the conversation's status says. */
function startTurn() {
  turn += 1;
  act(() => {
    addItems(TAB, { kind: 'user', id: `user-${turn}`, text: `Prompt ${turn}`, images: [] });
    patchChat(TAB, { isRunning: true, turnStartedAt: 1_000 * turn });
  });
}

/** The desktop's state as the background service sends it: the list Claude last wrote. */
function reportPlan(plan: readonly PlanItem[]) {
  act(() => patchChat(TAB, { plan }));
}

/** The turn ends with what closes it: its numbers, or a notice that it stopped or failed. */
function endTurn(ending: ChatItem) {
  act(() => {
    addItems(TAB, ending);
    patchChat(TAB, { isRunning: false, turnStartedAt: null });
  });
}

const summary = (): ChatItem => ({
  kind: 'turn_summary',
  id: `summary-${turn}`,
  files: 0,
  durationMs: 95_000,
  tokens: null,
  costUsd: null,
});
const notice = (code: NoticeCode): ChatItem => ({
  kind: 'notice',
  id: `notice-${turn}`,
  code,
  detail: '',
});

const card = () => screen.queryByRole('region', { name: '計畫' });
const marksUnderWay = () => screen.queryAllByRole('img', { name: '進行中' });

/** A turn that wrote `PLAN` and ended with steps of it left, the list still in the state. */
async function leftUnfinished() {
  renderWithProviders(<Live />);
  startTurn();
  reportPlan(PLAN);
  expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
  endTurn(notice('turn_stopped'));
  expect(card()).not.toBeInTheDocument();
}

beforeEach(() => {
  turn = 0;
  showChat(TAB);
});

afterEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('the task list under the transcript', () => {
  it('shows while the turn that wrote it runs, its step under way marked so', async () => {
    renderWithProviders(<Live />);
    startTurn();
    reportPlan(PLAN);
    expect(await screen.findByRole('region', { name: '計畫' })).toHaveTextContent('Read the form');
    expect(marksUnderWay()).toHaveLength(1);
  });

  it.each([
    ['ends', summary],
    ['is stopped', () => notice('turn_stopped')],
    ['fails', () => notice('turn_error')],
  ])('goes, with nothing under way, once the turn %s with steps left', async (_, ending) => {
    renderWithProviders(<Live />);
    startTurn();
    reportPlan(PLAN);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    endTurn(ending());
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
    expect(screen.queryByText('Read the form')).not.toBeInTheDocument();
  });

  it('stays away while the conversation waits for the person', async () => {
    showChat(TAB, {
      plan: PLAN,
      isRunning: false,
      items: [{ kind: 'assistant', id: 'reply', text: 'Which form should I start with?' }],
    });
    renderWithProviders(<Live />);
    expect(await screen.findByText('Which form should I start with?')).toBeInTheDocument();
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
  });

  it('leaves an earlier turn’s list out of the next turn until that turn writes one', async () => {
    await leftUnfinished();
    // The turn's start can come before the state that no longer holds the earlier list.
    startTurn();
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
    reportPlan([]);
    expect(card()).not.toBeInTheDocument();
    // The same list written again is this turn's.
    reportPlan(PLAN);
    expect(card()).toHaveTextContent('Read the form');
    expect(marksUnderWay()).toHaveLength(1);
    endTurn(notice('turn_error'));
    expect(card()).not.toBeInTheDocument();
  });

  it('shows the list as soon as the next turn changes it', async () => {
    await leftUnfinished();
    startTurn();
    expect(card()).not.toBeInTheDocument();
    reportPlan([
      { content: 'Read the form', status: 'completed' },
      { content: 'Check email', status: 'in_progress' },
      { content: 'Write tests', status: 'pending' },
    ]);
    expect(card()).toHaveTextContent('Check email');
    expect(marksUnderWay()).toHaveLength(1);
  });

  it('puts the list away when a waiting message starts the next turn at once', async () => {
    renderWithProviders(<Live />);
    startTurn();
    reportPlan(PLAN);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    act(() => addItems(TAB, summary()));
    startTurn();
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
  });

  it('draws the running turn’s list when the view opens mid-turn', async () => {
    showChat(TAB, { plan: PLAN, isRunning: true, turnStartedAt: 5_000 });
    renderWithProviders(<Live />);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
  });
});
