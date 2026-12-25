import './crewTheme.css';
import '@/features/claudeChat/chatTheme.css';
import { useSearch } from '@tanstack/react-router';
import { UsersRound } from 'lucide-react';
import { type ReactNode, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShortcuts } from '@/app/shortcuts';
import { isCrewUnreadable, useCrewProjects } from '@/ipc/crewQueries';
import type { CrewProject } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { setCrewShown } from './attention/crewSight';
import styles from './CrewPage.module.css';
import { CrewSkeleton } from './CrewSkeleton';
import { ChatTab } from './chat/ChatTab';
import { requestList } from './chat/showList';
import { WaitingOnLineup } from './chat/WaitingBanner';
import { modeShortcut, newGoalShortcut, pauseAllShortcut } from './crewKeys';
import { CREW_TABS, type CrewSearch, type CrewTab, parseCrewSearch } from './crewSearch';
import { CrewHeader } from './header/CrewHeader';
import { LineupTab } from './lineup/LineupTab';
import { ModeStage } from './motion/ModeStage';
import { PauseBanner } from './pause/PauseBanner';
import { usePauseAll } from './pause/usePauseAll';
import { FacesTogether } from './people/WorkerFace';
import { lastProject, placeOf, rememberPlace } from './placeMemory';
import { NewProjectSheet, ProjectSheet } from './project';
import { CrewUnreadable } from './ui/CrewUnreadable';
import { LoadProblem } from './ui/LoadProblem';
import { useCrewNav } from './useCrewNav';

function pickProject(
  projects: readonly CrewProject[],
  wanted: string | undefined,
): CrewProject | undefined {
  const last = lastProject();
  return (
    projects.find((project) => project.id === wanted) ??
    projects.find((project) => project.id === last) ??
    projects[0]
  );
}

/** Whether a popover or menu is open over the page (a tooltip does not count). */
function isOverlayOpen(): boolean {
  return document.querySelector('[data-placement]:not([role="tooltip"])') !== null;
}

/** An address that names no mode (the sidebar's) opens the mode the person left the project in. */
function withPlace(
  search: CrewSearch,
  raw: Record<string, unknown>,
  project: CrewProject | undefined,
): CrewSearch {
  if (!project || raw.tab !== undefined || search.task) return search;
  const tab = placeOf(project.id)?.tab;
  return tab && tab !== search.tab ? { ...search, tab } : search;
}

/**
 * 協作 (docs/crew.md): one project at a time, in two modes: 對話 with the goals, the conversation
 * with 駕駛員 and the tasks beside it, and 陣容 of its member cards. While all work is paused
 * (⇧⌘P), a thin line under the header says so.
 */
export function CrewPage() {
  const { t } = useTranslation();
  const raw = useSearch({ strict: false }) as Record<string, unknown>;
  const parsed = parseCrewSearch(raw);
  const go = useCrewNav();
  const panel = useId();
  const { data: projects, isPending, error, refetch } = useCrewProjects();
  const [isCreating, setIsCreating] = useState(false);
  const [isSettingsOpen, setIsSettingsOpen] = useState(false);
  const project = projects ? pickProject(projects, parsed.project) : undefined;
  const search = withPlace(parsed, raw, project);
  const isPlaceFromMemory = search !== parsed;

  // The address catches up with a remembered place, so what opens next keeps the mode.
  useEffect(() => {
    if (isPlaceFromMemory) go({ tab: search.tab });
  }, [isPlaceFromMemory, search.tab, go]);
  const shownProject = project?.id;
  useEffect(() => {
    if (shownProject && !isPlaceFromMemory) rememberPlace(shownProject, { tab: search.tab });
  }, [shownProject, isPlaceFromMemory, search.tab]);
  useEffect(() => {
    setCrewShown(shownProject ?? null);
    return () => setCrewShown(null);
  }, [shownProject]);

  const newGoal = newGoalShortcut();
  const pauseKeys = pauseAllShortcut();
  const pauseAll = usePauseAll();
  // A mode reached by its keys takes the keyboard to its tab: what had the focus went with the
  // mode it was in.
  const focusTab = useRef<CrewTab | null>(null);
  useEffect(() => {
    if (focusTab.current !== search.tab) return;
    focusTab.current = null;
    document
      .querySelector<HTMLElement>(`[role="tab"][data-tab="${search.tab}"]`)
      ?.focus({ preventScroll: true });
  }, [search.tab]);
  // An open popover or menu belongs to what is under it: the keys wait until it closes.
  const unlessOver = (run: () => void) => () => {
    if (!isOverlayOpen()) run();
  };
  useShortcuts(
    project
      ? [
          ...CREW_TABS.map((tab) => ({
            shortcut: modeShortcut(tab),
            run: unlessOver(() => {
              focusTab.current = tab === search.tab ? null : tab;
              go({ tab });
            }),
          })),
          ...(newGoal
            ? [
                {
                  shortcut: newGoal,
                  run: unlessOver(() => go({ tab: 'chat', goal: 'new', task: undefined })),
                },
              ]
            : []),
          ...(pauseKeys && pauseAll.isAvailable
            ? [{ shortcut: pauseKeys, run: unlessOver(pauseAll.toggle) }]
            : []),
        ]
      : [],
  );

  const creating = (
    <NewProjectSheet
      isOpen={isCreating}
      onOpenChange={setIsCreating}
      onCreated={(made: CrewProject) =>
        go({ project: made.id, tab: 'chat', goal: undefined, task: undefined })
      }
    />
  );

  // What was read before its data became unreadable is stale: every change would be refused.
  const isUnreadable = error !== null && isCrewUnreadable(error);
  if (!project || isUnreadable) {
    let body: ReactNode;
    if (isUnreadable) body = <CrewUnreadable />;
    else if (!projects && error) {
      body = (
        <LoadProblem error={error} title={t('crew.loadFailed')} onRetry={() => void refetch()} />
      );
    } else if (isPending || !projects) {
      return (
        <div className={styles.page}>
          <CrewSkeleton tab={search.tab} label={t('crew.loading')} />
        </div>
      );
    } else {
      body = (
        <div className={styles.center}>
          <EmptyState
            icon={<UsersRound />}
            title={t('crew.empty.title')}
            description={t('crew.empty.body')}
            actions={
              <Button variant="primary" onPress={() => setIsCreating(true)}>
                {t('crew.empty.action')}
              </Button>
            }
          />
        </div>
      );
    }
    return (
      <div className={styles.page}>
        <header className={styles.emptyHeader} data-tauri-drag-region>
          <h1 className={styles.emptyTitle} tabIndex={-1} data-page-title>
            {t('crew.title')}
          </h1>
        </header>
        {body}
        {creating}
      </div>
    );
  }

  return (
    <div className={styles.page} data-tab={search.tab}>
      <CrewHeader
        project={project}
        projects={projects ?? []}
        tab={search.tab}
        panel={panel}
        isSettingsOpen={isSettingsOpen}
        onTab={(tab) => go({ tab })}
        onSwitch={(id) =>
          go({
            project: id,
            tab: placeOf(id)?.tab ?? search.tab,
            goal: undefined,
            task: undefined,
          })
        }
        onNewProject={() => setIsCreating(true)}
        onSettings={() => setIsSettingsOpen(true)}
      />
      <PauseBanner />
      <WaitingOnLineup
        key={project.id}
        project={project.id}
        isShown={search.tab === 'lineup'}
        onShow={() => {
          requestList(project.id);
          go({ tab: 'chat', task: undefined });
        }}
      />
      <ModeStage
        stageKey={`${project.id}-${search.tab}`}
        project={project.id}
        index={CREW_TABS.indexOf(search.tab)}
        panel={panel}
        label={t(`crew.modes.${search.tab}`)}
      >
        <FacesTogether workers={project.members}>
          {search.tab === 'chat' ? (
            <ChatTab
              project={project}
              goal={search.goal}
              task={search.task}
              thread={search.thread}
              isTaskInMiddle={search.at === 'middle'}
              onSettings={() => setIsSettingsOpen(true)}
            />
          ) : (
            <LineupTab project={project} />
          )}
        </FacesTogether>
      </ModeStage>
      <ProjectSheet project={project} isOpen={isSettingsOpen} onOpenChange={setIsSettingsOpen} />
      {creating}
    </div>
  );
}
