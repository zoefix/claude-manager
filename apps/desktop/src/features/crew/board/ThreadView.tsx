import { AlarmClock, ChevronLeft, CircleCheck, Gavel, RotateCcw, Send, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewThread } from '@/ipc/crewBoardQueries';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewGoal, CrewProject, CrewThread } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { Tooltip } from '@/ui/Tooltip';
import conversation from '../chat/Conversation.module.css';
import { mayMove } from '../motion/motion';
import { LoadProblem } from '../ui/LoadProblem';
import { OriginalToggle } from '../ui/OriginalToggle';
import { TalkButton } from '../ui/TalkButton';
import { isSettled, openerOf, shownState } from './boardModel';
import { passUpWords, stateWords } from './boardWords';
import { KindMark } from './KindMark';
import { PostCard } from './PostCard';
import { FromTo } from './PosterFace';
import { StatePill } from './StatePill';
import { useSystemPost } from './SystemWords';
import { type ComposeMode, ThreadComposer } from './ThreadComposer';
import styles from './ThreadView.module.css';
import { useBoardActions } from './useBoardActions';

/** What the person can do about a thread, in one row under what it is. */
function Actions({
  thread,
  actions,
  onDecide,
}: {
  thread: CrewThread;
  actions: ReturnType<typeof useBoardActions>;
  onDecide: () => void;
}) {
  const { t } = useTranslation();
  const isBusy = actions.running !== null;
  if (isSettled(thread)) {
    return (
      <div className={styles.actions}>
        <TalkButton
          size="small"
          icon={<RotateCcw size={14} strokeWidth={2} aria-hidden="true" />}
          isPending={actions.running === 'open'}
          isDisabled={isBusy}
          onPress={() =>
            void actions.settle({ thread: thread.id, to: 'open' }, t('crew.board.said.reopened'))
          }
        >
          {t('crew.board.actions.reopen')}
        </TalkButton>
      </div>
    );
  }
  const isWithLead = thread.state === 'with_lead';
  return (
    <div className={styles.actions}>
      <TalkButton
        size="small"
        variant={thread.isForYou ? 'primary' : 'card'}
        icon={<Gavel size={14} strokeWidth={2} aria-hidden="true" />}
        isDisabled={isBusy}
        onPress={onDecide}
      >
        {t('crew.board.actions.decide')}
      </TalkButton>
      {!isWithLead && (
        <TalkButton
          size="small"
          icon={<Send size={14} strokeWidth={2} aria-hidden="true" />}
          isPending={actions.running === 'lead'}
          isDisabled={isBusy}
          onPress={() =>
            void actions.settle({ thread: thread.id, to: 'lead' }, t('crew.board.said.passedUp'))
          }
        >
          {t('crew.board.actions.passUp')}
        </TalkButton>
      )}
      <TalkButton
        size="small"
        icon={<X size={14} strokeWidth={2} aria-hidden="true" />}
        isPending={actions.running === 'closed'}
        isDisabled={isBusy}
        onPress={() =>
          void actions.settle({ thread: thread.id, to: 'closed' }, t('crew.board.said.closed'))
        }
      >
        {t('crew.board.actions.close')}
      </TalkButton>
    </div>
  );
}

/**
 * One thread at the side, as a task opens there: what it is and how it stands, every post as a
 * card, and under them the box to reply, ask one task, or decide. A question to a task that is
 * done or stopped offers to wake it to answer.
 */
export function ThreadView({
  project,
  goal,
  thread: id,
  backTo,
  onBack,
  onOpenTask,
}: {
  project: CrewProject;
  goal: CrewGoal | undefined;
  thread: string;
  /** What going back shows. */
  backTo: string;
  onBack: () => void;
  onOpenTask: (task: string) => void;
}) {
  const { t } = useTranslation();
  const { data: thread, error, refetch } = useCrewThread(id);
  const { data: tasks } = useCrewOpenTasks(project.id);
  const actions = useBoardActions();
  const field = useRef<HTMLTextAreaElement>(null);
  const posts = useRef<HTMLDivElement>(null);
  const [mode, setMode] = useState<ComposeMode | null>(null);
  const byId = useMemo(() => new Map((tasks ?? []).map((task) => [task.id, task])), [tasks]);
  const taskOf = useCallback((task: string) => byId.get(task), [byId]);
  const askable = useMemo(
    () => (tasks ?? []).filter((task) => task.goal === thread?.goal && task.state !== 'closed'),
    [tasks, thread?.goal],
  );
  const count = thread?.posts.length ?? 0;
  // The latest post in sight as the thread opens and as more come.
  useEffect(() => {
    if (count === 0) return;
    const list = posts.current;
    list?.scrollTo?.({ top: list.scrollHeight, behavior: mayMove() ? 'smooth' : 'auto' });
  }, [count]);

  const focusBox = () => field.current?.focus({ preventScroll: true });
  const opener = thread ? openerOf(thread) : undefined;
  const state = thread ? shownState(thread) : null;
  const woken = thread?.canWake ? taskOf(thread.canWake) : undefined;
  // Claude Manager's own note opens in the person's language, its English a press away.
  const isSystem = opener?.by.kind === 'system';
  const system = useSystemPost(isSystem && opener ? opener.text : '');
  const [isOriginal, setIsOriginal] = useState(false);
  const localTitle = (isSystem && system.sentences[0]) || opener?.text || '';
  const title = isOriginal ? (opener?.text ?? '') : localTitle;
  const label = opener
    ? t('crew.board.thread.panel', { text: localTitle.slice(0, 80) })
    : t('crew.board.tab');

  let body: React.ReactNode;
  if (!thread && error) {
    body = (
      <LoadProblem
        error={error}
        title={t('crew.board.thread.gone')}
        onRetry={() => void refetch()}
      />
    );
  } else if (!thread || !opener) {
    body = (
      <div className={styles.loading} role="status" aria-label={t('crew.board.loading')}>
        {[72, 54].map((width) => (
          <div key={width} className={styles.skelPost} aria-hidden="true">
            <span className={styles.skelHead} />
            <span className={styles.skelLine} style={{ width: `${width}%` }} />
            <span className={styles.skelLine} style={{ width: `${width - 22}%` }} />
          </div>
        ))}
      </div>
    );
  } else {
    body = (
      <div ref={posts} className={styles.posts}>
        <ol className={styles.list} aria-label={t('crew.board.thread.posts', { count })}>
          {thread.posts.map((post) => (
            <li key={post.id}>
              <PostCard
                post={post}
                project={project}
                goal={goal}
                taskOf={taskOf}
                onOpenTask={onOpenTask}
              />
            </li>
          ))}
        </ol>
      </div>
    );
  }

  return (
    <section className={styles.view} aria-label={label}>
      <header className={styles.header}>
        <div className={styles.bar}>
          <AriaButton className={styles.back} onPress={onBack}>
            <ChevronLeft size={15} strokeWidth={2} aria-hidden="true" />
            <span className={styles.backName}>{backTo}</span>
          </AriaButton>
        </div>
        {thread && opener && (
          <>
            <div className={styles.who}>
              <KindMark kind={thread.kind} size="large" />
              <div className={styles.words}>
                <h2
                  className={styles.title}
                  tabIndex={-1}
                  data-thread-title
                  title={title}
                  lang={isOriginal ? 'en' : undefined}
                >
                  {title}
                </h2>
                <p className={styles.line}>
                  <FromTo project={project} goal={goal} post={opener} />
                  {state && <StatePill state={state} label={stateWords(state, t)} />}
                  {localTitle !== opener.text && (
                    <OriginalToggle isOriginal={isOriginal} onChange={setIsOriginal} />
                  )}
                </p>
                {thread.state === 'with_lead' && thread.passedUp && (
                  <p className={styles.why}>{passUpWords(thread.passedUp, t)}</p>
                )}
              </div>
            </div>
            <Actions
              thread={thread}
              actions={actions}
              onDecide={() => {
                setMode({ kind: 'decide' });
                focusBox();
              }}
            />
          </>
        )}
      </header>
      <div className={conversation.views}>
        <div className={styles.column}>
          {body}
          {thread && (
            <div className={styles.foot}>
              {woken && !isSettled(thread) && (
                <section className={styles.wake} aria-label={t('crew.board.wake.label')}>
                  <AlarmClock className={styles.wakeIcon} aria-hidden="true" />
                  <p className={styles.wakeText}>
                    {tightenPunctuation(
                      t(
                        woken.state === 'stopped'
                          ? 'crew.board.wake.stopped'
                          : 'crew.board.wake.done',
                        { name: spacedName(woken.memberName) },
                      ),
                    )}
                  </p>
                  <Tooltip content={t('crew.board.wake.hint')}>
                    <TalkButton
                      size="small"
                      variant="primary"
                      isPending={actions.running === 'wake'}
                      isDisabled={actions.running !== null}
                      onPress={() =>
                        void actions.wake(
                          thread.id,
                          tightenPunctuation(
                            t('crew.board.said.woken', { name: spacedName(woken.memberName) }),
                          ),
                        )
                      }
                    >
                      {t('crew.board.actions.wake')}
                    </TalkButton>
                  </Tooltip>
                </section>
              )}
              {isSettled(thread) ? (
                <output className={styles.settled}>
                  <CircleCheck size={14} strokeWidth={1.9} aria-hidden="true" />
                  {t(
                    thread.state === 'decided'
                      ? 'crew.board.thread.decided'
                      : 'crew.board.thread.closed',
                  )}
                </output>
              ) : (
                <ThreadComposer
                  key={thread.id}
                  thread={thread}
                  tasks={askable}
                  chosen={mode}
                  fieldRef={field}
                  actions={actions}
                  onMode={setMode}
                  onSent={focusBox}
                />
              )}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
