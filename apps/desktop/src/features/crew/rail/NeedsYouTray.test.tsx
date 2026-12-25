import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { crewIds, goalIds, type MockCrew } from '@/ipc/mock/crew';
import { onceOnlyQuestion } from '@/ipc/mock/crew/approvalSamples';
import { ids } from '@/ipc/mock/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findRail, findTask, rowOf } from '../crewTestKit';
import { workerKey } from '../model/workers';
import { resetReplies } from './inbox/useReplies';
import { resetRailSearch } from './useTaskSearch';

let dispose: (() => void) | null = null;
const width = window.innerWidth;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetReplies();
  resetRailSearch();
  dispose?.();
  dispose = null;
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
});

function open(
  path = `/team?goal=${goalIds.signIn}`,
  { showcase = false, arrange }: { showcase?: boolean; arrange?: (crew: MockCrew) => void } = {},
) {
  const { connection, crew } = crewMock();
  if (showcase) crew.showOps();
  arrange?.(crew);
  dispose = connection.dispose;
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  return { ...rendered, crew, call };
}

/** A card of the tray, by what its head names. */
const card = async (rail: HTMLElement, name: RegExp) =>
  within(await within(rail).findByRole('region', { name: /^等你決定，/ })).findByRole('article', {
    name,
  });

describe('what waits for the person', () => {
  it('answers a member’s question in one press', async () => {
    const { user, call, crew } = open();
    const rail = await findRail();
    const question = await card(rail, /^提問：忘記密碼流程/);
    await user.click(within(question).getByRole('button', { name: '寄信' }));
    expect(call).toHaveBeenCalledWith('crew.answer', {
      task: 't00001',
      question: 'q1',
      answer: '寄信',
    });
    await waitFor(() =>
      expect(within(rail).queryByRole('article', { name: /^提問：/ })).toBeNull(),
    );
    expect(crew.task('t00001').state).toBe('working');
  });

  it('sends the person’s own words by Return', async () => {
    const { user, call } = open();
    const question = await card(await findRail(), /^提問：忘記密碼流程/);
    await user.click(within(question).getByRole('button', { name: '回答…' }));
    const box = within(question).getByRole('textbox', { name: '回答「忘記密碼流程」的問題' });
    expect(box).toHaveFocus();
    await user.type(box, '先做寄信{Enter}');
    expect(call).toHaveBeenCalledWith('crew.answer', {
      task: 't00001',
      question: 'q1',
      answer: '先做寄信',
    });
  });

  it('says so when it was answered elsewhere, and reads what still waits', async () => {
    const { user, call, crew } = open();
    const question = await card(await findRail(), /^提問：忘記密碼流程/);
    const asked = crew.task('t00001').question;
    if (asked) asked.id = 'q9';
    await user.click(within(question).getByRole('button', { name: '簡訊' }));
    expect(await screen.findByText('這個問題已經回答過了')).toBeInTheDocument();
    await waitFor(() => expect(call).toHaveBeenCalledWith('crew.inbox', expect.anything()));
  });

  it('leads to the conversation where an account’s Codex asked, to answer it there', async () => {
    const { user, connection } = open(undefined, { arrange: (crew) => crew.showCodex('asking') });
    act(() => connection.scenarios.codex.play(2, 'signedIn'));
    const question = await card(await findRail(), /^提問：登入回呼頁/);
    expect(question).toHaveTextContent('在對話裡問了一件事，等你回答');
    expect(within(question).queryByRole('button', { name: '回答…' })).toBeNull();
    await user.click(within(question).getByRole('button', { name: '打開任務' }));
    expect(await findTask('登入回呼頁')).toBeInTheDocument();
  });

  it('approves a command, with a word to it', async () => {
    const { user, call } = open(undefined, { showcase: true });
    const approval = await card(await findRail(), /^要你核准：部署登入頁預覽/);
    expect(approval).toHaveTextContent('pnpm run deploy:preview -- --site sign-in');
    await user.click(within(approval).getByRole('button', { name: '加一句話' }));
    await user.type(within(approval).getByRole('textbox', { name: '加一句話' }), '只部署預覽');
    await user.click(
      within(approval).getByRole('button', { name: '核准「部署登入頁預覽」的指令' }),
    );
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q2',
      approve: true,
      note: '只部署預覽',
    });
  });

  it('names what a command to approve hides, as the task’s card does', async () => {
    open(undefined, {
      showcase: true,
      arrange: (crew) => {
        const asked = crew.task('th0009').question;
        if (asked) asked.command = 'pnpm run deploy:preview‮ -- --site sign-in';
      },
    });
    const approval = await card(await findRail(), /^要你核准：部署登入頁預覽/);
    expect(approval).toHaveTextContent('pnpm run deploy:preview⟨U+202E⟩ -- --site⟨U+00A0⟩sign-in');
    expect(approval).toHaveTextContent('指令裡有看不見的字元，已經標出來，請看清楚。');
  });

  it('leads with what is said of a command 駕駛員 passed on, and may approve it for the task', async () => {
    const { user, call } = open(undefined, {
      showcase: true,
      arrange: (crew) => {
        const asked = crew.task('th0009').question;
        if (!asked) return;
        asked.to = 'lead';
        asked.summary = '只把 dist/ 上傳到預覽站台，不動正式站。';
        asked.passedOn = {
          at: new Date(crew.runtime.now()).toISOString(),
          advice: { approve: false, note: '預覽站台今天在維護' },
        };
      },
    });
    const approval = await card(await findRail(), /^要你核准：部署登入頁預覽/);
    expect(approval).toHaveTextContent('前端的說明只把 dist/ 上傳到預覽站台，不動正式站。');
    expect(approval).toHaveTextContent('駕駛員建議不核准預覽站台今天在維護');
    expect(approval).not.toHaveTextContent('pnpm run deploy:preview');
    await user.click(within(approval).getByRole('button', { name: '顯示完整指令' }));
    expect(approval).toHaveTextContent('pnpm run deploy:preview -- --site sign-in');
    await user.click(
      within(approval).getByRole('checkbox', { name: '這個任務之後再跑同一條指令，也直接核准' }),
    );
    await user.click(
      within(approval).getByRole('button', { name: '核准「部署登入頁預覽」的指令' }),
    );
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q2',
      approve: true,
      always: true,
    });
  });

  it('approves a command whose script was not read for this once, and says so', async () => {
    const { user, call } = open(undefined, {
      showcase: true,
      arrange: (crew) => {
        const task = crew.task('th0009');
        task.question = onceOnlyQuestion(new Date(crew.runtime.now()).toISOString());
      },
    });
    const approval = await card(await findRail(), /^要你核准：部署登入頁預覽/);
    expect(approval).toHaveTextContent('只核准這一次：這條指令會執行腳本，下次再跑還會問你。');
    expect(within(approval).queryByRole('checkbox', { name: /直接核准/ })).toBeNull();
    await user.click(
      within(approval).getByRole('button', { name: '核准「部署登入頁預覽」的指令' }),
    );
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q4',
      approve: true,
    });
  });

  it('hands in what 駕駛員 merged only once the person says so, naming the command', async () => {
    const { user, call } = open(undefined, {
      showcase: true,
      arrange: (crew) => {
        const project = crew.project(crewIds.app);
        project.askBeforeLanding = true;
        project.handIn = { command: 'scripts/submit.sh\u200B --queue main' };
        crew.handInAsks.set('th0010', new Date(crew.runtime.now() - 60_000).toISOString());
      },
    });
    const handIn = await card(await findRail(), /^交件：改版登入頁版面/);
    expect(handIn).toHaveTextContent('駕駛員想交件，這個專案要先問你。');
    expect(handIn).toHaveTextContent('scripts/submit.sh⟨U+200B⟩ --queue main');
    expect(handIn).toHaveTextContent('指令裡有看不見的字元，已經標出來，請看清楚。');
    expect(call).not.toHaveBeenCalledWith('crew.mergeTasks', expect.anything());
    await user.click(within(handIn).getByRole('button', { name: '交件「改版登入頁版面」' }));
    expect(call).toHaveBeenCalledWith('crew.mergeTasks', { tasks: ['th0010'] });
    const rail = await findRail();
    await waitFor(() =>
      expect(within(rail).queryByRole('article', { name: /^交件：/ })).toBeNull(),
    );
  });

  it('has an account whose organization’s settings do not load tried at once', async () => {
    const { user, call } = open(undefined, {
      arrange: (crew) => {
        const found = crew.workers.find((each) => workerKey(each.worker) === `account:${ids.work}`);
        if (found) Object.assign(found, { state: 'unavailable', problem: 'org_settings' });
      },
    });
    const rail = await findRail();
    const settings = await card(rail, /^組織設定/);
    expect(settings).toHaveTextContent(
      'Work 的 Claude 載入不了組織要求的設定。通常是網路或代理伺服器連不到 Anthropic，或是要重新登入',
    );
    expect(settings).toHaveTextContent('它會自己再試，也可以按「現在試試」。');
    await user.click(within(settings).getByRole('button', { name: '現在試試' }));
    expect(call).toHaveBeenCalledWith('crew.endRest', { helper: ids.work });
    await waitFor(() =>
      expect(within(rail).queryByRole('article', { name: /^組織設定/ })).toBeNull(),
    );
  });

  it('takes 駕駛員’s questions over its box or in the tray, and a report’s line', async () => {
    const { user, call } = open(undefined, { showcase: true });
    const rail = await findRail();
    const asks = await screen.findByRole('region', { name: '駕駛員的問題' });
    await user.click(within(asks).getByRole('button', { name: /^附上/ }));
    expect(call).toHaveBeenCalledWith('crew.answerAsk', {
      goal: goalIds.signIn,
      ask: 'k00001',
      answer: '附上',
    });
    await waitFor(() => expect(screen.queryByRole('region', { name: '駕駛員的問題' })).toBeNull());
    expect(within(rail).queryByRole('article', { name: /^駕駛員的問題/ })).toBeNull();
    const report = await card(rail, /^給你的話/);
    await user.click(within(report).getByRole('button', { name: '知道了' }));
    expect(call).toHaveBeenCalledWith('crew.dismissAsk', { goal: goalIds.signIn, ask: 'k00002' });
  });

  it('keeps its count in sight while a task shows at the side', async () => {
    const { user } = open('/team?task=t00002');
    await findTask('登入頁表單樣式');
    await user.click(await screen.findByRole('button', { name: /^還有 2 件等你決定/ }));
    const rail = await findRail();
    expect(await card(rail, /^提問：忘記密碼流程/)).toBeInTheDocument();
  });
});

describe('while the lineup is shown', () => {
  it('says how much waits and goes back to the list', async () => {
    const { user } = open('/team?tab=lineup');
    await user.click(await screen.findByRole('button', { name: /^還有 2 件等你決定/ }));
    expect(await card(await findRail(), /^提問：忘記密碼流程/)).toBeInTheDocument();
  });
});

describe('searching the tasks', () => {
  it('finds one by its number or what it changes, over every group', async () => {
    const { user } = open(undefined, { showcase: true });
    const rail = await findRail();
    await waitFor(() => expect(rail.querySelector('[data-group-head]')).not.toBeNull());
    await user.click(within(rail).getByRole('button', { name: '搜尋' }));
    const field = within(rail).getByRole('textbox', { name: '搜尋單號、檔名或文字' });
    expect(field).toHaveFocus();
    await user.type(field, '#482');
    await waitFor(() => expect(rowOf(rail, 't00003')).not.toBeNull());
    expect(rowOf(rail, 't00002')).toBeNull();
    await user.clear(field);
    await user.type(field, 'apps/desktop/src/features/auth');
    await waitFor(() => expect(rowOf(rail, 't00002')).not.toBeNull());
    await user.clear(field);
    await user.type(field, '找不到的字');
    expect(await within(rail).findByText('沒有符合的任務')).toBeInTheDocument();
  });

  it('opens by / and goes away by Escape', async () => {
    const { user } = open();
    const rail = await findRail();
    await waitFor(() => expect(rail.querySelector('[data-group-head]')).not.toBeNull());
    (rail.querySelector('[data-group-head]') as HTMLElement).focus();
    await user.keyboard('/');
    const field = within(rail).getByRole('textbox', { name: '搜尋單號、檔名或文字' });
    expect(field).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(within(rail).queryByRole('textbox', { name: '搜尋單號、檔名或文字' })).toBeNull();
  });
});

describe('a narrow window', () => {
  it('counts everything that waits on the way back to the list', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 960 });
    open(undefined, { showcase: true });
    const toggle = await screen.findByRole('button', { name: /^任務，\d+ 個等你$/ });
    const count = Number(toggle.getAttribute('aria-label')?.match(/\d+/)?.[0]);
    expect(count).toBeGreaterThan(2);
  });
});
