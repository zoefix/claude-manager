import { act, fireEvent, screen, within } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { CrewTask, TeamJobEvent, TeamJobItem } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { TranscriptState } from '../live/transcriptStore';
import { AgentTranscript } from './AgentTranscript';
import type { TaskTranscript } from './useTaskTranscript';

let transcript: TaskTranscript;
vi.mock('./useTaskTranscript', () => ({ useTaskTranscript: () => transcript }));

const TASK_VIEW: CrewTask = {
  id: 't00001',
  goal: 'o1role',
  project: 'g1cmdv',
  title: '登入頁',
  member: 'm00001',
  memberName: '前端',
  worker: { agent: 'a1cx' },
  workerName: 'Lucky',
  state: 'working',
  next: 'member',
  workspace: 'own',
  input: { isLive: true, canContinue: true },
  createdAt: '2026-11-17T08:00:00Z',
  since: '2026-11-17T08:00:00Z',
};

function events(items: TeamJobItem[], from = 1): TeamJobEvent[] {
  return items.map((item, index) => ({
    seq: from + index,
    at: new Date(Date.UTC(2026, 10, 17, 8, 0, from + index)).toISOString(),
    item,
  }));
}

function stateOf(list: TeamJobEvent[], patch: Partial<TranscriptState> = {}): TranscriptState {
  return {
    events: list,
    next: (list[list.length - 1]?.seq ?? 0) + 1,
    first: 1,
    hasEarlier: false,
    isLoadingEarlier: false,
    input: { isLive: true, canContinue: true },
    status: 'ready',
    ...patch,
  };
}

let show: (list: TeamJobEvent[]) => void = () => {};

/** The transcript as the store holds it, swapped by `show` the way new events would arrive. */
function Harness({
  task = TASK_VIEW,
  initial,
  patch,
  loadEarlier = () => {},
}: {
  task?: CrewTask;
  initial: TeamJobEvent[];
  patch?: Partial<TranscriptState>;
  loadEarlier?: () => void;
}) {
  const [list, setList] = useState(initial);
  show = setList;
  transcript = { state: stateOf(list, patch), loadEarlier, retry: () => {} };
  return (
    <div style={{ height: 400, display: 'flex' }}>
      <AgentTranscript task={{ ...task }} />
    </div>
  );
}

/** Gives the transcript's scroller a size jsdom does not lay out. */
function measure(scroller: HTMLElement, content: { height: number }) {
  let top = 0;
  Object.defineProperties(scroller, {
    scrollHeight: { configurable: true, get: () => content.height },
    clientHeight: { configurable: true, get: () => 400 },
    scrollTop: {
      configurable: true,
      get: () => top,
      set: (value: number) => {
        top = Math.max(0, Math.min(value, content.height - 400));
      },
    },
  });
  return { top: () => top };
}

const TASK: TeamJobItem = {
  kind: 'message',
  from: 'leader',
  text: 'Fix the login form.',
  images: [],
};

describe('a task’s live transcript', () => {
  it('shows a finished task’s history as the chat would, who said what included', async () => {
    const history = events([
      TASK,
      { kind: 'started', model: 'claude-sonnet' },
      {
        kind: 'tool',
        id: 't1',
        name: 'Edit',
        input: { file_path: '/repo/src/form.ts', old_string: 'a', new_string: 'b' },
      },
      { kind: 'toolResult', id: 't1', output: 'ok', isError: false },
      { kind: 'text', text: 'The form **validates** now.', group: 'g1' },
      { kind: 'finished', isError: false, text: 'The form **validates** now.', durationMs: 75_000 },
      { kind: 'message', from: 'user', text: 'Also the footer', images: [], id: 'm1' },
      { kind: 'delivery', id: 'm1', state: 'delivered' },
    ]);
    renderWithProviders(<Harness task={{ ...TASK_VIEW, state: 'done' }} initial={history} />);
    const log = await screen.findByRole('log', { name: '「登入頁」的對話' });
    expect(await within(log).findByText('駕駛員')).toBeVisible();
    expect(within(log).getByText('Fix the login form.')).toBeVisible();
    expect(within(log).getByText('你')).toBeVisible();
    expect(within(log).getByText('已送達')).toBeVisible();
    expect(within(log).getByText('開始工作')).toBeVisible();
    expect(within(log).getByText('claude-sonnet')).toBeVisible();
    expect(within(log).getByRole('button', { name: /編輯了 form\.ts/ })).toBeVisible();
    expect(within(log).getAllByText('validates')).toHaveLength(1);
    expect(within(log).getByText(/1m 15s/)).toBeVisible();
    expect(screen.queryByText('跳到最新')).toBeNull();
  });

  it('says a message the member finished before reading goes with the next reply', async () => {
    const history = events([
      TASK,
      { kind: 'started', model: 'gpt-5.5' },
      { kind: 'message', from: 'user', text: 'Also the footer', images: [], id: 'm1' },
      { kind: 'delivery', id: 'm1', state: 'queued' },
      { kind: 'finished', isError: false, text: 'The form validates now.', durationMs: 75_000 },
      {
        kind: 'delivery',
        id: 'm1',
        state: 'queued',
        reason: 'the helper finished before reading it; it goes with the next reply or fix',
      },
    ]);
    renderWithProviders(<Harness task={{ ...TASK_VIEW, state: 'done' }} initial={history} />);
    const log = await screen.findByRole('log', { name: '「登入頁」的對話' });
    expect(
      await within(log).findByText('Lucky 讀到之前就完成了任務，會隨你下次回覆一起送出'),
    ).toBeVisible();
    expect(within(log).queryByText('等待送達')).toBeNull();
  });

  it('draws the member writing to 駕駛員 on the member’s side, under its own name', async () => {
    const history = events([
      TASK,
      { kind: 'started', model: 'claude-sonnet' },
      { kind: 'text', text: 'Looking at the form.', group: 'g1' },
      { kind: 'message', from: 'helper', text: '要不要順便補上密碼強度提示？', images: [] },
      { kind: 'message', from: 'user', text: 'Keep going', images: [], id: 'm1' },
    ]);
    renderWithProviders(<Harness initial={history} />);
    const log = await screen.findByRole('log', { name: '「登入頁」的對話' });
    const question = await within(log).findByText(/要不要順便補上密碼強度提示/);
    const message = question.closest('[data-from]');
    expect(message).toHaveAttribute('data-from', 'helper');
    expect(message).toHaveTextContent(/Lucky.*駕駛員/);
    // Nothing to follow: the member's own words are not "sent" or "delivered".
    expect(within(message as HTMLElement).queryByText(/送/)).toBeNull();
    const asked = within(log).getByText('Fix the login form.');
    expect(asked.closest('[data-from]')).toHaveAttribute('data-from', 'leader');
    expect(within(log).getByText('你').closest('[data-from]')).toHaveAttribute('data-from', 'user');
  });

  it('draws a plain program’s output as one log, its errors marked', async () => {
    renderWithProviders(
      <Harness
        initial={events([
          { kind: 'started' },
          { kind: 'output', stream: 'stdout', text: 'compiling…\n\u001b[32mok\u001b[0m' },
          { kind: 'output', stream: 'stderr', text: 'warning: unused' },
        ])}
      />,
    );
    const output = await screen.findByRole('region', { name: '程式輸出' });
    expect(output).toHaveTextContent('compiling…');
    expect(within(output).getByText('ok')).toHaveAttribute('data-fg', '2');
    expect(within(output).getByText('warning: unused').closest('[data-stream]')).toHaveAttribute(
      'data-stream',
      'stderr',
    );
    expect(screen.getAllByRole('region', { name: '程式輸出' })).toHaveLength(1);
  });

  it('follows the newest row, and offers the way back once the person scrolled up', async () => {
    const start = events([TASK, { kind: 'text', text: 'Looking.' }]);
    renderWithProviders(<Harness initial={start} />);
    const log = await screen.findByRole('log');
    const scroller = log.parentElement?.parentElement as HTMLElement;
    const content = { height: 1200 };
    const scroll = measure(scroller, content);

    content.height = 1600;
    act(() => show([...start, ...events([{ kind: 'text', text: 'More.' }], 3)]));
    expect(scroll.top()).toBe(1200);
    expect(screen.queryByRole('button', { name: '跳到最新' })).toBeNull();

    scroller.scrollTop = 200;
    fireEvent.scroll(scroller);
    content.height = 2000;
    act(() =>
      show([
        ...start,
        ...events(
          [
            { kind: 'text', text: 'More.' },
            { kind: 'text', text: 'Yet.' },
          ],
          3,
        ),
      ]),
    );
    expect(scroll.top()).toBe(200);
    const jump = screen.getByRole('button', { name: '跳到最新' });
    fireEvent.click(jump);
    expect(scroll.top()).toBe(1600);
    expect(screen.queryByRole('button', { name: '跳到最新' })).toBeNull();
  });

  it('says older activity was trimmed, or asks the daemon for it', async () => {
    const later = events([{ kind: 'text', text: 'Late words' }], 900);
    const loadEarlier = vi.fn();
    const trimmed = renderWithProviders(<Harness initial={later} />);
    expect(await screen.findByText('更早的過程已刪除，以免佔用太多空間')).toBeVisible();
    expect(screen.queryByRole('button', { name: '顯示更早的內容' })).toBeNull();
    trimmed.unmount();

    renderWithProviders(
      <Harness initial={later} patch={{ hasEarlier: true }} loadEarlier={loadEarlier} />,
    );
    expect(screen.queryByText('更早的過程已刪除，以免佔用太多空間')).toBeNull();
    fireEvent.click(await screen.findByRole('button', { name: '顯示更早的內容' }));
    expect(loadEarlier).toHaveBeenCalledOnce();
  });

  it('keeps a subagent’s steps under its own line', async () => {
    renderWithProviders(
      <Harness
        initial={events([
          { kind: 'tool', id: 'a1', name: 'Task', input: { description: 'Explore the repo' } },
          { kind: 'tool', id: 's1', name: 'Grep', input: { pattern: 'login' }, parent: 'a1' },
          { kind: 'toolResult', id: 's1', output: 'src/form.ts', isError: false },
        ])}
      />,
    );
    const line = await screen.findByRole('button', { name: /子代理：Explore the repo/ });
    expect(line).toHaveTextContent('1 個步驟');
    expect(screen.queryByText(/login/)).toBeNull();
    fireEvent.click(line);
    expect(await screen.findByText(/login/)).toBeVisible();
  });

  it('says it works, and thinks only while thinking is the latest thing it did', async () => {
    const working = renderWithProviders(
      <Harness
        initial={events([
          { kind: 'started' },
          { kind: 'output', stream: 'stdout', text: 'goose is running' },
        ])}
      />,
    );
    expect((await screen.findAllByText(/工作中/))[0]).toBeInTheDocument();
    expect(screen.queryByText(/思考中/)).toBeNull();
    working.unmount();
    renderWithProviders(<Harness initial={events([{ kind: 'thinking', text: 'Hmm' }])} />);
    expect((await screen.findAllByText(/思考中/))[0]).toBeInTheDocument();
  });

  it('keeps the plan to one line until asked', async () => {
    const plan = events([
      {
        kind: 'todos',
        items: [
          { content: 'Read the form', status: 'completed' },
          { content: 'Check email', status: 'in_progress', activeForm: '正在檢查 email 格式' },
          { content: 'Write tests', status: 'pending' },
        ],
      },
      { kind: 'text', text: 'Working on it.' },
    ]);
    renderWithProviders(<Harness initial={plan} />);
    const line = await screen.findByRole('button', { name: /計畫 1\/3/ });
    expect(line).toHaveTextContent('計畫 1/3 · 正在檢查 email 格式');
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getByText('Write tests')).not.toBeVisible();
    fireEvent.click(line);
    expect(line).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Write tests')).toBeVisible();
  });

  it.each(['done', 'stopped', 'asking'] as const)(
    'leaves the plan out once the task is %s with steps left',
    async (ended) => {
      let setState: (state: CrewTask['state']) => void = () => {};
      function Switchable() {
        const [state, set] = useState<CrewTask['state']>('working');
        setState = set;
        return (
          <Harness
            task={{ ...TASK_VIEW, state }}
            initial={events([
              {
                kind: 'todos',
                items: [
                  { content: 'Read the form', status: 'in_progress' },
                  { content: 'Write tests', status: 'pending' },
                ],
              },
              { kind: 'text', text: 'Working on it.' },
            ])}
          />
        );
      }
      const underWay = () => screen.queryAllByRole('img', { name: '進行中', hidden: true });
      renderWithProviders(<Switchable />);
      expect(await screen.findByRole('button', { name: /計畫 0\/2/ })).toBeVisible();
      expect(underWay()).toHaveLength(1);
      act(() => setState(ended));
      expect(screen.queryByRole('region', { name: '計畫' })).toBeNull();
      expect(underWay()).toEqual([]);
    },
  );

  it('leaves an earlier turn’s plan out of the next turn until that turn writes one', async () => {
    const todos: TeamJobItem = {
      kind: 'todos',
      items: [
        { content: 'Read the form', status: 'in_progress' },
        { content: 'Write tests', status: 'pending' },
      ],
    };
    const first = events([{ kind: 'started' }, todos, { kind: 'text', text: 'Reading.' }]);
    renderWithProviders(<Harness initial={first} />);
    expect(await screen.findByRole('button', { name: /計畫 0\/2/ })).toBeVisible();
    const ended = [
      ...first,
      ...events(
        [
          { kind: 'finished', isError: false, text: 'Which form first?' },
          { kind: 'message', from: 'leader', text: 'The login form.', images: [] },
          { kind: 'started' },
          { kind: 'text', text: 'On it.' },
        ],
        4,
      ),
    ];
    act(() => show(ended));
    expect(screen.queryByRole('region', { name: '計畫' })).toBeNull();
    act(() => show([...ended, ...events([todos], 8)]));
    expect(screen.getByRole('button', { name: /計畫 0\/2/ })).toBeVisible();
  });
});
