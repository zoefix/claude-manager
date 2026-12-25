import type { TFunction } from 'i18next';
import { CircleAlert, GitBranch, Square } from 'lucide-react';
import {
  type RefObject,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { useHost } from '@/ipc/DaemonProvider';
import { send } from '../chatRoute';
import { formatElapsed } from '../format';
import { ChatIconButton } from '../kit/ChatButton';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_XS } from '../kit/icons';
import { Markdown } from '../Markdown';
import { tellsOutput } from '../provider';
import { ReadOnlyContext } from '../stopped/readOnly';
import { ToolRow } from '../ToolGroup';
import { useHasTabTerminal, useTabProvider } from '../tabProvider';
import { isQuietTool } from '../toolSummary';
import { exitCodeOnHost } from '../tools/hostCommand';
import { AgentPrompt } from './AgentPrompt';
import { stepTitle } from './stepTitle';
import styles from './TaskCard.module.css';
import { TaskRun } from './TaskRun';
import { type BackgroundTask, exitOf, plainOutput, taskDuration } from './taskModel';
import { latestStep, MAX_SHOWN_DEPTH } from './taskNesting';
import { canStopTask } from './taskStop';
import { pendingStop, stopFromPanel } from './tasksActions';
import { useTaskPrompt } from './useTaskPrompt';
import { type TaskRunSource, type TaskRunWords, useTaskRun } from './useTaskRun';
import { useTaskWords } from './useTaskWords';
import { useToldTask } from './useToldTask';

/** The CLI's line on a call to a server that it waited for no longer, however that went. */
const SERVER_COMPLETED = /^MCP task \S+ \([^)]*\) completed\b/;
const OUTPUT_POLL_MS = 2000;
const FLASH_MS = 1400;
/** Rows that held the focus as they left one list of the panel, for the same task in the next. */
const focusHandOff = new Set<string>();

/** Scrolls the panel's own list to the row, and nothing around it: the panel may be sliding in. */
export function revealInList(element: HTMLElement): void {
  const list = element.closest<HTMLElement>('[data-task-list]');
  if (!list) return;
  const row = element.getBoundingClientRect();
  const view = list.getBoundingClientRect();
  if (row.top < view.top) list.scrollTop -= view.top - row.top;
  else if (row.bottom > view.bottom) list.scrollTop += row.bottom - view.bottom;
}

/** The small triangle that says a row opens. */
export function Caret({ isOpen }: { isOpen: boolean }) {
  return (
    <svg
      className={styles.caret}
      data-open={isOpen || undefined}
      viewBox="0 0 8 8"
      width="8"
      height="8"
      aria-hidden="true"
    >
      <path d="M2.1 1.2a.4.4 0 0 1 .62-.33l3.5 2.8a.4.4 0 0 1 0 .66l-3.5 2.8a.4.4 0 0 1-.62-.33z" />
    </svg>
  );
}

/** The branch of the worktree a subagent works in, as quiet words beside what it is doing. */
export function TaskBranch({ branch, className }: { branch: string; className?: string }) {
  const { t } = useTranslation();
  return (
    <span className={className} title={branch}>
      <GitBranch {...ICON_XS} />
      <span aria-hidden="true">{branch}</span>
      <span className="visually-hidden">{t('chat.worktree.row.branch', { branch })}</span>
    </span>
  );
}

/** What a running command has written so far, read again while its row is open. */
function useLiveOutput(tabId: string, task: BackgroundTask, isExpanded: boolean): void {
  const { cliId, kind, state } = task;
  const isTold = tellsOutput(useTabProvider(tabId));
  useEffect(() => {
    if (isTold || !isExpanded || kind !== 'shell' || state !== 'running' || !cliId) return;
    const read = () => send(tabId, { type: 'read_task_output', task: cliId });
    read();
    const timer = window.setInterval(read, OUTPUT_POLL_MS);
    return () => window.clearInterval(timer);
  }, [tabId, cliId, kind, state, isExpanded, isTold]);
}

function Section({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className={styles.section}>
      <div className={styles.label}>{label}</div>
      {children}
    </div>
  );
}

function endingLine(task: BackgroundTask, t: TFunction): string {
  if (SERVER_COMPLETED.test(task.summary)) {
    const code = exitCodeOnHost(task.result);
    return code === undefined ? '' : t('chat.tasks.exitCode', { code });
  }
  const exit = exitOf(task.summary);
  if (exit?.note) return t('chat.tasks.exitCodeNote', { code: exit.code, note: exit.note });
  if (exit) return t('chat.tasks.exitCode', { code: exit.code });
  return task.state === 'done' ? '' : task.summary;
}

/** The model and effort in full, each under the name the model menu gives it. */
export function RunFacts({ task, run }: { task: TaskRunSource; run: TaskRunWords }) {
  const { t } = useTranslation();
  return (
    <dl className={styles.run}>
      <div className={styles.runFact}>
        <dt>{t('chat.model.label')}</dt>
        <dd title={task.model !== run.model ? (task.model ?? undefined) : undefined}>
          {run.model}
        </dd>
      </div>
      {run.effort && (
        <div className={styles.runFact}>
          <dt>{t('chat.effort.label')}</dt>
          <dd>{run.effort}</dd>
        </div>
      )}
    </dl>
  );
}

/**
 * What a task did. In place, under its line in the conversation: what it is that line says, and
 * what it was told whoever draws it.
 */
export function TaskDetails({
  tabId,
  task,
  run,
  isInPlace = false,
}: {
  tabId: string;
  task: BackgroundTask;
  run: TaskRunWords | null;
  isInPlace?: boolean;
}) {
  const { t } = useTranslation();
  const prompt = useTaskPrompt(tabId, task);
  const hasTerminal = useHasTabTerminal(tabId);
  const host = useHost();
  const openWebLink = useOpenWebLink();
  const words = useTaskWords();
  const steps = task.steps.filter((step) => !isQuietTool(step.tool));
  const ending = endingLine(task, t);
  const facts = [
    words.kind(task),
    task.detail,
    task.kind === 'agent' && task.isBackground ? t('chat.tasks.inBackground') : '',
  ].filter(Boolean);
  const isCommand = task.kind === 'shell';
  const isEmpty = !task.command && steps.length === 0 && !task.result && !ending;
  const nothing = hasTerminal ? 'chat.tasks.noDetails' : 'codex.chat.tasks.noDetails';
  const noOutput = task.isUnreadable ? t('chat.tasks.unreadable') : t('chat.tasks.noOutput');
  return (
    <div className={styles.details} data-in-place={isInPlace || undefined}>
      {(!isInPlace || run) && (
        <div className={styles.about}>
          {!isInPlace && (
            <div className={styles.facts}>
              {facts.join(' · ')}
              {task.branch && (
                <>
                  {' · '}
                  <TaskBranch branch={task.branch} className={styles.branchFact} />
                </>
              )}
            </div>
          )}
          {run && <RunFacts task={task} run={run} />}
        </div>
      )}
      {prompt && !isInPlace && <AgentPrompt text={prompt} />}
      {task.command && <pre className={styles.code}>{task.command}</pre>}
      {steps.length > 0 && (
        <Section label={t('chat.tasks.steps')}>
          <div className={styles.steps}>
            {steps.map((step) => (
              <ToolRow key={step.id} item={step} title={stepTitle(step, false, t)} isCompact />
            ))}
          </div>
        </Section>
      )}
      {ending && (
        <div className={styles.ending} data-failed={task.state === 'failed' || undefined}>
          {ending}
        </div>
      )}
      {task.result &&
        (isCommand ? (
          <Section label={t('chat.tasks.output')}>
            <pre className={styles.code}>{plainOutput(task.result)}</pre>
          </Section>
        ) : (
          <Section label={t('chat.tasks.result')}>
            <div className={styles.answer}>
              <Markdown
                text={task.result}
                onLink={(url) => openWebLink(url)}
                onCopy={(text) => void host.copyText(text)}
              />
            </div>
          </Section>
        ))}
      {isEmpty && (
        <p className={styles.quiet}>{task.state === 'running' ? noOutput : t(nothing)}</p>
      )}
      {!isEmpty && isCommand && (!task.result || task.isUnreadable) && task.state === 'running' && (
        <p className={styles.quiet}>{noOutput}</p>
      )}
    </div>
  );
}

/** A stop that outlives the row asking for it: the row may be drawn again before it is answered. */
function useStop(tabId: string, taskId: string, isAsked = false) {
  const { t } = useTranslation();
  const [request, setRequest] = useState(() => pendingStop(tabId, taskId) ?? null);
  useEffect(() => {
    if (!request) return;
    let isCurrent = true;
    void request.then(() => {
      if (isCurrent) setRequest(null);
    });
    return () => {
      isCurrent = false;
    };
  }, [request]);
  return {
    isStopping: request !== null || isAsked,
    stop: () => setRequest(stopFromPanel(tabId, taskId, t)),
  };
}

/** The task's own stop, beside its line and never inside it. No confirmation: `/tasks` asks none. */
function StopButton({
  tabId,
  task,
  title,
}: {
  tabId: string;
  task: BackgroundTask;
  title: string;
}) {
  const { t } = useTranslation();
  const { isStopping, stop } = useStop(tabId, task.id, task.isStopping === true);
  return (
    <span className={styles.stop}>
      <ChatIconButton
        label={isStopping ? t('chat.tasks.stopping') : t('chat.tasks.stopTask', { title })}
        size="small"
        isMuted
        isPending={isStopping}
        icon={
          isStopping ? (
            <DotsSpinner isSmall />
          ) : (
            <Square size={10} fill="currentColor" strokeWidth={0} aria-hidden="true" />
          )
        }
        onPress={stop}
      />
    </span>
  );
}

/**
 * A task that ends moves from the running list to the finished one, which draws its row anew.
 * Focus inside the old row goes on to the new one, instead of falling out of the panel.
 */
function useFocusHandOff(
  tabId: string,
  taskId: string,
  row: RefObject<HTMLElement | null>,
  head: RefObject<HTMLButtonElement | null>,
): void {
  useLayoutEffect(() => {
    const key = `${tabId}\u0000${taskId}`;
    const element = head.current;
    if (focusHandOff.delete(key) && element) {
      // Its list may be folded away: then the list's own toggle, which leads to it.
      if (element.closest('[hidden]')) {
        element.closest('section')?.querySelector<HTMLElement>('[data-list-toggle]')?.focus();
      } else {
        element.focus({ preventScroll: true });
        revealInList(element);
      }
    }
    return () => {
      if (!row.current?.contains(document.activeElement)) return;
      focusHandOff.add(key);
      // Only the row drawn in this same commit takes it up.
      queueMicrotask(() => focusHandOff.delete(key));
    };
  }, [tabId, taskId, row, head]);
}

/** What a running subagent does now, as one quiet line under its title while the row is shut. */
function useLatestLine(task: BackgroundTask, isExpanded: boolean): string | null {
  const { t } = useTranslation();
  if (isExpanded || task.state !== 'running' || task.kind !== 'agent') return null;
  const step = latestStep(task);
  return step ? stepTitle(step, step.state === 'running', t) : null;
}

/**
 * One task: a line with how long it took, opening to what it did. `depth` and `parent` place a
 * task a subagent started under that subagent.
 */
export function TaskCard({
  tabId,
  task,
  now,
  isExpanded,
  focusSerial,
  onToggle,
  depth = 0,
  parent = null,
}: {
  tabId: string;
  task: BackgroundTask;
  now: number;
  isExpanded: boolean;
  focusSerial: number | null;
  onToggle: () => void;
  depth?: number;
  parent?: BackgroundTask | null;
}) {
  const { t } = useTranslation();
  const words = useTaskWords();
  const run = useTaskRun(tabId)(task);
  const latest = useLatestLine(task, isExpanded);
  const row = useRef<HTMLLIElement>(null);
  const head = useRef<HTMLButtonElement>(null);
  const panel = useId();
  const [isFlashing, setIsFlashing] = useState(false);
  // Details stay in place once opened, so closing can animate and open rows keep their scroll.
  const [hasOpened, setHasOpened] = useState(isExpanded);
  const told = useToldTask(tabId, task);
  const title = words.title(told);
  const duration = taskDuration(task, now);
  const isReadOnly = useContext(ReadOnlyContext);
  const canStop = !isReadOnly && canStopTask(task);
  useLiveOutput(tabId, task, isExpanded);
  useFocusHandOff(tabId, task.id, row, head);

  useEffect(() => {
    if (isExpanded) setHasOpened(true);
  }, [isExpanded]);

  useEffect(() => {
    if (focusSerial === null) return;
    if (!head.current) return;
    head.current.focus({ preventScroll: true });
    revealInList(head.current);
    setIsFlashing(true);
    const timer = window.setTimeout(() => setIsFlashing(false), FLASH_MS);
    return () => window.clearTimeout(timer);
  }, [focusSerial]);

  return (
    <li
      ref={row}
      className={styles.task}
      data-state={task.state}
      data-open={isExpanded || undefined}
      data-flash={isFlashing || undefined}
      data-nested={depth > 0 || undefined}
      style={
        depth > 0
          ? ({ '--task-depth': Math.min(depth, MAX_SHOWN_DEPTH) } as React.CSSProperties)
          : undefined
      }
    >
      <div className={styles.bar} data-stoppable={canStop || undefined}>
        <button
          ref={head}
          type="button"
          className={styles.head}
          aria-expanded={isExpanded}
          aria-controls={panel}
          onClick={onToggle}
        >
          <Caret isOpen={isExpanded} />
          {task.state === 'running' && <DotsSpinner isSmall label={t('chat.tasks.working')} />}
          <span className={styles.titles}>
            <span className={styles.title} title={title}>
              {title}
              {parent && (
                <span className="visually-hidden">
                  {t('chat.tasks.startedBy', { title: words.title(parent) })}
                </span>
              )}
            </span>
            {latest && (
              <span className={styles.latest} title={latest}>
                {latest}
              </span>
            )}
          </span>
          {task.branch && <TaskBranch branch={task.branch} className={styles.branchLine} />}
          {run && <TaskRun run={run} className={styles.runLine} />}
          {task.state === 'failed' && (
            <span className={styles.failed}>
              <CircleAlert {...ICON_XS} />
              {t('chat.tasks.failed')}
            </span>
          )}
          {task.state === 'stopped' && (
            <span className={styles.stopped}>{t('chat.tasks.stopped')}</span>
          )}
          {duration !== null && <span className={styles.time}>{formatElapsed(duration)}</span>}
        </button>
        {canStop && <StopButton tabId={tabId} task={task} title={title} />}
      </div>
      <div id={panel} className={styles.fold} inert={!isExpanded}>
        <div className={styles.foldInner}>
          {hasOpened && <TaskDetails tabId={tabId} task={told} run={run} />}
        </div>
      </div>
    </li>
  );
}
