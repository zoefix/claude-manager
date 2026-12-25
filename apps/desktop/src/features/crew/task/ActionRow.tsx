import { ChevronDown, GitFork, GitMerge, GitPullRequestArrow, Play, Square } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { Tooltip } from '@/ui/Tooltip';
import { isAccount } from '../model/workers';
import { useMovableTo } from '../rail/MoveMenu';
import { TalkButton } from '../ui/TalkButton';
import { ForkSheet } from './ForkSheet';
import { MoveTaskMenu } from './MoveTaskMenu';
import styles from './TaskHeader.module.css';
import { hasWorkToMerge, movesFirst, offersOf } from './taskModel';
import type { TaskActions } from './useTaskActions';

/** Takes its work in: merged here, or handed in to the project's own merge queue. */
function MergeButton({
  project,
  task,
  actions,
}: {
  project: CrewProject;
  task: CrewTask;
  actions: TaskActions;
}) {
  const { t } = useTranslation();
  const hasWork = hasWorkToMerge(task);
  const handsIn = project.handIn !== undefined && hasWork;
  const button = (
    <TalkButton
      variant="primary"
      size="small"
      icon={
        handsIn ? (
          <GitPullRequestArrow size={14} strokeWidth={2} aria-hidden="true" />
        ) : (
          <GitMerge size={14} strokeWidth={2} aria-hidden="true" />
        )
      }
      isPending={actions.isMerging}
      onPress={actions.merge}
    >
      {handsIn
        ? t(task.handIn?.state === 'rejected' ? 'crewTask.handIn.again' : 'crewTask.handIn.action')
        : t(hasWork ? 'crew.task.merge' : 'crew.task.accept')}
    </TalkButton>
  );
  return handsIn ? <Tooltip content={t('crewTask.handIn.hint')}>{button}</Tooltip> : button;
}

/** What the person can do about a task, in one row under who does it. */
export function ActionRow({
  project,
  task,
  actions,
  onOpen,
}: {
  project: CrewProject;
  task: CrewTask;
  actions: TaskActions;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const offers = offersOf(task);
  const [isDiscarding, setIsDiscarding] = useState(false);
  const [isForking, setIsForking] = useState(false);
  const standIns = useMovableTo(project, task.member, task.worker);
  const isClosed = task.state === 'closed';
  // Where the stop card leads elsewhere (someone else, or signing in), going on steps back.
  const cause = task.stop?.cause;
  const goOnLeads = !(
    (movesFirst(cause) && standIns.length > 0) ||
    (cause === 'signed_out' && isAccount(task.worker))
  );
  if (isClosed && !offers.canFork) return null;
  return (
    <div className={styles.actions} role="toolbar" aria-label={t('crew.task.actions')}>
      {offers.canMerge && <MergeButton project={project} task={task} actions={actions} />}
      {offers.canGoOn && (
        <TalkButton
          variant={goOnLeads ? 'primary' : 'card'}
          size="small"
          icon={<Play size={12} fill="currentColor" strokeWidth={0} aria-hidden="true" />}
          isPending={actions.isGoingOn}
          onPress={actions.goOn}
        >
          {t('crew.task.goOn')}
        </TalkButton>
      )}
      {offers.canStop && (
        <TalkButton
          size="small"
          icon={<Square size={10} fill="currentColor" strokeWidth={0} aria-hidden="true" />}
          isPending={actions.isStopping}
          onPress={actions.stop}
        >
          {t('crew.task.stop')}
        </TalkButton>
      )}
      {offers.canMove && <MoveTaskMenu project={project} task={task} actions={actions} />}
      {offers.canFork && (
        <TalkButton
          size="small"
          icon={<GitFork size={13} strokeWidth={2} aria-hidden="true" />}
          onPress={() => setIsForking(true)}
        >
          {t('crewTask.fork.action')}
        </TalkButton>
      )}
      {offers.canClose && (
        <MenuTrigger>
          <TalkButton size="small">
            {t('crew.task.close')}
            <ChevronDown size={13} strokeWidth={2} aria-hidden="true" />
          </TalkButton>
          <Menu
            aria-label={t('crew.task.close')}
            placement="bottom start"
            onAction={(how) => {
              if (how === 'discarded') setIsDiscarding(true);
              else if (how === 'keepFolder') actions.close('accepted', true);
              else if (how === 'accepted' || how === 'kept') actions.close(how);
            }}
          >
            <MenuItem id="accepted" detail={t('crew.close.acceptedHint')}>
              {t('crew.close.accepted')}
            </MenuItem>
            {task.worktree && (
              <MenuItem id="keepFolder" detail={t('crewTask.close.keepFolderHint')}>
                {t('crewTask.close.keepFolder')}
              </MenuItem>
            )}
            <MenuItem id="kept" detail={t('crew.close.keptHint')}>
              {t('crew.close.kept')}
            </MenuItem>
            <MenuSeparator />
            <MenuItem id="discarded" isDestructive detail={t('crew.close.discardedHint')}>
              {t('crew.close.discarded')}
            </MenuItem>
          </Menu>
        </MenuTrigger>
      )}
      <AlertDialog
        isOpen={isDiscarding}
        onOpenChange={setIsDiscarding}
        tone="danger"
        title={t('crew.close.confirmTitle', { title: task.title })}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              onPress={() => {
                close();
                actions.close('discarded');
              }}
            >
              {t('crew.close.discarded')}
            </Button>
          </>
        )}
      >
        {t('crew.close.confirmBody')}
      </AlertDialog>
      {isForking && (
        <ForkSheet
          project={project}
          task={task}
          onClose={() => setIsForking(false)}
          onForked={onOpen}
        />
      )}
    </div>
  );
}
