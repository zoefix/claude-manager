// 交接頁, from a goal's menu: what a new lead conversation of the goal starts from (docs/crew.md
// 〈駕駛員對話〉).
import { screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goalIds, type MockCrew } from '@/ipc/mock/crew';
import type { CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findLead, findTask } from '../crewTestKit';

let dispose: (() => void) | null = null;

// The sample's answers are minutes old: just after midnight they would be yesterday's.
beforeEach(() => {
  localStorage.removeItem('cm:crew-place');
  const noon = new Date();
  noon.setHours(12, 0, 0, 0);
  vi.useFakeTimers({ toFake: ['Date'], shouldAdvanceTime: true });
  vi.setSystemTime(noon);
});

afterEach(() => {
  vi.useRealTimers();
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  dispose?.();
  dispose = null;
});

async function open(id: string, prepare?: (crew: MockCrew, goal: CrewGoal) => void) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  prepare?.(crew, crew.goal(id));
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${id}`,
    route: '/team',
    connection,
  });
  const lead = await findLead(crew.goal(id).title);
  return { ...rendered, crew, lead };
}

async function showHandover({ user, lead }: { user: UserEvent; lead: HTMLElement }) {
  await user.click(within(lead).getByRole('button', { name: '目標選項' }));
  await user.click(await screen.findByRole('menuitem', { name: '交接頁' }));
  return screen.findByRole('dialog', { name: '交接頁' });
}

describe('交接頁', () => {
  it('shows the switch planned ahead and the latest note whole, the earlier on request', async () => {
    const view = await open(goalIds.signIn);
    const sheet = await showHandover(view);
    const plan = await within(sheet).findByRole('region', {
      name: '即將改由 備援駕駛員 擔任駕駛員',
    });
    expect(plan).toHaveTextContent('目前駕駛員的額度快用完了。');
    expect(plan).toHaveTextContent('這一輪結束後，會請駕駛員寫交接筆記');
    expect(plan).toHaveTextContent(/最晚 \d{2}:\d{2} 換手/);

    const notes = within(sheet).getByRole('region', { name: '交接筆記' });
    expect(notes).toHaveTextContent('答應過使用者：鎖定時間照客服規定，定案前先問他。');
    expect(notes).toHaveTextContent('對話紀錄太大');
    const older = within(notes).getByRole('button', { name: '較早的 1 則筆記' });
    expect(older).toHaveAttribute('aria-expanded', 'false');
    await view.user.click(older);
    expect(older).toHaveAttribute('aria-expanded', 'true');
    expect(within(notes).getByText(/^忘記密碼流程做到一半/)).toBeVisible();
    view.unmount();
  });

  it('says how the rest of the goal stands', async () => {
    const view = await open(goalIds.signIn);
    const sheet = await showHandover(view);
    const section = (name: string) =>
      within(sheet).getByRole('region', { name: new RegExp(`^${name}`) });
    await within(sheet).findByRole('region', { name: '交接筆記' });
    expect(section('等你回覆')).toHaveTextContent('沒有等你回覆的事。');
    const watches = section('駕駛員的等候與計時');
    expect(watches).toHaveTextContent('再看一次預覽站台');
    expect(watches).toHaveTextContent('CI 跑完就併');
    expect(watches).toHaveTextContent(/最晚 /);
    expect(section('執行中的背景作業')).toHaveTextContent('cargo test -p auth');
    const answered = section('今天回覆過的');
    expect(answered).toHaveTextContent('回覆：先做 Google');
    expect(answered).toHaveTextContent('略過了');
    expect(section('今天合併的')).toHaveTextContent('登入改版：第 23 項');
    view.unmount();
  });

  // 09JFB2J1, SRPTGR5E.
  it('lists what members wait for and the hand-ins under way', async () => {
    const view = await open(goalIds.signIn, (crew) => crew.showOps());
    const sheet = await showHandover(view);
    const section = (name: string) =>
      within(sheet).getByRole('region', { name: new RegExp(`^${name}`) });
    await within(sheet).findByRole('region', { name: '交接筆記' });
    const waits = section('成員在等');
    expect(waits).toHaveTextContent('等設計稿匯出後切圖');
    expect(waits).toHaveTextContent('等設計稿');
    const handIns = section('交件中');
    expect(handIns).toHaveTextContent('忘記密碼信件範本');
    expect(handIns).toHaveTextContent('已交件，排第 2，MQ-142');
    await view.user.click(within(handIns).getByRole('button', { name: /^忘記密碼信件範本，/ }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '交接頁' })).toBeNull());
    await findTask('忘記密碼信件範本');
    view.unmount();
  });

  it('lists the goal’s open tasks by how they stand, each opening', async () => {
    const view = await open(goalIds.signIn);
    const sheet = await showHandover(view);
    const tasks = await within(sheet).findByRole('region', { name: /^任務/ });
    const group = (name: string) =>
      within(tasks).getByRole('list', { name: new RegExp(`^${name}`) });
    expect(group('等你決定')).toHaveTextContent('忘記密碼流程');
    expect(within(group('等待中')).getAllByRole('listitem')).toHaveLength(5);
    await view.user.click(within(tasks).getByRole('button', { name: '再顯示 1 個' }));
    expect(within(group('等待中')).getAllByRole('listitem')).toHaveLength(6);

    await view.user.click(within(tasks).getByRole('button', { name: /^登入頁表單樣式，/ }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '交接頁' })).toBeNull());
    await findTask('登入頁表單樣式');
    view.unmount();
  });

  it('says when there is nothing to hand over', async () => {
    const view = await open(goalIds.scroll);
    const sheet = await showHandover(view);
    expect(
      await within(sheet).findByRole('heading', { name: '還沒有要交接的事' }),
    ).toBeInTheDocument();
    view.unmount();
  });
});

describe('a large record', () => {
  it('says the lead writes a note, then goes on in a new conversation by itself', async () => {
    const { lead, unmount } = await open(goalIds.signIn, (_, goal) => {
      goal.record = { bytes: 620e6, limit: 1e9 };
    });
    expect(lead).toHaveTextContent('對話紀錄已有 620 MB：駕駛員寫好交接筆記後，會自動開新對話接手');
    expect(within(lead).getByRole('button', { name: '開新對話接手' })).toBeInTheDocument();
    unmount();
  });
});
