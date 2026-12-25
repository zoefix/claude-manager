// Which sign-in members and leads work with, and the authorization one may wait for
// (docs/engines.md): on the card, in the task list and for a goal.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { goalIds } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { needsYouIn } from './attention/useNeedsYouCount';
import { CrewPage } from './CrewPage';
import { crewMock, findRail, unfoldRail } from './crewTestKit';
import { cardLabel, findCard, memberOf, resetCrew } from './lineup/testKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetCrew();
  dispose?.();
  dispose = null;
});

function open(
  which: MockEngineCase,
  path: string,
  prepare?: (connection: MockConnection) => Promise<unknown>,
) {
  const { connection } = crewMock();
  connection.scenarios.engines(2, which);
  const call = vi.spyOn(connection.client, 'call');
  const render = () => {
    const view = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
    dispose = view.unmount;
    return { ...view, call };
  };
  return prepare ? prepare(connection).then(render) : Promise.resolve(render());
}

const lineup = `/team?tab=lineup`;
const editor = () => screen.findByRole('dialog', { name: '「前端」的設定' });

async function authorize(user: Awaited<ReturnType<typeof open>>['user']) {
  const sheet = await screen.findByRole('dialog', { name: '授權桌面版的帳號' });
  await user.type(await within(sheet).findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
}

describe('a member that waits for an authorization', () => {
  it('says so on its card, with the way to it, and works once it is given', async () => {
    const { user, call } = await open('desktopOnly', lineup);
    await waitFor(() => expect(cardLabel('前端')).toContain('要授權一次'));
    const card = (await findCard('前端')).closest('li') as HTMLElement;
    await user.click(await within(card).findByRole('button', { name: '授權 Personal 的桌面版' }));
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: expect.any(String),
      engine: 'desktop',
    });
    await authorize(user);
    await waitFor(() => expect(cardLabel('前端')).not.toContain('要授權一次'));
    expect(within(card).queryByRole('button', { name: '授權 Personal 的桌面版' })).toBeNull();
  });

  it('does not, by the sign-in its account works with', async () => {
    await open('bothUnauthorized', lineup);
    await findCard('前端');
    await waitFor(() => expect(cardLabel('前端')).toContain('等你回答'));
    expect(cardLabel('前端')).not.toContain('要授權一次');
  });

  it('does by the engine of its own card, though the account works with the other', async () => {
    await open('bothUnauthorized', lineup, async ({ client }) => {
      const member = { name: '前端', seats: 2, engine: 'desktop' as const };
      const card = (await client.call('crew.projects', null))[0]?.members.find(
        (each) => each.id === crewIds.frontend,
      );
      if (!card) throw new Error('no 前端');
      await client.call('crew.updateMember', {
        project: crewIds.app,
        id: card.id,
        member: { ...member, worker: card.worker },
      });
    });
    await waitFor(() => expect(cardLabel('前端')).toContain('要授權一次'));
    expect(cardLabel('前端')).toContain('引擎：桌面版');
    expect(cardLabel('駕駛員')).not.toContain('要授權一次');
  });
});

describe('a card’s engine', () => {
  it('follows its account, says whose that is, and keeps another', async () => {
    const { user, connection } = await open('both', lineup);
    await user.click(await findCard('前端'));
    const box = await editor();
    const group = within(box).getByRole('radiogroup', { name: '引擎' });
    expect(within(group).getByRole('radio', { name: '跟隨帳號' })).toBeChecked();
    expect(within(box).getByText('CLI · hello@example.net')).toBeVisible();
    await user.click(within(group).getByRole('radio', { name: '桌面版' }));
    expect(await within(box).findByText('studio@example.com')).toBeVisible();
    await waitFor(async () =>
      expect((await memberOf(connection, crewIds.frontend))?.engine).toBe('desktop'),
    );
    await user.click(within(group).getByRole('radio', { name: '跟隨帳號' }));
    await waitFor(async () =>
      expect((await memberOf(connection, crewIds.frontend))?.engine).toBeUndefined(),
    );
  });

  it('is marked on the card only while it is not the account’s', async () => {
    const { user } = await open('both', lineup);
    await user.click(await findCard('前端'));
    const group = within(await editor()).getByRole('radiogroup', { name: '引擎' });
    await user.click(within(group).getByRole('radio', { name: 'CLI' }));
    await waitFor(() => expect(cardLabel('前端')).not.toContain('引擎：'));
    await user.click(within(group).getByRole('radio', { name: '桌面版' }));
    await waitFor(() => expect(cardLabel('前端')).toContain('引擎：桌面版'));
  });

  it('is an account’s only', async () => {
    const { user } = await open('both', lineup);
    await user.click(await findCard('後端'));
    const box = await screen.findByRole('dialog', { name: '「後端」的設定' });
    expect(within(box).queryByRole('radiogroup', { name: '引擎' })).toBeNull();
  });

  it('has nothing to choose where both are one sign-in', async () => {
    const { user } = await open('same', lineup);
    await user.click(await findCard('前端'));
    expect(within(await editor()).queryByRole('radiogroup', { name: '引擎' })).toBeNull();
  });
});

describe('what waits for an authorization', () => {
  it('is the person’s in the task list, with the way to it at the end of its line', async () => {
    const { user } = await open('desktopOnly', `/team?goal=${goalIds.signIn}`);
    const rail = await findRail();
    // The tray asks for the authorization once; the task is listed with the others that wait.
    const tray = await within(rail).findByRole('region', { name: /^等你決定，/ });
    expect(tray).toHaveTextContent('Personal 的 Claude 要授權一次才能做事');
    expect(tray).not.toHaveTextContent('要重新登入');
    await unfoldRail(rail, '等待中', user);
    const row = await within(rail).findByRole('button', { name: /^登入頁無障礙檢查.*要授權一次/ });
    const item = row.closest('li') as HTMLElement;
    await user.click(await within(item).findByRole('button', { name: '授權 Personal 的桌面版' }));
    await authorize(user);
    await waitFor(() => expect(within(rail).queryByText(/要授權一次/)).toBeNull());
  });

  it('counts as 「需要你」, a goal’s lead too', async () => {
    const { connection } = await open('desktopOnly', `/team?goal=${goalIds.release}`);
    const goals = await connection.client.call('crew.goals', { project: crewIds.app });
    const before = needsYouIn([goals]);
    expect(goals.find((goal) => goal.id === goalIds.release)?.counts.needsYou).toBe(1);
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    const after = await connection.client.call('crew.goals', { project: crewIds.app });
    expect(needsYouIn([after])).toBe(before - 2);
  });

  it('is asked for in a goal’s place, which goes on once it is given', async () => {
    const { user, call } = await open('desktopOnly', `/team?goal=${goalIds.release}`);
    const panel = (await screen.findByRole('heading', { name: 'Personal 的 Claude 要授權一次' }))
      .parentElement as HTMLElement;
    await user.click(await within(panel).findByRole('button', { name: '授權 Personal 的桌面版' }));
    await authorize(user);
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.release }),
    );
  });
});
