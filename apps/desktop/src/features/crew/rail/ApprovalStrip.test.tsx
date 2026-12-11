// Commands waiting for the person, decided together from the rail (docs/crew.md〈指令核准〉).
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goalIds } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findRail } from '../crewTestKit';
import { resetReplies } from './inbox/useReplies';
import { resetRailSearch } from './useTaskSearch';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetReplies();
  resetRailSearch();
  dispose?.();
  dispose = null;
});

/** The showcase, whose 部署登入頁預覽 and 登入頁檢查腳本 wait for the person's OK. */
function open() {
  const { connection, crew } = crewMock();
  crew.showOps();
  dispose = connection.dispose;
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  return { ...rendered, crew, call };
}

const trayOf = async (rail: HTMLElement) =>
  within(rail).findByRole('region', { name: /^等你決定，/ });

const approvalCard = (tray: HTMLElement, title: string) =>
  within(tray).getByRole('article', { name: `要你核准：${title}` });

/** What `crew.approveMany` was asked, its items in a fixed order. */
function asked(call: { mock: { calls: unknown[][] } }) {
  const [, params] = call.mock.calls.find(([method]) => method === 'crew.approveMany') ?? [];
  const { items = [], ...rest } = (params ?? {}) as { items?: { task: string }[] };
  return { ...rest, items: [...items].sort((a, b) => a.task.localeCompare(b.task)) };
}

describe('commands decided together', () => {
  it('picks every one that waits, and approves them once each is shown whole', async () => {
    const { user, call, crew } = open();
    const rail = await findRail();
    const tray = await trayOf(rail);
    await user.click(within(tray).getByRole('button', { name: '一起決定 2 個指令' }));
    for (const title of ['部署登入頁預覽', '登入頁檢查腳本']) {
      expect(
        within(approvalCard(tray, title)).getByRole('button', { pressed: true }),
      ).toBeInTheDocument();
    }
    const strip = within(rail).getByRole('group', { name: '要決定的指令' });
    expect(strip).toHaveTextContent('其中 2 個指令等你核准');
    const approve = within(strip).getByRole('button', { name: '核准所選的 2 個指令' });
    await waitFor(() => expect(approve).toHaveFocus());

    await user.keyboard('{Enter}');
    const dialog = await screen.findByRole('alertdialog', { name: '核准這 2 個指令？' });
    expect(dialog).toHaveTextContent('pnpm run deploy:preview -- --site sign-in');
    expect(dialog).toHaveTextContent('bash scripts/check-sign-in.sh --quick');
    expect(dialog).toHaveTextContent('腳本：已改動');
    expect(call).not.toHaveBeenCalledWith('crew.approveMany', expect.anything());

    await user.click(within(dialog).getByRole('button', { name: '核准 2 個' }));
    expect(await screen.findByText('核准了 2 個指令')).toBeInTheDocument();
    expect(asked(call)).toEqual({
      items: [
        { task: 'th0009', question: 'q2' },
        { task: 'th0014', question: 'q3' },
      ],
      approve: true,
    });
    expect(crew.task('th0009').state).toBe('working');
    expect(crew.task('th0014').state).toBe('working');
    await waitFor(() =>
      expect(within(rail).queryByRole('group', { name: '要決定的指令' })).toBeNull(),
    );
    expect(within(rail).queryByRole('article', { name: /^要你核准：/ })).toBeNull();
  });

  it('turns them down at once, and says why one that could not be was not', async () => {
    const { user, call, crew } = open();
    const rail = await findRail();
    const tray = await trayOf(rail);
    await user.click(within(tray).getByRole('button', { name: '一起決定 2 個指令' }));
    // Answered elsewhere meanwhile: the daemon refuses it alone.
    const elsewhere = crew.task('th0014').question;
    if (elsewhere) elsewhere.id = 'q9';
    const strip = within(rail).getByRole('group', { name: '要決定的指令' });
    await user.click(within(strip).getByRole('button', { name: '拒絕所選的 2 個指令' }));

    expect(await screen.findByText('拒絕了 1 個指令')).toBeInTheDocument();
    expect(screen.getByText('「登入頁檢查腳本」：這個問題已經回答過了')).toBeInTheDocument();
    expect(asked(call)).toEqual({
      items: [
        { task: 'th0009', question: 'q2' },
        { task: 'th0014', question: 'q3' },
      ],
      approve: false,
    });
    expect(crew.task('th0009').state).toBe('working');
    expect(crew.task('th0014').state).toBe('asking');
    // The one that did not go stays picked, to be looked at again.
    await waitFor(() => expect(strip).toHaveTextContent('其中 1 個指令等你核准'));
  });

  it('picks one card by its head with Shift, as a row is picked', async () => {
    const { user } = open();
    const rail = await findRail();
    const tray = await trayOf(rail);
    const card = approvalCard(tray, '登入頁檢查腳本');
    const head = within(card).getAllByRole('button')[0];
    if (!head) throw new Error('no head');
    await user.keyboard('{Shift>}');
    await user.click(head);
    await user.keyboard('{/Shift}');
    expect(head).toHaveAttribute('aria-pressed', 'true');
    const strip = within(rail).getByRole('group', { name: '要決定的指令' });
    expect(strip).toHaveTextContent('其中 1 個指令等你核准');
    expect(within(tray).queryByRole('button', { name: /^一起決定/ })).toBeNull();
    await user.click(head);
    expect(within(rail).queryByRole('group', { name: '要決定的指令' })).toBeNull();
  });
});
