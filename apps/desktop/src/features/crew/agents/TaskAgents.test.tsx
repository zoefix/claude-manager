import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findRail, rowOf, unfoldRail } from '../crewTestKit';
import { resetAgentsOpen } from './openAgents';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  act(() => resetAgentsOpen());
  dispose?.();
  dispose = null;
});

/** The rail with its working group open; the sample's 「登入狀態與權杖更新」 has many subagents. */
async function atWork() {
  const { connection } = crewMock();
  dispose = connection.dispose;
  const page = renderWithProviders(<CrewPage />, { path: '/team', route: '/team', connection });
  const rail = await findRail();
  await waitFor(() => expect(rail.querySelector('[data-group-head]')).not.toBeNull());
  await unfoldRail(rail, '進行中', page.user);
  return { ...page, rail };
}

const stripOf = (rail: HTMLElement, label: RegExp) =>
  within(rail).getByRole('button', { name: label });

it('says under a task’s row how its subagents go, beside the row rather than inside it', async () => {
  const { rail } = await atWork();
  const row = rowOf(rail, 't00003') as HTMLElement;
  const strip = stripOf(rail, /^3 個子代理執行中，9 個完成，1 個失敗$/);
  expect(strip).toHaveAttribute('aria-expanded', 'false');
  // The row stays one button that opens the task; the strip is no part of it.
  expect(row.contains(strip)).toBe(false);
  expect(row.querySelector('button')).toBeNull();
  expect(stripOf(rail, /^1 個子代理執行中，2 個完成$/)).toBeInTheDocument();
  // Not laid out to measure, it says the sentence (`stripForm.test.tsx` has the narrower forms).
  expect(strip).toHaveTextContent('3 個子代理執行中 · 9 個完成 · 1 個失敗');
  // A task without subagents has no strip.
  expect(within(rail).queryByRole('button', { name: /第三方登入.*子代理/ })).toBeNull();
});

it('opens the list on request: running ones first with what they do, six, then all', async () => {
  const { rail, user } = await atWork();
  const strip = stripOf(rail, /^3 個子代理執行中/);
  await user.click(strip);
  expect(strip).toHaveAttribute('aria-expanded', 'true');
  const list = await within(rail).findByRole('list', { name: '「登入狀態與權杖更新」的子代理' });
  const lines = within(list).getAllByRole('listitem');
  expect(lines).toHaveLength(6);
  expect(lines[0]).toHaveTextContent('Run the auth test suite');
  expect(lines[0]).toHaveTextContent('執行中');
  expect(lines[0]).toHaveTextContent('背景');
  expect(lines[0]).toHaveTextContent('31 步');
  expect(lines[0]).toHaveTextContent('Bash cargo test -p auth -- --nocapture');
  expect(lines[3]).toHaveTextContent('完成');
  await user.click(within(rail).getByRole('button', { name: '顯示全部（12）' }));
  expect(within(list).getAllByRole('listitem')).toHaveLength(12);
  expect(within(rail).getByText('還有 1 個較早結束的沒有列出')).toBeInTheDocument();
  // By keyboard as well; it closes as it opened.
  strip.focus();
  await user.keyboard('{Enter}');
  await waitFor(() => expect(strip).toHaveAttribute('aria-expanded', 'false'));
});

it('remembers an open list while the app runs, and the details show it too', async () => {
  const first = await atWork();
  await first.user.click(stripOf(first.rail, /^1 個子代理執行中/));
  first.unmount();
  dispose?.();
  const again = await atWork();
  expect(stripOf(again.rail, /^1 個子代理執行中/)).toHaveAttribute('aria-expanded', 'true');
  await again.user.click(rowOf(again.rail, 't00002') as HTMLElement);
  const details = await screen.findByRole('region', { name: '任務：登入頁表單樣式' });
  expect(
    within(details).getByRole('button', { name: '1 個子代理執行中，2 個完成' }),
  ).toHaveAttribute('aria-expanded', 'true');
});

it('counts the subagents running under a group in its heading', async () => {
  const { rail } = await atWork();
  const head = within(rail).getByRole('button', { name: /^進行中，/ });
  expect(head).toHaveAccessibleName('進行中，3 個任務，4 個子代理執行中');
  expect(head).toHaveTextContent('子代理 4');
  // A group with none running says nothing of them.
  expect(within(rail).getByRole('button', { name: /^待驗收，/ })).not.toHaveTextContent('子代理');
});

it('is walked to with the arrow keys from its row, and → opens it', async () => {
  const { rail, user } = await atWork();
  const row = rowOf(rail, 't00002') as HTMLElement;
  row.focus();
  await user.keyboard('{ArrowDown}');
  const strip = stripOf(rail, /^1 個子代理執行中/);
  expect(strip).toHaveFocus();
  await user.keyboard('{ArrowRight}');
  expect(strip).toHaveAttribute('aria-expanded', 'true');
  await user.keyboard('{ArrowLeft}');
  expect(strip).toHaveAttribute('aria-expanded', 'false');
  await user.keyboard('{ArrowLeft}');
  expect(row).toHaveFocus();
});
