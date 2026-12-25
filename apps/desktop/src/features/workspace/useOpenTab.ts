import { useMemo } from 'react';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import {
  providerToStart,
  rememberProvider,
  useProviderToStart,
} from '@/features/claudeChat/prefs/startProvider';
import { defaultProvider, providersOf, saidProvider } from '@/features/claudeChat/provider';
import { openWorktreeTab, showWorktreeList } from '@/features/claudeChat/worktree/worktreeActions';
import { projectKey, projectNames, wholeName } from '@/features/sidebar/projectPaths';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { defaultFolderFor, useTerminalStore } from '@/features/terminal/terminalStore';
import { useFolders } from '@/ipc/queries';
import type { InstanceView, Provider, SessionKind } from '@/ipc/types';
import { baseName, isWithin } from '@/lib/paths';
import { openBesideDesktop } from './besideDesktop';
import { useCurrentFolder } from './currentFolder';
import { thisComputerOf, useThisComputer } from './thisComputer';
import { useFolderPick } from './useFolderPick';

/**
 * Opening tabs for an account. What names no folder opens in the current one (`currentFolder.ts`):
 * a project, or "This computer", which needs none. A worktree needs a project: on "This computer"
 * it goes to the last one used, or one the person chooses, and so does a shell while nothing was
 * chosen or opened yet. The first tab beside an open 桌面版 asks first (`useBothSides`). A chat is
 * with the agent last chosen in its folder unless one is named, which the folder then keeps
 * (`claudeChat/prefs/startProvider.ts`).
 */
export function useOpenTab(view: InstanceView) {
  const sides = useBothSides(view);
  const pickFolder = useFolderPick(view);
  const thisComputer = useThisComputer(view);
  const current = useCurrentFolder(view);
  const { data: folders } = useFolders();
  const recentFolders = useTerminalStore((state) => state.recentFolders);
  const { instance } = view;
  const { id, slot } = instance;
  const home = thisComputerOf(folders, id)?.path;
  const usualAtHome = useProviderToStart(instance, home);
  const usual = useProviderToStart(instance, current.kind === 'project' ? current.path : home);

  return useMemo(() => {
    // Projects only: "This computer" has its own place in every menu.
    const shared = (folders ?? [])
      .filter(
        (folder) => folder.instances.includes(id) && folder.state === 'ok' && !folder.workspaceOf,
      )
      .map((folder) => folder.path);
    const visibleRecent = recentFolders.filter((path) =>
      shared.some((folder) => isWithin(path, folder)),
    );
    const defaultFolder =
      current.kind === 'project' ? current.path : defaultFolderFor(shared, recentFolders);

    // One path per folder: spelled two ways, it is not told apart from itself.
    const byKey = new Map(
      [...shared, ...visibleRecent, ...(defaultFolder ? [defaultFolder] : [])].map((path) => [
        projectKey(path),
        path,
      ]),
    );
    const names = projectNames([...byKey.values()]);

    /** Whom a tab in `cwd` is with: `chosen`, which the folder then keeps, else its own. */
    const startsWith = (cwd: string, chosen?: Provider): Provider => {
      // With one agent alone there was nothing to choose.
      if (chosen && providersOf(instance).length > 1) rememberProvider(id, cwd, chosen);
      return chosen ?? providerToStart(instance, cwd);
    };

    const openIn = (kind: SessionKind, cwd: string, chosen?: Provider) =>
      openTerminalTab(slot, kind, cwd, saidProvider(startsWith(cwd, chosen)));

    /** Asks for a folder, shares it with this account if needed, and goes on there. */
    const inChosenFolder = async (open: (path: string) => void) => {
      const path = await pickFolder();
      if (path) open(path);
    };

    const chooseFolder = (kind: SessionKind = 'claude') =>
      inChosenFolder((path) => openIn(kind, path));

    /** In the current project, or the last one used; with none yet, the person chooses one. */
    const inDefaultFolder = (open: (path: string) => void) => {
      if (defaultFolder) open(defaultFolder);
      else void inChosenFolder(open);
    };
    const usualInDefaultFolder = () => providerToStart(instance, defaultFolder ?? undefined);

    /** Opens a tab about worktrees there; Claude goes unsaid, as in the tab. */
    const inWorktreeTab = (
      open: (slot: number, cwd: string, provider?: Provider) => void,
      cwd: string,
      chosen?: Provider,
    ) => {
      const { provider } = saidProvider(startsWith(cwd, chosen));
      if (provider) open(slot, cwd, provider);
      else open(slot, cwd);
    };

    const openThisComputer = async (kind: SessionKind, provider?: Provider) => {
      const path = await thisComputer();
      if (path) openIn(kind, path, provider);
    };

    const openDefault = (kind: SessionKind, provider?: Provider) => {
      const isInProject =
        current.kind === 'project' || (current.kind === 'none' && kind === 'shell');
      if (isInProject) inDefaultFolder((path) => openIn(kind, path, provider));
      else void openThisComputer(kind, provider);
    };

    // The reminder comes before any folder is asked for. A shell, which is nobody's, has it too.
    const gate = (kind: SessionKind, provider: Provider, open: () => void) =>
      openBesideDesktop(sides, kind === 'shell' ? null : provider, open);

    return {
      /** False until shared folders are known, so nothing is offered that may change. */
      isReady: folders !== undefined,
      /** Where a new tab opens when nothing says otherwise. */
      current,
      /** The project a worktree is made in, and a shell opens in while nothing is current. */
      defaultFolder,
      recentFolders: visibleRecent,
      /** A folder's name, with the folder it is in when another the account has shares it. */
      nameOf: (path: string) => {
        const known = byKey.get(projectKey(path));
        return wholeName((known && names.get(known)) || { name: baseName(path), hint: null });
      },
      /** Whom a conversation opened in the current folder, or on "This computer", is with. */
      usual,
      usualAtHome,
      openIn: (kind: SessionKind, cwd: string) =>
        gate(kind, providerToStart(instance, cwd), () => openIn(kind, cwd)),
      openDefault: (kind: SessionKind, chosen?: Provider) =>
        gate(kind, chosen ?? usual, () => openDefault(kind, chosen)),
      openThisComputer: () => gate('claude', usualAtHome, () => void openThisComputer('claude')),
      /** The account's "This computer" folder, made and shared if it has none yet. */
      thisComputer,
      chooseFolder: (kind: SessionKind = 'claude') =>
        gate(kind, defaultProvider(instance), () => void chooseFolder(kind)),
      /** A tab whose conversation starts in a worktree of its own. */
      openWorktree: (chosen?: Provider) =>
        gate('claude', chosen ?? usualInDefaultFolder(), () =>
          inDefaultFolder((path) => inWorktreeTab(openWorktreeTab, path, chosen)),
        ),
      /** The worktrees of the default folder's repository, on a new chat's first page. */
      showWorktrees: () =>
        gate('claude', usualInDefaultFolder(), () =>
          inDefaultFolder((path) => inWorktreeTab(showWorktreeList, path)),
        ),
    };
  }, [
    folders,
    recentFolders,
    current,
    pickFolder,
    thisComputer,
    instance,
    id,
    slot,
    usual,
    usualAtHome,
    sides,
  ]);
}
