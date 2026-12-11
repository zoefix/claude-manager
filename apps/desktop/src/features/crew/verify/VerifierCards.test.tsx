import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { CrewProject } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { LineupTab } from '../lineup/LineupTab';
import {
  cardLabel,
  crewMock,
  findCard,
  memberOf,
  resetCrew,
  useSampleProject,
} from '../lineup/testKit';
import { ProjectSheet } from '../project/ProjectSheet';

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

function Lineup() {
  const project = useSampleProject(crewIds.app);
  return project ? <LineupTab project={project} /> : null;
}

function Settings() {
  const project = useSampleProject(crewIds.app);
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

/** Marks the sample's 測試 card a verifier, as the daemon keeps it. */
function verifierCard(): void {
  const project = latestMockCrew()?.projects.find((each) => each.id === crewIds.app) as
    | CrewProject
    | undefined;
  const card = project?.members.find((each) => each.id === crewIds.test);
  if (card) Object.assign(card, { isVerifier: true });
}

describe('a verifier card', () => {
  it('is switched on in its popover, kept by the daemon and marked on the card', async () => {
    const { connection, call } = crewMock();
    const view = renderWithProviders(<Lineup />, { connection, path: '/team', route: '/team' });
    await view.user.click(await findCard('測試'));
    const editor = await screen.findByRole('dialog', { name: '「測試」的設定' });
    await view.user.click(within(editor).getByRole('switch', { name: '驗證員' }));
    await waitFor(async () =>
      expect(await memberOf(connection, crewIds.test)).toMatchObject({ isVerifier: true }),
    );
    expect(
      call.mock.calls.some(
        ([method, params]) =>
          method === 'crew.updateMember' &&
          (params as { member: { isVerifier?: boolean } }).member.isVerifier === true,
      ),
    ).toBe(true);
    await waitFor(() => expect(cardLabel('測試')).toContain('驗證員'));
    // The editor lies over the lineup, which is hidden from a screen reader meanwhile.
    const card = document.querySelector<HTMLElement>(`[data-card="${crewIds.test}"]`);
    expect(within(card as HTMLElement).getByText('驗證員')).toBeVisible();
    view.unmount();
  });

  it('is never a lead’s: a lead takes no tasks', async () => {
    const { connection } = crewMock();
    const view = renderWithProviders(<Lineup />, { connection, path: '/team', route: '/team' });
    await view.user.click(await findCard('駕駛員'));
    const editor = await screen.findByRole('dialog', { name: '「駕駛員」的設定' });
    expect(within(editor).queryByRole('switch', { name: '驗證員' })).toBeNull();
    view.unmount();
  });
});

/** The menu of 預設驗證員, not the ⓘ beside it. */
const pickerIn = (sheet: HTMLElement) =>
  within(sheet)
    .getAllByRole('button', { name: /預設驗證員/ })
    .find((button) => button.getAttribute('aria-haspopup') === 'listbox') as HTMLElement;

describe('預設驗證員', () => {
  it('waits for a verifier card before it offers one', async () => {
    const { connection } = crewMock();
    renderWithProviders(<Settings />, { connection, path: '/team', route: '/team' });
    const sheet = await screen.findByRole('dialog', { name: '專案設定' });
    const picker = pickerIn(sheet);
    expect(picker).toBeDisabled();
    expect(picker).toHaveAccessibleDescription('在陣容把成員設成驗證員後就能選');
  });

  it('is chosen from the verifier cards, or none', async () => {
    const { connection, call } = crewMock();
    verifierCard();
    const view = renderWithProviders(<Settings />, { connection, path: '/team', route: '/team' });
    const sheet = await screen.findByRole('dialog', { name: '專案設定' });
    const picker = pickerIn(sheet);
    expect(picker).toHaveTextContent('不指定');
    await view.user.click(picker);
    const options = await screen.findAllByRole('option');
    expect(options.map((option) => option.textContent)).toEqual(['不指定', '測試']);
    await view.user.click(screen.getByRole('option', { name: '測試' }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.updateProject', {
        project: crewIds.app,
        defaultVerifier: crewIds.test,
      }),
    );
  });
});
