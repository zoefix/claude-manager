import { useQueryClient } from '@tanstack/react-query';
import { ChevronDown, Play } from 'lucide-react';
import { useState } from 'react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { CrewMember, CrewProject, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button as UiButton } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import { putTask } from '../crewMutations';
import { isAccount } from '../model/workers';
import { movesFirst, offersOf } from '../task/taskModel';
import { useTaskActions } from '../task/useTaskActions';
import { EngineFixButton } from '../ui/EngineFixButton';
import { useRefusal } from '../useRefusal';
import { useEngineOf } from '../useWorkers';
import { MoveMenu, movableTo, useMovableTo } from './MoveMenu';
import styles from './StoppedActions.module.css';

/**
 * Hands the task over and says so. By the call itself: these buttons go as soon as the task
 * goes on, which may be before the answer comes.
 */
function useHandOver(task: CrewTask): (member: CrewMember) => void {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  return (member) => {
    client.call('crew.moveTask', { task: task.id, member: member.id }).then((moved) => {
      putTask(queryClient, moved);
      const said = t('crew.task.moved', { member: spacedName(member.name) });
      showToast({ title: tightenPunctuation(said) });
    }, refuse);
  };
}

/**
 * Under a stopped task's row: continue it, hand it to someone else, or close it. The way its
 * cause asks for leads: someone else where going on would stop again, signing in where that is
 * what it lacks.
 */
export function StoppedActions({ project, task }: { project: CrewProject; task: CrewTask }) {
  const { t } = useTranslation();
  const actions = useTaskActions(task);
  const handOver = useHandOver(task);
  const engineOf = useEngineOf();
  const offers = offersOf(task);
  const [isDiscarding, setIsDiscarding] = useState(false);
  const others = movableTo(project, task.member);
  const standIns = useMovableTo(project, task.member, task.worker);
  const cause = task.stop?.cause;
  const isMoveFirst = movesFirst(cause) && standIns.length > 0;
  const needsSignIn = cause === 'signed_out' && isAccount(task.worker);
  const engine = project.members.find((each) => each.id === task.member)?.engine;

  const goOn = offers.canGoOn && (
    <Button
      key="goOn"
      className={styles.action}
      data-primary={(!isMoveFirst && !needsSignIn) || undefined}
      isPending={actions.isGoingOn}
      onPress={() => {
        actions.goOn();
        announce(t('crewRail.actions.goingOn', { title: task.title }));
      }}
    >
      {actions.isGoingOn ? (
        <Spinner size="small" />
      ) : (
        <Play size={10} fill="currentColor" strokeWidth={0} aria-hidden="true" />
      )}
      {t('crewRail.actions.goOn')}
    </Button>
  );
  const move = others.length > 0 && (
    <MoveMenu
      key="move"
      project={project}
      exclude={task.member}
      avoid={isMoveFirst ? task.worker : undefined}
      onPick={handOver}
    >
      <Button className={styles.action} data-primary={isMoveFirst || undefined}>
        {t('crewRail.actions.move')}
        <ChevronDown className={styles.more} aria-hidden="true" />
      </Button>
    </MoveMenu>
  );
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset holds form fields; these are buttons.
    <div
      className={styles.actions}
      role="group"
      aria-label={t('crewRail.actions.label', { title: task.title })}
    >
      {needsSignIn && (
        <EngineFixButton worker={task.worker} engine={engineOf(task.worker, engine)} />
      )}
      {isMoveFirst ? [move, goOn] : [goOn, move]}
      {offers.canClose && (
        <MenuTrigger>
          <Button className={styles.action}>
            {t('crewRail.actions.close')}
            <ChevronDown className={styles.more} aria-hidden="true" />
          </Button>
          <Menu
            aria-label={t('crewRail.actions.close')}
            placement="top start"
            onAction={(how) => {
              if (how === 'discarded') setIsDiscarding(true);
              else if (how === 'accepted' || how === 'kept') actions.close(how);
            }}
          >
            <MenuItem id="accepted" detail={t('crew.close.acceptedHint')}>
              {t('crew.close.accepted')}
            </MenuItem>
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
            <UiButton onPress={close} autoFocus>
              {t('common.cancel')}
            </UiButton>
            <UiButton
              variant="destructive"
              onPress={() => {
                close();
                actions.close('discarded');
              }}
            >
              {t('crew.close.discarded')}
            </UiButton>
          </>
        )}
      >
        {t('crew.close.confirmBody')}
      </AlertDialog>
    </div>
  );
}
