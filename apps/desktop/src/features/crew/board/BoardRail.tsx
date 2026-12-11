import { MessagesSquare, X } from 'lucide-react';
import { type ReactNode, useCallback, useEffect, useMemo, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewBoard } from '@/ipc/crewBoardQueries';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewBoardMode, CrewGoal, CrewMember, CrewProject } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { leadCard } from '../chat/TalkRows';
import { useKeptScroll } from '../motion/keptScroll';
import { membersIn } from '../rail/MemberChips';
import { LoadProblem } from '../ui/LoadProblem';
import { useScrollEdges } from '../ui/scrollEdges';
import { BoardFilters } from './BoardFilters';
import styles from './BoardRail.module.css';
import { BudgetLine } from './BudgetLine';
import { boardKey } from './boardKeys';
import {
  type BoardFilter,
  byLatest,
  involvesLead,
  isFiltered,
  NO_FILTER,
  queryFilter,
} from './boardModel';
import { type TabPanel, tabPanelProps } from './PanelTabs';
import { PinnedDecisions } from './PinnedDecisions';
import { ThreadRow } from './ThreadRow';
import { useTellBrake } from './useBoardBrake';

/** The cards the filter offers: the goal's lead, then each with a task in the goal. */
function membersOf(
  project: CrewProject,
  goal: CrewGoal,
  tasks: Parameters<typeof membersIn>[1],
): CrewMember[] {
  const lead = leadCard(project, goal.lead);
  const working = membersIn(project.members, tasks, goal.id).map((use) => use.member);
  return lead ? [lead, ...working.filter((member) => member.id !== lead.id)] : working;
}

function Empty({
  mode,
  isFiltered: filtered,
  onClear,
}: {
  mode: CrewBoardMode;
  isFiltered: boolean;
  onClear: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.empty}>
      <span className={styles.emptyIcon} aria-hidden="true">
        <MessagesSquare size={20} strokeWidth={1.7} />
      </span>
      <p className={styles.emptyTitle}>
        {t(filtered ? 'crew.board.empty.filtered' : 'crew.board.empty.title')}
      </p>
      {filtered ? (
        <Button className={styles.clear} onPress={onClear}>
          {t('crew.board.empty.clear')}
        </Button>
      ) : (
        <p className={styles.emptyBody}>{t(`crew.board.empty.${mode}`)}</p>
      )}
    </div>
  );
}

/**
 * 討論: the open goal's board beside 駕駛員's conversation. On top what the board cost this hour,
 * then the filters, the goal's pinned decisions and the threads, the latest active first. A
 * thread opens at the side as a task does.
 */
export function BoardRail({
  project,
  goal,
  tabs,
  panel,
  label,
  openThread,
  isDrawer,
  onOpen,
  onClose,
}: {
  project: CrewProject;
  goal: CrewGoal;
  /** 「任務｜討論」, the column's title. */
  tabs: ReactNode;
  /** What the board is as the shown tab's panel. */
  panel: TabPanel;
  label: string;
  /** The thread shown at the side, or shown last. */
  openThread: string | undefined;
  isDrawer: boolean;
  onOpen: (thread: string) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const now = useNow(30_000);
  const [filter, setFilter] = useState<BoardFilter>(NO_FILTER);
  const { data: tasks } = useCrewOpenTasks(project.id);
  // 駕駛員's card is no task's: the daemon finds its threads by no card, so they are kept here.
  const leadId = leadCard(project, goal.lead)?.id;
  const isLeadFilter = filter.member !== null && filter.member === leadId;
  const query = useCrewBoard(
    goal.id,
    queryFilter(isLeadFilter ? { ...filter, member: null } : filter),
  );
  const pages = query.data?.pages;
  const first = pages?.[0];
  // A brake that began while the app was not there to hear it is told as the board shows it.
  const tellBrake = useTellBrake();
  const budget = first?.budget;
  useEffect(() => {
    if (budget?.brakedUntil) tellBrake(project.id, goal.id, budget);
  }, [budget, tellBrake, project.id, goal.id]);
  // The latest active first, however the pages came and whatever changed in them since.
  const read = useMemo(
    () =>
      byLatest(pages?.flatMap((page) => page.threads) ?? []).filter(
        (thread) => !isLeadFilter || involvesLead(thread),
      ),
    [pages, isLeadFilter],
  );
  const byId = useMemo(() => new Map((tasks ?? []).map((task) => [task.id, task])), [tasks]);
  const taskOf = useCallback((id: string) => byId.get(id), [byId]);
  const members = useMemo(() => membersOf(project, goal, tasks ?? []), [project, goal, tasks]);
  // A decision pinned on top is not listed again, unless decisions are what is asked for.
  const pinned = useMemo(
    () => new Set((first?.decisions ?? []).map((decision) => decision.thread)),
    [first],
  );
  const threads = useMemo(
    () =>
      !pages
        ? undefined
        : filter.kind === 'decision'
          ? read
          : read.filter((thread) => thread.kind !== 'decision' || !pinned.has(thread.id)),
    [pages, read, filter.kind, pinned],
  );
  const motion = useListMotion(threads, (thread) => thread.id);
  const kept = useKeptScroll(`${project.id}:board:${goal.id}`);
  const edges = useScrollEdges('y');
  const scrollRef = useCallback(
    (element: HTMLDivElement | null) => {
      const forget = kept(element);
      const unmark = edges(element);
      return () => {
        forget?.();
        unmark?.();
      };
    },
    [kept, edges],
  );

  let body: ReactNode;
  if (!first && query.error) {
    body = (
      <LoadProblem
        error={query.error}
        title={t('crew.board.loadFailed')}
        onRetry={() => void query.refetch()}
        isCompact
      />
    );
  } else if (!first) {
    body = <BoardSkeleton label={t('crew.board.loading')} />;
  } else {
    const { decisions, budget } = first;
    const isEmpty = motion.entries.length === 0;
    body = (
      <>
        <PinnedDecisions decisions={decisions} now={now} onOpen={onOpen} />
        {isEmpty && (decisions.length === 0 || isFiltered(filter)) && (
          <Empty
            mode={budget.mode}
            isFiltered={isFiltered(filter)}
            onClear={() => setFilter(NO_FILTER)}
          />
        )}
        <ul
          className={styles.list}
          aria-label={t('crew.board.threads')}
          data-stale={query.isPlaceholderData || undefined}
          {...motion.listProps}
        >
          {motion.entries.map((entry) => (
            <li key={entry.key} {...motion.rowProps(entry)}>
              <ThreadRow
                thread={entry.item}
                project={project}
                goal={goal}
                taskOf={taskOf}
                now={now}
                isOpen={entry.item.id === openThread}
                onOpen={onOpen}
              />
            </li>
          ))}
        </ul>
        {query.hasNextPage && (
          <Button
            className={styles.more}
            isPending={query.isFetchingNextPage}
            onPress={() => void query.fetchNextPage()}
          >
            {t('crew.board.more')}
          </Button>
        )}
      </>
    );
  }

  return (
    <aside className={styles.rail} aria-label={label} onKeyDown={boardKey}>
      <div className={styles.head}>
        {tabs}
        {isDrawer && (
          <IconButton
            label={t('common.close')}
            icon={<X />}
            size="small"
            className={styles.close}
            onPress={onClose}
          />
        )}
      </div>
      <div className={styles.panel} {...tabPanelProps(panel)}>
        {first && <BudgetLine budget={first.budget} />}
        {first && (
          <BoardFilters project={project} members={members} filter={filter} onFilter={setFilter} />
        )}
        <div ref={scrollRef} className={styles.scroll}>
          {body}
        </div>
      </div>
    </aside>
  );
}

/** Quiet rows in the shape the board will have while it is read for the first time. */
function BoardSkeleton({ label }: { label: string }) {
  return (
    <div className={styles.skeleton} role="status" aria-label={label}>
      {[70, 54, 62].map((width) => (
        <div key={width} className={styles.skelRow} aria-hidden="true">
          <span className={styles.skelMark} />
          <span className={styles.skelLines}>
            <span style={{ width: `${width - 24}%` }} data-quiet="" />
            <span style={{ width: `${width}%` }} />
            <span style={{ width: `${width - 12}%` }} />
          </span>
        </div>
      ))}
    </div>
  );
}
