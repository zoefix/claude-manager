import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { useCrewProjects } from '@/ipc/crewQueries';
import { useDaemon, useDaemonEvents, useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewHandbook, CrewTask } from '@/ipc/types';
import { nestQuotes, spacedName, tightenPunctuation, wrapperIn } from '@/lib/quotes';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { useBoardBrake } from '../board/useBoardBrake';
import { fullName, problemWords } from '../model/words';
import { workerKey } from '../model/workers';
import { taskDraftKey } from '../task/useTaskSend';
import { useWorkers } from '../useWorkers';
import { isProjectInSight } from './crewSight';
import { NeedsWatch, WorkersWatch } from './needsYou';
import { useNeedsYouCount } from './useNeedsYouCount';

/**
 * Lets the person look away: the Dock counts what waits on them, and a goal whose board ran out of
 * its hour's turns says so once. A task that needs them and a member that cannot work at all are
 * the notice window's to say, which tells of this computer only: a linked window says those of
 * the computer it shows. Mounted once, in the main window.
 */
export function useCrewAttention(): void {
  const { t } = useTranslation();
  useBoardBrake();
  const host = useHost();
  const isLinked = useLinkedWindow() !== null;
  const daemon = useDaemon();
  const showError = useErrorToast();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { data: projects } = useCrewProjects();
  const { workers } = useWorkers();
  const needs = useRef<NeedsWatch | null>(null);
  needs.current ??= new NeedsWatch(Date.now());
  const watch = useRef<WorkersWatch | null>(null);
  watch.current ??= new WorkersWatch();

  const remind = (task: CrewTask) => {
    const words = task.state === 'asking' ? 'asks' : 'needs';
    const wrapper = wrapperIn(t(`crew.notice.${words}`, { name: '', title: '' }));
    const headline = tightenPunctuation(
      t(`crew.notice.${words}`, {
        name: spacedName(task.memberName),
        title: nestQuotes(task.title, wrapper),
      }),
    );
    // On the page it shows at the top of the list already: it is only said.
    if (isProjectInSight(task.project)) {
      announce(headline);
      return;
    }
    if (!isLinked) return;
    showToast({
      title: headline,
      tone: 'warn',
      action: {
        label: t('crew.notice.view'),
        onAction: () =>
          void navigate({
            to: '/team',
            search: { project: task.project, goal: task.goal, task: task.id },
          }),
      },
    });
  };

  const tellHandbook = ({ project, before }: CrewHandbook) => {
    const name = projects?.find((each) => each.id === project)?.name;
    const undo = async (text: string) => {
      try {
        await daemon.call('crew.setHandbook', { project, text });
        showToast({ title: t('crew.notice.restored'), tone: 'success' });
      } catch (error) {
        showError(toApiError(error));
      }
    };
    showToast({
      title: name ? t('crew.notice.handbook', { project: name }) : t('crew.notice.handbookPlain'),
      ...(before === undefined
        ? {}
        : { action: { label: t('crew.notice.undo'), onAction: () => void undo(before) } }),
    });
  };

  useDaemonEvents((event) => {
    if (event.event === 'crew.handbook' && event.data.by === 'lead') tellHandbook(event.data);
    if (event.event !== 'crew.task') return;
    const known = queryClient.getQueryData<CrewTask[]>(queryKeys.crewOpenTasks(event.data.project));
    if (known) needs.current?.know(known.filter((task) => task.id !== event.data.id));
    if (needs.current?.isNew(event.data)) remind(event.data);
    if (event.data.state === 'closed') forgetDraft(taskDraftKey(event.data.id));
  });

  useEffect(() => {
    if (!workers || !isLinked) return;
    const members = new Set(
      (projects ?? []).flatMap((project) =>
        project.members.map((member) => workerKey(member.worker)),
      ),
    );
    for (const worker of watch.current?.changed(workers) ?? []) {
      if (!members.has(workerKey(worker.worker))) continue;
      showToast({
        title: problemWords(t, worker.problem, fullName(t, worker)),
        description: worker.detail,
        tone: 'warn',
        action: {
          label: t('crew.modes.lineup'),
          onAction: () => void navigate({ to: '/team', search: { tab: 'lineup' } }),
        },
      });
    }
  }, [workers, projects, isLinked, navigate, t]);

  const count = useNeedsYouCount();
  const shown = useRef<number | null>(null);
  useEffect(() => {
    if (count === shown.current) return;
    shown.current = count;
    void host.setBadgeCount(count > 0 ? count : null).catch(() => {});
  }, [count, host]);
}
