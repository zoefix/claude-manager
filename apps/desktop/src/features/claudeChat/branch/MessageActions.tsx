import { Check, Copy, Pencil, Split } from 'lucide-react';
import { createContext, useContext, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { showToast } from '@/ui/Toast';
import { type ChatItem, isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { canBranchSessions } from '../cliSupport';
import { ChatIconButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { copiesConversations, forksWhileBusy } from '../provider';
import { RewindMenu } from '../rewind/RewindMenu';
import { RewindQuestion, useRunningTasks } from '../rewind/RewindQuestion';
import { type RewindPoint, rewind, rewindPointAfter, rewindPointAt } from '../rewind/rewindActions';
import { useTabProvider } from '../tabProvider';
import { useIsBranchingUnsupported } from '../viewer/useEngineLimits';
import { type BranchPoint, branch, type Draft, pointAfter } from './branchActions';
import { ForkQuestion, takesTurnAlong } from './ForkQuestion';

const COPIED_MS = 1600;
const NO_ITEMS: readonly ChatItem[] = [];

/** A running conversation can be gone back in; one being read from the history cannot. */
export const BranchContext = createContext<{ readDraft: () => Draft | null } | null>(null);

export type ActionTarget =
  | { kind: 'prompt'; id: string; ref: string | undefined }
  | { kind: 'reply'; itemId: string };

function useBranching(tabId: string) {
  const isBranching = useContext(BranchContext) !== null;
  const provider = useTabProvider(tabId);
  const phase = useChatStore((state) => state.chats[tabId]?.phase);
  const cli = useChatStore((state) => state.chats[tabId]?.cli ?? null);
  const hasSession = useChatStore((state) => Boolean(state.chats[tabId]?.sessionId));
  // While a turn runs, or is about to, its rows are still being written: no settled place yet.
  const isBusyNow = useChatStore((state) => isBusy(state.chats[tabId]));
  const isUp = isBranching && phase === 'active';
  const canAct = isUp && !isBusyNow;
  const isCopied = hasSession && canBranchSessions(cli, provider);
  return {
    canAct,
    canCopySession: canAct && isCopied,
    canFork: isUp && isCopied && (!isBusyNow || forksWhileBusy(provider)),
  };
}

/**
 * An agent that copies conversations itself cuts them only between turns: a message put into a
 * turn that ran, and what was said before it in there, never get a place to go back to.
 */
function useIsInsideTurn(tabId: string, target: ActionTarget): boolean {
  const cutsAtTurns = copiesConversations(useTabProvider(tabId));
  return useChatStore((state) => {
    if (!cutsAtTurns) return false;
    if (target.kind === 'prompt') return target.ref === undefined;
    return pointAfter(state.chats[tabId]?.items ?? NO_ITEMS, target.itemId) === null;
  });
}

/** Where going back from here lands: before this prompt, or before the turn after this reply. */
function useRewindPoint(tabId: string, target: ActionTarget, canAct: boolean) {
  // Read only while the button can show: a running turn changes the items all the time.
  const items = useChatStore((state) =>
    canAct ? (state.chats[tabId]?.items ?? NO_ITEMS) : NO_ITEMS,
  );
  const id = target.kind === 'prompt' ? target.id : target.itemId;
  const isPrompt = target.kind === 'prompt';
  return useMemo(() => {
    if (!canAct) return null;
    return isPrompt ? rewindPointAt(items, id) : rewindPointAfter(items, id);
  }, [canAct, items, id, isPrompt]);
}

/**
 * Edit and resend: the conversation goes back to just before the prompt, which waits in the box
 * to be changed. Files stay as they are. Running background tasks would stop, so it asks first.
 */
function EditButton({
  tabId,
  point,
  isDisabled,
  readDraft,
  onWorking,
}: {
  tabId: string;
  point: RewindPoint;
  isDisabled: boolean;
  readDraft: () => Draft | null;
  onWorking: (isWorking: boolean) => void;
}) {
  const { t } = useTranslation();
  const runningTasks = useRunningTasks(tabId);
  const [asks, setAsks] = useState(false);
  const isSaved = point.ref !== undefined;

  const run = async () => {
    onWorking(true);
    try {
      if ((await rewind(tabId, point, 'conversation', readDraft(), 'edit')) === 'failed') {
        showToast({
          title: t('chat.branch.failed'),
          description: t('chat.branch.failedLead'),
          tone: 'warn',
        });
      }
    } finally {
      onWorking(false);
    }
  };

  return (
    <>
      <ChatIconButton
        label={t('chat.message.edit')}
        hint={isSaved ? t('chat.message.editHint') : t('chat.rewind.notSaved')}
        size="small"
        isMuted
        isDisabled={isDisabled || !isSaved}
        icon={<Pencil {...ICON_SM} />}
        onPress={() => {
          if (runningTasks === 0) void run();
          else setAsks(true);
        }}
      />
      <RewindQuestion
        tabId={tabId}
        isOpen={asks}
        onOpenChange={setAsks}
        onConfirm={() => void run()}
      />
    </>
  );
}

/**
 * A new conversation beside this one from here: with all before the prompt, or up to the end of the
 * turn. One of everything takes a turn that still runs along, as far as it has come, so it asks.
 */
function ForkButton({
  tabId,
  target,
  isDisabled,
  onWorking,
}: {
  tabId: string;
  target: ActionTarget;
  isDisabled: boolean;
  onWorking: (isWorking: boolean) => void;
}) {
  const { t } = useTranslation();
  const [asks, setAsks] = useState(false);

  const point = (): BranchPoint | null => {
    if (target.kind === 'prompt') return target.ref ? { at: target.ref, mode: 'before' } : null;
    return pointAfter(useChatStore.getState().chats[tabId]?.items ?? [], target.itemId);
  };

  const run = async (at: BranchPoint) => {
    onWorking(true);
    try {
      if ((await branch(tabId, at, 'fork', target.kind, null)) === 'failed') {
        showToast({
          title: t('chat.branch.failed'),
          description: t('chat.branch.failedLead'),
          tone: 'warn',
        });
      }
    } finally {
      onWorking(false);
    }
  };

  const start = (isAsked: boolean) => {
    const at = point();
    if (!at) showToast({ title: t('chat.branch.notSaved'), tone: 'neutral' });
    else if (at.mode === 'all' && !isAsked && takesTurnAlong(tabId)) setAsks(true);
    else void run(at);
  };

  return (
    <>
      <ChatIconButton
        label={t('chat.branch.fork')}
        hint={target.kind === 'prompt' ? t('chat.branch.forkHint') : t('chat.branch.forkReplyHint')}
        size="small"
        isMuted
        isDisabled={isDisabled}
        icon={<Split {...ICON_SM} />}
        onPress={() => start(false)}
      />
      <ForkQuestion isOpen={asks} onOpenChange={setAsks} onConfirm={() => start(true)} />
    </>
  );
}

/**
 * Copy, and for a running conversation: under a prompt, edit and resend and fork from it; under a
 * turn, rewind to before the next prompt and fork from the reply. Where the conversation can
 * never be cut, only copy.
 */
export function MessageActions({
  tabId,
  text,
  target,
  className,
  menuPlacement,
  onCopy,
}: {
  tabId: string;
  text: string;
  target: ActionTarget;
  className?: string;
  /** Where the rewind menu opens under a turn: from the line's start or from its end. */
  menuPlacement?: 'bottom start' | 'bottom end';
  onCopy: (text: string) => void;
}) {
  const { t } = useTranslation();
  const context = useContext(BranchContext);
  const { canAct, canCopySession, canFork } = useBranching(tabId);
  // The daemon's engine does not say yet what going back needs: the buttons say so, off.
  const isUnsupported = useIsBranchingUnsupported(tabId) && canAct;
  const isInsideTurn = useIsInsideTurn(tabId, target);
  const point = useRewindPoint(tabId, target, canAct && !isInsideTurn);
  const [isCopied, setIsCopied] = useState(false);
  const [isWorking, setIsWorking] = useState(false);
  const readDraft = () => context?.readDraft() ?? null;

  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setIsCopied(false), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);

  const isPrompt = target.kind === 'prompt';
  return (
    <span className={className} data-working={isWorking || undefined}>
      {text && (
        <ChatIconButton
          label={isCopied ? t('common.copied') : t('common.copy')}
          size="small"
          isMuted
          icon={isCopied ? <Check {...ICON_SM} /> : <Copy {...ICON_SM} />}
          onPress={() => {
            onCopy(text);
            setIsCopied(true);
          }}
        />
      )}
      {isPrompt && point && canCopySession && (
        <EditButton
          tabId={tabId}
          point={point}
          isDisabled={isWorking}
          readDraft={readDraft}
          onWorking={setIsWorking}
        />
      )}
      {isPrompt && point && isUnsupported && (
        <ChatIconButton
          label={t('chat.message.edit')}
          hint={t('chat.engine.branchUnavailable')}
          size="small"
          isMuted
          isDisabled
          icon={<Pencil {...ICON_SM} />}
        />
      )}
      {!isPrompt && point && (
        <RewindMenu
          tabId={tabId}
          point={point}
          canCopySession={canCopySession}
          placement={menuPlacement ?? 'bottom start'}
          isDisabled={isWorking}
          readDraft={readDraft}
          onWorking={setIsWorking}
        />
      )}
      {isUnsupported && (
        <ChatIconButton
          label={t('chat.branch.fork')}
          hint={t('chat.engine.branchUnavailable')}
          size="small"
          isMuted
          isDisabled
          icon={<Split {...ICON_SM} />}
        />
      )}
      {canFork && !isInsideTurn && (target.kind === 'reply' || target.ref !== undefined) && (
        <ForkButton tabId={tabId} target={target} isDisabled={isWorking} onWorking={setIsWorking} />
      )}
    </span>
  );
}
