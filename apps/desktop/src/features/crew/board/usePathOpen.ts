// A path a post names, opened where the person can see it: in the 改動 view when the task it is
// about changed that file, else in the editor or where it lies. Nothing outside the project's
// folders opens: the words come from a member.
import { useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewGoal, CrewProject, CrewTask, TeamChangedFile } from '@/ipc/types';
import { openChanges } from '../changes/changesStore';
import { resolveFile } from '../task/reportFiles';
import { useOpenFile } from '../task/useOpenFile';
import { useCrewNav } from '../useCrewNav';
import { splitLine } from './boardModel';

export function usePathOpen(
  project: CrewProject,
  goal: Pick<CrewGoal, 'folder'> | undefined,
  task: CrewTask,
): (named: string) => void {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const go = useCrewNav();
  const files = useOpenFile(task, project, goal?.folder);
  return useCallback(
    (named: string) => {
      const { path, line } = splitLine(named);
      const at = line === undefined ? {} : { line };
      const changed: Promise<readonly TeamChangedFile[]> = queryClient
        .fetchQuery({
          queryKey: queryKeys.crewTask(task.id),
          queryFn: () => client.call('crew.taskDetail', { task: task.id }),
          staleTime: 10_000,
        })
        .then((detail) => detail.files)
        .catch(() => []);
      void changed.then((list) => {
        const found = resolveFile(path, list, task.worktree ?? goal?.folder, goal?.folder);
        if (!found) return;
        if (found.changed) {
          openChanges(task.id, { path: found.path, ...at });
          go({ task: task.id, at: 'middle', tab: 'chat' });
          return;
        }
        files.open(found.path, line);
      });
    },
    [client, queryClient, go, files, task.id, task.worktree, goal?.folder],
  );
}
