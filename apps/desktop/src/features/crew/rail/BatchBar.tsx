import {
  Archive,
  ArrowRightLeft,
  ArrowUpToLine,
  GitMerge,
  GitPullRequestArrow,
  MessageSquare,
  Play,
  X,
} from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Button, DialogTrigger, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject, CrewTask } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button as UiButton } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { Popover } from '@/ui/Popover';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import { Tooltip } from '@/ui/Tooltip';
import { type BatchAction, takers } from '../model/batch';
import { ApprovalStrip } from './ApprovalStrip';
import styles from './BatchBar.module.css';
import { BatchSend } from './BatchSend';
import { MoveMenu, movableTo } from './MoveMenu';
import { type BatchRequest, useBatch } from './useBatch';

const ICONS: Readonly<Record<BatchAction, ReactNode>> = {
  send: <MessageSquare />,
  merge: <GitMerge />,
  goOn: <Play />,
  first: <ArrowUpToLine />,
  move: <ArrowRightLeft />,
  close: <Archive />,
};

/** A step the person confirms first, when it takes more than one task. */
type Confirmed = Extract<BatchRequest, { action: 'merge' | 'close' }>;

/**
 * What can be done with the picked tasks, floating at the foot of the rail. Each action takes the
 * picked ones it can and says how many; one it cannot take says why.
 */
export function BatchBar({
  project,
  tasks,
  hasAll,
  onSelectAll,
  onStop,
  onDone,
}: {
  project: CrewProject;
  /** The picked tasks. */
  tasks: readonly CrewTask[];
  /** Every task in view is picked. */
  hasAll: boolean;
  onSelectAll: () => void;
  onStop: () => void;
  onDone: (done: readonly string[]) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const batch = useBatch(onDone);
  const [open, setOpen] = useState<'send' | 'move' | 'close' | null>(null);
  const [confirm, setConfirm] = useState<Confirmed | null>(null);
  const [draft, setDraft] = useState('');

  // With a hand-in command set, finished work goes to the project's own queue, not merged here.
  const handsIn = project.handIn !== undefined;
  const wordsOf = (id: BatchAction) => (handsIn && id === 'merge' ? 'handIn' : id);

  const reasonFor = (action: BatchAction): string | undefined => {
    if (tasks.length === 0) return t('crewRail.batch.none');
    if (takers(action, tasks).length === 0) return t(`crewRail.batch.why.${wordsOf(action)}`);
    if (action === 'move' && movableTo(project).length === 0) {
      return t('crewRail.batch.why.noMember');
    }
    return undefined;
  };
  const run = (request: BatchRequest) => batch.run(request, takers(request.action, tasks));
  const askFirst = (request: Confirmed) => {
    if (takers(request.action, tasks).length > 1) setConfirm(request);
    else run(request);
  };
  const move = (member: CrewMember) => {
    const there = takers('move', tasks).filter((task) => task.member !== member.id);
    if (there.length === 0) {
      showToast({ title: t('crewRail.batch.alreadyThere', { member: member.name }) });
      return;
    }
    batch.run({ action: 'move', member }, there);
  };

  /** One of the bar's buttons; `onPress` is left out where a trigger around it opens something. */
  const action = (id: BatchAction, onPress?: () => void) => {
    const reason = reasonFor(id);
    const count = takers(id, tasks).length;
    const words = wordsOf(id);
    const caption = t(`crewRail.batch.actions.${words}`);
    const label = reason
      ? t('crewRail.batch.unavailable', { action: caption, reason })
      : t(`crewRail.batch.labels.${words}`, { count });
    return (
      <Tooltip content={reason ?? label} placement="top">
        <Button
          className={styles.action}
          aria-label={label}
          aria-disabled={reason ? true : undefined}
          isDisabled={batch.running !== null && batch.running !== id}
          isPending={batch.running === id}
          onPress={reason ? undefined : onPress}
        >
          <span className={styles.icon} aria-hidden="true">
            {batch.running === id ? (
              <Spinner size="small" />
            ) : words === 'handIn' ? (
              <GitPullRequestArrow />
            ) : (
              ICONS[id]
            )}
          </span>
          <span className={styles.caption} aria-hidden="true">
            {caption}
          </span>
          {!reason && count < tasks.length && (
            <span className={styles.badge} aria-hidden="true">
              {format.number(count)}
            </span>
          )}
        </Button>
      </Tooltip>
    );
  };
  const opens = (id: 'send' | 'move' | 'close') => (isOpen: boolean) =>
    setOpen(isOpen && !reasonFor(id) && batch.running === null ? id : null);

  const confirmCount = confirm ? takers(confirm.action, tasks).length : 0;

  return (
    <section className={styles.bar} aria-label={t('crewRail.batch.label')} data-crew-glass="">
      <div className={styles.head}>
        <span className={styles.selected} role="status">
          {t('crewRail.batch.selected', { count: tasks.length })}
        </span>
        {!hasAll && (
          <Button className={styles.all} onPress={onSelectAll}>
            {t('crewRail.batch.all')}
          </Button>
        )}
        <IconButton
          label={t('crewRail.batch.stop')}
          icon={<X />}
          size="small"
          className={styles.stop}
          onPress={onStop}
        />
      </div>
      <ApprovalStrip project={project.id} tasks={tasks} onDone={onDone} />
      <div className={styles.actions}>
        <DialogTrigger isOpen={open === 'send'} onOpenChange={opens('send')}>
          {action('send')}
          <Popover aria-label={t('crewRail.batch.actions.send')} placement="top start">
            <BatchSend
              count={takers('send', tasks).length}
              draft={draft}
              onDraft={setDraft}
              onSend={(text) => {
                setOpen(null);
                setDraft('');
                run({ action: 'send', text });
              }}
            />
          </Popover>
        </DialogTrigger>
        {action('merge', () => askFirst({ action: 'merge', isHandIn: handsIn }))}
        {action('goOn', () => run({ action: 'goOn' }))}
        {action('first', () => run({ action: 'first' }))}
        <MoveMenu
          project={project}
          isOpen={open === 'move'}
          onOpenChange={opens('move')}
          onPick={move}
        >
          {action('move')}
        </MoveMenu>
        <MenuTrigger isOpen={open === 'close'} onOpenChange={opens('close')}>
          {action('close')}
          <Menu
            aria-label={t('crewRail.batch.actions.close')}
            placement="top end"
            onAction={(how) => {
              if (how === 'accepted' || how === 'kept') askFirst({ action: 'close', how });
            }}
          >
            <MenuItem id="accepted" detail={t('crew.close.acceptedHint')}>
              {t('crew.close.accepted')}
            </MenuItem>
            <MenuItem id="kept" detail={t('crew.close.keptHint')}>
              {t('crew.close.kept')}
            </MenuItem>
          </Menu>
        </MenuTrigger>
      </div>
      <AlertDialog
        isOpen={confirm !== null}
        onOpenChange={(isOpen) => {
          if (!isOpen) setConfirm(null);
        }}
        title={
          confirm?.action === 'close'
            ? t(`crewRail.confirm.${confirm.how}Title`, { count: confirmCount })
            : t(`crewRail.confirm.${handsIn ? 'handIn' : 'merge'}Title`, { count: confirmCount })
        }
        actions={(close) => (
          <>
            <UiButton onPress={close} autoFocus>
              {t('common.cancel')}
            </UiButton>
            <UiButton
              variant="primary"
              onPress={() => {
                close();
                if (confirm) run(confirm);
              }}
            >
              {confirm?.action === 'close'
                ? t(`crew.close.${confirm.how}`)
                : t(handsIn ? 'crewTask.handIn.action' : 'crew.task.merge')}
            </UiButton>
          </>
        )}
      >
        {confirm?.action === 'close'
          ? t(`crew.close.${confirm.how}Hint`)
          : t(`crewRail.confirm.${handsIn ? 'handIn' : 'merge'}Body`)}
      </AlertDialog>
    </section>
  );
}
