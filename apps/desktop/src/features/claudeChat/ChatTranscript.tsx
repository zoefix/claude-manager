import { ArrowDown } from 'lucide-react';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import styles from './ChatTranscript.module.css';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import type { FileTarget } from './fileLinks';
import { FindRevealContext } from './find/findReveal';
import { useFindHighlights } from './find/useFindHighlights';
import { useTranscriptFind } from './find/useTranscriptFind';
import { ICON_SM } from './kit/icons';
import { CompanyAnnouncement } from './org/CompanyAnnouncement';
import { PlanCard } from './PlanCard';
import { PluginChatNote } from './PluginChatNote';
import { PictureStage } from './pictures/PictureStage';
import { StatusLine } from './StatusLine';
import { useAgentName } from './tabProvider';
import { TasksWait } from './tasks/TasksWait';
import { openTasksPanel } from './tasks/tasksActions';
import { arrivalsAfter } from './transcript/arrivals';
import { EarlierCut, EarlierRow } from './transcript/EarlierRow';
import {
  arrivedBelow,
  contentTop,
  type EndMark,
  glideDown,
  lastItemOf,
  stopGlide,
} from './transcript/followGlide';
import { HoldFollowingContext } from './transcript/holdFollowing';
import { useKeptRows, useKeptSegments } from './transcript/keptRows';
import { hasOpened, type Press, pressOf } from './transcript/openedByHand';
import { onOwnAnswer, onOwnSend } from './transcript/ownSend';
import { firstShown, keepPlace, keptPlace } from './transcript/readingPlace';
import { openingPromptId, type Row, rowIndexOf } from './transcript/rows';
import { DrawnRow, type RowContext, TurnView } from './transcript/TurnView';
import { useMessageLinks } from './useMessageLinks';
import { type PastProblem, pastOf } from './viewer/chatViewer';
import { showEarlier } from './viewer/daemonWatch';

export {
  groupRows,
  lastPromptBefore,
  type Row,
  type Segment,
  segmentRows,
} from './transcript/rows';

const NO_ITEMS: readonly ChatItem[] = [];

/** Scrolled back down to this close, it follows again; further away, the way back shows. */
const FOLLOW_SLOP_PX = 48;
/** A scroll this soon after the wheel, a key or the pointer in the view is the person's. */
const HAND_MS = 400;
/** Rows drawn at a time: a long session opens at once, and earlier rows come on request. */
const ROW_WINDOW = 150;

export interface ChatTranscriptProps {
  tabId: string;
  isRunning: boolean;
  isAwaiting: boolean;
  /** Left out where the conversation has no terminal. */
  onShowTerminal?: (() => void) | undefined;
}

export interface TranscriptFrameProps {
  tabId: string;
  /** Where the conversation runs, when no tab says so: the files it names are read from there. */
  folder?: string | undefined;
  /** Opens a file it names, where no account runs it (協作's agents). */
  onOpenPath?: ((target: FileTarget) => void) | undefined;
  rows: readonly Row[];
  isRunning: boolean;
  /** A running conversation is announced as it grows; a saved one is simply there to read. */
  isLive: boolean;
  onShowTerminal?: (() => void) | undefined;
  header?: ReactNode;
  /** What opens the conversation, above its first row: drawn only once that row is. */
  preface?: ReactNode;
  footer?: ReactNode;
  /** Draws a row in its own way, `own` rows above all; undefined leaves the row to the chat. */
  renderRow?: (row: Row, isStreaming: boolean) => ReactNode | undefined;
  /** More rows come before the first one held: once every held row is drawn, asks for them. */
  hasEarlier?: boolean;
  onEarlier?: () => void;
  /** They are on their way. */
  isLoadingEarlier?: boolean;
  /** What kept them away when they were last asked for. */
  earlierProblem?: PastProblem | null;
  /** There are more than can be held: they cannot be asked for, and are not the beginning. */
  isCut?: boolean;
  /** A small panel inside a card: closer margins, and only as tall as what it holds. */
  isCompact?: boolean;
  /** What the log is called; the conversation's name by default. */
  label?: string;
}

/** The first item drawn while earlier rows are on their way, and where: it stays there. */
interface EarlierAnchor {
  first: string | undefined;
  item: string;
  top: number;
}

function isNearEnd(element: HTMLElement | null): boolean {
  if (!element) return true;
  return element.scrollHeight - element.scrollTop - element.clientHeight <= FOLLOW_SLOP_PX;
}

function itemElement(log: HTMLElement | null, item: string): Element | null {
  for (const element of log?.querySelectorAll('[data-item-id]') ?? []) {
    if ((element.getAttribute('data-item-id') ?? '').split(' ').includes(item)) return element;
  }
  return null;
}

/**
 * Rows top to bottom, starting at the end. It follows new output unless the person scrolled up,
 * or an open find brought a match into view.
 */
export function TranscriptFrame({
  tabId,
  folder,
  onOpenPath,
  rows,
  isRunning,
  isLive,
  onShowTerminal,
  header,
  preface,
  footer,
  renderRow,
  hasEarlier = false,
  onEarlier,
  isLoadingEarlier = false,
  earlierProblem = null,
  isCut = false,
  isCompact = false,
  label,
}: TranscriptFrameProps) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const host = useHost();
  const scroller = useRef<HTMLDivElement>(null);
  const log = useRef<HTMLDivElement>(null);
  // Back on screen, it opens where the person was reading; null for its end.
  const [place] = useState(() => keptPlace(tabId, rows));
  const isFollowing = useRef(place === null);
  const isHeld = useRef(false);
  const heightBeforeEarlier = useRef<number | null>(null);
  const earlierAnchor = useRef<EarlierAnchor | null>(null);
  const [showsJump, setShowsJump] = useState(false);
  /** The last row the person had seen at the end: what comes after it is new to them. */
  const seen = useRef<string | null>(place?.seen ?? null);
  const answered = useRef(new Set(place?.answered));
  useEffect(() => onOwnAnswer(tabId, (id) => answered.current.add(id)), [tabId]);
  const [, countAnew] = useReducer((times: number) => times + 1, 0);
  const [rowLimit, setRowLimit] = useState(place?.rowLimit ?? ROW_WINDOW);
  const latestLimit = useRef(rowLimit);
  latestLimit.current = rowLimit;

  const isAway = earlierProblem !== null && !isLoadingEarlier;
  const find = useTranscriptFind(tabId, rows, scroller, {
    state: hasEarlier && onEarlier ? (isAway ? 'away' : 'more') : isCut ? 'cut' : 'none',
    isLoading: isLoadingEarlier,
    load: () => onEarlier?.(),
  });
  const revealed = find?.revealed ?? null;
  // A jump to a match in a row not drawn yet draws every row down from it first.
  const [drawnFor, setDrawnFor] = useState(0);
  if (revealed && revealed.serial !== drawnFor) {
    setDrawnFor(revealed.serial);
    const index = rowIndexOf(rows).get(revealed.itemId);
    if (index !== undefined && rows.length - index > rowLimit) setRowLimit(rows.length - index);
  }

  const hiddenRows = Math.max(0, rows.length - rowLimit);
  const segments = useKeptSegments(rows, hiddenRows);
  const lastRow = rows[rows.length - 1];
  const isWhole = !hasEarlier && !isCut;
  const opening = useMemo(() => openingPromptId(rows, !isWhole), [rows, isWhole]);
  const links = useMessageLinks(tabId, folder);
  const { openLink } = links;
  const openPath = onOpenPath ?? links.openPath;
  const copy = useCallback((text: string) => void host.copyText(text), [host]);
  const streamingId = isRunning ? (lastRow?.id ?? null) : null;
  const rowContext = useMemo<RowContext>(
    () => ({
      tabId,
      openLink,
      openPath,
      copy,
      onShowTerminal,
      renderRow,
      streamingId,
      openingId: opening,
    }),
    [tabId, openLink, openPath, copy, onShowTerminal, renderRow, streamingId, opening],
  );

  // Shown once, what arrives at the end comes in with a short glide instead of a jump; only
  // that: rows above that grew, or a view that resized, still jump (followGlide.ts).
  const isShown = useRef(false);
  const endMark = useRef<EndMark | null>(null);
  const viewHeight = useRef(0);
  const viewWidth = useRef(0);
  // How the view stood when it was last looked at, to tell the person's scroll from the layout's.
  const contentHeight = useRef(0);
  const lastTop = useRef(0);
  const noteView = useCallback((element: HTMLElement) => {
    viewHeight.current = element.clientHeight;
    viewWidth.current = element.clientWidth;
    contentHeight.current = element.scrollHeight;
    lastTop.current = element.scrollTop;
  }, []);
  const scrollToEnd = useCallback(
    (isJump = false) => {
      const element = scroller.current;
      const rows = log.current;
      if (!element || !rows) return;
      const mark = endMark.current;
      const shift = mark?.item.isConnected ? contentTop(rows, mark.item) - mark.top : null;
      const isResize = viewHeight.current !== element.clientHeight;
      const before = element.scrollTop;
      element.scrollTop = element.scrollHeight;
      noteView(element);
      const moved = element.scrollTop - before;
      const last = lastItemOf(rows);
      endMark.current = last ? { item: last, top: contentTop(rows, last) } : null;
      if (!isShown.current) return;
      const distance = isJump ? moved : arrivedBelow({ moved, shift, isResize });
      glideDown(element.firstElementChild, distance, element.clientHeight);
    },
    [noteView],
  );
  const hand = useRef({ at: Number.NEGATIVE_INFINITY, isDown: false });
  const press = useRef<Press | null>(null);
  const latestRows = useRef(rows);
  latestRows.current = rows;
  const noteSeen = useCallback(() => {
    if (isFollowing.current && !isHeld.current)
      seen.current = latestRows.current.at(-1)?.id ?? null;
  }, []);
  useEffect(() => {
    isShown.current = true;
    const element = scroller.current;
    if (!element) return;
    // The person's own scrolling wins at once over a glide still under way.
    const takeOver = (event: Event) => {
      hand.current = {
        at: performance.now(),
        isDown: hand.current.isDown || event.type === 'pointerdown',
      };
      stopGlide(element.firstElementChild);
    };
    const notePress = ({ target }: Event) => {
      const isAtEnd = isFollowing.current && !isHeld.current;
      press.current = isAtEnd ? pressOf(target, element.scrollHeight, latestRows.current) : null;
    };
    const letGo = () => {
      if (hand.current.isDown) hand.current = { at: performance.now(), isDown: false };
    };
    const events = ['wheel', 'touchstart', 'touchmove', 'pointerdown', 'keydown'] as const;
    const ends = ['pointerup', 'pointercancel'] as const;
    for (const name of events) element.addEventListener(name, takeOver, { passive: true });
    for (const name of ends) window.addEventListener(name, letGo);
    // Before the button hears of it: how it stood is known only then.
    element.addEventListener('click', notePress, true);
    return () => {
      element.removeEventListener('click', notePress, true);
      for (const name of events) element.removeEventListener(name, takeOver);
      for (const name of ends) window.removeEventListener(name, letGo);
    };
  }, []);
  const holdFollowing = useCallback(() => {
    isFollowing.current = false;
  }, []);
  const isByHand = useCallback(
    () => hand.current.isDown || performance.now() - hand.current.at < HAND_MS,
    [],
  );
  /**
   * How far the person scrolled since the view was last looked at, up being negative. A view or
   * content of another size moves the end away, or the engine keeps a row in place as the rest
   * wraps anew: neither is theirs, nor is ending up higher because the content got shorter.
   */
  const scrolledByPerson = useCallback(
    (element: HTMLElement) => {
      const isLayout =
        element.clientHeight !== viewHeight.current ||
        element.clientWidth !== viewWidth.current ||
        element.scrollHeight !== contentHeight.current;
      if (isLayout && !isByHand()) return 0;
      const end = element.scrollHeight - element.clientHeight;
      return element.scrollTop - Math.min(lastTop.current, end);
    },
    [isByHand],
  );
  /** Where the reader is now decides whether it follows: the latest `onScroll`. */
  const syncFollowing = useRef<() => void>(() => {});
  /**
   * On to the end as it moves away, unless the person just opened a row, which stays where it is,
   * or a scroll up came first and was not told yet.
   */
  const followEnd = useCallback(() => {
    const element = scroller.current;
    if (!element || !isFollowing.current || isHeld.current) return;
    const pressed = press.current;
    press.current = null;
    const isOpened =
      pressed !== null &&
      log.current !== null &&
      hasOpened(pressed, log.current, element.scrollHeight, latestRows.current);
    if (isOpened) isFollowing.current = false;
    if (isOpened || scrolledByPerson(element) < -1) syncFollowing.current();
    else scrollToEnd();
  }, [scrolledByPerson, scrollToEnd]);
  const isFinding = find !== null;
  // Back at the end, only the latest rows stay drawn: earlier ones come again on request.
  const settleWindow = () => {
    if (!isHeld.current && !isFinding) setRowLimit((limit) => Math.min(limit, ROW_WINDOW));
  };

  // Following stops at the first jump of a find, and starts again once the bar closes or the
  // person jumps to the latest; while output streams in, that way back stays in sight.
  useLayoutEffect(() => {
    if (revealed) isHeld.current = true;
  }, [revealed]);
  useEffect(() => {
    if (revealed && isRunning && isHeld.current) setShowsJump(true);
  }, [isRunning, revealed]);
  useEffect(() => {
    if (isFinding) return;
    isHeld.current = false;
    setShowsJump(!isFollowing.current && !isNearEnd(scroller.current));
    if (isFollowing.current) setRowLimit((limit) => Math.min(limit, ROW_WINDOW));
    noteSeen();
  }, [isFinding, noteSeen]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: new content is what moves the end.
  useLayoutEffect(() => {
    followEnd();
    noteSeen();
  }, [rows, isRunning, followEnd, noteSeen]);

  // Rows added above keep what the person was reading where it was; rows taken away above leave
  // a reader at the end there.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new limit is what added them.
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && heightBeforeEarlier.current !== null) {
      element.scrollTop += element.scrollHeight - heightBeforeEarlier.current;
      heightBeforeEarlier.current = null;
      noteView(element);
    } else {
      followEnd();
    }
  }, [rowLimit]);

  useLayoutEffect(() => {
    const element = scroller.current;
    const rows = log.current;
    if (!element || !rows) return;
    const item = place && itemElement(rows, place.item);
    if (item) {
      const { top, bottom } = item.getBoundingClientRect();
      // A row left open is folded again by now, maybe to less than was read of it: its start shows.
      const offset = place.offset > top - bottom ? place.offset : 0;
      element.scrollTop += top - element.getBoundingClientRect().top - offset;
      noteView(element);
    }
    return () => {
      const shown = isFollowing.current ? null : firstShown(element, rows);
      keepPlace(
        tabId,
        shown && {
          ...shown,
          rowLimit: latestLimit.current,
          seen: seen.current,
          answered: answered.current,
        },
      );
    };
  }, [tabId, place, noteView]);

  const noteAnchor = useCallback(() => {
    const element = log.current?.querySelector('[data-item-id]');
    const item = element?.getAttribute('data-item-id')?.split(' ')[0];
    const first = latestRows.current[0]?.id;
    earlierAnchor.current =
      element && item ? { first, item, top: element.getBoundingClientRect().top } : null;
  }, []);
  // Whoever asked for them: a find loads one page after another.
  useLayoutEffect(() => {
    if (isLoadingEarlier) noteAnchor();
  }, [isLoadingEarlier, noteAnchor]);

  // Earlier rows that came in keep what the person was reading where it was.
  useLayoutEffect(() => {
    const anchor = earlierAnchor.current;
    if (!anchor || rows[0]?.id === anchor.first) return;
    earlierAnchor.current = null;
    // At the end, that is what stays.
    if (isFollowing.current && !isHeld.current) return;
    const element = itemElement(log.current, anchor.item);
    if (element && scroller.current) {
      scroller.current.scrollTop += element.getBoundingClientRect().top - anchor.top;
      noteView(scroller.current);
    }
  }, [rows, noteView]);

  const showEarlier = () => {
    if (hiddenRows > 0) {
      heightBeforeEarlier.current = scroller.current?.scrollHeight ?? null;
      setRowLimit((limit) => limit + ROW_WINDOW);
      return;
    }
    noteAnchor();
    // What arrives is drawn whole, however many rows it makes.
    setRowLimit(rows.length + ROW_WINDOW);
    onEarlier?.();
  };

  useFindHighlights(find, log, scroller);

  // The end moves when the content grows, and when the box under the view takes up more room.
  useEffect(() => {
    const element = scroller.current;
    if (!element?.firstElementChild) return;
    const observer = new ResizeObserver(() => {
      if (isFollowing.current || isHeld.current) followEnd();
      else syncFollowing.current();
    });
    observer.observe(element);
    observer.observe(element.firstElementChild);
    return () => observer.disconnect();
  }, [followEnd]);

  const onScroll = () => {
    const element = scroller.current;
    if (!element) return;
    if (earlierAnchor.current) noteAnchor();
    const moved = scrolledByPerson(element);
    const isNear = isNearEnd(element);
    const isAtEnd = element.scrollHeight - element.scrollTop - element.clientHeight <= 1;
    const wasFollowing = isFollowing.current;
    if (isHeld.current) {
      isFollowing.current = isNear;
      const last = latestRows.current.at(-1)?.id ?? null;
      if (isAtEnd && seen.current !== last) {
        seen.current = last;
        countAnew();
      }
    } else if (wasFollowing) {
      // Only the person's own scroll up stops following, however short. A step of a pixel is not
      // noted: a slow one adds up.
      if (moved >= -1) {
        if (moved >= 0) noteView(element);
        return;
      }
      isFollowing.current = false;
    } else {
      // Near the end only a scroll back down follows again, or what the person just folded.
      isFollowing.current = isNear && (moved > 0 || (isAtEnd && isByHand()));
    }
    noteView(element);
    setShowsJump(!isNear || (isHeld.current && isRunning));
    if (isFollowing.current && !wasFollowing) {
      press.current = null;
      noteSeen();
      settleWindow();
    }
  };
  syncFollowing.current = onScroll;

  const toLatest = useRef<() => void>(() => {});
  toLatest.current = () => {
    isFollowing.current = true;
    isHeld.current = false;
    press.current = null;
    noteSeen();
    setShowsJump(false);
    settleWindow();
    scrollToEnd(true);
  };
  // Whoever sends from here means to see their words, and the answer to them.
  useEffect(() => onOwnSend(tabId, () => toLatest.current()), [tabId]);

  const arrivals = showsJump ? arrivalsAfter(rows, seen.current, answered.current) : 0;
  return (
    <PictureStage tabId={tabId}>
      <div className={styles.frame} data-compact={isCompact || undefined}>
        <div ref={scroller} className={styles.scroller} onScroll={onScroll}>
          <div className={styles.column}>
            {header}
            {(hiddenRows > 0 || (hasEarlier && onEarlier)) && (
              <EarlierRow
                problem={hiddenRows > 0 ? null : earlierProblem}
                isLoading={hiddenRows === 0 && isLoadingEarlier}
                onShow={showEarlier}
              />
            )}
            {hiddenRows === 0 && isCut && <EarlierCut />}
            {hiddenRows === 0 && isWhole && (
              <HoldFollowingContext.Provider value={holdFollowing}>
                {preface}
              </HoldFollowingContext.Provider>
            )}
            <FindRevealContext.Provider value={revealed}>
              <div
                ref={log}
                className={styles.log}
                role="log"
                aria-live={isLive ? 'polite' : 'off'}
                aria-label={label ?? t('chat.region', { name })}
              >
                {segments.map((segment, index) =>
                  segment.kind === 'turn' ? (
                    <TurnView
                      key={segment.key}
                      segment={segment}
                      isOpen={isRunning && index === segments.length - 1 && !segment.summary}
                      context={rowContext}
                    />
                  ) : (
                    <DrawnRow key={segment.row.id} row={segment.row} context={rowContext} />
                  ),
                )}
              </div>
            </FindRevealContext.Provider>
            {footer}
          </div>
        </div>
        {showsJump && (
          <button type="button" className={styles.jump} onClick={() => toLatest.current()}>
            <ArrowDown {...ICON_SM} />
            <span>{t('chat.jumpToLatest')}</span>{' '}
            {arrivals > 0 && (
              <span className={styles.jumpNews}>{t('chat.jumpNews', { count: arrivals })}</span>
            )}
          </button>
        )}
      </div>
    </PictureStage>
  );
}

/** The running conversation, with its task list and what it is doing now under the rows. */
export function ChatTranscript({
  tabId,
  isRunning,
  isAwaiting,
  onShowTerminal,
}: ChatTranscriptProps) {
  const { t } = useTranslation();
  const turnStartedAt = useChatStore((state) => state.chats[tabId]?.turnStartedAt ?? null);
  // A `/compact` is no turn: it shows how long it has run by itself.
  const compactingSince = useChatStore((state) => state.chats[tabId]?.compactingSince ?? null);
  const tokens = useChatStore((state) => {
    const chat = state.chats[tabId];
    return chat?.isRunning ? chat.turnTokens + Math.round(chat.streamChars / 4) : 0;
  });
  const items = useChatStore((state) => state.chats[tabId]?.items ?? NO_ITEMS);
  const rows = useKeptRows(items);
  const lastRow = rows[rows.length - 1];
  // On the daemon's engine older items come a page at a time, as the person asks for them.
  const hasEarlier = useChatStore(
    (state) => (state.viewers[tabId]?.viewer.earlier ?? null) !== null,
  );
  const isCut = useChatStore((state) => state.viewers[tabId]?.viewer.isCut === true);
  const past = useChatStore((state) => pastOf(state.viewers[tabId]?.viewer));
  const isLoadingPast = useChatStore((state) => state.chats[tabId]?.isLoadingHistory === true);
  const isStepShown =
    lastRow?.kind === 'crewCard'
      ? lastRow.tool.state === 'running'
      : (lastRow?.kind === 'tools' || lastRow?.kind === 'tasks') &&
        lastRow.tools.some((tool) => tool.state === 'running');

  return (
    <TranscriptFrame
      tabId={tabId}
      rows={rows}
      isRunning={isRunning}
      isLive
      onShowTerminal={onShowTerminal}
      hasEarlier={hasEarlier}
      onEarlier={hasEarlier ? () => showEarlier(tabId) : undefined}
      isLoadingEarlier={past === 'loading' || isLoadingPast}
      earlierProblem={past === 'loading' ? null : past}
      isCut={isCut}
      preface={
        <>
          <PluginChatNote tabId={tabId} />
          <CompanyAnnouncement tabId={tabId} level={3} className={styles.announcement} />
        </>
      }
      footer={
        <>
          {/* Right under the turn: when it ends, the turn's line takes this very space. */}
          {(isRunning || compactingSince !== null) && (
            <StatusLine
              startedAt={turnStartedAt ?? compactingSince}
              tokens={tokens}
              isAwaiting={isAwaiting}
              isHidden={isStepShown && !isAwaiting && compactingSince === null}
              activity={compactingSince === null ? undefined : t('chat.statusCompacting')}
            />
          )}
          <PlanCard tabId={tabId} />
          <TasksWait tabId={tabId} onOpen={() => openTasksPanel(tabId)} />
        </>
      }
    />
  );
}
