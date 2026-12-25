// An account's Codex in 陣容: among those who could do a card, and as the one who does it.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import { latestMockCrew } from '@/ipc/mock/crew';
import type { CodexScene } from '@/ipc/mock/crew/codex';
import { crewIds } from '@/ipc/mock/crew/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { markIn } from '../crewTestKit';
import { LineupTab } from './LineupTab';
import { cardLabel, crewMock, findCard, memberOf, resetCrew, useSampleProject } from './testKit';

function Tab() {
  const project = useSampleProject();
  return project ? <LineupTab project={project} /> : null;
}

let dispose = () => {};
afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
  dispose();
  dispose = () => {};
  vi.restoreAllMocks();
});

/** Personal has both, but for null; with `scene` its Codex has a card too, 「串接」. */
function open(which: MockCodexCase | null, scene?: CodexScene) {
  const { connection, call } = crewMock();
  if (which) connection.scenarios.codex.play(2, which);
  if (scene) latestMockCrew()?.showCodex(scene);
  const view = renderWithProviders(<Tab />, { connection, path: '/team', route: '/team' });
  dispose = view.unmount;
  return { ...view, call };
}

async function openCard(view: ReturnType<typeof open>, name: string) {
  await view.user.click(await findCard(name));
  return within(await screen.findByRole('dialog', { name: `「${name}」的設定` }));
}

async function openChooser(view: ReturnType<typeof open>) {
  const box = await openCard(view, '後端');
  await view.user.click(box.getByRole('button', { name: '由誰做：Codex' }));
  return { box, list: within(await box.findByRole('listbox', { name: '由誰做' })) };
}

describe('who could do a card', () => {
  it('has an account’s Codex after its Claude, each with its own usage', async () => {
    const { list } = await openChooser(open('signedIn'));
    const codex = await list.findByRole('option', { name: 'Personal · Codex，有空' });
    const claude = list.getByRole('option', { name: /^Personal · Claude，正在做/ });
    const options = list.getAllByRole('option');
    expect(options.indexOf(codex)).toBe(options.indexOf(claude) + 1);
    expect(codex).toHaveAccessibleDescription(/^5 小時額度已用 64%，/);
    expect(claude).toHaveAccessibleDescription(/^5 小時額度已用 93%，/);
  });

  it('tells whose agent each account’s is, in words where the name does not', async () => {
    const { list } = await openChooser(open('signedIn'));
    const codex = await list.findByRole('option', { name: /^Personal · Codex，/ });
    const claude = list.getByRole('option', { name: /^Personal · Claude，/ });
    // It has Claude alone, which its name says nothing of.
    const work = list.getByRole('option', { name: /^Work，Claude，/ });
    expect([codex, claude, work].map(markIn)).toEqual(['codex', 'claude', 'claude']);
    expect(markIn(list.getByRole('option', { name: /^Codex，/ }))).toBeNull();
  });

  it('tells nothing of it while no account has Codex', async () => {
    const { list } = await openChooser(open(null));
    for (const name of [/^Personal，(?!Claude)/, /^Work，(?!Claude)/]) {
      expect(markIn(await list.findByRole('option', { name }))).toBeNull();
    }
  });

  it('has its usage read while the list shows, where what was read is old', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const view = open('signedIn');
    await findCard('後端');
    const readAt = () => {
      const { workers } = latestMockCrew() ?? {};
      const codex = workers?.find(({ worker }) => 'codex' in worker);
      return Date.parse(codex?.windows?.[0]?.observedAt ?? '');
    };
    const asked = () =>
      view.call.mock.calls.flatMap(([method, params]) =>
        method === 'codex.refresh' ? [params] : [],
      );
    act(() => latestMockCrew()?.readCodex(ids.personal, 20 * 60_000));
    const before = Date.now();
    expect(asked()).toEqual([]);
    await openChooser(view);
    await waitFor(() => expect(asked()).toEqual([{ instance: ids.personal }]));
    await waitFor(() => expect(readAt()).toBeGreaterThanOrEqual(before));
  });

  it('leaves the other’s model, effort and speed behind, and offers what Codex lists', async () => {
    const view = open('signedIn');
    const { box, list } = await openChooser(view);
    await view.user.click(await list.findByRole('option', { name: /^Personal · Codex，/ }));
    await waitFor(async () => {
      const member = await memberOf(view.connection, crewIds.backend);
      expect(member).toMatchObject({
        worker: { codex: ids.personal },
        workerName: 'Personal · Codex',
      });
      expect(member).not.toHaveProperty('effort');
      expect(member).not.toHaveProperty('tier');
    });
    expect(box.queryByRole('radiogroup', { name: '速度' })).toBeNull();
    expect(box.queryByRole('radiogroup', { name: '引擎' })).toBeNull();
    await view.user.click(await box.findByRole('button', { name: /模型/ }));
    const models = within(await screen.findByRole('listbox'));
    // None by its id: Codex takes what it lists.
    expect(models.getAllByRole('option').map((option) => option.textContent)).toEqual([
      '預設',
      'GPT Mock Codex',
      'GPT Mock Codex mini',
    ]);
  });
});

describe('a card an account’s Codex does', () => {
  it('rests by itself, and is tried again now by the Codex alone', async () => {
    const view = open('signedIn', 'resting');
    await findCard('串接');
    await waitFor(() =>
      expect(cardLabel('串接')).toMatch(/^串接，由 Personal · Codex 做，休息到 /),
    );
    expect(cardLabel('前端')).toMatch(/^前端，由 Personal · Claude 做，等你回答/);
    const box = await openCard(view, '串接');
    await view.user.click(box.getByRole('button', { name: '現在試試' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.endRest', { codex: ids.personal }),
    );
    await waitFor(() => expect(box.queryByRole('button', { name: '現在試試' })).toBeNull());
    expect(cardLabel('串接')).not.toContain('休息到');
  });

  it('signs in to Codex where nobody is, and not to Claude', async () => {
    const view = open('ended', 'working');
    await findCard('串接');
    await waitFor(() => expect(cardLabel('串接')).toContain('要重新登入'));
    expect(cardLabel('前端')).not.toContain('要重新登入');
    const box = await openCard(view, '串接');
    await view.user.click(await box.findByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
    await waitFor(() => expect(cardLabel('串接')).not.toContain('要重新登入'));
  });
});
