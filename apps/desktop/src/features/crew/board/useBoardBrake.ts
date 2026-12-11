// Telling the person once that a goal's board reaches 駕駛員 only for the rest of the hour: as the
// daemon says the budget ran out, and as a board read shows it (the app may have started since).
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { useDaemonEvents } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewBoardBudget, CrewGoal } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { brakedToast } from './brakedNotice';
import { setPanelTab } from './panelTab';

/** Says a goal's brake once, with the way to its board. */
export function useTellBrake(): (project: string, goal: string, budget: CrewBoardBudget) => void {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { locale } = useFormat();
  return useCallback(
    (project, goal, budget) => {
      if (!budget.brakedUntil) return;
      const goals = queryClient.getQueryData<CrewGoal[]>(queryKeys.crewGoals(project));
      const title = goals?.find((each) => each.id === goal)?.title;
      const toast = brakedToast({ goal, title, budget }, t, Date.now(), locale, () => {
        setPanelTab(project, 'board');
        void navigate({ to: '/team', search: { project, tab: 'chat', goal } });
      });
      if (toast) showToast(toast, { timeout: 15_000 });
    },
    [queryClient, navigate, t, locale],
  );
}

/** Mounted once with the page's other crew attention: the daemon's word that a brake began. */
export function useBoardBrake(): void {
  const tell = useTellBrake();
  useDaemonEvents((event) => {
    if (event.event === 'crew.board') tell(event.data.project, event.data.goal, event.data.budget);
  });
}
