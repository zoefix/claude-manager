import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useCrewLineups } from '@/ipc/crewQueries';
import { goalIds } from '@/ipc/mock/crew';
import { lineupIds } from '@/ipc/mock/crew/lineupSamples';
import { crewIds } from '@/ipc/mock/crew/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { markIn } from '../crewTestKit';
import { crewMock, memberOf, resetCrew } from '../lineup/testKit';
import { LineupCard } from './LineupCard';
import { LineupPin } from './LineupPin';

function One({ id, isReadOnly }: { id: string; isReadOnly?: boolean }) {
  const { data } = useCrewLineups(crewIds.app);
  const lineup = data?.find((each) => each.id === id);
  return lineup ? <LineupCard lineup={lineup} isReadOnly={isReadOnly} /> : null;
}

function open(id: string = lineupIds.pending, isReadOnly?: boolean) {
  const { connection, call } = crewMock();
  const view = renderWithProviders(<One id={id} isReadOnly={isReadOnly} />, {
    connection,
    path: '/team',
    route: '/team',
  });
  return { ...view, connection, call };
}

afterEach(() => {
  resetCrew();
  vi.unstubAllGlobals();
});

const card = () => screen.findByRole('region', { name: '陣容建議' });
const row = (box: HTMLElement, name: string) => {
  const found = within(box)
    .getAllByRole('listitem')
    .find((item) => item.textContent?.startsWith(name));
  if (!found) throw new Error(`no row ${name}`);
  return found;
};

describe('a lineup that waits', () => {
  it('says why, who and how many for each member, marks changes, and applies as it came', async () => {
    const view = open();
    const box = await card();
    expect(box).toHaveTextContent('我想多一位資安把關');
    expect(row(box, '資安')).toHaveTextContent('權杖與重設密碼牽涉登入安全，需要有人專門看。');
    await waitFor(() => expect(row(box, '測試')).toHaveTextContent('調整'));
    expect(row(box, '測試')).toHaveTextContent('原本由 Antigravity 做');
    expect(row(box, '資安')).not.toHaveTextContent('調整');
    await view.user.click(within(box).getByRole('button', { name: '套用' }));
    expect(await screen.findByText('已套用 3 位成員')).toBeVisible();
    expect(view.call).toHaveBeenCalledWith('crew.applyLineup', { lineup: lineupIds.pending });
    expect(await memberOf(view.connection, crewIds.test)).toMatchObject({
      workerName: 'Codex',
      seats: 5,
    });
    view.unmount();
  });

  it('is sent as edited: who, how many, one left out and one more', async () => {
    const view = open();
    const box = await card();
    await view.user.click(
      within(row(box, '資安')).getByRole('button', { name: '資安由誰做：Research' }),
    );
    await view.user.click(await screen.findByRole('menuitem', { name: /Personal/ }));
    await view.user.click(within(row(box, '資安')).getByRole('button', { name: /增加一個/ }));
    await view.user.click(within(box).getByRole('button', { name: '拿掉「翻譯」' }));
    await view.user.click(within(box).getByRole('button', { name: '加入成員' }));
    const menu = await screen.findByRole('dialog', { name: '加入成員' });
    await view.user.click(within(menu).getByRole('button', { name: '文件' }));
    await waitFor(() => expect(row(box, '文件 2')).toBeVisible());
    await view.user.click(within(box).getByRole('button', { name: '套用' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.applyLineup', {
        lineup: lineupIds.pending,
        members: [
          expect.objectContaining({ name: '資安', seats: 2, effort: 'xhigh' }),
          expect.objectContaining({ name: '測試', seats: 5 }),
          expect.objectContaining({ name: '文件 2', seats: 1 }),
        ],
      }),
    );
    view.unmount();
  });

  it('can have an account’s Codex do one, told apart from every Claude', async () => {
    const view = open();
    const box = await card();
    act(() => view.connection.scenarios.codex.play(2, 'signedIn'));
    const who = (name: string) =>
      within(row(box, '資安')).getByRole('button', { name: `資安由誰做：${name}` });
    expect(markIn(who('Research'))).toBeNull();
    await view.user.click(who('Research'));
    const codex = await screen.findByRole('menuitem', { name: /^Personal · Codex/ });
    const claude = screen.getByRole('menuitem', { name: /^Personal · Claude/ });
    // Research has Claude alone, which its name says nothing of.
    const research = screen.getByRole('menuitem', { name: /^Research，Claude/ });
    expect([codex, claude, research].map(markIn)).toEqual(['codex', 'claude', 'claude']);
    await view.user.click(codex);
    expect(markIn(who('Personal · Codex'))).toBe('codex');
    await view.user.click(within(box).getByRole('button', { name: '套用' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.applyLineup', {
        lineup: lineupIds.pending,
        members: expect.arrayContaining([
          expect.objectContaining({ name: '資安', worker: { codex: ids.personal } }),
        ]),
      }),
    );
    view.unmount();
  });

  it('can be left for now, in one line', async () => {
    const view = open();
    const box = await card();
    await view.user.click(within(box).getByRole('button', { name: '先不要' }));
    expect(await screen.findByText('沒有套用這個陣容')).toBeVisible();
    expect(view.call).toHaveBeenCalledWith('crew.dismissLineup', { lineup: lineupIds.pending });
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: '套用' })).not.toBeInTheDocument(),
    );
    view.unmount();
  });

  it('says it was decided elsewhere already', async () => {
    const view = open();
    const box = await card();
    // Its event has not come yet.
    view.call.mockImplementationOnce(() =>
      Promise.reject(
        Object.assign(new Error('decided'), {
          code: 'conflict',
          params: { reason: 'decided' },
        }),
      ),
    );
    await view.user.click(within(box).getByRole('button', { name: '套用' }));
    expect(await screen.findByText('這個建議已經處理過了')).toBeVisible();
    view.unmount();
  });

  it('only shows where nothing may be changed', async () => {
    const view = open(lineupIds.pending, true);
    const box = await card();
    expect(within(box).queryByRole('button')).toBeNull();
    expect(row(box, '翻譯')).toHaveTextContent('×2');
    view.unmount();
  });
});

describe('a lineup decided', () => {
  it('is one line, faint with the way to the newer one when replaced', async () => {
    const view = open(lineupIds.superseded);
    expect(await screen.findByText('陣容建議，已有新的')).toBeVisible();
    expect(screen.getByRole('button', { name: '看新的' })).toBeVisible();
    expect(screen.queryByRole('region', { name: '陣容建議' })).toBeNull();
    view.unmount();
  });

  it('folds by itself when it is decided somewhere else', async () => {
    const view = open();
    await card();
    await act(() =>
      view.connection.client.call('crew.dismissLineup', { lineup: lineupIds.pending }),
    );
    expect(await screen.findByText('沒有套用這個陣容')).toBeVisible();
    view.unmount();
  });
});

describe('the pin above the box', () => {
  it('shows the waiting lineup while its card is out of view, opens it and applies it', async () => {
    const { connection, call } = crewMock();
    const view = renderWithProviders(<LineupPin project={crewIds.app} goal={goalIds.signIn} />, {
      connection,
      path: '/team',
      route: '/team',
    });
    const pin = await screen.findByRole('region', { name: '陣容建議' });
    await view.user.click(within(pin).getByRole('button', { name: '查看' }));
    await waitFor(() => expect(within(pin).getAllByRole('listitem')).toHaveLength(3));
    const [apply] = within(pin).getAllByRole('button', { name: '套用' });
    await view.user.click(apply as HTMLElement);
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.applyLineup', { lineup: lineupIds.pending }),
    );
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: '陣容建議' })).not.toBeInTheDocument(),
    );
    view.unmount();
  });

  it('stays away while the card itself shows', async () => {
    const { connection } = crewMock();
    const view = renderWithProviders(
      <>
        <One id={lineupIds.pending} />
        <LineupPin project={crewIds.app} goal={goalIds.signIn} />
      </>,
      { connection, path: '/team', route: '/team' },
    );
    await card();
    expect(screen.getAllByRole('region', { name: '陣容建議' })).toHaveLength(1);
    expect(screen.queryByRole('button', { name: '查看' })).toBeNull();
    view.unmount();
  });
});

describe('a lineup’s verifiers', () => {
  it('are asked for, one for every 2–4 working members, and one is added on request', async () => {
    const view = open();
    const box = await card();
    expect(within(box).getByText('建議配一位驗證員：每 2–4 位做事的成員配一位')).toBeVisible();
    await view.user.click(within(box).getByRole('button', { name: '加驗證員' }));
    const added = row(box, '驗證員');
    // Named for what it does, it is not marked again.
    expect(within(added).getAllByText('驗證員')).toHaveLength(1);
    expect(within(box).getByText(/^驗證員偏少：\d+ 位做事的成員建議配 2 位$/)).toBeVisible();
    view.unmount();
  });

  it('are not asked for on a lineup that cannot be changed, but said', async () => {
    open(lineupIds.pending, true);
    const box = await card();
    expect(within(box).getByText(/建議配一位驗證員/)).toBeVisible();
    expect(within(box).queryByRole('button', { name: '加驗證員' })).toBeNull();
  });
});
