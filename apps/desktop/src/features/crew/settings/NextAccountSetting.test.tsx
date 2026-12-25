import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { CrewProject, Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { ProjectSheet } from '../project/ProjectSheet';

const NAME = 'Codex 額度用完時，自動換到下一個 Codex 帳號';
const ASK = '要開啟自動換 Codex 帳號嗎？';

function Live() {
  const project = useSampleProject(crewIds.app);
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

/** The project's settings; `withCodex`: accounts that have Codex, by their number. */
async function open(withCodex: readonly number[] = [2], arrange?: (project: CrewProject) => void) {
  const { connection, call } = crewMock();
  for (const slot of withCodex) connection.scenarios.codex.play(slot, 'signedIn');
  const crew = latestMockCrew();
  if (crew) arrange?.(crew.project(crewIds.app));
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  await screen.findByRole('dialog', { name: '專案設定' });
  const project = async () => {
    const projects = await connection.client.call('crew.projects', null);
    return projects.find((each) => each.id === crewIds.app) as CrewProject;
  };
  const updates = () =>
    call.mock.calls
      .filter(([method]) => method === 'crew.updateProject')
      .map(([, params]) => params);
  return { ...view, project, updates };
}

const toggle = () => screen.findByRole('switch', { name: NAME });

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

describe('switching Codex accounts', () => {
  it('is off, and nothing to choose while no account has Codex', async () => {
    const { unmount } = await open([]);
    expect(await screen.findByRole('switch', { name: '合併前問我' })).toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: NAME })).toBeNull();
    unmount();
    resetCrew();
    await open();
    expect(await toggle()).not.toBeChecked();
  });

  it('says what it does and what the terms say before it is turned on', async () => {
    const { user, project, updates } = await open();
    await user.click(await toggle());
    const ask = await screen.findByRole('alertdialog', { name: ASK });
    const about = document.getElementById(ask.getAttribute('aria-describedby') ?? '');
    for (const words of [
      '換到陣容裡下一個 Codex 帳號，開新對話',
      '還沒開始的任務改給另一個 Codex 成員，已經在做的不動',
      '只在這個專案的陣容裡換，不會來回換',
      'OpenAI 的條款不允許用輪換帳號的辦法繞過額度限制',
      '這些帳號可能因此被限制或停用',
    ]) {
      expect(about).toHaveTextContent(words);
    }
    expect(about?.textContent?.endsWith('由你決定。')).toBe(true);
    // Nothing is kept before the person agreed, and leaving it is the choice at hand.
    expect(updates()).toEqual([]);
    expect(within(ask).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(ask).getByRole('button', { name: '開啟' }));
    await waitFor(() =>
      expect(updates()).toEqual([{ project: crewIds.app, switchCodexAccounts: true }]),
    );
    await waitFor(async () => expect((await project()).switchCodexAccounts).toBe(true));
    expect(await toggle()).toBeChecked();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it.each(['取消', 'Escape'])('stays off when the person leaves it (%s)', async (way) => {
    const { user, updates } = await open();
    const own = await toggle();
    own.focus();
    await user.keyboard(' ');
    const ask = await screen.findByRole('alertdialog', { name: ASK });
    if (way === 'Escape') await user.keyboard('{Escape}');
    else await user.click(within(ask).getByRole('button', { name: way }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(updates()).toEqual([]);
    expect(await toggle()).not.toBeChecked();
    await waitFor(() => expect(own).toHaveFocus());
  });

  it('is turned off at once', async () => {
    const { user, project, updates } = await open([2], (shown) => {
      shown.switchCodexAccounts = true;
    });
    await user.click(await toggle());
    await waitFor(() =>
      expect(updates()).toEqual([{ project: crewIds.app, switchCodexAccounts: false }]),
    );
    expect(screen.queryByRole('alertdialog')).toBeNull();
    await waitFor(async () => expect((await project()).switchCodexAccounts).toBeUndefined());
    expect(await toggle()).not.toBeChecked();
  });

  it('says so while the lineup has no other Codex account to go to', async () => {
    const nobody = '陣容裡還沒有可以換的 Codex 帳號';
    const { unmount } = await open([2], (shown) => {
      shown.switchCodexAccounts = true;
    });
    expect(await toggle()).toHaveAccessibleDescription(nobody);
    unmount();
    resetCrew();
    await open([1, 2], (shown) => {
      shown.switchCodexAccounts = true;
      const [first] = shown.members;
      if (!first) return;
      for (const [id, codex] of [
        ['m1c', ids.work],
        ['m2c', ids.personal],
      ] as const) {
        const { isLead: _, ...card } = first;
        shown.members.push({ ...card, id, name: id, worker: { codex } });
      }
    });
    expect(await toggle()).toBeChecked();
    expect(screen.queryByText(nobody)).toBeNull();
  });

  it('can be turned off where no account has Codex any more', async () => {
    const { user, updates } = await open([], (shown) => {
      shown.switchCodexAccounts = true;
    });
    await user.click(await toggle());
    await waitFor(() =>
      expect(updates()).toEqual([{ project: crewIds.app, switchCodexAccounts: false }]),
    );
  });
});

describe('its words', () => {
  it.each<[Language, string, string]>([
    ['zh-CN', 'Codex 额度用完时，自动换到下一个 Codex 账号', '由你决定。'],
    ['zh-TW', NAME, '由你決定。'],
    [
      'en',
      'When Codex runs out of usage, switch to the next Codex account automatically',
      'up to you.',
    ],
    [
      'ja',
      'Codex の利用枠を使い切ったら、次の Codex アカウントに自動で切り替える',
      'あなたが決めてください。',
    ],
  ])('are there in %s', async (language, name, last) => {
    const { connection } = crewMock();
    connection.scenarios.codex.play(2, 'signedIn');
    const { user } = renderWithProviders(<Live />, {
      connection,
      path: '/team',
      route: '/team',
      language,
    });
    await user.click(await screen.findByRole('switch', { name }));
    const ask = await screen.findByRole('alertdialog');
    const about = document.getElementById(ask.getAttribute('aria-describedby') ?? '');
    expect(about).toHaveTextContent('OpenAI');
    expect(about?.textContent?.endsWith(last)).toBe(true);
  });
});
