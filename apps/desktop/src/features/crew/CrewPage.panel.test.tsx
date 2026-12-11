import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import notes from '@/features/claudeChat/crew/mergeNotes.json';
import { renderWithProviders } from '@/test/renderWithProviders';
import { resetSeen } from './attention/seenStore';
import { CrewPage } from './CrewPage';
import { crewMock, findLead, findRail, findTask, rowOf, unfoldRail } from './crewTestKit';

let dispose: (() => void) | null = null;
const width = window.innerWidth;

beforeEach(() => {
  localStorage.removeItem('cm:crew-place');
  resetSeen(Date.now() - 60 * 60_000);
});
afterEach(() => {
  dispose?.();
  dispose = null;
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
});

function open(path = '/team') {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const rendered = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  return { ...rendered, connection, crew };
}

const press = async (element: Element | null, user = userEvent.setup()) => {
  expect(element).not.toBeNull();
  await user.click(element as Element);
};

describe('the task list', () => {
  it('pins what waits for the person on top, folds the rest and says each in one line', async () => {
    const { user } = open();
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00001')).not.toBeNull());
    const heads = within(rail)
      .getAllByRole('heading', { level: 3 })
      .map((head) => head.textContent);
    // A member’s question and 駕駛員’s lineup suggestion wait for the person; the tasks at work
    // run 4 subagents between them.
    expect(heads).toEqual([
      '等你決定2',
      '進行中子代理 43',
      '待驗收1',
      '停下了1',
      '等待中6',
      '已關閉23',
    ]);
    const working = rowOf(rail, 't00003') as HTMLElement;
    expect(working).toHaveTextContent('進行中');
    expect(within(working).getByTitle('執行 cargo test -p auth')).toBeInTheDocument();
    expect(working).toHaveTextContent('#482');
    // A long group starts as its count; its rows are drawn once it opens.
    expect(rowOf(rail, 't00007')).toBeNull();
    await unfoldRail(rail, '等待中', user);
    expect(rowOf(rail, 't00007')).toHaveTextContent('等「登入頁表單樣式」等 2 個任務');
    expect(rowOf(rail, 't00012')).toHaveTextContent('文件已暫停');
  });

  it('folds what waits for the same thing into one row that opens', async () => {
    const { user } = open();
    const rail = await findRail();
    await unfoldRail(rail, '等待中', user);
    const fold = await within(rail).findByRole('button', { name: /^3 個任務/ });
    expect(rowOf(rail, 't00008')).toBeNull();
    await user.click(fold);
    expect(fold).toHaveAttribute('aria-expanded', 'true');
    expect(rowOf(rail, 't00008')).toHaveTextContent('鍵盤操作測試');
  });

  it('keeps one member’s tasks only, by its chip', async () => {
    const { user } = open();
    const rail = await findRail();
    const chip = await within(rail).findByRole('button', { name: '前端，2 個任務' });
    await user.click(chip);
    expect(rowOf(rail, 't00002')).not.toBeNull();
    expect(rowOf(rail, 't00003')).toBeNull();
    await user.click(chip);
    expect(rowOf(rail, 't00003')).not.toBeNull();
  });

  it('draws a page of a large group and the next on request', async () => {
    const { connection, crew } = crewMock();
    dispose = connection.dispose;
    crew.addTasks(90, 't00004', (index) => `大量任務 ${index + 1}`);
    const { user } = renderWithProviders(<CrewPage />, {
      path: '/team',
      route: '/team',
      connection,
    });
    const rail = await findRail();
    await unfoldRail(rail, '進行中', user);
    const more = await within(rail).findByRole('button', { name: '再顯示，還有 53 個' });
    const shown = () => rail.querySelectorAll('[data-task-open]').length;
    const before = shown();
    await user.click(more);
    expect(shown()).toBe(before + 40);
    expect(within(rail).getByRole('button', { name: '再顯示，還有 13 個' })).toBeInTheDocument();
  });

  it('opens 已關閉 on request, reads it by pages and finds what is closed', async () => {
    const { connection, crew } = crewMock();
    dispose = connection.dispose;
    crew.addTasks(60, 't00035', (index) => `舊任務 ${index + 1}`);
    const { user } = renderWithProviders(<CrewPage />, {
      path: '/team',
      route: '/team',
      connection,
    });
    const rail = await findRail();
    await user.click(await within(rail).findByRole('button', { name: /^已關閉/ }));
    await waitFor(() => expect(rowOf(rail, 't00013')).toHaveTextContent('做完未驗收'));
    const closed = within(rail).getByRole('region', { name: '已關閉' });
    const shown = () => closed.querySelectorAll('[data-task-open]').length;
    expect(shown()).toBe(50);
    await user.click(within(closed).getByRole('button', { name: '再顯示' }));
    await waitFor(() => expect(shown()).toBe(83));
    await user.click(within(rail).getByRole('button', { name: '搜尋' }));
    await user.type(
      within(rail).getByRole('textbox', { name: '搜尋單號、檔名或文字' }),
      '第 22 項',
    );
    const found = await within(rail).findByRole('region', { name: '已關閉1' });
    await waitFor(() => expect(found.querySelectorAll('[data-task-open]')).toHaveLength(1));
    expect(found).toHaveTextContent('登入改版：第 22 項');
    // Escape empties the words, then puts the search away.
    await user.keyboard('{Escape}');
    await user.keyboard('{Escape}');
    expect(within(rail).queryByRole('textbox', { name: '搜尋單號、檔名或文字' })).toBeNull();
    expect(within(rail).getByRole('button', { name: '搜尋' })).toHaveFocus();
  });

  it('marks a result not looked at until its task is opened', async () => {
    const { user } = open();
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00006')).toHaveAccessibleName(/有新結果/));
    await press(rowOf(rail, 't00006'), user);
    const view = await findTask('登入失敗次數限制');
    await user.click(within(view).getByRole('button', { name: '任務' }));
    const again = await findRail();
    expect(rowOf(again, 't00006')).not.toHaveAccessibleName(/有新結果/);
  });
});

describe('a task at the side', () => {
  it('takes the list’s place with 駕駛員 still in view, and goes back to its row', async () => {
    const { user } = open();
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00002')).not.toBeNull());
    await press(rowOf(rail, 't00002'), user);
    const view = await findTask('登入頁表單樣式');
    expect(screen.queryByRole('complementary', { name: '任務' })).toBeNull();
    expect(await findLead()).toBeInTheDocument();
    await user.click(within(view).getByRole('button', { name: '任務' }));
    const again = await findRail();
    await waitFor(() => expect(rowOf(again, 't00002')).toHaveFocus());
  });

  it('opens in the middle by ⌘-click, the list beside it, with a way back to 駕駛員', async () => {
    const { user, router } = open();
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00002')).not.toBeNull());
    const row = rowOf(rail, 't00002') as HTMLElement;
    fireEvent.pointerDown(row, { metaKey: true, button: 0, pointerType: 'mouse' });
    fireEvent.pointerUp(row, { metaKey: true, button: 0, pointerType: 'mouse' });
    fireEvent.click(row, { metaKey: true, detail: 1 });
    const view = await findTask('登入頁表單樣式');
    expect(view).toHaveAttribute('data-at', 'middle');
    expect(await findRail()).toBeInTheDocument();
    expect(rowOf(await findRail(), 't00002')).toHaveAttribute('aria-current', 'true');
    expect(screen.queryByRole('region', { name: /^駕駛員對話/ })).toBeNull();
    expect(router.state.location.search).toMatchObject({ task: 't00002', at: 'middle' });
    await user.click(within(view).getByRole('button', { name: /^駕駛員：登入頁改版/ }));
    expect(await findLead()).toBeInTheDocument();
  });

  it('moves between the side and the middle', async () => {
    const { user } = open('/team?task=t00003');
    const view = await findTask('登入狀態與權杖更新');
    expect(view).toHaveAttribute('data-at', 'side');
    await user.click(within(view).getByRole('button', { name: '在中間打開' }));
    const middle = await findTask('登入狀態與權杖更新');
    expect(middle).toHaveAttribute('data-at', 'middle');
    await user.click(within(middle).getByRole('button', { name: '移到側邊' }));
    expect(await findTask('登入狀態與權杖更新')).toHaveAttribute('data-at', 'side');
  });

  it('switches to a task looked at lately', async () => {
    const { user } = open('/team?task=t00002');
    await findTask('登入頁表單樣式');
    await user.click(screen.getByRole('button', { name: '任務' }));
    const rail = await findRail();
    await press(rowOf(rail, 't00003'), user);
    const view = await findTask('登入狀態與權杖更新');
    await user.click(within(view).getByRole('button', { name: '最近看過' }));
    await user.click(await screen.findByRole('menuitem', { name: /^登入頁表單樣式/ }));
    expect(await findTask('登入頁表單樣式')).toBeInTheDocument();
  });

  it('draws an account’s conversation and an agent’s work', async () => {
    const { user } = open('/team?task=t00002');
    const account = await findTask('登入頁表單樣式');
    expect(await within(account).findByText(/表單的欄位與錯誤訊息/)).toBeInTheDocument();
    expect(within(account).getByRole('radio', { name: '終端機' })).toBeInTheDocument();
    await user.click(within(account).getByRole('button', { name: '任務' }));
    await press(rowOf(await findRail(), 't00003'), user);
    const agent = await findTask('登入狀態與權杖更新');
    expect(await within(agent).findByText(/我先看現有的程式與測試/)).toBeInTheDocument();
    expect(within(agent).queryByRole('radio', { name: '終端機' })).toBeNull();
  });

  it('says the speed it runs at, above the standard one only', async () => {
    const { user } = open('/team?task=t00003');
    const fast = await findTask('登入狀態與權杖更新');
    expect(await within(fast).findByText('Fast')).toBeInTheDocument();
    await user.click(within(fast).getByRole('button', { name: '任務' }));
    await press(rowOf(await findRail(), 't00002'), user);
    expect(await findTask('登入頁表單樣式')).not.toHaveTextContent('Fast');
  });

  it('shows what a task that has not started was asked', async () => {
    open('/team?task=t00007');
    const view = await findTask('登入流程測試');
    expect(await within(view).findByText(/登入流程測試。做完跑測試並回報/)).toBeInTheDocument();
  });

  it('says in the finished group that old tasks left their work folders', async () => {
    const { user, crew } = open();
    for (const project of crew.projects) crew.leaveOld(project.id, 2);
    const rail = await findRail();
    const head = await within(rail).findByRole('button', { name: /^已關閉/ });
    // The app remembers that another test opened it.
    if (head.getAttribute('aria-expanded') === 'false') await user.click(head);
    expect(await within(rail).findByText('2 個舊任務還留著工作資料夾')).toBeInTheDocument();
    await user.click(within(rail).getByRole('button', { name: '查看' }));
    const sheet = await screen.findByRole('dialog', { name: '舊任務的工作資料夾' });
    expect(within(sheet).getAllByRole('listitem')).toHaveLength(2);
  });

  it('says why a closed one’s work folder is still there, with the daemon’s words a press away', async () => {
    const { crew, user } = open('/team?task=t00013');
    crew.kept.set('t00013', notes.keptAsked);
    act(() => {
      crew.changeTask('t00013', { worktree: '/Users/me/app/.claude/worktrees/cm-a-t00013' });
    });
    const line = await screen.findByText('工作資料夾還留著：關閉時要求保留');
    const original = within(line).getByRole('button', { name: '原文' });
    await user.click(original);
    expect(line).toHaveTextContent(`工作資料夾還留著：${notes.keptAsked}`);
    expect(original).toHaveAttribute('aria-pressed', 'true');
  });

  it('copies its branch and hands it to another member', async () => {
    const { user, crew } = open('/team?task=t00006');
    const view = await findTask('登入失敗次數限制');
    await user.click(within(view).getByRole('button', { name: '更多' }));
    expect(await screen.findByRole('menuitem', { name: /複製分支名稱/ })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await user.click(within(view).getByRole('button', { name: '換人' }));
    const item = await screen.findByRole('menuitem', { name: /^調研/ });
    expect(item).toHaveTextContent('Gemini · 有空');
    await user.click(item);
    await waitFor(() => expect(view).toHaveTextContent('調研 · Gemini'));
    expect(crew.handlers()['crew.taskDetail']({ task: 't00006' })).toMatchObject({
      task: { memberName: '調研', state: 'working' },
    });
  });
});

describe('a narrow window', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 960 });
  });

  it('opens the list as a drawer, gives the keyboard back, and Escape closes it', async () => {
    const { user, container } = open();
    const toggle = await screen.findByRole('button', { name: '任務，2 個等你' });
    expect(container.querySelector('[data-panel="drawer"]')).not.toBeNull();
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const rail = await findRail();
    await waitFor(() => expect(rail.parentElement?.closest('[tabindex="-1"]')).toHaveFocus());
    await user.keyboard('{Escape}');
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(toggle).toHaveFocus();
  });

  it('opens a task’s drawer by itself, and back shows the list', async () => {
    const { user, container } = open('/team?task=t00001');
    const view = await findTask('忘記密碼流程');
    expect(container.querySelector('[data-side="panel"]')).not.toBeNull();
    await user.click(within(view).getByRole('button', { name: '任務' }));
    expect(await findRail()).toBeInTheDocument();
    expect(container.querySelector('[data-side="panel"]')).not.toBeNull();
  });

  it('is a column again once the window is wide', async () => {
    const { container } = open();
    await screen.findByRole('button', { name: '任務，2 個等你' });
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1440 });
    act(() => {
      window.dispatchEvent(new Event('resize'));
    });
    expect(container.querySelector('[data-panel="drawer"]')).toBeNull();
    expect(screen.queryByRole('button', { name: '任務，2 個等你' })).toBeNull();
  });
});

describe('a folder wider than the project', () => {
  it('is named whole on the task and given by one press', async () => {
    const { connection, crew } = open();
    const [folder] = await connection.client.call('folder.list', null);
    const account = crew.workers.flatMap((each) =>
      'account' in each.worker ? [each.worker.account] : [],
    )[0];
    if (!folder || !account) throw new Error('the sample has no folder or account');
    const rail = await findRail();
    await unfoldRail(rail, '等待中');
    await waitFor(() => expect(rowOf(rail, 't00007')).not.toBeNull());
    await press(rowOf(rail, 't00007'));
    act(() => {
      crew.changeTask('t00007', {
        state: 'waiting',
        next: 'you',
        worker: { account },
        workerName: 'Personal',
        wait: {
          reason: 'folder',
          wider: { folder: folder.id, path: folder.path, account, name: 'Personal' },
        },
      });
    });
    const about = await screen.findByText((text) => text.includes(`專案在「${folder.path}」裡面`));
    expect(about).toBeVisible();
    expect(screen.getByTitle('Personal 還不能用專案的資料夾')).toBeVisible();
    await press(screen.getByRole('button', { name: /^讓 Personal 使用/ }));
    await waitFor(async () => {
      const [now] = await connection.client.call('folder.list', null);
      expect(now?.instances).toContain(account);
    });
    await waitFor(() => expect(screen.queryByRole('button', { name: /使用「/ })).toBeNull());
  });
});
