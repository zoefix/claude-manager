import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { crewIds, sampleProjects } from '@/ipc/mock/crew/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CrewSeatsBadge } from './CrewSeatsBadge';
import { crewSeatsOf } from './crewSeats';

describe('where an account serves', () => {
  it('names its projects and its cards once each', () => {
    const work = crewSeatsOf(sampleProjects(Date.now()), ids.work);
    expect(work.projects.map((project) => project.id)).toContain(crewIds.app);
    expect(new Set(work.names).size).toBe(work.names.length);
    expect(work.names.length).toBeGreaterThan(0);
    expect(crewSeatsOf(sampleProjects(Date.now()), 'nobody').projects).toEqual([]);
    expect(crewSeatsOf(undefined, ids.work).names).toEqual([]);
  });

  it('counts the cards that its Codex does as well', () => {
    const projects = sampleProjects(Date.now());
    expect(crewSeatsOf(projects, ids.work).names).not.toContain('前端');
    for (const { members } of projects) {
      const card = members.find(({ id }) => id === crewIds.frontend);
      if (card) card.worker = { codex: ids.work };
    }
    expect(crewSeatsOf(projects, ids.work).names).toContain('前端');
  });

  it('says so beside the account, and opens the lineup of its first project', async () => {
    const { user, router, unmount } = renderWithProviders(<CrewSeatsBadge account={ids.work} />);
    await user.click(await screen.findByRole('button', { name: /個專案擔任：.*在協作頁查看/ }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
    expect(router.state.location.search).toMatchObject({ tab: 'lineup' });
    unmount();
  });

  it('shows nothing for an account in no project', async () => {
    const { container, unmount } = renderWithProviders(<CrewSeatsBadge account="nobody" />);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(container.querySelector('button')).toBeNull();
    unmount();
  });
});
