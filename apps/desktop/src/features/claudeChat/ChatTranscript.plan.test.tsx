// The task list under the transcript is there while a turn runs: however a turn ends, it goes with
// it, and the next turn that writes a list brings one back.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import type { ChatItem, NoticeCode, ToolItem } from './chatModel';
import { useChatStore } from './chatStore';
import { addItems, patchChat, setRunning, showChat } from './chatTestKit';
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
let writes = 0;

/** A prompt goes out and its turn starts. */
function startTurn() {
  turn += 1;
  act(() => {
    addItems(TAB, { kind: 'user', id: `user-${turn}`, text: `Prompt ${turn}`, images: [] });
    setRunning(TAB, true);
  });
}

/** Claude writes its task list (TodoWrite), as the plugin then reports it. */
function writePlan(plan: PlanItem[]) {
  writes += 1;
  const call: ToolItem = {
    kind: 'tool',
    id: `todo-${writes}`,
    tool: 'TodoWrite',
    input: { todos: plan },
    state: 'done',
    output: '',
  };
  act(() => {
    addItems(TAB, call, { kind: 'assistant', id: `reply-${writes}`, text: 'On it.' });
    patchChat(TAB, { plan });
  });
}

/** The turn ends with what closes it: its numbers, or a notice that it stopped or failed. */
function endTurn(ending: ChatItem) {
  act(() => {
    addItems(TAB, ending);
    setRunning(TAB, false);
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

beforeEach(() => {
  turn = 0;
  writes = 0;
  showChat(TAB);
});

afterEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('the task list under the transcript', () => {
  it('shows while the turn that wrote it runs, its step under way marked so', async () => {
    renderWithProviders(<Live />);
    startTurn();
    writePlan(PLAN);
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
    writePlan(PLAN);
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

  it('comes back when the next turn writes its list', async () => {
    renderWithProviders(<Live />);
    startTurn();
    writePlan(PLAN);
    expect(await screen.findByRole('region', { name: '計畫' })).toBeInTheDocument();
    writePlan(PLAN.map((step) => ({ ...step, status: 'completed' })));
    endTurn(summary());
    expect(card()).not.toBeInTheDocument();

    // A list with nothing left belongs to the turn that finished it: the next one starts without.
    act(() => patchChat(TAB, { plan: [] }));
    startTurn();
    expect(card()).not.toBeInTheDocument();
    writePlan([
      { content: 'Fix the form', status: 'completed' },
      { content: 'Run the tests', status: 'in_progress' },
    ]);
    expect(card()).toHaveTextContent('Run the tests');
    expect(marksUnderWay()).toHaveLength(1);

    endTurn(notice('turn_error'));
    expect(card()).not.toBeInTheDocument();
    expect(marksUnderWay()).toEqual([]);
  });
});
