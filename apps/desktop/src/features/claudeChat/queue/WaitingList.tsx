import {
  CircleAlert,
  CircleCheck,
  Clock3,
  CornerDownRight,
  File as FileIcon,
  Hourglass,
  ImageIcon,
  Puzzle,
  RotateCw,
  Undo2,
  X,
} from 'lucide-react';
import { type FocusEvent, useEffect, useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { quotedIn, usePluginNames } from '@/features/plugins/pluginNames';
import { pluginWords } from '@/features/plugins/pluginWords';
import type { PluginActor } from '@/ipc/types';
import { shortcutLabel } from '@/lib/platform';
import { announce } from '@/ui/LiveRegion';
import { splitAttachedFiles } from '../attachmentNote';
import { type ChatState, isWaitedFor, type QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import { ChatIconButton } from '../kit/ChatButton';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { isWindow, limitKeeping, type UsageLimit } from '../limit/limitModel';
import { useHasReset, useLimitWords } from '../limit/useLimit';
import { useTabPlugin } from '../pluginChat';
import { useProgramName, useTabProvider } from '../tabProvider';
import { type GoesAfter, handedWords, queueTitle } from './handedWords';
import { hasUnsent } from './sendButton';
import { wasTakenBack } from './takenBack';
import { hasToTell, isHandedOver } from './tellNow';
import styles from './WaitingList.module.css';
import { tellNow } from './waitingQueue';

const NO_WAITING: readonly QueuedPrompt[] = [];
const SEND_NOW_KEYS = '⌘↩';

/** A card waits for the person: the turn, and so what waits for its end, goes on only after it. */
function isAsking(chat: ChatState | undefined): boolean {
  if (!chat || chat.waiting.length === 0) return false;
  return chat.items.some((item) => isWaitedFor(item) && !item.isAnswering);
}

/** What the terminal asks before the conversation begins comes before all else. */
function goesAfter(chat: ChatState | undefined): GoesAfter {
  if (chat?.startPrompt) return chat.startPrompt.title ? 'choice' : 'start';
  return isAsking(chat) ? 'answer' : 'turn';
}

function isLost(element: Element | null): boolean {
  return element === null || element === document.body || !element.isConnected;
}

/**
 * What was sent while Claude was busy, at the top of the message box: a quiet list, one line a
 * message, that goes when the turn ends. Each line can go back into the box or be deleted. After a
 * turn that a used-up limit ended it stays until the person sends it. An agent that takes something
 * in while it works can be told right away, and what it was given stays here until it read it.
 */
export function WaitingList({
  tabId,
  onTakeBack,
  onDiscard,
  onSendNow,
  onEmptied,
}: {
  tabId: string;
  onTakeBack: (entryId: string) => void;
  onDiscard: (entryId: string) => void;
  onSendNow: () => void;
  /** The keyboard was in the list, and nothing there is left to take it. */
  onEmptied: () => void;
}) {
  const { t } = useTranslation();
  const provider = useTabProvider(tabId);
  const waiting = useChatStore((state) => state.chats[tabId]?.waiting ?? NO_WAITING);
  const after = useChatStore((state) => goesAfter(state.chats[tabId]));
  const program = useProgramName(tabId);
  const canTell = useChatStore((state) => hasToTell(state.chats[tabId], provider));
  const limit = useChatStore((state) => limitKeeping(state.chats[tabId]));
  const hasReset = useHasReset(limit);
  const seen = useRef(waiting);
  const hasFocus = useRef(false);
  const head = useRef<HTMLButtonElement>(null);
  const entries = useRef<HTMLUListElement>(null);
  const isFailed = hasUnsent(waiting) && !limit;
  // Nothing goes in before the conversation begins, however soon it is asked to.
  const hasBegun = after !== 'choice' && after !== 'start';
  const canSendNow = hasBegun || isFailed || limit !== null;

  /** The button that had the keyboard is gone: another takes it, or the box. */
  const keepKeyboard = () => {
    if (!hasFocus.current || !isLost(document.activeElement)) return;
    if (waiting.length > 0 && head.current) {
      head.current.focus({ preventScroll: true });
    } else {
      hasFocus.current = false;
      onEmptied();
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: looks each time the list changes.
  useEffect(() => {
    const present = new Set(waiting.map((entry) => entry.id));
    const known = new Set(seen.current === waiting ? [] : seen.current.map((entry) => entry.id));
    const wasHanded = new Set(seen.current.filter(isHandedOver).map((entry) => entry.id));
    let isSent = false;
    for (const entry of seen.current) {
      if (!present.has(entry.id) && !wasTakenBack(entry.id)) isSent = true;
    }
    seen.current = waiting;
    // The newest message sits nearest the box: a full list scrolls to show it.
    const list = entries.current;
    if (list && waiting.some((entry) => !known.has(entry.id))) list.scrollTop = list.scrollHeight;
    const handed = waiting.some((entry) => isHandedOver(entry) && !wasHanded.has(entry.id));
    if (isSent && useChatStore.getState().chats[tabId]?.phase === 'active') {
      announce(t('chat.queue.sent'));
    } else if (handed) {
      announce(queueTitle(waiting.filter(isHandedOver), 'turn', program, t));
    }
    keepKeyboard();
  }, [waiting]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: looks each time the button may go.
  useEffect(keepKeyboard, [canSendNow]);

  // The turn's own row tells of the limit; what that means for these is told here, once each.
  const keeps = limit && (hasReset ? 'unsent' : 'kept');
  const told = useRef(keeps);
  // biome-ignore lint/correctness/useExhaustiveDependencies: tells of a change, not of each count.
  useEffect(() => {
    if (told.current === keeps) return;
    told.current = keeps;
    if (!keeps) return;
    const words = t(`chat.limit.${keeps}`, { count: waiting.length });
    announce(hasReset ? `${t('chat.limit.reset')} ${words}` : words);
  }, [keeps]);

  const onBlur = (event: FocusEvent<HTMLElement>) => {
    const next = event.relatedTarget;
    if (next !== null && !event.currentTarget.contains(next)) hasFocus.current = false;
  };

  if (waiting.length === 0) return null;
  const action = isFailed ? t('chat.queue.retry') : t('chat.queue.sendNow');
  const limitHint =
    limit && !isWindow(limit, provider) ? 'chat.limit.tryNowHint' : 'chat.limit.sendNowHint';
  const hint = limit ? limitHint : 'chat.queue.sendNowHint';
  const isAllHanded = waiting.every(isHandedOver);

  return (
    <section
      className={styles.list}
      aria-label={t('chat.queue.label')}
      onFocus={() => {
        hasFocus.current = true;
      }}
      onBlur={onBlur}
    >
      <div className={styles.head}>
        {limit ? (
          <KeptTitle tabId={tabId} limit={limit} hasReset={hasReset} count={waiting.length} />
        ) : (
          <span className={styles.title} data-failed={isFailed || undefined}>
            {isFailed && <CircleAlert {...ICON_XS} className={styles.alert} />}
            <span className={styles.titleText}>
              {isFailed ? t('chat.queue.failedTitle') : queueTitle(waiting, after, program, t)}
            </span>
          </span>
        )}
        {canTell && (
          <ChatTooltip
            content={t('codex.chat.queue.tellNow')}
            description={t('codex.chat.queue.tellNowHint')}
          >
            <Button className={styles.sendNow} onPress={() => tellNow(tabId)}>
              <CornerDownRight {...ICON_XS} />
              {t('codex.chat.queue.tellNow')}
            </Button>
          </ChatTooltip>
        )}
        {canSendNow && (
          <ChatTooltip
            content={action}
            description={isFailed || hasReset ? undefined : t(hint)}
            keys={shortcutLabel(SEND_NOW_KEYS)}
          >
            <Button
              ref={head}
              className={styles.sendNow}
              data-primary={hasReset || undefined}
              onPress={onSendNow}
            >
              {isFailed && <RotateCw {...ICON_XS} />}
              {action}
            </Button>
          </ChatTooltip>
        )}
      </div>
      <ul ref={entries} className={styles.entries}>
        {waiting.map((entry) => (
          <WaitingEntry
            key={entry.id}
            tabId={tabId}
            entry={entry}
            isKept={limit !== null}
            stage={isHandedOver(entry) && !isAllHanded ? handedWords(entry, t) : null}
            onTakeBack={() => onTakeBack(entry.id)}
            onDiscard={() => onDiscard(entry.id)}
          />
        ))}
      </ul>
    </section>
  );
}

/**
 * In place of when they go: which limit keeps them and until when, then that there is room again
 * and the person's next message takes them along.
 */
function KeptTitle({
  tabId,
  limit,
  hasReset,
  count,
}: {
  tabId: string;
  limit: UsageLimit;
  hasReset: boolean;
  count: number;
}) {
  const { t } = useTranslation();
  const used = useLimitWords(limit, tabId);
  const Glyph = hasReset ? CircleCheck : Hourglass;
  return (
    <span className={styles.kept} data-reset={hasReset || undefined}>
      <Glyph {...ICON_SM} className={styles.keptGlyph} />
      <span className={styles.keptTitle}>{hasReset ? t('chat.limit.reset') : used}</span>
      <span className={styles.keptNote}>
        {t(hasReset ? 'chat.limit.unsent' : 'chat.limit.kept', { count })}
      </span>
    </span>
  );
}

/** Who a plugin's waiting message is from: the plugin, by the name the app gives it. */
function usePluginSpeaker(tabId: string, plugin: PluginActor | null): string | null {
  const { t } = useTranslation();
  const opener = useTabPlugin(tabId);
  const nameOf = usePluginNames();
  if (!plugin) return null;
  const name = nameOf(opener ?? plugin);
  return t('chat.plugin.says', { name: quotedIn(t('chat.plugin.says', { name: '' }), name) });
}

function WaitingEntry({
  tabId,
  entry,
  isKept,
  stage,
  onTakeBack,
  onDiscard,
}: {
  tabId: string;
  entry: QueuedPrompt;
  /** A used-up limit keeps the list: nothing went wrong with the message itself. */
  isKept: boolean;
  /** Where it is, beside others that are not there yet; else the list's own line says it. */
  stage: string | null;
  onTakeBack: () => void;
  onDiscard: () => void;
}) {
  const { t } = useTranslation();
  const isFailed = entry.state === 'failed' && !isKept;
  const isHanded = isHandedOver(entry);
  const photos = entry.images.length;
  // A plugin's words wait under its name, and never go into the person's box.
  const said = pluginWords(entry.text);
  const speaker = usePluginSpeaker(tabId, said?.plugin ?? null);
  const { words, files } = splitAttachedFiles(said?.text ?? entry.text);
  const full = [speaker, words, ...files.map((file) => file.name)].filter(Boolean).join('\n');
  return (
    <li
      className={styles.entry}
      data-state={isFailed ? 'failed' : 'waiting'}
      data-handed={isHanded || undefined}
    >
      <EntryGlyph isFailed={isFailed} isHanded={isHanded} />
      <span className={styles.body} title={full || undefined}>
        {isFailed && <span className={styles.failed}>{t('chat.queue.failedTitle')}</span>}
        {speaker && (
          <span className={styles.from}>
            <Puzzle {...ICON_XS} />
            {speaker}
          </span>
        )}
        {words && <span className={styles.text}>{words}</span>}
        {photos > 0 && (
          <span className={styles.photos}>
            <ImageIcon {...ICON_XS} />
            {t('chat.queue.images', { count: photos })}
          </span>
        )}
        {files.length > 0 && (
          <span className={styles.photos}>
            <FileIcon {...ICON_XS} />
            {t('chat.queue.files', { count: files.length })}
          </span>
        )}
      </span>
      {isHanded ? (
        <span className={styles.stage}>{stage}</span>
      ) : (
        <span className={styles.actions}>
          {!said && (
            <ChatIconButton
              label={t('chat.queue.takeBack')}
              hint={t('chat.queue.takeBackHint')}
              size="small"
              isMuted
              icon={<Undo2 {...ICON_SM} />}
              onPress={onTakeBack}
            />
          )}
          <ChatIconButton
            label={t('chat.queue.discard')}
            hint={t('chat.queue.discardHint')}
            size="small"
            isMuted
            icon={<X {...ICON_SM} />}
            onPress={onDiscard}
          />
        </span>
      )}
    </li>
  );
}

function EntryGlyph({ isFailed, isHanded }: { isFailed: boolean; isHanded: boolean }) {
  if (isFailed) return <CircleAlert {...ICON_SM} className={styles.alert} />;
  const Glyph = isHanded ? CornerDownRight : Clock3;
  return <Glyph {...ICON_SM} className={styles.clock} />;
}
