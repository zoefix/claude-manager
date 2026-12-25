import { CircleAlert, FileText, Lock } from 'lucide-react';
import { type ReactNode, useCallback, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { LinkAccountProvider, useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { Files } from '@/features/claudeChat/crew/CrewCallCard';
import { mergeNote } from '@/features/claudeChat/crew/mergeNote';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useCrewTask } from '@/ipc/crewQueries';
import type { CrewGoal, CrewProject, CrewTask } from '@/ipc/types';
import { keepsToastsAbove } from '@/ui/toastFoot';
import { ChangesView } from '../changes/ChangesView';
import { closeChanges, openChanges, useTaskChanges } from '../changes/changesStore';
import { ChatWaits } from '../chat/ChatWaits';
import conversation from '../chat/Conversation.module.css';
import { showPane, useOwnTerminal, usePaneView } from '../chat/chatPane';
import { TerminalPane } from '../chat/TerminalPane';
import { taskChatKey, useWatchedChat } from '../chat/watchedChat';
import { isHandInPending, takeInProblem } from '../model/handIn';
import { accountOf, providerOfWorker, runsInTerminal } from '../model/workers';
import { GiveFolder } from '../project/GiveFolder';
import { useScrollEdges } from '../ui/scrollEdges';
import { WithOriginal } from '../ui/WithOriginal';
import { AgentTranscript } from './AgentTranscript';
import { ApprovalCard } from './ApprovalCard';
import { HandInCard } from './HandInCard';
import { QuestionCard } from './QuestionCard';
import { ReportCard } from './ReportCard';
import { StopNote } from './StopNote';
import { TaskChat } from './TaskChat';
import { TaskComposer, useAnswer } from './TaskComposer';
import { TaskHeader } from './TaskHeader';
import styles from './TaskView.module.css';
import { chatOf, programPrompt } from './taskModel';
import { useHeldMenu } from './useHeldMenu';
import { useTaskActions } from './useTaskActions';
import { QuotaCard, WaitsCard } from './WaitsCard';

/** What the member was asked, while there is nothing it did to show. */
function Brief({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const { data: detail } = useCrewTask(task.id);
  const openWebLink = useOpenWebLink();
  const openLink = useCallback((url: string) => openWebLink(url), [openWebLink]);
  return (
    <div className={styles.brief}>
      <h3 className={styles.briefHead}>
        <FileText size={14} strokeWidth={1.8} aria-hidden="true" />
        {t('crew.task.brief')}
      </h3>
      {detail?.spec && (
        <div className={styles.spec}>
          <Markdown text={detail.spec} onLink={openLink} />
        </div>
      )}
    </div>
  );
}

/** Why a closed task's worktree is still there. */
function KeptLine({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const { data: detail } = useCrewTask(task.id);
  if (detail?.kept) {
    return (
      <p className={styles.kept}>
        <WithOriginal words={mergeNote(detail.kept, t)} original={detail.kept}>
          {(reason) => t('crew.task.kept', { reason })}
        </WithOriginal>
      </p>
    );
  }
  if (!task.closed?.keepsWorktree) return null;
  return <p className={styles.kept}>{t('crewTask.close.keptFolder')}</p>;
}

/** A report stays in sight while it says how things stand. */
function showsReport(task: CrewTask): boolean {
  if (task.state === 'done') return true;
  if (task.state === 'closed') return task.outcome !== undefined;
  return task.standing !== undefined && (task.state === 'stopped' || task.state === 'waiting');
}

/** A hand-in worth a card: not one the task has since left behind. */
function showsHandIn(task: CrewTask): boolean {
  const { handIn, settledAt } = task;
  if (!handIn) return false;
  switch (handIn.state) {
    case 'withdrawn':
      return task.state === 'done';
    case 'rejected':
      return settledAt === undefined || settledAt <= handIn.at;
    case 'merged':
      return task.state === 'closed' || isHandInPending(task);
    default:
      return true;
  }
}

/**
 * One task's conversation, beside 駕駛員's or in the middle: what the member does and says, and
 * under it what it asks or reported and the box that reaches it in any state. In the middle,
 * what it changed can take the conversation's place.
 */
export function TaskView({
  project,
  goal,
  task,
  at,
  isAlone = false,
  onBack,
  onMove,
  onOpen,
}: {
  project: CrewProject;
  goal: CrewGoal | undefined;
  task: CrewTask;
  at: 'side' | 'middle';
  /** The side is out for it alone, its list hidden: leaving it closes the side. */
  isAlone?: boolean;
  onBack: () => void;
  onMove: (to: 'side' | 'middle') => void;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const field = useRef<HTMLTextAreaElement>(null);
  const focusBox = useCallback(() => field.current?.focus({ preventScroll: true }), []);
  const changesToggle = useRef<HTMLButtonElement>(null);
  const cardEdges = useScrollEdges('y');
  const canBeTerminal = runsInTerminal(task.worker);
  const provider = providerOfWorker(task.worker);
  const chatKey = useWatchedChat(taskChatKey(task.id), chatOf(task), task.state, provider);
  const showTerminal = useOwnTerminal(chatKey);
  const heldMenu = useHeldMenu(chatKey);
  const view = usePaneView(chatKey, focusBox, canBeTerminal);
  const actions = useTaskActions(task);
  const answer = useAnswer(task);
  const changes = useTaskChanges(task.id);
  const { question } = task;
  // 駕駛員's question is answered here only once the person says so.
  const [steppedIn, setSteppedIn] = useState<string | null>(null);
  // A command is approved or not, never answered in words.
  const isCommand = question?.kind === 'command';
  const isAnswering =
    task.state === 'asking' &&
    question !== undefined &&
    !isCommand &&
    programPrompt(question) === null &&
    (question.to === 'you' || steppedIn === question.id);
  const account = accountOf(task.worker);
  const hasChat = account !== undefined && (task.chat !== undefined || task.session !== undefined);
  // A terminal only while its program runs; the conversation stays either way.
  const hasTerminal = account !== undefined && canBeTerminal && task.chat !== undefined;
  const showsChanges = at === 'middle' && changes.isOpen;
  const showsTerminal = hasTerminal && view.showsTerminal && !showsChanges;
  const changedFiles = task.changes?.files ?? 0;
  // Whose links these are, the account that took the task up first; an agent's are nobody's.
  const linkAccount = task.chat?.instance ?? account ?? null;

  const showChanges = (path?: string, line?: number) => {
    openChanges(task.id, path ? { path, ...(line === undefined ? {} : { line }) } : undefined);
    if (at === 'side') onMove('middle');
  };
  const hideChanges = () => {
    changesToggle.current?.focus({ preventScroll: true });
    closeChanges(task.id);
  };

  let body: ReactNode;
  if (hasChat) {
    body = (
      <TaskChat
        task={task}
        folder={goal?.folder}
        chatKey={chatKey}
        onShowTerminal={canBeTerminal ? showTerminal : undefined}
        onFocusBox={focusBox}
      />
    );
  } else if (task.hasTranscript) {
    body = <AgentTranscript task={task} project={project} folder={goal?.folder} />;
  } else body = <Brief task={task} />;

  return (
    <LinkAccountProvider value={linkAccount}>
      <section
        className={styles.view}
        data-at={at}
        aria-label={t('crew.task.panel', { title: task.title })}
      >
        <TaskHeader
          project={project}
          task={task}
          at={at}
          backTo={
            at === 'middle'
              ? t('crew.task.backToLead', { title: goal?.title || t('crew.lead.name') })
              : isAlone
                ? null
                : t('crew.rail.title')
          }
          pane={hasTerminal && !showsChanges ? view.pane : null}
          onPane={(pane) => showPane(chatKey, pane)}
          changes={
            changedFiles > 0
              ? {
                  count: changedFiles,
                  isShown: showsChanges,
                  onToggle: () => (showsChanges ? hideChanges() : showChanges()),
                  ref: changesToggle,
                }
              : null
          }
          actions={actions}
          onBack={onBack}
          onMove={(to) => {
            if (to === 'side') closeChanges(task.id);
            onMove(to);
          }}
          onOpen={onOpen}
        />
        <div className={conversation.views}>
          <div
            className={conversation.chatView}
            data-covered={showsTerminal || showsChanges || undefined}
            data-switched={view.hasSwitched || undefined}
            inert={showsTerminal || showsChanges}
          >
            <div className={conversation.conversation}>{body}</div>
            <div
              ref={showsTerminal || showsChanges ? undefined : keepsToastsAbove}
              className={styles.foot}
            >
              <div ref={cardEdges} className={styles.cards}>
                {actions.problem && (
                  <section className={styles.problem} role="alert">
                    <p className={styles.problemHead}>
                      <CircleAlert size={15} strokeWidth={2} aria-hidden="true" />
                      {t(
                        actions.problem.result === 'conflict'
                          ? 'crew.merge.conflict'
                          : 'crew.merge.refused',
                      )}
                    </p>
                    {actions.problem.files && actions.problem.files.length > 0 && (
                      <Files files={actions.problem.files} />
                    )}
                    {actions.problem.reason && (
                      <p className={styles.problemText}>
                        <WithOriginal
                          words={mergeNote(actions.problem.reason, t)}
                          original={actions.problem.reason}
                        />
                      </p>
                    )}
                    {actions.problem.result === 'conflict' && (
                      <p className={styles.problemText}>{t('crew.merge.conflictHint')}</p>
                    )}
                  </section>
                )}
                {account !== undefined && task.chat && <ChatWaits chatKey={chatKey} />}
                {showsReport(task) && (
                  <ReportCard
                    project={project}
                    folder={goal?.folder}
                    task={task}
                    onShowChanges={showChanges}
                  />
                )}
                {task.handIn && showsHandIn(task) && (
                  <HandInCard project={project} task={task} handIn={task.handIn} />
                )}
                {task.state === 'waiting' && <WaitsCard project={project} task={task} />}
                {task.state === 'waiting' && task.wait?.reason === 'quota' && (
                  <QuotaCard task={task} />
                )}
                {task.state === 'stopped' && task.stop && (
                  <StopNote project={project} task={task} stop={task.stop} actions={actions} />
                )}
                {task.state === 'waiting' && task.wait?.wider && (
                  <GiveFolder project={project.id} wider={task.wait.wider} />
                )}
                {task.state === 'closed' && task.worktree && <KeptLine task={task} />}
                {task.state === 'asking' &&
                  question &&
                  (isCommand ? (
                    <ApprovalCard key={question.id} task={task} question={question} />
                  ) : (
                    <QuestionCard
                      key={question.id}
                      question={question}
                      worker={task.worker}
                      isAnswering={isAnswering}
                      isPending={answer.isPending}
                      onAnswer={(words) => answer.answer(words, focusBox)}
                      onStepIn={() => {
                        setSteppedIn(question.id);
                        focusBox();
                      }}
                      onShowTerminal={hasTerminal ? () => showPane(chatKey, 'terminal') : undefined}
                      menu={hasTerminal ? heldMenu : undefined}
                    />
                  ))}
              </div>
              {isHandInPending(task) ? (
                <output className={styles.held}>
                  <Lock size={14} strokeWidth={1.9} aria-hidden="true" />
                  {t(
                    takeInProblem(task) !== undefined
                      ? 'crewTask.handIn.heldNotTaken'
                      : task.handIn?.state === 'merged'
                        ? 'crewTask.handIn.heldMerged'
                        : 'crewTask.handIn.held',
                  )}
                </output>
              ) : (
                <TaskComposer
                  key={task.id}
                  task={task}
                  answering={isAnswering}
                  isAnswerPending={answer.isPending}
                  fieldRef={field}
                  onAnswer={answer.answer}
                  onStop={actions.stop}
                  isStopping={actions.isStopping}
                />
              )}
            </div>
          </div>
          {hasTerminal && view.hasTerminal && (
            <div
              className={conversation.terminalView}
              data-covered={!showsTerminal || undefined}
              data-switched={view.hasSwitched || undefined}
              inert={!showsTerminal}
            >
              <TerminalPane
                chatKey={chatKey}
                host={task.host}
                instance={task.chat?.instance}
                label={t('crew.terminal.taskLabel', { title: task.title })}
                name={task.workerName}
                isShown={showsTerminal}
                onBack={() => showPane(chatKey, 'chat')}
              />
            </div>
          )}
          {showsChanges && (
            <div className={styles.changes}>
              <ChangesView task={task} project={project} onClose={hideChanges} />
            </div>
          )}
        </div>
      </section>
    </LinkAccountProvider>
  );
}
