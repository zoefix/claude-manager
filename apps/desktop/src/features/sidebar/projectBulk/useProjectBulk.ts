// Opening and closing all of a project folder's conversations, and closing every tab but one, for
// the account on screen: what each would do now, the one question it may ask, and doing it.
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getUiPreferences } from '@/app/uiPreferences';
import { desktopStatusesOf } from '@/features/accounts/desktop/desktopStatuses';
import { isProxyHidden } from '@/features/accounts/hiddenProxy';
import { hasChosenBoth, rememberBothChosen } from '@/features/accounts/startChoice/startMemory';
import { desktopInUse, hasLiveTabs } from '@/features/accounts/startChoice/startSides';
import { hasDesktopApp, namedInList, saidProvider } from '@/features/claudeChat/provider';
import { requestCloseTabs } from '@/features/claudeChat/worktree/worktreeClose';
import { agentTrouble, isAgentComing } from '@/features/terminal/agentInstall';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { isThisComputer } from '@/features/workspace/thisComputer';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import { useFolders } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView, Provider } from '@/ipc/types';
import { projectNames, wholeName } from '../projectPaths';
import { rowProvider, rowSaid } from '../rowProvider';
import type { RowTitle } from '../rowTitles';
import type { ProjectGroup, SidebarTree } from '../sidebarTree';
import { needsStart } from '../useSidebarOpen';
import {
  type AskFacts,
  type BulkCounts,
  type Candidate,
  candidatesIn,
  chosenFrom,
  closingOrder,
  conversationsIn,
  countBulk,
  needsAsking,
  type OpenPlan,
  type OpenRow,
  openIn,
  othersOpen,
  stillAmong,
} from './bulkRules';
import { sayAllOpen, sayClosed, sayOpened } from './bulkToasts';
import { openFactsOf, planOpening } from './openFacts';
import {
  dropRun,
  type OpenRun,
  type OpenTools,
  openMany,
  showRun,
  stopOpening,
  useOpenRuns,
} from './openRun';
import { shortOfMemory } from './room';
import {
  type Stays,
  staysOf,
  type Unfinished,
  unfinishedIn,
  unfinishedInShell,
} from './unfinished';

export interface OpenAsk {
  /** `projectKey` of the folder, and what the list calls it. */
  project: string;
  name: string;
  /** Only those with this agent; left out, all of them. */
  agent?: Provider | undefined;
  candidates: readonly Candidate[];
  plan: OpenPlan;
  facts: AskFacts;
}

/**
 * Closes a folder's conversations, or those with `agent` alone, or every tab of the account but
 * `keep` and those under it.
 */
export type CloseScope =
  | { kind: 'folder'; project: string; agent?: Provider | undefined }
  | { kind: 'others'; keep: string };

export interface CloseAsk {
  scope: CloseScope;
  /** The ones it is about: no other is closed, whatever opens while it waits. */
  counted: readonly OpenRow[];
  /** The conversations among them that stay in the list. */
  stays: Stays;
  /** The ones closing cuts off or loses something of. */
  busy: readonly { key: string; title: string; agent: Provider | null; unfinished: Unfinished }[];
}

/** With `agent`, each is about the folder's conversations with it alone. */
export interface ProjectBulk {
  countsOf(project: ProjectGroup, agent?: Provider): BulkCounts;
  /** The folder whose conversations open now, if any's do. */
  run: OpenRun | null;
  openAll(project: string, agent?: Provider): void;
  closeAll(project: string, agent?: Provider): void;
  closeOthers(keep: string): void;
  stop(): void;
  opening: OpenAsk | null;
  /** null: nothing opens. */
  answerOpen(answer: { takesOver: boolean } | null): void;
  closing: CloseAsk | null;
  answerClose(answer: 'all' | 'idle' | null): void;
}

/** Some of those that open now may be among the ones that close. */
function isAbout(scope: CloseScope & { kind: 'folder' }, { project, agent }: OpenRun): boolean {
  const isApart = scope.agent && agent && scope.agent !== agent;
  return project === scope.project && !isApart;
}

export function useProjectBulk(
  view: InstanceView,
  tree: SidebarTree,
  titles: ReadonlyMap<string, RowTitle>,
): ProjectBulk {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const queries = useQueryClient();
  const navigate = useNavigate();
  const { data: folders } = useFolders();
  const { id: instance, slot, name: account } = view.instance;
  const run = useOpenRuns((state) => state.runs[instance] ?? null);
  const [opening, setOpening] = useState<OpenAsk | null>(null);
  const [closing, setClosing] = useState<CloseAsk | null>(null);
  // Looking where they are open takes a moment: what is decided then goes by how things are then.
  const latest = useRef({ view, tree, titles });
  latest.current = { view, tree, titles };

  const bridge = desktopAppFor(host);
  const statuses = desktopStatusesOf(bridge);
  // Heard from before the first press on.
  useEffect(() => statuses.subscribe(() => {}), [statuses]);
  // A question that comes once the page is gone is asked of nobody.
  useEffect(
    () => () => {
      if (useOpenRuns.getState().runs[instance]?.phase === 'checking') dropRun(instance);
    },
    [instance],
  );

  /** The whole folder, whatever a search leaves of it on screen. */
  const groupOf = (project: string) =>
    latest.current.tree.projects.find((group) => group.key === project);
  /** As the list tells it apart from others of the same name. */
  const nameOf = ({ path }: ProjectGroup) => {
    if (isThisComputer(path, folders)) return t('tabs.thisComputer');
    const name = projectNames(latest.current.tree.projects.map((group) => group.path)).get(path);
    return name ? wholeName(name) : path;
  };
  const titleOf = (key: string) =>
    latest.current.titles.get(key)?.title ?? t('sidebar.newConversation');
  /** Whom the list names beside its title. */
  const agentOf = (row: OpenRow) =>
    row.kind === 'shell' ? null : namedInList(latest.current.view.instance, rowSaid(row));
  /** As for a single conversation (`besideDesktop.ts`): the first one beside an open 桌面版. */
  const isFirstBesideDesktop = (opened: readonly Candidate[]) =>
    bridge.isSupported &&
    opened.some(({ node }) => hasDesktopApp(rowProvider(node))) &&
    desktopInUse(statuses.get(instance)) &&
    !hasLiveTabs(slot) &&
    !hasChosenBoth(instance);

  const statusNow = () =>
    queries
      .getQueryData<InstanceView[]>(queryKeys.instances)
      ?.find((one) => one.instance.id === instance)?.status;
  const tools: OpenTools = {
    shortOf: (growing) => shortOfMemory(client, instance, growing),
    isSettingUp: (agent) => {
      const status = statusNow();
      return status !== undefined && isAgentComing(agent, status);
    },
    troubleWith: (agent) => {
      const status = statusNow();
      return status ? agentTrouble(agent, status) : null;
    },
    onAccountChange: (listener) =>
      queries.getQueryCache().subscribe(({ query }) => {
        if (query.queryKey[0] === queryKeys.instances[0]) listener();
      }),
    accountState: () => {
      const views = queries.getQueryData<InstanceView[]>(queryKeys.instances);
      if (!views) return 'unknown';
      const kind = views.find((one) => one.instance.id === instance)?.status.state.kind;
      return kind === 'running' || kind === 'starting' || kind === 'failed' ? kind : 'down';
    },
  };

  const begin = ({ project, name, agent, candidates, plan }: OpenAsk, takesOver: boolean) => {
    const chosenOnes = chosenFrom(candidates, plan, takesOver);
    const items = chosenOnes.map((chosen) => ({
      session: chosen.session,
      title: titleOf(chosen.node.key),
      path: chosen.node.projectPath,
      tabId: chosen.node.tab?.id ?? null,
      takesOver: chosen.takesOver,
      ...saidProvider(rowProvider(chosen.node)),
    }));
    if (isFirstBesideDesktop(chosenOnes)) rememberBothChosen(statuses, instance);
    const goToAccount = () => void navigate({ to: '/accounts/$slot', params: { slot } });
    void openMany({ instance, slot, project, name, agent }, items, tools).then((end) =>
      sayOpened(end, { slot, account, proxyHidden: isProxyHidden(view), goToAccount }),
    );
  };

  const openAll = async (project: string, agent?: Provider) => {
    const group = groupOf(project);
    if (!group || useOpenRuns.getState().runs[instance]) return;
    const candidates = candidatesIn(conversationsIn(group, agent), openFactsOf(instance, slot));
    if (candidates.length === 0) return;
    const name = nameOf(group);
    const looking: OpenRun = {
      ...{ instance, slot, project, name, agent },
      phase: 'checking',
      total: candidates.length,
      done: 0,
    };
    showRun(looking);
    const plan = await planOpening(client, instance, candidates);
    if (useOpenRuns.getState().runs[instance] !== looking) return;
    dropRun(instance);
    const isReminded = getUiPreferences().bothSidesReminderOff[instance] !== true;
    const facts: AskFacts = {
      needsStart: needsStart(latest.current.view),
      isBesideDesktop: isReminded && isFirstBesideDesktop([...plan.free, ...plan.elsewhere]),
    };
    const ask: OpenAsk = { project, name, agent, candidates, plan, facts };
    if (plan.free.length + plan.elsewhere.length === 0) sayAllOpen(name, agent);
    else if (needsAsking(plan, facts)) setOpening(ask);
    else begin(ask, false);
  };

  const rowsOf = (scope: CloseScope): OpenRow[] => {
    if (scope.kind === 'others') return othersOpen(latest.current.tree, scope.keep);
    const group = groupOf(scope.project);
    return group ? openIn(group, scope.agent) : [];
  };
  const withUnfinished = (rows: readonly OpenRow[]) =>
    Promise.all(
      rows.map(async (row) => ({
        row,
        unfinished:
          row.kind === 'shell' ? await unfinishedInShell(row) : unfinishedIn(instance, row),
      })),
    );

  /** Each goes the way its own 「關閉」 does: a worktree that holds work still asks. */
  const closeNow = (scope: CloseScope, rows: readonly OpenRow[]) => {
    // No more of them open while these close.
    const now = useOpenRuns.getState().runs[instance];
    if (now && (scope.kind === 'others' || isAbout(scope, now))) {
      stopOpening(instance, { kind: 'closing' });
    }
    const ids = closingOrder(rows);
    const stays = staysOf(rows);
    requestCloseTabs(ids);
    if (scope.kind === 'others') return;
    const { tabs } = useTerminalStore.getState();
    sayClosed(ids.filter((id) => !tabs[id]).length, stays);
  };

  const close = async (scope: CloseScope) => {
    const rows = rowsOf(scope);
    const busy = (await withUnfinished(rows)).flatMap(({ row, unfinished }) =>
      unfinished
        ? [{ key: row.key, title: titleOf(row.key), agent: agentOf(row), unfinished }]
        : [],
    );
    if (busy.length === 0) closeNow(scope, rows);
    else {
      setClosing({ scope, counted: rows, stays: staysOf(rows), busy });
    }
  };

  const closeIdle = async (scope: CloseScope, rows: readonly OpenRow[]) => {
    const found = await withUnfinished(rows);
    closeNow(
      scope,
      found.flatMap(({ row, unfinished }) => (unfinished ? [] : [row])),
    );
  };

  return {
    countsOf: (project, agent) =>
      countBulk(groupOf(project.key) ?? project, openFactsOf(instance, slot), agent),
    run,
    openAll: (project, agent) => void openAll(project, agent),
    closeAll: (project, agent) => void close({ kind: 'folder', project, agent }),
    closeOthers: (keep) => void close({ kind: 'others', keep }),
    stop: () => stopOpening(instance),
    opening,
    answerOpen: (answer) => {
      if (opening && answer) begin(opening, answer.takesOver);
      setOpening(null);
    },
    closing,
    answerClose: (answer) => {
      if (closing && answer) {
        const { scope, counted } = closing;
        const rows = stillAmong(rowsOf(scope), counted);
        if (answer === 'idle') void closeIdle(scope, rows);
        else closeNow(scope, rows);
      }
      setClosing(null);
    },
  };
}
