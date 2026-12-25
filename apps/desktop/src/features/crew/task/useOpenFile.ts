// Files on this computer that a task names: text opens in the editor, as an account that
// shares the folder sees it, and anything else is shown where it is. Its words come from a
// member, so nothing outside the project's folders opens or shows. In a window that shows another
// computer the files are over there, and it says so instead.
import { useCallback, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { guestFolder } from '@/features/claudeChat/fileLinks';
import { useFileElsewhere } from '@/features/claudeChat/useFileElsewhere';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { baseName, isWithin, tildePath } from '@/lib/paths';
import { showToast } from '@/ui/Toast';
import { accountOf } from '../model/workers';
import { pathInProject, reportRoots } from './reportFiles';

/** What no text editor should be handed. */
const NOT_TEXT =
  /\.(png|jpe?g|gif|webp|heic|bmp|tiff?|ico|pdf|zip|gz|tgz|bz2|xz|7z|rar|tar|dmg|iso|app|exe|dll|so|dylib|bin|o|a|class|jar|wasm|mp[34]|mov|avi|mkv|wav|flac|ttf|otf|woff2?|docx?|xlsx?|pptx?|key|numbers|pages)$/i;

export function isTextPath(path: string): boolean {
  return !NOT_TEXT.test(path);
}

/** A path as read: within a project folder from that folder, else from home. */
export function shownPath(path: string, folders: readonly string[]): string {
  const folder = folders.find((each) => path !== each && isWithin(path, each));
  return folder ? path.slice(folder.length).replace(/^[\\/]+/, '') : tildePath(path);
}

/** The account whose shared folders decide whether the editor can open a task's files. */
function editorAccount(task: CrewTask, project: CrewProject): string | null {
  if (task.chat) return task.chat.instance;
  const lead = project.members.find((member) => member.isLead === true);
  return accountOf(task.worker) ?? (lead && accountOf(lead.worker)) ?? null;
}

/** `repository` is the goal's folder, where delivered files are. */
export function useOpenFile(task: CrewTask, project: CrewProject, repository?: string) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const sayElsewhere = useFileElsewhere();
  const account = editorAccount(task, project);
  const roots = useMemo(
    () => reportRoots(project.folders, repository, task.worktree),
    [project.folders, repository, task.worktree],
  );
  const canOpen = useCallback((path: string) => pathInProject(path, roots) !== null, [roots]);
  const warn = useCallback(
    (key: 'crewTask.report.notFound' | 'crewTask.report.outside', path: string) =>
      showToast({ title: t(key, { name: baseName(path) }), tone: 'warn' }),
    [t],
  );
  // The app looks at the same folders again with every link followed.
  const refused = useCallback(
    (error: unknown, path: string) => {
      const { code } = toApiError(error);
      if (code === 'folder_not_shared') warn('crewTask.report.outside', path);
      else if (code === 'not_found') warn('crewTask.report.notFound', path);
      else showError(error);
    },
    [warn, showError],
  );
  const reveal = useCallback(
    (path: string) => {
      const local = pathInProject(path, roots);
      if (local === null) {
        warn('crewTask.report.outside', path);
        return;
      }
      if (sayElsewhere) {
        sayElsewhere();
        return;
      }
      void host.revealInFinder(local, roots).catch((error: unknown) => refused(error, local));
    },
    [host, roots, sayElsewhere, warn, refused],
  );
  const open = useCallback(
    (path: string, line?: number) => {
      const local = pathInProject(path, roots);
      const linuxPath = local === null ? null : guestFolder(local);
      if (
        sayElsewhere ||
        local === null ||
        account === null ||
        linuxPath === null ||
        !isTextPath(local)
      ) {
        reveal(path);
        return;
      }
      void host.openInEditor(account, linuxPath, line, roots).catch((error: unknown) => {
        // Not shared with the account, or outside after all: showing it tells which.
        if (toApiError(error).code === 'folder_not_shared') reveal(local);
        else refused(error, local);
      });
    },
    [account, host, roots, sayElsewhere, reveal, refused],
  );
  return { open, reveal, canOpen };
}
