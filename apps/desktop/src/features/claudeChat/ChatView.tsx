import './chatTheme.css';
import { type ReactNode, useCallback, useEffect, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import {
  LinkAccountProvider,
  useAccountInSlot,
  useOpenWebLink,
} from '@/features/accounts/browser/webLinks';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { keepsToastsAbove } from '@/ui/toastFoot';
import { AccountSwitchNotice } from './accountSwitch/AccountSwitchNotice';
import { joinDraft, takeHandover, useHandoverSerial } from './branch/handover';
import { BranchContext } from './branch/MessageActions';
import { ChatTranscript } from './ChatTranscript';
import styles from './ChatView.module.css';
import { Composer, type ComposerHandle } from './Composer';
import { showChatPane } from './chatActions';
import { type ChatItem, isWaitedFor, openCards } from './chatModel';
import { useChatStore } from './chatStore';
import { EmptyChat } from './EmptyChat';
import { useHistoryStore } from './history/historyStore';
import { PastUnread } from './history/PastUnread';
import {
  focusPreviewBar,
  HistoryLoading,
  PreviewBar,
  SessionPreviewView,
} from './history/SessionPreview';
import { useAwaitedPast } from './history/useAwaitedPast';
import { isShown } from './kit/isShown';
import { addInTurn, readSaved } from './mention/arrivals';
import { useRepairNotice } from './org/useRepairNotice';
import { RequestCard } from './PermissionCard';
import { canDo } from './provider';
import { RecoveryNote } from './recovery/RecoveryNote';
import { ToolsNote } from './recovery/ToolsNote';
import { RewindFollowUp } from './rewind/RewindFollowUp';
import { StartPromptNote } from './startPrompt/StartPromptNote';
import { ReadTab } from './stopped/EndedPast';
import { ReadOnlyContext } from './stopped/readOnly';
import { focusStoppedBar } from './stopped/StoppedBar';
import { useAgentName, useHasTabTerminal, useTabProvider } from './tabProvider';
import { TasksPanel } from './tasks/TasksPanel';
import { useTasksPanelStore } from './tasks/tasksPanelStore';
import { useChatEscape } from './useChatEscape';
import { sayImagesLost } from './viewer/backInBox';

const NO_ITEMS: readonly ChatItem[] = [];

function isTypingKey(event: KeyboardEvent): boolean {
  return (
    event.key.length === 1 && event.key !== ' ' && !event.metaKey && !event.ctrlKey && !event.altKey
  );
}

/** Focus left on a button by a closed menu shouldn't swallow what the person types next. */
function takesTyping(element: Element | null): boolean {
  if (!element || element === document.body) return false;
  return (
    element instanceof HTMLInputElement ||
    element instanceof HTMLTextAreaElement ||
    (element instanceof HTMLElement && element.isContentEditable) ||
    element.closest('[role="menu"], [role="dialog"], [role="alertdialog"], .xterm') !== null
  );
}

/**
 * The chat over one tab's running session; the terminal stays live underneath it. Where the
 * session runs comes from the tab itself (folder/FolderChip), not from `folder`, its title. Once
 * the session is over the conversation stays to be read, with `stopped` in place of the box and
 * of everything else that would be sent somewhere.
 */
export function ChatView({
  tabId,
  stopped = null,
}: {
  tabId: string;
  folder: string;
  stopped?: ReactNode;
}) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const openWebLink = useOpenWebLink();
  // Whose links these are: on a Mac they open in the account's own Chrome.
  const account = useAccountInSlot(useTerminalStore((state) => state.tabs[tabId]?.slot));
  const isOver = stopped !== null;
  const isRunning = useChatStore((state) => !isOver && state.chats[tabId]?.isRunning === true);
  const composer = useRef<ComposerHandle>(null);
  const root = useRef<HTMLElement>(null);

  const past = useAwaitedPast(tabId);
  const preview = useHistoryStore((state) =>
    isOver ? null : (state.tabs[tabId]?.preview ?? null),
  );
  const isPreviewing = preview !== null;
  // On the daemon's engine a conversation with a past holds it in the record, a page away.
  const hasEarlier = useChatStore(
    (state) => (state.viewers[tabId]?.viewer.earlier ?? null) !== null,
  );
  // Where the session's worktree changed is no conversation yet: the first page stays up.
  // Read as what they come to, not as the items: a streamed chunk leaves this view as it is.
  const isEmpty = useChatStore(
    (state) =>
      state.chats[tabId]?.isRunning !== true &&
      (state.chats[tabId]?.items ?? NO_ITEMS).every((item) => item.kind === 'worktree'),
  );
  const pending = useChatStore(
    useShallow((state) => openCards(isOver ? NO_ITEMS : (state.chats[tabId]?.items ?? NO_ITEMS))),
  );
  // What waits in the terminal waits on the person just as a card here does.
  const isAwaitedInTerminal = useChatStore((state) => state.chats[tabId]?.attention != null);
  const isCovered = useTasksPanelStore((state) => {
    const panel = state.tabs[tabId];
    return panel?.isOpen === true && panel.isWide;
  });
  const hasTerminal = useHasTabTerminal(tabId);
  const openTerminal = useCallback(() => showChatPane(tabId, 'terminal'), [tabId]);
  // Every row and notice offers the terminal by this alone: with none, they have no button for it.
  const showTerminal = hasTerminal ? openTerminal : undefined;
  useRepairNotice(tabId);
  useChatEscape(tabId, root, isOver);

  // A tab opened to go back to a message starts with it in the box, images and all.
  const isActive = useChatStore((state) => !isOver && state.chats[tabId]?.phase === 'active');
  const handoverSerial = useHandoverSerial((state) => state.serial[tabId] ?? 0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new handover is what to look for.
  useEffect(() => {
    if (!isActive) return;
    const handover = takeHandover(tabId);
    if (!handover) return;
    // What was sent from a tab that started this one in a worktree goes on its way by itself.
    if (handover.send) {
      const { text, waiting: images, files } = handover;
      void composer.current?.sendDraft({ text, images, files });
      return;
    }
    // What the person had already typed stays, after what was handed over.
    composer.current?.fill(joinDraft(handover.text, composer.current.read().text));
    // The files are at hand; saved photos are read from the old session first.
    const box = composer.current;
    box?.attachFiles(handover.files);
    const { saved, waiting } = handover;
    if (!saved) {
      box?.attach(waiting);
      return;
    }
    addInTurn(
      tabId,
      readSaved(tabId, saved, waiting),
      // Into this tab's draft, even once the view shows another tab.
      (files) => box?.attach(files.map(({ file }) => file)) ?? false,
      (count, first) => {
        // Closed meanwhile, the tab misses none: the old session still has them.
        if (first) sayImagesLost(count);
      },
    );
  }, [isActive, tabId, handoverSerial]);

  const branching = useMemo(() => ({ readDraft: () => composer.current?.read() ?? null }), []);
  const canBranch = canDo(useTabProvider(tabId), 'branch');

  // Typing anywhere in the view goes to the message box.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (isTypingKey(event) && !takesTyping(document.activeElement) && isShown(root.current)) {
        composer.current?.focus();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  // Back from reading a past session, the person is where they left off: at the box.
  const wasPreviewing = useRef(false);
  useEffect(() => {
    if (wasPreviewing.current && !isPreviewing) composer.current?.focus();
    wasPreviewing.current = isPreviewing;
  }, [isPreviewing]);

  /** Where the keyboard goes when something above or beside the conversation closes. */
  const returnFocus = () => {
    if (isOver) focusStoppedBar(tabId);
    else if (preview) focusPreviewBar(tabId);
    else composer.current?.focus();
  };

  const body = preview ? (
    <SessionPreviewView key={preview.requestId} tabId={tabId} preview={preview} />
  ) : past === 'loading' ? (
    <HistoryLoading note={t('chat.history.past.loading')} />
  ) : past ? (
    <PastUnread tabId={tabId} problem={past} onShowTerminal={showTerminal} />
  ) : isEmpty && !hasEarlier ? (
    <EmptyChat tabId={tabId} />
  ) : (
    <BranchContext.Provider value={isOver || !canBranch ? null : branching}>
      <ReadTab.Provider value={tabId}>
        <ReadOnlyContext.Provider value={isOver}>
          <ChatTranscript
            tabId={tabId}
            isRunning={isRunning}
            isAwaiting={
              pending.some((item) => isWaitedFor(item) && !item.isAnswering) || isAwaitedInTerminal
            }
            onShowTerminal={showTerminal}
          />
        </ReadOnlyContext.Provider>
      </ReadTab.Provider>
    </BranchContext.Provider>
  );

  return (
    <LinkAccountProvider value={account}>
      <section ref={root} className={styles.chat} aria-label={t('chat.region', { name })}>
        <div className={styles.main} data-covered={isCovered || undefined}>
          {!isOver && hasTerminal && <AccountSwitchNotice tabId={tabId} />}
          {body}
          <div className={styles.bottom}>
            <div ref={keepsToastsAbove} className={styles.stack}>
              {pending.map((item, index) => (
                <RequestCard
                  key={item.id}
                  tabId={tabId}
                  item={item}
                  position={index + 1}
                  total={pending.length}
                  onLink={(url) => openWebLink(url, account)}
                />
              ))}
              {stopped ?? (
                <>
                  <RewindFollowUp
                    tabId={tabId}
                    readDraft={branching.readDraft}
                    onClosed={returnFocus}
                  />
                  <RecoveryNote tabId={tabId} />
                  <StartPromptNote tabId={tabId} />
                  <ToolsNote tabId={tabId} />
                  {preview && <PreviewBar tabId={tabId} preview={preview} />}
                  {/* Hidden, not removed: what the person was writing waits here for them. */}
                  <div hidden={isPreviewing}>
                    <Composer ref={composer} tabId={tabId} />
                  </div>
                </>
              )}
            </div>
          </div>
        </div>
        <ReadOnlyContext.Provider value={isOver}>
          <TasksPanel tabId={tabId} onClosed={returnFocus} />
        </ReadOnlyContext.Provider>
      </section>
    </LinkAccountProvider>
  );
}
