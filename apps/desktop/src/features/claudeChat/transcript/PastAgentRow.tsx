import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolItem } from '../chatModel';
import { useOpenOnFind } from '../find/findReveal';
import { formatElapsed } from '../format';
import { useRetry } from '../history/useRetry';
import { ChatButton } from '../kit/ChatButton';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM } from '../kit/icons';
import { field } from '../runs/commandWords';
import { AgentPrompt } from '../tasks/AgentPrompt';
import { type AgentProblem, usePastAgents } from '../tasks/pastAgents';
import { readPastAgent } from '../tasks/readPastAgent';
import { TaskDetails } from '../tasks/TaskCard';
import { type BackgroundTask, taskDuration } from '../tasks/taskModel';
import { useTaskRun } from '../tasks/useTaskRun';
import { RowHead } from '../tools/RowHead';
import { toolIcon } from '../tools/toolIcon';
import styles from './PastAgentRow.module.css';

const PROBLEMS = {
  accountOff: 'codex.chat.subagent.accountOff',
  gone: 'codex.chat.subagent.gone',
  unread: 'codex.chat.subagent.unread',
} as const satisfies Record<AgentProblem, string>;

/** How it ended, known once it was read: nothing on the line guesses at it before. */
function Ending({ task }: { task: BackgroundTask }) {
  const { t } = useTranslation();
  const { state, startedAt, endedAt } = task;
  const duration = startedAt === null || endedAt === null ? null : taskDuration(task, endedAt);
  return (
    <>
      {duration !== null && <span>{formatElapsed(duration)}</span>}
      {state === 'running' && <span>{t('chat.tasks.working')}</span>}
      {state === 'failed' && <span className={styles.failed}>{t('chat.tasks.failed')}</span>}
      {state === 'stopped' && <span>{t('chat.tasks.stopped')}</span>}
    </>
  );
}

/** In its place until it is read: that it is on its way, or why it does not come. */
function NotRead({
  problem,
  head,
  onRetry,
}: {
  problem: AgentProblem | null;
  /** The button of the line above. */
  head: string;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  const note = useRef<HTMLDivElement>(null);
  const { isPending, retry } = useRetry(problem === null, onRetry);
  // Once pressed it stays, for the next press.
  const [hasRetried, setHasRetried] = useState(false);
  const canRetry = hasRetried || (problem !== null && problem !== 'gone');

  // The line takes the focus this had as it gives way to what was read.
  useLayoutEffect(
    () => () => {
      if (!note.current?.contains(document.activeElement)) return;
      document.getElementById(head)?.focus({ preventScroll: true });
    },
    [head],
  );

  return (
    <div ref={note} className={styles.note}>
      <p className={styles.words} role="status">
        {problem === null && <DotsSpinner isSmall />}
        <span>{t(problem === null ? 'codex.chat.subagent.reading' : PROBLEMS[problem])}</span>
      </p>
      {canRetry && (
        <ChatButton
          size="small"
          isPending={isPending}
          onPress={() => {
            setHasRetried(true);
            retry();
          }}
        >
          {t('chat.history.past.retry')}
        </ChatButton>
      )}
    </div>
  );
}

/**
 * A subagent the tasks panel does not list, as one of an earlier turn: its line opens in place to
 * what it was told and what it did, which is read once somebody looks.
 */
export function PastAgentRow({ tabId, tool }: { tabId: string; tool: ToolItem }) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const agent = usePastAgents((state) => state.tabs[tabId]?.[tool.id]);
  const runOf = useTaskRun(tabId);
  const head = useId();
  const panel = useId();
  useOpenOnFind(() => setIsOpen(true), tool.id);

  useEffect(() => {
    if (isOpen) readPastAgent(tabId, tool.id);
  }, [isOpen, tabId, tool.id]);

  const Icon = toolIcon(tool.tool);
  const name = field(tool.input, 'description').trim() || t('chat.tasks.untitled');
  const prompt = field(tool.input, 'prompt').trim();
  const task = agent?.state === 'read' ? agent.task : null;
  return (
    <div className={styles.row} data-item-id={tool.id}>
      <RowHead
        id={head}
        icon={<Icon {...ICON_SM} />}
        title={t('chat.tasks.line', { kind: t('chat.tasks.kindAgent'), title: name })}
        meta={task && <Ending task={task} />}
        isOpen={isOpen}
        controls={panel}
        onToggle={() => setIsOpen(!isOpen)}
      />
      {isOpen && (
        <div id={panel} className={styles.panel}>
          {prompt && <AgentPrompt text={prompt} />}
          {task ? (
            // Find knows the words of the conversation alone, not these.
            <div className={styles.did} data-find-skip="">
              <TaskDetails tabId={tabId} task={task} run={runOf(task)} isInPlace />
            </div>
          ) : (
            <NotRead
              problem={agent?.state === 'failed' ? agent.why : null}
              head={head}
              onRetry={() => readPastAgent(tabId, tool.id)}
            />
          )}
        </div>
      )}
    </div>
  );
}
