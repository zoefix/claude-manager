import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { agentsOf } from '../agents/fields';
import { TaskAgents } from '../agents/TaskAgents';
import { needsAuthorization } from '../model/engines';
import { flagsOf } from '../model/flags';
import { rowLine, type WordContext } from '../model/taskWords';
import { EngineFixButton } from '../ui/EngineFixButton';
import { useWhen } from '../useWhen';
import { StartAnyway } from './StartAnyway';
import { StoppedActions } from './StoppedActions';
import { TaskRow } from './TaskRow';
import type { RailSelection } from './useRailSelection';
import type { TaskTime } from './useTaskTime';

/** What every row of the rail takes from it. */
export interface RowSetting {
  project: CrewProject;
  context: WordContext;
  now: number;
  timeOf: (task: CrewTask) => TaskTime;
  /** The task open in the middle. */
  openTask: string | undefined;
  selection: RailSelection;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}

/**
 * A task as the rail shows it: its row and marks, with the one thing the person does before its
 * account can take it; under it its subagents at a glance; under a stopped one the ways on, under
 * one held back for quota the way to start it all the same.
 */
export function RailTaskRow({
  task,
  setting,
  isNested = false,
  isOnCard = false,
}: {
  task: CrewTask;
  setting: RowSetting;
  isNested?: boolean;
  isOnCard?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const { project, context, selection, now } = setting;
  const words = rowLine(task, context, t, isOnCard);
  const flags = flagsOf(
    task,
    { titleOf: context.titleOf, isPaused: context.isPaused, now, span: when.span },
    t,
  );
  const account = 'account' in task.worker ? task.worker.account : null;
  const needsSignIn =
    account !== null && task.state === 'waiting' && needsAuthorization(context.workerOf(task));
  const agents = agentsOf(task);
  return (
    <>
      <TaskRow
        action={needsSignIn ? <EngineFixButton account={account} engine="desktop" /> : null}
        project={project.id}
        task={task}
        member={context.memberOf(task.member)}
        line={words.text}
        detail={words.detail}
        tone={words.tone}
        flags={flags}
        time={setting.timeOf(task)}
        isOpen={task.id === setting.openTask}
        isNested={isNested}
        isOnCard={isOnCard}
        pick={{
          isOn: selection.isOn,
          isPicked: selection.ids.has(task.id),
          press: (isRange) => selection.press(task.id, isRange),
        }}
        onOpen={setting.onOpen}
      />
      <Collapse isOpen={agents !== undefined}>
        {agents && <TaskAgents task={task} agents={agents} place="rail" isNested={isNested} />}
      </Collapse>
      {task.state === 'stopped' && (
        <Collapse isOpen={!selection.isOn}>
          <StoppedActions project={project} task={task} />
        </Collapse>
      )}
      {task.state === 'waiting' && task.wait?.reason === 'quota' && (
        <Collapse isOpen={!selection.isOn}>
          <StartAnyway worker={task.worker} name={task.workerName} />
        </Collapse>
      )}
    </>
  );
}
