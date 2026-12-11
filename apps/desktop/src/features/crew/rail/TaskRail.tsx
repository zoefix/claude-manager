import { ListChecks, X } from 'lucide-react';
import { type ReactNode, useCallback, useId, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewGoals, useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewGoal, CrewProject, CrewTask } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { requestLeadFocus } from '../chat/focusLead';
import { pickableOf } from '../model/inbox';
import { type RailBy, railByMember, railOf } from '../model/rail';
import { orderOf } from '../model/railList';
import { useKeptScroll } from '../motion/keptScroll';
import { placeOf, rememberPlace } from '../placeMemory';
import { LoadProblem } from '../ui/LoadProblem';
import { useScrollEdges } from '../ui/scrollEdges';
import { TalkButton } from '../ui/TalkButton';
import { useCrewNav } from '../useCrewNav';
import { useWordContext } from '../useWordContext';
import { BatchBar } from './BatchBar';
import { CLOSED_GROUP, ClosedTasks } from './ClosedTasks';
import type { CardSetting } from './inbox/cardSetting';
import { useLostDrafts, useTray } from './inbox/useTray';
import { MemberChips, membersIn } from './MemberChips';
import { NeedsYouTray } from './NeedsYouTray';
import { OpenTasks } from './OpenTasks';
import { RailToolbar } from './RailToolbar';
import { isSearchKey, railKey } from './railKeys';
import { resultCounts } from './results';
import { SearchResults } from './SearchResults';
import styles from './TaskRail.module.css';
import { UpdateStopped } from './UpdateStopped';
import { useRailList } from './useRailList';
import { type RailSelection, useRailSelection } from './useRailSelection';
import { useRailSearch, useTaskSearch } from './useTaskSearch';
import { useTaskTime } from './useTaskTime';

export type RailScope = 'goal' | 'all';

/** The scope the person left this project with: the open goal's tasks unless they chose all. */
export function keptScope(project: string): RailScope {
  return placeOf(project)?.scope === 'all' ? 'all' : 'goal';
}

/** The goal whose tasks the rail shows: the open one, unless every goal's are asked for. */
function scopedGoal(scope: RailScope, goal: CrewGoal | undefined): string | null {
  return scope === 'goal' && goal ? goal.id : null;
}

/** Each task once, in the order given. */
function once(tasks: readonly CrewTask[]): CrewTask[] {
  return [...new Map(tasks.map((task) => [task.id, task])).values()];
}

/**
 * The tasks of the open goal, or of every goal: what waits for the person pinned on top, the rest
 * folded by how it stands or by who does it, what is closed last. A search takes the groups'
 * place with what it finds in every goal. A row opens its task at the side, ⌘-clicked in the
 * middle; several can be picked and dealt with at once.
 */
export function TaskRail({
  project,
  goal,
  scope,
  onScope,
  openTask,
  revealTask,
  isDrawer,
  onOpen,
  onClose,
}: {
  project: CrewProject;
  /** The goal the conversation shows; none for a new goal. */
  goal: CrewGoal | undefined;
  scope: RailScope;
  onScope: (scope: RailScope) => void;
  /** The task open in the middle. */
  openTask: string | undefined;
  /** The task whose row must be in sight, folded or not: the one shown or last shown. */
  revealTask: string | undefined;
  /** It lies over the conversation in a narrow window, with a way to close it. */
  isDrawer: boolean;
  onOpen: (task: string, at: 'side' | 'middle') => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const titleId = useId();
  const now = useNow(30_000);
  const taskTime = useTaskTime();
  const context = useWordContext(project);
  const go = useCrewNav();
  const { data: tasks, error, refetch } = useCrewOpenTasks(project.id);
  const { data: goals } = useCrewGoals(project.id);
  const tray = useTray(project.id);
  useLostDrafts(project.id, tray.entries, tray.isRead);
  const [view, setView] = useState<RailBy>(() => placeOf(project.id)?.view ?? 'status');
  const [picked, setPicked] = useState<string | null>(null);
  const [search, setSearch] = useRailSearch(project.id);
  const results = useTaskSearch(project.id, tasks, search ?? '');
  const isShowingResults = (search ?? '').trim() !== '';
  const goalId = scopedGoal(scope, goal);
  const members = useMemo(
    () => membersIn(project.members, tasks ?? [], goalId),
    [project.members, tasks, goalId],
  );
  // A member with nothing left here has no chip to let go of: its filter goes with it.
  const member =
    view === 'status' && members.some((one) => one.member.id === picked) ? picked : null;
  const rail = useMemo(() => {
    const within = { goal: goalId, member, aside: tray.aside };
    return view === 'member'
      ? railByMember(tasks ?? [], project.members, within)
      : railOf(tasks ?? [], within);
  }, [tasks, view, project.members, goalId, member, tray.aside]);
  const grouped = rail.groups.flatMap((group) => group.tasks);
  const count = rail.you.length + grouped.length;
  const closedCount = goalId === null ? null : (goal?.counts.closed ?? 0);
  const ended = useMemo(
    () => resultCounts(goals ?? [], goalId === null ? null : (goal ?? null)),
    [goals, goal, goalId],
  );
  const trayRows = tray.entries.flatMap((entry) => {
    const task = pickableOf(entry);
    return task ? [task] : [];
  });
  // What can be picked: the rows on screen, folded or not.
  const inView = once([...trayRows, ...(isShowingResults ? results.found : grouped)]);

  const list = useRailList({
    project: project.id,
    view: `${view}/${goalId ?? 'all'}/${member ?? ''}`,
    groups: rail.groups,
    reveal: revealTask,
  });
  const order = useRef<string[]>([]);
  order.current = [
    ...trayRows.map((task) => task.id),
    ...(isShowingResults ? results.found.map((task) => task.id) : orderOf(list.entries)),
  ];
  const selection = useRailSelection(() => order.current);

  // The keyboard goes back to the toolbar as the bar it was in goes.
  const pickButton = useRef<HTMLButtonElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const leaveBar = () => {
    if (bar.current?.contains(document.activeElement)) pickButton.current?.focus();
  };
  const picking: RailSelection = {
    ...selection,
    stop: () => {
      leaveBar();
      selection.stop();
    },
    drop: (done) => {
      if ([...selection.ids].every((id) => done.includes(id))) leaveBar();
      selection.drop(done);
    },
  };
  const selectAll = () =>
    picking.setMany(
      inView.map((task) => task.id),
      true,
    );
  const setting: CardSetting = {
    project,
    context,
    now,
    timeOf: (task) => taskTime(task, now),
    openTask,
    selection: picking,
    onOpen,
    goalOf: (id) => goals?.find((each) => each.id === id),
    onGoal: (id) => {
      if (isDrawer) onClose();
      go({ goal: id, tab: 'chat', task: undefined });
    },
    onLineup: () => go({ tab: 'lineup' }),
  };
  const closedOpen = list.isOpen(CLOSED_GROUP, Number.POSITIVE_INFINITY);
  const stoppedByUpdate = (tasks ?? []).filter(
    (task) => task.state === 'stopped' && task.stop?.reason === 'update',
  );

  const kept = useKeptScroll(
    `${project.id}:rail:${goalId ?? 'all'}${view === 'member' ? ':member' : ''}${
      isShowingResults ? ':search' : ''
    }`,
  );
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
  if (!tasks && error) {
    body = (
      <LoadProblem
        error={error}
        title={t('crew.rail.loadFailed')}
        onRetry={() => void refetch()}
        isCompact
      />
    );
  } else if (!tasks) {
    body = <RailSkeleton label={t('crew.rail.loading')} />;
  } else if (isShowingResults) {
    body = <SearchResults {...results} setting={setting} />;
  } else {
    body = (
      <>
        {count === 0 && (
          <div className={styles.empty}>
            <span className={styles.emptyIcon} aria-hidden="true">
              <ListChecks size={20} strokeWidth={1.7} />
            </span>
            <p className={styles.emptyTitle}>
              {t(closedCount ? 'crew.rail.allDone' : 'crew.rail.empty')}
            </p>
            {!closedCount && (
              <TalkButton
                size="small"
                onPress={() => {
                  if (isDrawer) onClose();
                  requestLeadFocus(goal?.id);
                }}
              >
                {t('crew.rail.tellLead')}
              </TalkButton>
            )}
          </div>
        )}
        {/* Another grouping is another list: nothing glides between the two. */}
        <OpenTasks
          key={view}
          entries={list.entries}
          setting={setting}
          onToggleGroup={list.toggleGroup}
          onToggleFold={list.toggleFold}
          onMore={list.more}
        />
        <ClosedTasks
          project={project}
          goal={goalId}
          member={member}
          count={closedCount}
          results={ended}
          isOpen={closedOpen}
          onToggle={() => list.setOpen(CLOSED_GROUP, !closedOpen)}
          openTask={openTask}
          onOpen={onOpen}
        />
      </>
    );
  }

  const hasToolbar =
    tasks !== undefined && (count > 0 || closedCount !== 0 || selection.isOn || search !== null);

  return (
    <aside
      className={styles.rail}
      aria-labelledby={titleId}
      data-picking={selection.isOn || undefined}
      onKeyDown={(event) => {
        if (isSearchKey(event)) {
          event.preventDefault();
          event.stopPropagation();
          const field = event.currentTarget.querySelector<HTMLInputElement>('[data-rail-search]');
          if (field) field.select();
          else setSearch('');
          return;
        }
        railKey(event, picking, selectAll);
      }}
    >
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t('crew.rail.title')}
        </h2>
        <span className={styles.count}>
          <span aria-hidden="true">{tasks ? format.number(count) : '–'}</span>
          {tasks && <span className="visually-hidden">{t('crew.rail.count', { count })}</span>}
        </span>
        <SegmentedControl
          className={styles.scope}
          aria-label={t('crew.rail.scope')}
          value={goal ? scope : 'all'}
          isDisabled={!goal}
          onChange={onScope}
          segments={[
            { id: 'goal', label: t('crew.rail.scopeGoal') },
            { id: 'all', label: t('crew.rail.scopeAll') },
          ]}
        />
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
      {hasToolbar && (
        <RailToolbar
          view={view}
          onView={(next) => {
            setView(next);
            rememberPlace(project.id, { view: next === 'member' ? 'member' : undefined });
          }}
          search={search}
          onSearch={setSearch}
          isPicking={selection.isOn}
          onPicking={(isPicking) => (isPicking ? picking.start() : picking.stop())}
          canPick={inView.length > 0}
          pickRef={pickButton}
        />
      )}
      {view === 'status' && members.length > 1 && !isShowingResults && (
        <MemberChips
          project={project}
          members={members}
          picked={member}
          onPick={(next) => setPicked(next)}
        />
      )}
      {tasks && <NeedsYouTray entries={tray.entries} setting={setting} />}
      <UpdateStopped tasks={stoppedByUpdate} />
      <div ref={scrollRef} className={styles.scroll}>
        {body}
      </div>
      {selection.isOn && (
        <div ref={bar} className={styles.barSlot}>
          <BatchBar
            project={project}
            tasks={inView.filter((task) => selection.ids.has(task.id))}
            hasAll={inView.every((task) => selection.ids.has(task.id))}
            onSelectAll={selectAll}
            onStop={picking.stop}
            onDone={picking.drop}
          />
        </div>
      )}
    </aside>
  );
}

/** Quiet rows in the shape the rail will have while the tasks are read for the first time. */
function RailSkeleton({ label }: { label: string }) {
  return (
    <div className={styles.skeleton} role="status" aria-label={label}>
      {[62, 48, 56, 40].map((width) => (
        <div key={width} className={styles.skelRow} aria-hidden="true">
          <span className={styles.skelFace} />
          <span className={styles.skelLines}>
            <span style={{ width: `${width}%` }} />
            <span style={{ width: `${width - 16}%` }} data-quiet="" />
          </span>
        </div>
      ))}
    </div>
  );
}
