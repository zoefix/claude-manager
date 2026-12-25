import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { addItems, patchChat } from '@/features/claudeChat/chatTestKit';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { useCrewGoals } from '@/ipc/crewQueries';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { latestMockCrew, type MockCrew } from '@/ipc/mock/crew';
import { codexIds } from '@/ipc/mock/crew/codex';
import { crewIds, goalIds } from '@/ipc/mock/crew/samples';
import { ids } from '@/ipc/mock/fixtures';
import type { CrewFlow, CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CrewPage } from '../../CrewPage';
import { crewMock, findLead } from '../../crewTestKit';
import { resetCrew, useSampleProject } from '../../lineup/testKit';
import { trayOf } from '../../model/inbox';
import { resetReplies } from '../../rail/inbox/useReplies';
import { leadChatKey } from '../watchedChat';
import { FlowCard } from './FlowCard';
import { goalOfEntry } from './flowModel';

const MINUTE = 60_000;
const FOLDED = 'cm:crew-flow-folded';

const ago = (minutes: number) => new Date(Date.now() - minutes * MINUTE).toISOString();

/** A command that goes on in the background. */
const SERVER: BackgroundTask = {
  id: 'dev',
  kind: 'shell',
  title: '開發伺服器',
  detail: '',
  command: 'pnpm dev',
  state: 'running',
  isBackground: true,
  startedAt: null,
  endedAt: null,
  cliId: 'dev',
  steps: [],
  summary: '',
  result: '',
  isHandedBack: false,
  isCleared: false,
  model: null,
  effort: null,
  branch: null,
};

function Live({ goal }: { goal: string }) {
  const project = useSampleProject();
  const { data: goals } = useCrewGoals(crewIds.app);
  const found = goals?.find((each) => each.id === goal);
  return project && found ? (
    <FlowCard
      project={project}
      goal={found}
      makesRoomFor={found.state === 'waiting' ? 'wait' : undefined}
    />
  ) : null;
}

/** A flow with something in every place. */
const flowOf = (patch: Partial<CrewFlow> = {}): CrewFlow => ({
  goal: goalIds.signIn,
  landedToday: 4,
  landedYesterday: 2,
  queue: 3,
  queueSince: ago(90),
  branch: { state: 'green', at: ago(5) },
  stages: [
    { step: 'lead', count: 2, oldest: ago(180) },
    { step: 'start', count: 5, oldest: ago(12) },
  ],
  ...patch,
});

function theCrew(): MockCrew {
  const crew = latestMockCrew();
  if (!crew) throw new Error('the mock has no crew');
  return crew;
}

/**
 * The card of `goal` on the mock; `answer` stands in for what `crew.flow` says, as it is when
 * asked. `prepare` changes the mock's crew before anything is read.
 */
async function open({
  goal = goalIds.signIn,
  answer,
  isShowcase = false,
  prepare,
}: {
  goal?: string;
  answer?: () => CrewFlow | Error;
  isShowcase?: boolean;
  prepare?: (crew: MockCrew) => void;
} = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (isShowcase) theCrew().showOps();
  prepare?.(theCrew());
  const real = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  call.mockImplementation((method, ...params) => {
    if (method !== 'crew.flow' || !answer) return real(method, ...params);
    const said = answer();
    return said instanceof Error ? Promise.reject(said) : Promise.resolve(said as never);
  });
  const view = renderWithProviders(<Live goal={goal} />, {
    connection,
    path: '/team',
    route: '/team',
  });
  return { ...view, connection, call };
}

const findCard = () => screen.findByRole('region', { name: '流動' });

beforeEach(() => {
  const noon = new Date();
  noon.setHours(12, 0, 0, 0);
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(noon);
});

afterEach(() => {
  vi.useRealTimers();
  localStorage.removeItem(FOLDED);
  resetReplies();
  resetCrew();
});

describe('the flow card', () => {
  it('puts today’s merges first, then the queue, its wait and the work branch', async () => {
    const view = await open({ answer: () => flowOf() });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('今天有 4 件合入工作分支，昨天 2 件'));
    expect(card).toHaveTextContent('今天合入工作分支');
    expect(card).toHaveTextContent('昨天 2');
    const [queue, wait, branch] = within(card).getAllByRole('definition');
    expect(queue).toHaveTextContent('3 件');
    expect(wait).toHaveTextContent('1 小時');
    expect(branch).toHaveTextContent('綠燈');
    expect(within(card).getByTitle(/讀到$/)).toHaveAttribute('data-state', 'green');
    expect(card).toHaveTextContent('最卡 等駕駛員處理 · 2 件 · 最久等了 3 小時');
    expect(card).not.toHaveTextContent('等著開始');
    view.unmount();
  });

  it('keeps every place while nothing waits, with a quiet dash said in words', async () => {
    const empty = flowOf({ queue: 0, branch: undefined, stages: [] });
    delete empty.queueSince;
    const view = await open({ answer: () => empty });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('沒有卡住的地方'));
    const [queue, wait, branch] = within(card).getAllByRole('definition');
    expect(queue).toHaveTextContent('0 件');
    expect(wait).toHaveTextContent('沒有在等的');
    // The sample project hands nothing in: no merge queue says how the branch stands.
    expect(branch).toHaveTextContent('專案的合併佇列回報後才會顯示');
    view.unmount();
  });

  it('says the merge queue has not reported yet where the project has one', async () => {
    const view = await open({ isShowcase: true, answer: () => flowOf({ branch: undefined }) });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('合併佇列還沒回報'));
    view.unmount();
  });

  it('fades a reading of the work branch over an hour old, and says when it was read', async () => {
    const view = await open({ answer: () => flowOf({ branch: { state: 'red', at: ago(125) } }) });
    const card = await findCard();
    const light = await within(card).findByTitle(/讀到$/);
    expect(light).toHaveAttribute('data-state', 'red');
    expect(light).toHaveAttribute('data-stale');
    expect(light).toHaveTextContent(`紅燈${light.getAttribute('title')}`);
    view.unmount();
  });

  it.each([
    ['start', '等著開始'],
    ['lead', '等駕駛員處理'],
    ['you', '等你決定'],
    ['queue', '在合併佇列裡'],
    ['land', '已合併，還沒進工作分支'],
  ] as const)('names the %s stage in plain words', async (step, words) => {
    const stages = [{ step, count: 1, oldest: ago(30) }];
    const view = await open({ answer: () => flowOf({ stages }) });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent(`最卡 ${words} · 1 件 · 最久等了 30 分鐘`));
    view.unmount();
  });

  it('says when the flow cannot be read, and reads it again', { timeout: 10_000 }, async () => {
    let said: CrewFlow | Error = new DaemonError(apiError('internal', 'the store failed'));
    const view = await open({ answer: () => said });
    const card = await findCard();
    expect(await within(card).findByText('讀不到流動的資料', {}, { timeout: 4000 })).toBeVisible();
    said = flowOf();
    await view.user.click(within(card).getByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(card).toHaveTextContent('今天有 4 件合入工作分支，昨天 2 件'));
    expect(card).not.toHaveTextContent('讀不到流動的資料');
    view.unmount();
  });

  it('folds to its first line, and stays folded the next time', async () => {
    const view = await open({ answer: () => flowOf() });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('最卡'));
    await view.user.click(within(card).getByRole('button', { name: '收起細節' }));
    const unfold = within(card).getByRole('button', { name: '展開細節' });
    expect(unfold).toHaveAttribute('aria-expanded', 'false');
    await waitFor(() => expect(card).not.toHaveTextContent('最卡'));
    expect(card).toHaveTextContent('今天有 4 件合入工作分支，昨天 2 件');
    expect(localStorage.getItem(FOLDED)).toBe('1');
    view.unmount();

    const again = await open({ answer: () => flowOf() });
    const shown = await findCard();
    expect(within(shown).getByRole('button', { name: '展開細節' })).toBeInTheDocument();
    await again.user.click(within(shown).getByRole('button', { name: '展開細節' }));
    await waitFor(() => expect(shown).toHaveTextContent('最卡'));
    expect(localStorage.getItem(FOLDED)).toBeNull();
    again.unmount();
  });

  it('takes the keyboard where its rest does not all fit, to scroll it', async () => {
    const height = vi.spyOn(Element.prototype, 'scrollHeight', 'get').mockReturnValue(300);
    const view = await open({ answer: () => flowOf() });
    const rest = await within(await findCard()).findByRole('group', { name: '流動' });
    expect(rest).toHaveAttribute('tabindex', '0');
    expect(rest).toHaveTextContent('最卡');
    view.unmount();

    height.mockReturnValue(0);
    const roomy = await open({ answer: () => flowOf() });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('最卡'));
    expect(within(card).queryByRole('group')).toBeNull();
    roomy.unmount();
  });

  it('stays away from a goal none of whose tasks has started', async () => {
    const view = await open({ goal: goalIds.scroll });
    await waitFor(() => expect(view.call).toHaveBeenCalledWith('crew.goals', expect.anything()));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByRole('region', { name: '流動' })).toBeNull();
    expect(view.call).not.toHaveBeenCalledWith('crew.flow', expect.anything());
    view.unmount();
  });

  it('shows each account’s week, coloured only when it nearly runs out', async () => {
    const view = await open({
      answer: () => flowOf(),
      prepare: (crew) => {
        const research = crew.workers.find(
          (each) => 'account' in each.worker && each.worker.account === ids.research,
        );
        const week = research?.windows?.find((each) => each.window === 'weekly' && !each.name);
        if (!week) throw new Error('the sample has no week for Research');
        week.usedPercent = 97;
      },
    });
    const card = await findCard();
    const quota = await within(card).findByRole('region', { name: '各帳號週額度' });
    const rows = await within(quota).findAllByRole('listitem');
    const row = (name: string) => rows.find((each) => each.textContent?.startsWith(name));
    expect(rows.map((each) => each.textContent?.split(/\d/)[0])).toEqual([
      'Personal',
      'Research',
      'Work',
    ]);
    expect(row('Research')).toHaveAttribute('data-tone', 'warn');
    expect(row('Research')).toHaveTextContent('97');
    expect(row('Personal')).toHaveAttribute('data-tone', 'ok');
    expect(row('Work')).toHaveAttribute('data-tone', 'ok');
    view.unmount();
  });

  it('lists the first three things to decide about the goal, and how many more', async () => {
    const view = await open({ isShowcase: true });
    const { client } = view.connection;
    const { items } = await client.call('crew.inbox', { project: crewIds.app });
    const { tasks } = await client.call('crew.tasks', { project: crewIds.app });
    const mine = trayOf(items, tasks).filter((entry) => goalOfEntry(entry) === goalIds.signIn);
    expect(mine.length).toBeGreaterThan(3);
    const card = await findCard();
    const decide = await within(card).findByRole('region', { name: `等你決定 ${mine.length}` });
    await waitFor(() => expect(within(decide).getAllByRole('listitem')).toHaveLength(3));
    expect(
      within(decide).getByRole('button', { name: `還有 ${mine.length - 3} 件` }),
    ).toBeInTheDocument();
    view.unmount();
  });

  it('answers 駕駛員’s question in one press when its answers are few and short', async () => {
    const view = await open({
      prepare: (crew) => {
        const goal = crew.goal(goalIds.signIn);
        goal.asks = [
          {
            id: 'k00009',
            goal: goal.id,
            kind: 'question',
            text: '忘記密碼的信要不要附上登入裝置的資訊？',
            options: ['附上', '不附'],
            recommended: '附上',
            at: ago(50),
          },
        ];
      },
    });
    const card = await findCard();
    const decide = await within(card).findByRole('region', { name: /^等你決定/ });
    const row = (await within(decide).findByText('忘記密碼的信要不要附上登入裝置的資訊？')).closest(
      'li',
    );
    if (!row) throw new Error('no row for the question');
    await view.user.click(within(row).getByRole('button', { name: '附上' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.answerAsk', {
        goal: goalIds.signIn,
        ask: 'k00009',
        answer: '附上',
      }),
    );
    await waitFor(() =>
      expect(card).not.toHaveTextContent('忘記密碼的信要不要附上登入裝置的資訊？'),
    );
    view.unmount();
  });

  it('leads to the conversation where an account’s Codex asked, to answer it there', async () => {
    const view = await open({ prepare: (crew) => crew.showCodex('asking') });
    act(() => view.connection.scenarios.codex.play(2, 'signedIn'));
    const decide = await within(await findCard()).findByRole('region', { name: /^等你決定/ });
    const row = (await within(decide).findByText('在對話裡問了一件事，等你回答')).closest('li');
    if (!row) throw new Error('no row for the question');
    await view.user.click(within(row).getByRole('button', { name: '打開任務' }));
    await waitFor(() =>
      expect(view.router.state.location.search).toMatchObject({ task: codexIds.task }),
    );
    view.unmount();
  });
});

describe('the flow card in a short window', () => {
  const waits = (crew: MockCrew) => {
    crew.changeGoal(goalIds.signIn, { state: 'waiting' });
  };
  const fold = (card: HTMLElement) => within(card).getByRole('button', { name: /細節$/ });

  /** A window that tall, as a media query sees it; what it returns makes it another height. */
  function windowOf(height: number): (next: number) => void {
    let now = height;
    const listeners = new Set<() => void>();
    vi.spyOn(window, 'matchMedia').mockImplementation((query: string) => {
      const limit = /\(max-height: (\d+)px\)/.exec(query)?.[1];
      return {
        media: query,
        matches: limit !== undefined && now <= Number(limit),
        addEventListener: (_type: string, listener: () => void) => {
          if (limit !== undefined) listeners.add(listener);
        },
        removeEventListener: (_type: string, listener: () => void) => listeners.delete(listener),
      } as unknown as MediaQueryList;
    });
    return (next) =>
      act(() => {
        now = next;
        for (const listener of [...listeners]) listener();
      });
  }

  it('is one line in a short window, and as it was once the goal goes on', async () => {
    windowOf(760);
    const view = await open({ isShowcase: true, answer: () => flowOf(), prepare: waits });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('今天有 4 件合入工作分支，昨天 2 件'));
    expect(fold(card)).toHaveAttribute('aria-expanded', 'false');
    // What does not show is out of the keyboard's reach too.
    expect(within(card).getAllByRole('button')).toEqual([fold(card)]);
    expect(within(card).queryByRole('region')).toBeNull();

    act(() => {
      theCrew().changeGoal(goalIds.signIn, { state: 'running' });
    });
    expect(await within(card).findByRole('region', { name: /^等你決定/ })).toBeInTheDocument();
    expect(fold(card)).toHaveAttribute('aria-expanded', 'true');
    expect(localStorage.getItem(FOLDED)).toBeNull();
    view.unmount();
  });

  it.each([
    ['open', null],
    ['folded', '1'],
  ] as const)('opens when asked, and with room is as the person left it: %s', async (_, kept) => {
    if (kept !== null) localStorage.setItem(FOLDED, kept);
    const resize = windowOf(760);
    const view = await open({ answer: () => flowOf(), prepare: waits });
    const card = await findCard();
    await view.user.click(within(card).getByRole('button', { name: '展開細節' }));
    await waitFor(() => expect(card).toHaveTextContent('最卡'));
    expect(fold(card)).toHaveAttribute('aria-expanded', 'true');
    expect(localStorage.getItem(FOLDED)).toBe(kept);

    resize(900);
    expect(fold(card)).toHaveAttribute('aria-expanded', String(kept === null));
    // Opened for want of room, it was opened for that time only.
    resize(760);
    expect(fold(card)).toHaveAttribute('aria-expanded', 'false');
    expect(localStorage.getItem(FOLDED)).toBe(kept);
    view.unmount();
  });

  it.each([
    ['there is room for both', 900, waits],
    ['nothing waits for the person', 760, undefined],
  ] as const)('stays open, and folds for good when asked, while %s', async (_, height, prepare) => {
    windowOf(height);
    const view = await open({ answer: () => flowOf(), prepare });
    const card = await findCard();
    await waitFor(() => expect(card).toHaveTextContent('最卡'));
    await view.user.click(within(card).getByRole('button', { name: '收起細節' }));
    await waitFor(() => expect(card).not.toHaveTextContent('最卡'));
    expect(localStorage.getItem(FOLDED)).toBe('1');
    view.unmount();
  });

  /** The goal's page, in a short window unless `height` says another. */
  async function openPage(patch: Partial<CrewGoal> = {}, height = 760) {
    windowOf(height);
    const { connection, crew } = crewMock();
    crew.changeGoal(goalIds.signIn, patch);
    const view = renderWithProviders(<CrewPage />, {
      connection,
      path: `/team?goal=${goalIds.signIn}`,
      route: '/team',
    });
    const close = () => {
      view.unmount();
      connection.dispose();
    };
    return { lead: await findLead(), card: await findCard(), close, user: view.user };
  }

  it.each<[string, 'place' | 'box', () => Partial<CrewGoal>]>([
    [
      'a lead',
      'place',
      () => ({ state: 'waiting', chat: undefined, waiting: { reason: 'no_lead' } }),
    ],
    ['their word to go on', 'place', () => ({ state: 'waiting', chat: undefined })],
    ['a menu in its terminal to close', 'box', () => ({ menuSince: ago(4) })],
    [
      'their answer to 駕駛員',
      'box',
      () => ({
        asks: [
          {
            id: 'k00009',
            goal: goalIds.signIn,
            kind: 'question',
            text: '忘記密碼的信要不要附上登入裝置的資訊？',
            at: ago(50),
          },
        ],
      }),
    ],
  ])('is one line on the page while the goal waits for %s', async (_, where, patch) => {
    const { lead, card, close } = await openPage(patch());
    expect(lead).toHaveAttribute('data-waits', where);
    expect(fold(card)).toHaveAttribute('aria-expanded', 'false');
    close();
  });

  it('is one line on the page only as long as a card asks the person', async () => {
    const { lead, card, close } = await openPage();
    const key = leadChatKey(goalIds.signIn);
    await within(lead).findByRole('log');
    await waitFor(() => expect(useChatStore.getState().chats[key]?.isRunning).toBe(false));
    expect(lead).not.toHaveAttribute('data-waits');
    expect(fold(card)).toHaveAttribute('aria-expanded', 'true');

    const items = useChatStore.getState().chats[key]?.items ?? [];
    const ask: ChatItem = {
      kind: 'request',
      id: 'request-1',
      request: 'permission',
      tool: 'Bash',
      input: { command: 'npm test' },
      canRemember: false,
      state: 'pending',
      summary: '',
      suggestions: [],
    };
    act(() => addItems(key, ask));
    expect(lead).toHaveAttribute('data-waits', 'box');
    expect(fold(card)).toHaveAttribute('aria-expanded', 'false');

    act(() => patchChat(key, { items }));
    expect(lead).not.toHaveAttribute('data-waits');
    expect(fold(card)).toHaveAttribute('aria-expanded', 'true');
    close();
  });

  it.each([
    [900, 'false'],
    [960, 'true'],
  ] as const)(
    'gives a window of %i its room while the background tasks are listed',
    async (height, isOpen) => {
      const { lead, card, close, user } = await openPage({}, height);
      const key = leadChatKey(goalIds.signIn);
      await within(lead).findByRole('log');
      await waitFor(() => expect(useChatStore.getState().chats[key]?.isRunning).toBe(false));
      act(() => patchChat(key, { tasks: [SERVER] }));
      expect(fold(card)).toHaveAttribute('aria-expanded', 'true');

      await user.click(within(lead).getByRole('button', { name: '在等 1 個背景任務' }));
      expect(fold(card)).toHaveAttribute('aria-expanded', isOpen);
      await user.keyboard('{Escape}');
      expect(fold(card)).toHaveAttribute('aria-expanded', 'true');
      expect(localStorage.getItem(FOLDED)).toBeNull();
      close();
    },
  );
});
