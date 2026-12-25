import {
  type CSSProperties,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { languageTag, toLanguage } from '@/i18n/language';
import { motionScale } from '@/lib/motion/tokens';
import { announce } from '@/ui/LiveRegion';
import { NoticeCard } from '../card/NoticeCard';
import { LIST_MS } from '../model/clocks';
import type { Card } from '../model/desk';
import { hasWords } from '../model/entry';
import { boxesOf, CLEAR, EDGE, layoutPile, ROOM_ABOVE, type Slot } from '../model/pile';
import type { NoticeShell } from '../shell/shell';
import type { Desk } from '../useDesk';
import { spokenLineOf } from '../words/line';
import type { Speech } from '../words/words';
import { onStackKey } from './keys';
import { LEAVE_MS, MOVE_MS, useLeaving, useMoving } from './motion';
import styles from './NoticeStack.module.css';
import { PileTop } from './PileTop';
import { useBoxes, useMinutes, usePageSize, useStays } from './usePage';

interface Placed {
  id: string;
  card: Card;
  slot: Slot;
}

/** The pile at the corner of the screen. */
export function NoticeStack({ desk: { state, acts }, shell }: { desk: Desk; shell: NoticeShell }) {
  const { cards, openId, isListing, isShown, arrivals, isConnected, isOperated } = state;
  const { t } = useTranslation();
  const speech = useSpeech(isShown && cards.length > 0);
  const page = usePageSize();
  /** The open card's height with all of it in sight. */
  const [natural, setNatural] = useState<{ id: string; height: number } | null>(null);
  const [pillWidth, setPillWidth] = useState(0);
  const beyond = state.list.more;
  const openHeight = natural?.id === openId ? natural?.height : undefined;

  const pile = useMemo(
    () =>
      layoutPile({
        ids: cards.map((card) => card.id),
        openId,
        openHeight,
        room: page.height - EDGE - ROOM_ABOVE,
        isListing,
        beyond,
      }),
    [cards, openId, openHeight, page.height, isListing, beyond],
  );
  const placed = useMemo<readonly Placed[]>(() => {
    const byId = new Map(cards.map((card) => [card.id, card]));
    return pile.slots.flatMap((slot) => {
      const card = byId.get(slot.id);
      return card ? [{ id: slot.id, card, slot }] : [];
    });
  }, [cards, pile]);
  const leaving = useLeaving(placed, LEAVE_MS);

  const open = cards.find((card) => card.id === openId);
  // Typing makes a card grow at once; everything else moves there.
  const arrangement = [
    ...pile.slots.map((slot) => slot.id),
    openId,
    isListing,
    open?.entry.page,
    open?.entry.phase.kind,
    open?.why,
  ].join('|');
  const glides = useMoving(arrangement, MOVE_MS + 40);

  const onHeight = useCallback((id: string, height: number) => {
    setNatural((now) => (now?.id === id && now.height === height ? now : { id, height }));
  }, []);
  const isMeasured = openId === null || openHeight !== undefined;
  useBoxes(shell, boxesOf(pile, isListing, pillWidth, page), isMeasured, MOVE_MS + 60);
  useCountdown(state, placed, acts.expire);
  useNews(cards, isShown, speech);
  useFolding(state, acts.list);
  useKeyboardBack(state, open, acts.keyboard);

  /** Cards seen before: one that comes back in sight was among those that didn't fit. */
  const known = useRef<ReadonlySet<string>>(new Set());
  useEffect(() => {
    known.current = new Set(cards.map((card) => card.id));
  }, [cards]);

  const standing = useMemo(
    () => ({ isShown, arrivals, isConnected, isOperated }),
    [isShown, arrivals, isConnected, isOperated],
  );
  const onEscape = () => {
    const kind = open?.entry.phase.kind;
    if (open && kind && ['counting', 'wordless', 'parting', 'failed'].includes(kind)) {
      acts.back(open.id);
      return;
    }
    if (isListing) acts.list(false);
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    acts.keyboard(false);
  };

  if (placed.length === 0 && leaving.length === 0) return null;
  const hidden = cards.filter((card) => !placed.some(({ id }) => id === card.id));
  return (
    <section
      className={styles.stack}
      aria-label={t('notices.label')}
      onKeyDown={(event) => onStackKey(event, onEscape)}
      style={{ '--view': `${pile.view}px`, '--clear': `${CLEAR}px` } as CSSProperties}
    >
      <Pane
        isListing={isListing}
        height={pile.height}
        scrolls={isListing && pile.height > pile.view}
        openId={openId}
        onMove={acts.moved}
      >
        {[...placed, ...leaving].map(({ id, card, slot }, index) => (
          <NoticeCard
            key={id}
            card={card}
            slot={slot}
            index={index}
            standing={standing}
            glides={glides}
            isFromPile={known.current.has(id)}
            isLeaving={index >= placed.length}
            speech={speech}
            acts={acts}
            onHeight={onHeight}
          />
        ))}
      </Pane>
      {pile.pill !== null && (
        <PileTop
          y={pile.pill}
          hidden={hidden}
          count={pile.hidden}
          isListing={isListing}
          standing={standing}
          glides={glides}
          acts={acts}
          onWidth={setPillWidth}
        />
      )}
    </section>
  );
}

function useSpeech(isSeen: boolean): Speech {
  const { t, i18n } = useTranslation();
  const locale = languageTag(toLanguage(i18n.language));
  const now = useMinutes(isSeen);
  return useMemo(() => ({ t, locale, now }), [t, locale, now]);
}

/** Holds the cards; in the list of everything it scrolls, from the corner up. */
function Pane({
  isListing,
  height,
  scrolls,
  openId,
  onMove,
  children,
}: {
  isListing: boolean;
  height: number;
  /** There is more of it than shows. */
  scrolls: boolean;
  openId: string | null;
  /** The cards are about to stand elsewhere, without anyone having scrolled them. */
  onMove: () => void;
  children: React.ReactNode;
}) {
  const pane = useRef<HTMLDivElement>(null);
  // A card opened at the edge of the list comes into sight as a whole, who asks above all.
  // biome-ignore lint/correctness/useExhaustiveDependencies: again for each card opened.
  useLayoutEffect(() => {
    if (!isListing || !scrolls) return;
    const timer = window.setTimeout(() => {
      const view = pane.current?.getBoundingClientRect();
      const card = pane.current?.querySelector('[data-card]:not([data-leaving]) > [data-open]');
      const box = card?.getBoundingClientRect();
      if (!view || !box) return;
      // The pane's scroll-padding, to the pixel.
      const isClear = box.top > view.top + CLEAR - 1 && box.bottom < view.bottom - EDGE + 1;
      if (isClear) return;
      onMove();
      card?.scrollIntoView({ block: 'nearest', behavior: motionScale() === 0 ? 'auto' : 'smooth' });
    }, MOVE_MS);
    return () => window.clearTimeout(timer);
  }, [isListing, scrolls, openId, onMove]);
  return (
    <div
      ref={pane}
      className={styles.pane}
      data-listing={isListing || undefined}
      data-scrolls={scrolls || undefined}
    >
      <div className={styles.cards} style={{ height }}>
        {children}
      </div>
    </div>
  );
}

/** What asks for nothing leaves by itself, once it was in sight long enough with nobody at it. */
function useCountdown(
  { isShown, isConnected, isInside, hasKeyboard, isListing }: Desk['state'],
  placed: readonly Placed[],
  expire: (ids: readonly string[]) => void,
): void {
  const stays = useMemo(() => {
    const running = new Map<string, number>();
    for (const { id, card } of placed) {
      const { staysSecs } = card.notice;
      const isIdle = card.entry.phase.kind === 'open' && !hasWords(card.entry);
      if (staysSecs !== undefined && isIdle && card.why === null) running.set(id, staysSecs * 1000);
    }
    return running;
  }, [placed]);
  const isRunning = isShown && isConnected && !isInside && !hasKeyboard && !isListing;
  useStays(stays, isRunning, expire);
}

/** Each notice is read out once, when it first shows. */
function useNews(cards: readonly Card[], isShown: boolean, speech: Speech): void {
  const said = useRef(new Set<string>());
  useEffect(() => {
    if (!isShown) return;
    const news = cards.filter((card) => !said.current.has(card.id));
    said.current = new Set(cards.map((card) => card.id));
    if (news.length === 0) return;
    const lines = news.slice(0, 3).map(({ notice }) => spokenLineOf(notice, speech));
    announce(lines.join('\n'));
  }, [cards, isShown, speech]);
}

/**
 * The keyboard goes back to the app it came from once an answer is given, so what is typed next
 * lands there, and whenever nothing in here has the focus any more, as after a card left with it.
 */
function useKeyboardBack(
  { hasKeyboard, cards }: Desk['state'],
  open: Card | undefined,
  keyboard: (isWanted: boolean) => void,
): void {
  const kind = open?.entry.phase.kind;
  const isOut = ['counting', 'sending', 'starting', 'sent'].includes(kind ?? '');
  // biome-ignore lint/correctness/useExhaustiveDependencies: a card that left may have had it.
  useEffect(() => {
    if (!hasKeyboard) return;
    // A press brings the keyboard here first and the focus right after.
    const timer = window.setTimeout(() => {
      const active = document.activeElement;
      const isHere = active instanceof HTMLElement && active !== document.body;
      if (isHere && !isOut && !active.closest('[inert]')) return;
      if (isHere) active.blur();
      keyboard(false);
    });
    return () => window.clearTimeout(timer);
  }, [hasKeyboard, isOut, cards, keyboard]);
}

/** The list folds again a while after everybody left it. */
function useFolding(
  { isListing, isInside, hasKeyboard }: Desk['state'],
  list: (isListing: boolean) => void,
): void {
  const isLeft = isListing && !isInside && !hasKeyboard;
  useEffect(() => {
    if (!isLeft) return;
    const timer = window.setTimeout(() => list(false), LIST_MS);
    return () => window.clearTimeout(timer);
  }, [isLeft, list]);
}
