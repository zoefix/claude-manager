import { Ellipsis, Folder } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { LinkAccountProvider } from '@/features/accounts/browser/webLinks';
import { PaneSwitch } from '@/features/claudeChat/ChatPaneSwitch';
import { CrewCardsScope } from '@/features/claudeChat/crew/crewCardsScope';
import { useTasksPanelStore } from '@/features/claudeChat/tasks/tasksPanelStore';
import { useCrewPause } from '@/ipc/crewQueries';
import { useConnection } from '@/ipc/DaemonProvider';
import type { CrewGoal, CrewProject } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { keepsToastsAbove } from '@/ui/toastFoot';
import { useGoalChange } from '../crewMutations';
import { GoalDashboard } from '../dashboard';
import { DecisionsSheet } from '../decisions/DecisionsSheet';
import { HandoverSheet } from '../handover/HandoverSheet';
import { LineupPin } from '../lineupCard';
import { isSetAside } from '../model/landing';
import { providerOfWorker, runsInTerminal } from '../model/workers';
import { RulesSheet } from '../rules/RulesSheet';
import { rulesOf } from '../rules/ruleModel';
import { useCrewNav } from '../useCrewNav';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { ChatWaits, MenuNotice, useIsAsking } from './ChatWaits';
import styles from './Conversation.module.css';
import { showPane, useOwnTerminal, usePaneView } from './chatPane';
import { FlowCard } from './flow/FlowCard';
import { requestLeadFocus } from './focusLead';
import { GoalBranch } from './GoalBase';
import { GoalWaitPanel } from './GoalWaitPanel';
import { goalWaitWords } from './goalWords';
import { LandingLine } from './LandingLine';
import { LeadAsks } from './LeadAsks';
import { LeadComposer } from './LeadComposer';
import { LeadDelay } from './LeadDelay';
import { LeadQueue } from './LeadQueue';
import { LeadTranscript } from './LeadTranscript';
import { clearSaid, useSaid } from './outbox';
import { useChatReadiness } from './queueModel';
import { TerminalPane } from './TerminalPane';
import { RecordLine } from './takeOver/RecordLine';
import { TakeOverDialog } from './takeOver/TakeOverDialog';
import { type TalkState, talkState } from './talkState';
import { leadChatKey, useWatchedChat } from './watchedChat';

const CHIP: Readonly<Record<TalkState, string>> = {
  running: 'run',
  starting: 'run',
  waiting: 'rest',
  idle: 'idle',
  done: 'done',
};

/** Who runs the goal now, beside its state in the head. */
function useLeadLine(goal: CrewGoal): string {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const { data: pause } = useCrewPause();
  if (goal.state === 'waiting') return goalWaitWords(goal.waiting, clock, t, pause?.plugin);
  return goal.lead?.name ?? '';
}

/** Where it says what it waits on the person for: in the conversation's place or over its box. */
function useWaits(goal: CrewGoal, chatKey: string): 'place' | 'box' | undefined {
  const isAsking = useIsAsking(chatKey);
  if (!goal.chat) return goal.state === 'waiting' ? 'place' : undefined;
  const hasQuestion = goal.asks?.some((ask) => ask.kind === 'question') === true;
  return isAsking || hasQuestion || goal.menuSince !== undefined ? 'box' : undefined;
}

/**
 * One goal's conversation: its title and state, where its branch stands, how its work flows into
 * the work branch, the conversation with 駕駛員 as the chat keeps it, and the box to talk to it; or,
 * switched to, 駕駛員's own terminal in their place. An idle goal is taken up again on its lead as
 * it opens.
 */
export function GoalConversation({
  project,
  goal,
  onSettings,
}: {
  project: CrewProject;
  goal: CrewGoal;
  onSettings: () => void;
}) {
  const { t } = useTranslation();
  const lead = goal.lead?.worker;
  const canBeTerminal = !lead || runsInTerminal(lead);
  const provider = lead && providerOfWorker(lead);
  const chatKey = useWatchedChat(leadChatKey(goal.id), goal.chat, goal.state, provider);
  const open = useGoalChange('crew.openGoal');
  const update = useGoalChange('crew.updateGoal');
  const land = useGoalChange('crew.landGoal');
  const go = useCrewNav();
  const refuse = useRefusal();
  const readiness = useChatReadiness(chatKey);
  const line = useLeadLine(goal);
  const said = useSaid(goal, chatKey);
  const opened = useRef<string | null>(null);
  const [isAskingAnew, setAskingAnew] = useState(false);
  const [isShowingDecisions, setShowingDecisions] = useState(false);
  const [isShowingHandover, setShowingHandover] = useState(false);
  const [isShowingRules, setShowingRules] = useState(false);
  const showTerminal = useOwnTerminal(chatKey);
  const focusBox = () => requestLeadFocus(goal.id);
  const { pane, showsTerminal, hasTerminal, hasSwitched } = usePaneView(
    chatKey,
    focusBox,
    canBeTerminal,
  );
  const waits = useWaits(goal, chatKey);
  const isListingTasks = useTasksPanelStore((state) => state.tabs[chatKey]?.isOpen === true);

  const { connection } = useConnection();

  useEffect(() => {
    // A service that went away may have dropped the take-up: ask again once it is back.
    if (connection !== 'connected') {
      opened.current = null;
      return;
    }
    if (goal.state !== 'idle' || opened.current === goal.id) return;
    opened.current = goal.id;
    open.mutate({ goal: goal.id }, { onError: refuse });
  }, [connection, goal.id, goal.state, open, refuse]);

  const isHandedIn = project.handIn !== undefined;
  // What the person set aside has no line to try again from.
  const canLand =
    !isHandedIn &&
    goal.landing !== undefined &&
    goal.landing.ahead > 0 &&
    (goal.landing.state === 'open' || isSetAside(goal.landing));
  const state = talkState(goal, isHandedIn, readiness);
  const name = goal.lead?.name ?? t('crew.lead.name');
  const title = goal.title || t('crew.goals.untitled');
  return (
    <section
      className={styles.panel}
      data-waits={waits}
      aria-label={t('crew.lead.panel', { title })}
    >
      <div className={styles.head}>
        <h2 className={styles.title} title={title}>
          {title}
        </h2>
        <span className={styles.state} data-tone={CHIP[state]}>
          {t(`crew.lead.state.${state}`)}
        </span>
        <span className={styles.leadLine} title={line}>
          <span>{line}</span>
        </span>
        {canBeTerminal && (goal.chat !== undefined || showsTerminal) && (
          <PaneSwitch
            value={pane}
            onChange={(next) => showPane(chatKey, next)}
            className={styles.paneSwitch}
            labelClassName={styles.paneName}
          />
        )}
        <GoalBranch goal={goal} className={styles.branch} />
        <button
          type="button"
          className={styles.folder}
          title={goal.folder}
          aria-label={t('crew.lead.folder', { name: baseName(goal.folder) })}
          onClick={onSettings}
        >
          <Folder size={14} strokeWidth={1.7} aria-hidden="true" />
          <span className={styles.folderName}>{baseName(goal.folder)}</span>
        </button>
        <MenuTrigger>
          <IconButton
            label={t('crew.goals.more')}
            icon={<Ellipsis />}
            size="small"
            className={styles.more}
          />
          <Menu
            aria-label={t('crew.goals.more')}
            placement="bottom end"
            onAction={(action) => {
              if (action === 'land') {
                land.mutate({ goal: goal.id }, { onError: refuse });
                return;
              }
              if (action === 'anew') {
                setAskingAnew(true);
                return;
              }
              if (action === 'decisions') {
                setShowingDecisions(true);
                return;
              }
              if (action === 'handover') {
                setShowingHandover(true);
                return;
              }
              if (action === 'rules') {
                setShowingRules(true);
                return;
              }
              update.mutate(
                { goal: goal.id, isArchived: true },
                // An archived goal leaves the column: the page moves on to the next one.
                {
                  onSuccess: () => {
                    clearSaid(goal.id);
                    go({ goal: undefined });
                  },
                  onError: refuse,
                },
              );
            }}
          >
            {canLand && goal.landing && (
              <MenuItem id="land">{t('crew.landing.land', { into: goal.landing.into })}</MenuItem>
            )}
            {goal.session !== undefined && !goal.isArchived && (
              <MenuItem id="anew">{t('crew.anew.menu')}</MenuItem>
            )}
            <MenuItem id="decisions">{t('crewPanels.decisions.menu')}</MenuItem>
            <MenuItem id="handover">{t('crewPanels.handover.menu')}</MenuItem>
            <MenuItem id="rules">
              {t('crew.rules.menu', { count: rulesOf(goal).active.length })}
            </MenuItem>
            <MenuItem id="archive">{t('crew.goals.archive')}</MenuItem>
          </Menu>
        </MenuTrigger>
      </div>
      <LandingLine goal={goal} isHandedIn={isHandedIn} />
      <RecordLine goal={goal} />
      <FlowCard
        project={project}
        goal={goal}
        makesRoomFor={isListingTasks ? 'tasks' : waits && 'wait'}
      />
      <GoalDashboard project={project} />
      <TakeOverDialog goal={goal} isOpen={isAskingAnew} onOpenChange={setAskingAnew} />
      {isShowingDecisions && (
        <DecisionsSheet
          project={project.id}
          goal={goal.id}
          isOpen
          onOpenChange={setShowingDecisions}
        />
      )}
      <HandoverSheet
        project={project}
        goal={goal}
        isOpen={isShowingHandover}
        onOpenChange={setShowingHandover}
      />
      <RulesSheet
        project={project.id}
        goal={goal}
        isOpen={isShowingRules}
        onOpenChange={setShowingRules}
      />
      <LinkAccountProvider value={goal.chat?.instance ?? null}>
        {/* Both views stay laid out, one over the other: switching only uncovers. */}
        <div className={styles.views}>
          <div
            className={styles.chatView}
            data-covered={showsTerminal || undefined}
            data-switched={hasSwitched || undefined}
            inert={showsTerminal}
          >
            <div className={styles.conversation}>
              {goal.chat ? (
                <CrewCardsScope>
                  <LeadTranscript
                    chatKey={chatKey}
                    project={project}
                    goal={goal}
                    said={said}
                    label={t('crew.lead.transcript', { title })}
                    onShowTerminal={canBeTerminal ? showTerminal : undefined}
                    onFocusBox={focusBox}
                  />
                </CrewCardsScope>
              ) : (
                <>
                  {goal.state === 'waiting' ? (
                    <GoalWaitPanel goal={goal} onSettings={onSettings} />
                  ) : (
                    <p className={styles.quiet}>{t('crew.lead.opening')}</p>
                  )}
                  <div className={styles.unread}>
                    <LeadQueue chatKey={chatKey} goal={{ id: goal.id, said }} onEmpty={focusBox} />
                  </div>
                </>
              )}
            </div>
            <div ref={showsTerminal ? undefined : keepsToastsAbove} className={styles.composerSlot}>
              <LeadAsks project={project.id} goal={goal} />
              {goal.chat && <LineupPin project={project.id} goal={goal.id} />}
              {goal.chat && (
                <ChatWaits
                  chatKey={chatKey}
                  notice={
                    goal.menuSince !== undefined && (
                      <MenuNotice chatKey={chatKey} name={name} since={goal.menuSince} />
                    )
                  }
                />
              )}
              <LeadComposer project={project} target={{ kind: 'chat', chatKey, goal }} />
              <LeadDelay goal={goal} />
            </div>
          </div>
          {hasTerminal && (
            <div
              className={styles.terminalView}
              data-covered={!showsTerminal || undefined}
              data-switched={hasSwitched || undefined}
              inert={!showsTerminal}
            >
              <TerminalPane
                chatKey={chatKey}
                host={goal.chat ? goal.host : undefined}
                instance={goal.chat?.instance}
                label={t('crew.terminal.label', { title })}
                name={name}
                isShown={showsTerminal}
                onBack={() => showPane(chatKey, 'chat')}
              />
            </div>
          )}
        </div>
      </LinkAccountProvider>
    </section>
  );
}
