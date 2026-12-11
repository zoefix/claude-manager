import { X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isSettingUp } from '@/features/accounts/accountStatus';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { isCopyRestrictedError } from '@/features/accounts/copyRestriction';
import { ChatView } from '@/features/claudeChat/ChatView';
import { reopenAfterFailure } from '@/features/claudeChat/chatStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { hostEndedOf } from '@/features/claudeChat/hostSeam';
import { TerminalChatBar } from '@/features/claudeChat/TerminalChatBar';
import { useChatCurtain, WORKTREE_CURTAIN_MS } from '@/features/claudeChat/useChatCurtain';
import { useChatFallbackNotice } from '@/features/claudeChat/useChatFallbackNotice';
import { useMarkSeen } from '@/features/claudeChat/useMarkSeen';
import { EnginePanel } from '@/features/engines/EnginePanel';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { actionsFor } from '@/features/errors/errorActions';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { PhoneTerminalBar } from '@/features/phoneRemote/PhoneTerminalBar';
import { useTabHost } from '@/features/phoneRemote/phonesAtTerminal';
import { TerminalFitBanner } from '@/features/phoneRemote/TerminalFitBanner';
import { BootChecklist } from '@/features/workspace/BootChecklist';
import { SetupChecklist } from '@/features/workspace/SetupChecklist';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { InstanceStatus, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import { reopenChatTab } from './chatTabReopen';
import { useHostRecovery } from './hostRecovery';
import { useEngineRefusal } from './hostRefusal';
import { isBrowsingConversations } from './listFocus';
import styles from './TabContent.module.css';
import { TabStatusBar } from './TabStatusBar';
import { TerminalView } from './TerminalView';
import { closeTab, openTerminalTab } from './tabActions';
import { useTerminalCover } from './terminalCover';
import { fitTerminal, focusTerminal, reconnectTerminal } from './terminalRegistry';
import { type TerminalTab, useTerminalStore } from './terminalStore';
import { useCopyFromLinux } from './useCopyFromLinux';

/** What covers a tab until its session opens: the boot, Claude Code's install, or a spinner. */
export function waitingFor(
  tab: Pick<TerminalTab, 'kind' | 'phase'>,
  status: InstanceStatus,
): 'boot' | 'setup' | 'connecting' | null {
  if (tab.phase !== 'connecting' && tab.phase !== 'starting') return null;
  if (status.state.kind === 'starting') return 'boot';
  // Claude tabs wait for Claude Code's first-time install; shells open right away.
  if (tab.kind === 'claude' && status.state.kind === 'running' && isSettingUp(status.setup)) {
    return 'setup';
  }
  return 'connecting';
}

/** One tab's area: the terminal, plus startup progress or what ended it. */
export function TabContent({ tab, view }: { tab: TerminalTab; view: InstanceView }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const copyFromLinux = useCopyFromLinux();
  const openWebLink = useOpenWebLink();
  const imageError = useErrorToast();
  const pane = useChatStore((state) => state.chats[tab.id]?.pane);
  const chatPhase = useChatStore((state) => state.chats[tab.id]?.phase);
  const recovery = useHostRecovery(tab.id);
  const hostId = useTabHost(tab.id);
  const refusal = useEngineRefusal(tab);
  const showsChat = pane === 'chat' && tab.phase === 'ready';
  const isChatComing = useChatCurtain(chatPhase, tab.worktree ? WORKTREE_CURTAIN_MS : undefined);
  // Reopened, the tab finds the worktree its first session made: it only opens it again.
  const hasMadeWorktree = useChatStore((state) => state.chats[tab.id]?.hasAnnouncedWorktree);
  const [isWorktreeMade, setIsWorktreeMade] = useState(hasMadeWorktree === true);
  if (hasMadeWorktree === true && !isWorktreeMade) setIsWorktreeMade(true);
  // Until the plugin says hello, a tab that makes its worktree says so; an existing one only opens.
  // A tab the background service held is being attached again instead.
  const connecting =
    tab.held?.kind === 'attaching'
      ? t('terminal.held.attaching')
      : tab.worktree && !tab.worktree.isExisting && !isWorktreeMade
        ? t('chat.worktree.row.creating')
        : t('terminal.connecting');
  const area = useRef<HTMLDivElement>(null);
  useChatFallbackNotice(tab.id);
  useMarkSeen(tab.id, area);
  useTerminalCover(tab.id, showsChat);
  useEffect(() => {
    if (pane === 'terminal') {
      fitTerminal(tab.id);
      if (!isBrowsingConversations()) focusTerminal(tab.id);
    }
  }, [pane, tab.id]);
  const targetOf = () => ({
    client,
    instance: view.instance.id,
    appVersion: host.appVersion,
    openLink: (url: string) => openWebLink(url, view.instance.id),
    copyText: (text: string) => void host.copyText(text),
    copyFromLinux,
    imageError,
  });
  const reopen = () => {
    const target = targetOf();
    const program = { kind: tab.kind, cwd: tab.cwd };
    if (!tab.chat) {
      reconnectTerminal(tab.id, target, program);
      return;
    }
    void reopenChatTab(tab, target, program);
  };

  if (refusal) {
    return (
      <EnginePanel
        view={view}
        choice={tab.engine}
        error={refusal}
        onReady={reopen}
        onUse={(engine) => {
          useTerminalStore.getState().updateTab(tab.id, { engine });
          reopen();
        }}
      />
    );
  }

  if (tab.phase === 'failed' && tab.error) {
    return (
      <div className={styles.failure}>
        <ErrorNotice
          error={tab.error}
          instanceId={view.instance.id}
          title={t('terminal.failedTitle')}
          retry={reopen}
          sandboxOnly
        />
        <div className={styles.failureActions}>
          {/* A copy the company keeps stopped here would only fail again. */}
          {!actionsFor(tab.error.code).includes('retry') && !isCopyRestrictedError(tab.error) && (
            <Button size="small" onPress={reopen}>
              {t('common.retry')}
            </Button>
          )}
          <Button size="small" variant="plain" icon={<X />} onPress={() => closeTab(tab.id)}>
            {t('terminal.closeTab')}
          </Button>
        </div>
      </div>
    );
  }

  const waiting = waitingFor(tab, view.status);
  // The conversation goes on in a new `claude`: the old one's screen is covered until it shows.
  const isRelaunching = tab.held?.kind === 'relaunching' && !showsChat && !isChatComing && !waiting;
  const isOverlaid = waiting !== null || isChatComing || isRelaunching;
  return (
    <div ref={area} className={styles.content}>
      {tab.chat && !showsChat && tab.phase !== 'exited' && (
        // Over the terminal, never taking room from it: a new size would redraw it. Read and
        // reached before it, as it shows. The chat says which phones are at the terminal in the
        // tab's bar instead (PhoneTerminalChip).
        <div className={styles.bars}>
          <TerminalFitBanner host={hostId} terminal={tab.id} />
          <PhoneTerminalBar host={hostId} />
          <TerminalChatBar
            tabId={tab.id}
            onReopen={() => void reopenAfterFailure(tab.id, targetOf())}
          />
        </div>
      )}
      {/* Hidden, not removed: the terminal keeps its size and screen, one click away. */}
      <div
        className={styles.terminalLayer}
        data-covered={showsChat || undefined}
        data-overlaid={isOverlaid || undefined}
      >
        <TerminalView tab={tab} view={view} />
      </div>
      {showsChat && <ChatView tabId={tab.id} folder={tab.title} />}
      {isChatComing && !waiting && (
        <div className={styles.overlay}>
          <div className={styles.connecting}>
            <Spinner />
            <span>{connecting}</span>
          </div>
        </div>
      )}
      {isRelaunching && (
        <div className={styles.overlay}>
          <div className={styles.connecting} role="status">
            <Spinner />
            <span>{t('terminal.held.relaunching')}</span>
          </div>
        </div>
      )}
      {waiting && (
        <div className={styles.overlay}>
          {waiting === 'boot' ? (
            <BootChecklist view={view} />
          ) : waiting === 'setup' ? (
            <SetupChecklist
              view={view}
              onOpenShell={() => openTerminalTab(view.instance.slot, 'shell', tab.cwd)}
            />
          ) : (
            <div className={styles.connecting}>
              <Spinner />
              <span>{connecting}</span>
            </div>
          )}
        </div>
      )}
      {tab.phase === 'exited' && (
        <TabStatusBar
          tab={tab}
          chatEnded={tab.chat ? hostEndedOf(tab.id) : null}
          recovery={tab.chat ? recovery : null}
          onReopen={reopen}
          onClose={() => closeTab(tab.id)}
        />
      )}
    </div>
  );
}
