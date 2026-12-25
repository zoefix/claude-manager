import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DroppedFile } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { useFolders, useInstanceBySlot } from '@/ipc/queries';
import { showToast } from '@/ui/Toast';
import type { NamedFile } from '../composerFiles';
import { isDropClaimedElsewhere } from '../kit/dropOwner';
import { isDialogOpen } from '../kit/isDialogOpen';
import { isShown } from '../kit/isShown';
import { addInTurn, readDrop } from './arrivals';
import { planDrop } from './fileDrop';
import { sessionFolder } from './fileList';

export interface DropTarget {
  /** False while the box takes nothing, such as a draft on its way to another session. */
  isEnabled: boolean;
  /** A drop was taken: said at once, before anything is read. */
  onTaken: () => void;
  /**
   * Attaches what was dropped to this tab's box: photos as photos, anything else as a file. False
   * when the box left some out, having said why.
   */
  onAttach: (files: readonly NamedFile[]) => boolean;
  /** Types the shared folders dropped on this tab's box. */
  onMentions: (mentions: readonly string[]) => void;
}

/**
 * Files dragged from this computer onto the window, for the message box `target` while it is on
 * screen: they are attached, the account's shared folders among them are mentioned, and what
 * could not be added is explained in one notice. True while files hover over the window.
 */
export function useFileDrop(
  tabId: string,
  target: RefObject<HTMLElement | null>,
  drop: DropTarget,
): boolean {
  const { t } = useTranslation();
  const host = useHost();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot ?? -1);
  const account = useInstanceBySlot(slot)?.instance;
  const { data: folders } = useFolders();
  const [isOver, setIsOver] = useState(false);

  const shared = (folders ?? [])
    .filter((folder) => account && folder.instances.includes(account.id) && folder.state === 'ok')
    .map((folder) => folder.path);

  const take = (files: readonly DroppedFile[]) => {
    const plan = planDrop(files, { sharedFolders: shared, folder: sessionFolder(tabId) });
    if (plan.isCut) showToast({ title: t('chat.drop.tooMany'), tone: 'warn' });
    if (plan.attach.length === 0) return;
    drop.onTaken();
    // `drop` is this tab's as it was dropped on, even once the view shows another tab.
    addInTurn(
      tabId,
      readDrop(host, plan.attach),
      (added, mentions) => {
        const isAllTaken = added.length === 0 || drop.onAttach(added);
        if (mentions.length > 0) drop.onMentions(mentions);
        return isAllTaken;
      },
      (count, first) => {
        showToast({
          title: t('chat.drop.refusedTitle', { count }),
          description:
            first &&
            t(`chat.drop.${first.reason}`, {
              name: first.name,
              account: account?.name ?? `#${slot}`,
            }),
          tone: 'warn',
        });
      },
    );
  };

  const latest = useRef({ isEnabled: drop.isEnabled, take });
  useLayoutEffect(() => {
    latest.current = { isEnabled: drop.isEnabled, take };
  });

  useEffect(
    () =>
      host.onFileDrop((event) => {
        if (event.phase === 'over') return;
        const isTaken =
          latest.current.isEnabled &&
          isShown(target.current) &&
          // While a dialog is open, a drop belongs to it, or to nothing.
          !isDialogOpen() &&
          !isDropClaimedElsewhere(target.current);
        if (event.phase === 'enter') {
          setIsOver(isTaken);
          return;
        }
        setIsOver(false);
        if (event.phase === 'drop' && isTaken) latest.current.take(event.files);
      }),
    [host, target],
  );

  return isOver;
}
