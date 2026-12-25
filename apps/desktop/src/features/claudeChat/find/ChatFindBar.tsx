import type { TFunction } from 'i18next';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { IconButton } from '@/ui/IconButton';
import { Spinner } from '@/ui/Spinner';
import { TextField } from '@/ui/TextField';
import { useChatStore } from '../chatStore';
import { useHistoryStore } from '../history/historyStore';
import { focusPreviewBar } from '../history/SessionPreview';
import { isComposing } from '../kit/isComposing';
import { isShown } from '../kit/isShown';
import { focusMessageBox } from '../kit/messageBox';
import { EndedPast } from '../stopped/EndedPast';
import { focusStoppedBar } from '../stopped/StoppedBar';
import { useHasTabTerminal } from '../tabProvider';
import { isSettled } from '../viewer/chatViewer';
import { showEarlier } from '../viewer/daemonWatch';
import styles from './ChatFindBar.module.css';
import { MAX_FIND_MATCHES } from './findModel';
import {
  type ChatFind,
  closeChatFind,
  FIND_DELAY_MS,
  isLookingBack,
  lookBack,
  MAX_QUERY_CHARS,
  openChatFind,
  searchChat,
  stepChatFind,
  stopLookingBack,
  useChatFind,
} from './findStore';

/** Where the count stands: nothing until something was looked for, up to the beginning if need be. */
export function countText(find: ChatFind, t: TFunction): string | null {
  const isUnsearched = find.earlier === 'more' || find.earlier === 'away';
  if (find.matches.length === 0) return isUnsearched ? null : t('terminal.noMatches');
  if (find.isCapped) return t('chat.find.tooMany', { count: MAX_FIND_MATCHES });
  return t('terminal.matches', { index: find.active + 1, count: find.matches.length });
}

/** What the bar says of the part before what was searched, and what the person can do about it. */
function earlierNote(find: ChatFind, hasTerminal: boolean) {
  switch (find.earlier) {
    case 'none':
      return null;
    case 'cut':
      return {
        text: hasTerminal ? 'chat.find.earlierCut' : 'codex.chat.find.earlierCut',
        action: null,
      } as const;
    case 'away':
      return { text: 'chat.find.earlierAway', action: 'common.retry' } as const;
    default:
      if (isLookingBack(find)) {
        return { text: 'chat.find.lookingBack', action: 'chat.find.stop' } as const;
      }
      return {
        text: 'chat.find.earlierNotSearched',
        // With more than it keeps, it looks no further.
        action: find.isCapped ? null : 'chat.find.lookBack',
      } as const;
  }
}

/**
 * ⌘F over a chat: finds text anywhere in the conversation, folded parts included, and steps
 * through it with Enter, ⇧Enter, ⌘G and ⇧⌘G. What the loaded part does not have is looked for
 * further back, until it is found, stopped or the bar closed. It stands where the terminal's bar
 * does.
 */
export function ChatFindBar({ tabId, onClose }: { tabId: string; onClose: () => void }) {
  const { t } = useTranslation();
  const [text, setText] = useState('');
  const found = useChatFind(tabId);
  // Once the conversation is over, what lies further back is out of reach.
  const isEnded = useChatStore((state) => {
    const problem = state.viewers[tabId]?.viewer.pastProblem;
    return problem != null && isSettled(problem);
  });
  const find = found && isEnded ? { ...found, earlier: 'cut' as const } : found;
  const input = useRef<HTMLInputElement>(null);
  const bar = useRef<HTMLElement>(null);
  const before = useRef<Element | null>(null);
  const hasFocus = useRef(false);
  const pending = useRef<number | null>(null);
  const isInComposition = useRef(false);

  // biome-ignore lint/correctness/useExhaustiveDependencies: one find per bar, for its whole life.
  useEffect(() => {
    if (!bar.current?.contains(document.activeElement)) before.current = document.activeElement;
    openChatFind(tabId);
    input.current?.focus();
    input.current?.select();
    return () => {
      if (pending.current !== null) window.clearTimeout(pending.current);
      closeChatFind(tabId);
      // Closed by a change of tab or pane: the keyboard goes back only where it can still be used.
      const previous = before.current;
      if (hasFocus.current && previous instanceof HTMLElement && isShown(previous)) {
        previous.focus({ preventScroll: true });
      }
    };
  }, []);

  // The note's button goes once there is nothing more to ask for: the keyboard it had stays here.
  const keepKeyboard = useCallback(
    (button: HTMLButtonElement) => () => {
      if (button === document.activeElement) input.current?.focus();
    },
    [],
  );

  /** Once typing pauses; letters an input method still turns into words are not looked for. */
  const searchSoon = (next: string) => {
    if (pending.current !== null) window.clearTimeout(pending.current);
    pending.current = isInComposition.current
      ? null
      : window.setTimeout(() => {
          pending.current = null;
          searchChat(tabId, next);
        }, FIND_DELAY_MS);
  };

  const flush = (): boolean => {
    if (pending.current === null) return false;
    window.clearTimeout(pending.current);
    pending.current = null;
    searchChat(tabId, input.current?.value ?? text);
    return true;
  };

  const goFurther = () => {
    input.current?.focus();
    if (find?.earlier === 'away') showEarlier(tabId);
    lookBack(tabId);
  };

  const step = (by: 1 | -1) => {
    // A query still waiting for typing to pause is a new one: it starts at its first match.
    if (flush()) return;
    if (find?.matches.length === 0) goFurther();
    else stepChatFind(tabId, by);
  };

  const close = () => {
    hasFocus.current = false;
    onClose();
    const previous = before.current;
    if (previous instanceof HTMLElement && previous.isConnected && isShown(previous)) {
      previous.focus({ preventScroll: true });
    } else if (!focusStoppedBar(tabId)) {
      if (useHistoryStore.getState().tabs[tabId]?.preview) focusPreviewBar(tabId);
      else focusMessageBox(tabId);
    }
  };

  const isLooking = find !== null && isLookingBack(find);
  const stop = () => {
    input.current?.focus();
    // What was still being typed is looked for in the loaded part, and no further back either.
    flush();
    stopLookingBack(tabId);
  };

  useShortcuts([
    {
      shortcut: SHORTCUTS.find,
      run: () => {
        input.current?.focus();
        input.current?.select();
      },
    },
    { shortcut: SHORTCUTS.findNext, run: () => step(1) },
    { shortcut: SHORTCUTS.findPrevious, run: () => step(-1) },
  ]);

  const isSearched = text.trim() !== '' && Boolean(find?.foundQuery?.trim());
  const summary = isSearched && find ? countText(find, t) : null;
  const hasTerminal = useHasTabTerminal(tabId);
  const note = isSearched && find ? earlierNote(find, hasTerminal) : null;
  const hasMatches = (find?.matches.length ?? 0) > 0 && text.trim() !== '';
  return (
    <search
      ref={bar}
      className={styles.bar}
      aria-label={t('chat.find.label')}
      onFocus={() => {
        hasFocus.current = true;
      }}
      onBlur={(event) => {
        if (!bar.current?.contains(event.relatedTarget as Node | null)) hasFocus.current = false;
      }}
      onKeyDown={(event) => {
        // Esc on one of the bar's buttons does the same.
        if (event.key !== 'Escape' || event.defaultPrevented) return;
        event.preventDefault();
        close();
      }}
    >
      <div className={styles.row}>
        <TextField
          aria-label={t('chat.find.label')}
          placeholder={t('chat.find.label')}
          value={text}
          maxLength={MAX_QUERY_CHARS}
          inputRef={input}
          leading={<Search />}
          className={styles.field}
          onChange={(value) => {
            const next = value.slice(0, MAX_QUERY_CHARS);
            setText(next);
            searchSoon(next);
          }}
          onCompositionStart={() => {
            isInComposition.current = true;
          }}
          onCompositionEnd={(event) => {
            isInComposition.current = false;
            searchSoon(event.currentTarget.value);
          }}
          onKeyDown={(event) => {
            if (isComposing(event)) return;
            if (event.key === 'Enter') {
              step(event.shiftKey ? -1 : 1);
            } else if (event.key === 'Escape') {
              event.preventDefault();
              close();
            } else {
              // ⌘G, ⇧⌘G and ⌘F come through to the bar's shortcuts.
              event.continuePropagation();
            }
          }}
        />
        <span className={styles.count} aria-live="polite">
          {summary}
        </span>
        <IconButton
          size="small"
          label={t('terminal.findPrevious')}
          shortcut={SHORTCUTS.findPrevious.display}
          icon={<ChevronUp />}
          onPress={() => step(-1)}
          isDisabled={!hasMatches}
        />
        <IconButton
          size="small"
          label={t('terminal.findNext')}
          shortcut={SHORTCUTS.findNext.display}
          icon={<ChevronDown />}
          onPress={() => step(1)}
          isDisabled={!hasMatches}
        />
        <IconButton size="small" label={t('terminal.closeFind')} icon={<X />} onPress={close} />
      </div>
      <div aria-live="polite">
        {note && (
          <p className={styles.note}>
            {isLooking && <Spinner size="small" className={styles.spinner} />}
            <span>{isEnded ? <EndedPast tabId={tabId} /> : t(note.text)}</span>
            {note.action && (
              <button
                ref={keepKeyboard}
                type="button"
                className={styles.action}
                onClick={isLooking ? stop : goFurther}
              >
                {t(note.action)}
              </button>
            )}
          </p>
        )}
      </div>
    </search>
  );
}
