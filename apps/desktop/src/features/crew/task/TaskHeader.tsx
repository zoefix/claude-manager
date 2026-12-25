import { FileDiff, Maximize2, Minimize2, Zap } from 'lucide-react';
import type { Ref } from 'react';
import { Button as AriaButton, ToggleButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PaneSwitch } from '@/features/claudeChat/ChatPaneSwitch';
import type { ChatPane } from '@/features/claudeChat/chatModel';
import { useCrewTask } from '@/ipc/crewQueries';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { IconButton } from '@/ui/IconButton';
import { agentsOf } from '../agents/fields';
import { TaskAgents } from '../agents/TaskAgents';
import { needsAuthorization } from '../model/engines';
import { taskLine } from '../model/taskWords';
import { isAccount } from '../model/workers';
import { TaskFace } from '../people/TaskFace';
import { WorkerName } from '../people/WorkerName';
import { BackWords } from '../ui/BackWords';
import { EngineFixButton } from '../ui/EngineFixButton';
import { useRunsWith } from '../useRunsWith';
import { useWordContext } from '../useWordContext';
import { ActionRow } from './ActionRow';
import styles from './TaskHeader.module.css';
import { MoreMenu, RecentMenu } from './TaskMenus';
import { TaskNotes } from './TaskNotes';
import type { TaskActions } from './useTaskActions';

/** The way into what it changed, in the middle column. */
export interface ChangesToggle {
  count: number;
  isShown: boolean;
  onToggle: () => void;
  ref: Ref<HTMLButtonElement>;
}

/**
 * Over a task's conversation: the way back, the tasks looked at lately, who does it and how it
 * goes, what else to know, and what the person can do about it.
 */
export function TaskHeader({
  project,
  task,
  at,
  backTo,
  pane,
  onPane,
  changes,
  actions,
  onBack,
  onMove,
  onOpen,
}: {
  project: CrewProject;
  task: CrewTask;
  at: 'side' | 'middle';
  /** What going back shows: the list, or a goal's conversation; null: it hides the side. */
  backTo: string | null;
  /** Which of its two views shows; null for a task with only one, or while changes show. */
  pane: ChatPane | null;
  onPane: (pane: ChatPane) => void;
  changes: ChangesToggle | null;
  actions: TaskActions;
  onBack: () => void;
  /** Between the side and the middle. */
  onMove: (to: 'side' | 'middle') => void;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const context = useWordContext(project);
  const member = context.memberOf(task.member);
  const { text, tone } = taskLine(task, { ...context, isBesideName: true }, t, true);
  const { data: detail } = useCrewTask(task.id);
  const runs = useRunsWith({ ...task, tier: task.tier ?? detail?.tier }, member?.engine);
  const tier = runs.speed;
  const agents = agentsOf(task);
  return (
    <header className={styles.header} data-at={at} data-reviewing={changes?.isShown || undefined}>
      <div className={styles.bar}>
        <AriaButton className={styles.back} onPress={onBack}>
          <BackWords to={backTo} className={styles.backName} />
        </AriaButton>
        <RecentMenu project={project} task={task} onOpen={onOpen} />
        <span className={styles.spacer} />
        {changes && (
          <ToggleButton
            ref={changes.ref}
            className={styles.diff}
            isSelected={changes.isShown}
            onChange={changes.onToggle}
            aria-label={t('crewTask.changes.toggleCount', { count: changes.count })}
          >
            <FileDiff size={14} strokeWidth={1.9} aria-hidden="true" />
            <span className={styles.diffName}>{t('crewTask.changes.toggle')}</span>
            <span className={styles.count}>{changes.count}</span>
          </ToggleButton>
        )}
        {pane !== null && (
          <PaneSwitch
            value={pane}
            onChange={onPane}
            className={styles.panes}
            labelClassName={styles.paneName}
          />
        )}
        <IconButton
          label={t(at === 'side' ? 'crew.task.enlarge' : 'crew.task.shrink')}
          icon={at === 'side' ? <Maximize2 /> : <Minimize2 />}
          size="small"
          onPress={() => onMove(at === 'side' ? 'middle' : 'side')}
        />
        <MoreMenu task={task} />
      </div>
      <div className={styles.who}>
        <TaskFace
          project={project.id}
          member={member}
          task={task}
          size={36}
          tone={task.state === 'working' || tone === 'you' ? tone : undefined}
        />
        <div className={styles.words}>
          <h2 className={styles.title} title={task.title} tabIndex={-1} data-task-title>
            {task.title}
            {task.ref && <span className={styles.ref}>{task.ref}</span>}
          </h2>
          <p className={styles.line} data-tone={tone}>
            <WorkerName
              worker={task.worker}
              name={task.workerName}
              before={task.memberName}
              className={styles.name}
            />
            <span className={styles.state} title={text}>
              {text}
            </span>
          </p>
          <p className={styles.setup}>
            <span className={styles.runs} title={runs.words.sentence} aria-hidden="true">
              {[runs.words.model, runs.words.effort].filter(Boolean).join(' · ')}
            </span>
            <span className="visually-hidden">{runs.words.sentence}</span>
            {tier && (
              <span className={styles.tier}>
                <Zap aria-hidden="true" />
                <span className="visually-hidden">{t('crew.task.speed')}</span>
                {tier}
              </span>
            )}
          </p>
        </div>
        {task.state === 'waiting' &&
          isAccount(task.worker) &&
          needsAuthorization(context.workerOf(task)) && (
            <EngineFixButton worker={task.worker} engine="desktop" />
          )}
      </div>
      {/* Reviewing the lines, the room goes to them; the notes are one step back. */}
      {!changes?.isShown && <TaskNotes project={project} task={task} onOpen={onOpen} />}
      <Collapse isOpen={!changes?.isShown && agents !== undefined}>
        {agents && <TaskAgents task={task} agents={agents} place="details" />}
      </Collapse>
      <ActionRow project={project} task={task} actions={actions} onOpen={onOpen} />
    </header>
  );
}
