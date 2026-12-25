import type { TFunction } from 'i18next';
import { ArrowUpRight, Ellipsis, GitBranch, History, MessageCirclePlus } from 'lucide-react';
import { type CSSProperties, type ReactNode, useId, useRef, useState } from 'react';
import { Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { Provider } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { StatusDot } from '@/ui/StatusDot';
import { showToast, type ToastMessage } from '@/ui/Toast';
import { parseSessionId } from '../history/historyProtocol';
import { InUseDialog } from '../history/InUseDialog';
import { SessionTime } from '../history/SessionTime';
import { useAskedTakeUp } from '../history/useContinueSession';
import { ChatButton, ChatIconButton } from '../kit/ChatButton';
import { ChatMenuItem, ChatMenuSeparator, ChatPopover, menuClass } from '../kit/ChatMenu';
import { ConfirmDialog } from '../kit/ConfirmDialog';
import { ICON_SM } from '../kit/icons';
import { ProviderTag } from '../ProviderTag';
import { providerName, providerOf } from '../provider';
import type { WorktreePlaces } from './useWorktreePlaces';
import styles from './WorktreeList.module.css';
import { openWorktreeChat, removeWorktree, resumeWorktree } from './worktreeActions';
import { hasWork, isCollabWorktree, type RemoveResult, type WorktreeRow } from './worktreeModel';
import { nameProblem } from './worktreeName';

const SEPARATOR = ' · ';

export interface StatusPart {
  kind: 'kept' | 'collab' | 'inUse' | 'changes' | 'commits' | 'clean' | 'unknown';
  text: string;
}

/**
 * What a row says of its worktree, most telling first. What it holds is only known once git
 * has been asked about each one (`hasDetail`).
 */
export function statusParts(
  row: WorktreeRow,
  isInUse: boolean,
  hasDetail: boolean,
  t: TFunction,
): StatusPart[] {
  const parts: StatusPart[] = [];
  if (row.keeper) {
    const name = providerName(row.keeper);
    parts.push({ kind: 'kept', text: t('chat.worktree.list.kept', { name }) });
  }
  if (isCollabWorktree(row)) parts.push({ kind: 'collab', text: t('chat.worktree.list.collab') });
  if (isInUse) parts.push({ kind: 'inUse', text: t('chat.worktree.list.inUse') });
  if (!hasDetail) return parts;
  const work = hasWork(row);
  if (work === null) {
    parts.push({ kind: 'unknown', text: t('chat.worktree.list.unknown') });
  } else if (!work) {
    parts.push({ kind: 'clean', text: t('chat.worktree.list.clean') });
  } else {
    if (row.changes) {
      parts.push({
        kind: 'changes',
        text: t('chat.worktree.list.changes', { count: row.changes }),
      });
    }
    if (row.ahead) {
      parts.push({ kind: 'commits', text: t('chat.worktree.list.commits', { count: row.ahead }) });
    }
  }
  return parts;
}

/** The work a removal would lose, in words: changes, commits, both, or nobody knows. */
export function workPhrase(row: Pick<WorktreeRow, 'changes' | 'ahead'>, t: TFunction): string {
  const changes = row.changes ? t('chat.worktree.work.changes', { count: row.changes }) : null;
  const commits = row.ahead ? t('chat.worktree.work.commits', { count: row.ahead }) : null;
  if (changes && commits) return t('chat.worktree.work.both', { changes, commits });
  return changes ?? commits ?? t('chat.worktree.work.unknown');
}

function removalToast(result: RemoveResult, name: string, t: TFunction): ToastMessage {
  if (result.ok) return { title: t('chat.worktree.toast.removed', { name }), tone: 'success' };
  switch (result.reason) {
    case 'busy':
      return { title: t('chat.worktree.toast.busy', { name }), tone: 'warn' };
    case 'locked':
      return { title: t('chat.worktree.toast.locked', { name }), tone: 'warn' };
    case 'dirty':
      return { title: t('chat.worktree.toast.dirty', { name }), tone: 'warn' };
    default:
      return { title: t('chat.worktree.toast.failed', { name }), tone: 'error' };
  }
}

/** A row's action: words where there is room, an icon with the words in its tooltip where not. */
function RowAction({
  label,
  icon,
  isNarrow,
  isDefault,
  unavailable,
  onPress,
}: {
  label: string;
  icon: ReactNode;
  isNarrow: boolean;
  isDefault: boolean;
  /** Why it cannot be done now; a disabled button says so to the pointer and to a reader. */
  unavailable?: string;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  const reasonId = useId();
  const isDisabled = unavailable !== undefined;
  const describedBy = isDisabled ? reasonId : undefined;
  const button = isNarrow ? (
    <ChatIconButton
      label={label}
      size="small"
      icon={icon}
      isDisabled={isDisabled}
      aria-describedby={describedBy}
      onPress={onPress}
    />
  ) : (
    <ChatButton
      size="small"
      variant={isDefault ? 'secondary' : 'ghost'}
      isDisabled={isDisabled}
      aria-describedby={describedBy}
      onPress={onPress}
    >
      {label}
    </ChatButton>
  );
  if (!isDisabled) return button;
  return (
    <span
      className={styles.unavailable}
      title={isNarrow ? `${label}${t('common.listSeparator')}${unavailable}` : unavailable}
    >
      {button}
      <span id={reasonId} className="visually-hidden">
        {unavailable}
      </span>
    </span>
  );
}

export interface WorktreeListRowProps {
  tabId: string;
  row: WorktreeRow;
  /** Whom its last conversation is with, where that has to be said. */
  agent: Provider | null;
  /** The live tab whose session is in this worktree, if any. */
  userTab: string | null;
  hasDetail: boolean;
  isRemoving: boolean;
  isNarrow: boolean;
  now: number;
  /** Its place in the list, for the staggered entrance. */
  order: number;
  places: WorktreePlaces;
  onGoToTab: (tabId: string) => void;
  /** The worktree is gone and the keyboard was in its row: it needs somewhere to be. */
  onRemoved: () => void;
}

/**
 * One worktree of the repository: its name, which does what is most likely wanted; its branch,
 * what it holds and when it was last used; and what else can be done with it at the row's end.
 */
export function WorktreeListRow({
  tabId,
  row,
  agent,
  userTab,
  hasDetail,
  isRemoving,
  isNarrow,
  now,
  order,
  places,
  onGoToTab,
  onRemoved,
}: WorktreeListRowProps) {
  const { t } = useTranslation();
  const [confirmsRemoval, setConfirmsRemoval] = useState(false);
  const item = useRef<HTMLLIElement>(null);
  const isInUse = userTab !== null || row.isBusy || row.isLocked;
  const canStartNew =
    userTab === null && row.keeper === undefined && nameProblem(row.name) === null;
  const parts = statusParts(row, isInUse, hasDetail, t);

  const resuming = useAskedTakeUp(
    tabId,
    parseSessionId(row.session),
    (choice) => resumeWorktree(tabId, row, choice),
    providerOf(row.provider),
  );
  const resume = resuming.request;
  // Looking where its conversation is open may take a few seconds.
  const isWorking = isRemoving || resuming.isChecking;
  const startNew = () => openWorktreeChat(tabId, row);
  const primary =
    userTab !== null
      ? { label: t('chat.worktree.list.goToTab'), run: () => onGoToTab(userTab) }
      : row.session !== null
        ? { label: t('chat.worktree.list.resume'), run: resume }
        : canStartNew
          ? { label: t('chat.worktree.list.newChat'), run: startNew }
          : null;

  const remove = async (force: boolean) => {
    const result = await removeWorktree(tabId, row, force);
    showToast(removalToast(result, row.name, t));
    const focused = document.activeElement;
    if (result.ok && (focused === document.body || item.current?.contains(focused))) onRemoved();
  };

  const onMenuAction = (key: string | number) => {
    if (key === 'shell') places.openShell(row.path);
    else if (key === 'editor') places.openEditor(row.path);
    else if (key === 'copy') {
      void places
        .copyPath(row.path)
        .then(() => showToast({ title: t('common.copied'), tone: 'success' }));
    } else if (key === 'remove') {
      // A clean worktree holds nothing to lose; anything else is asked about first.
      if (row.changes === 0 && row.ahead === 0) void remove(false);
      else setConfirmsRemoval(true);
    }
  };

  const cantRemove = row.keeper
    ? t('chat.worktree.list.removeKept', { name: providerName(row.keeper) })
    : isInUse
      ? t('chat.worktree.list.removeInUse')
      : undefined;
  const named = [row.name, ...(agent ? [providerName(agent)] : [])];
  const hasOwnBranch = row.branch === `worktree-${row.name}`;
  const work = workPhrase(row, t);
  return (
    <li
      ref={item}
      className={styles.row}
      style={{ '--row': order } as CSSProperties}
      data-removing={isRemoving || undefined}
      aria-busy={isWorking || undefined}
    >
      <button
        type="button"
        className={styles.main}
        disabled={primary === null || isRemoving}
        aria-label={primary ? [...named, primary.label].join(t('common.listSeparator')) : undefined}
        onClick={() => primary?.run()}
      >
        <GitBranch {...ICON_SM} className={styles.glyph} />
        <span className={styles.name}>{row.name}</span>
        <ProviderTag provider={agent} />
      </button>
      <span className={styles.branch} data-none={row.branch === null || undefined}>
        {row.branch ?? t('chat.worktree.list.noBranch')}
      </span>
      <span className={styles.status}>
        {parts.map((part, index) => (
          <span key={part.kind}>
            {index > 0 && SEPARATOR}
            {part.kind === 'inUse' && <StatusDot tone="ok" size="small" className={styles.dot} />}
            {part.text}
          </span>
        ))}
      </span>
      {isWorking ? (
        <Spinner size="small" className={styles.time} />
      ) : row.lastActiveAt !== null ? (
        <SessionTime className={styles.time} updatedAt={row.lastActiveAt} now={now} />
      ) : (
        <span className={styles.time} />
      )}
      {!isRemoving && (
        <span className={styles.actions}>
          {userTab !== null ? (
            <RowAction
              label={t('chat.worktree.list.goToTab')}
              icon={<ArrowUpRight {...ICON_SM} />}
              isNarrow={isNarrow}
              isDefault
              onPress={() => onGoToTab(userTab)}
            />
          ) : (
            <>
              <RowAction
                label={t('chat.worktree.list.resume')}
                icon={<History {...ICON_SM} />}
                isNarrow={isNarrow}
                isDefault={row.session !== null}
                unavailable={row.session === null ? t('chat.worktree.list.noSession') : undefined}
                onPress={resume}
              />
              {canStartNew && (
                <RowAction
                  label={t('chat.worktree.list.newChat')}
                  icon={<MessageCirclePlus {...ICON_SM} />}
                  isNarrow={isNarrow}
                  isDefault={row.session === null}
                  onPress={startNew}
                />
              )}
            </>
          )}
          <MenuTrigger>
            <ChatIconButton
              label={t('chat.worktree.list.more')}
              size="small"
              icon={<Ellipsis {...ICON_SM} />}
            />
            <ChatPopover placement="bottom end" offset={4}>
              <Menu
                aria-label={t('chat.worktree.list.more')}
                className={menuClass}
                onAction={onMenuAction}
              >
                <ChatMenuItem id="shell" label={t('chat.worktree.list.openShell')} />
                {/* One an agent keeps for itself is in the Linux user's home, out of its reach. */}
                {!row.keeper && (
                  <ChatMenuItem id="editor" label={t('chat.worktree.list.openEditor')} />
                )}
                <ChatMenuItem id="copy" label={t('chat.worktree.list.copyPath')} />
                <ChatMenuSeparator />
                <ChatMenuItem
                  id="remove"
                  label={t('chat.worktree.list.remove')}
                  description={cantRemove}
                  isDanger
                  isDisabled={cantRemove !== undefined}
                />
              </Menu>
            </ChatPopover>
          </MenuTrigger>
        </span>
      )}
      <ConfirmDialog
        isOpen={confirmsRemoval}
        title={t('chat.worktree.list.removeTitle', { name: row.name })}
        body={
          hasOwnBranch && row.branch !== null
            ? t('chat.worktree.list.removeBody', { work, branch: row.branch })
            : t('chat.worktree.list.removeBodyNoBranch', { work })
        }
        confirmLabel={t('common.remove')}
        isDanger
        onOpenChange={setConfirmsRemoval}
        onConfirm={() => void remove(true)}
      />
      <InUseDialog
        places={resuming.places}
        onFork={resuming.fork}
        onTakeOver={resuming.takeOver}
        onDismiss={resuming.dismiss}
      />
    </li>
  );
}
