import {
  type CSSProperties,
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { announce } from '@/ui/LiveRegion';
import type { Card } from '../model/desk';
import type { Slot } from '../model/pile';
import { pressesOf } from '../model/presses';
import { ARRIVE_MS, MOVE_MS, useGlide, useLingering } from '../stack/motion';
import type { DeskActs } from '../useDesk';
import { spokenLineOf } from '../words/line';
import { hueOf, nameOf } from '../words/who';
import type { Speech } from '../words/words';
import { CardBody } from './CardBody';
import { CardFoot } from './CardFoot';
import { CardHead } from './CardHead';
import styles from './NoticeCard.module.css';
import { SourceMark } from './SourceMark';
import { standingOf, toldWords } from './standing';
import { useFocusKept } from './useFocusKept';
import { useGuard } from './useGuard';
import { contentOf } from './Well';

/** All of the window that decides what may be pressed. */
export interface Standing {
  isShown: boolean;
  arrivals: number;
  isConnected: boolean;
  isOperated: boolean;
}

export interface NoticeCardProps {
  card: Card;
  slot: Slot;
  /** Its place in the pile, the corner's first. */
  index: number;
  standing: Standing;
  /** The pile is being put in order: the card glides to its place. */
  glides: boolean;
  /** It was only out of sight, among those that don't fit. */
  isFromPile: boolean;
  /** On its way out: there to be seen, not to be used. */
  isLeaving: boolean;
  speech: Speech;
  acts: DeskActs;
  /** How high the open card is with all of it in sight. */
  onHeight: (id: string, height: number) => void;
}

/**
 * One notice, on one line or in full. Every kind keeps the same parts in the same places: who and
 * where, what it says, and one row to answer in, so the eye finds the answer each time.
 */
export const NoticeCard = memo(function NoticeCard(props: NoticeCardProps) {
  const { card, slot, index, standing, glides, isLeaving, speech, acts, onHeight } = props;
  const { id, notice, entry, why } = card;
  const { phase } = entry;
  const isOpen = slot.isOpen && phase.kind !== 'told';

  const place = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const answer = useRef<HTMLDivElement>(null);
  const [isFromPile] = useState(props.isFromPile);
  const hasArrived = useArrived(standing.isShown);
  const hasBody = useLingering(isOpen, MOVE_MS);
  // One that only just came is the height it needs from the start.
  useGlide(place, slot, glides && hasArrived);

  const [isWellWhole, setWellWhole] = useState(false);
  const isWhole = !slot.isTight && (contentOf(notice) === null || isWellWhole);
  const presses = pressesOf(notice, { isOperated: standing.isOperated, isWhole });
  const hasFoot = presses.field !== null || presses.presses.length > 0;

  // Whatever puts something else under the pointer: where the card stands, and what it asks.
  const { y, height } = slot;
  const asked = useMemo(() => JSON.stringify([notice.body, notice.answer]), [notice]);
  const stamp = [standing.arrivals, y, height, isOpen, entry.page, asked].join('|');
  const guard = useGuard(standing.isShown ? stamp : null, glides ? MOVE_MS : 0);
  // The buttons change as an answer goes its way. The options stay what they were, so whoever
  // picked the wrong one can pick another at once.
  const buttons = useGuard([phase.kind, why, presses.presses].join('|'));
  useFocusKept(inner, entry);

  // After every render: typing, a line that comes or goes, another question. By its parts, never
  // by the height it has, which may be too little for it or still on its way to another.
  useLayoutEffect(() => {
    if (!isOpen || isLeaving) return;
    const measure = () => {
      if (!scroller.current || !body.current || !answer.current) return;
      const { offsetTop } = scroller.current;
      onHeight(id, offsetTop + body.current.offsetHeight + answer.current.offsetHeight);
    };
    measure();
    const observer = new ResizeObserver(measure);
    for (const part of [body.current, answer.current]) if (part) observer.observe(part);
    return () => observer.disconnect();
  });

  useSaid(card, isLeaving);

  return (
    <div
      ref={place}
      className={styles.place}
      style={{ '--y': `${y}px`, height, '--index': Math.min(index, 8) } as CSSProperties}
      data-card={index}
      data-leaving={isLeaving || undefined}
      inert={isLeaving}
    >
      <article
        {...guard}
        className={styles.card}
        aria-label={spokenLineOf(notice, speech)}
        style={{ '--notice-hue': hueOf(notice.source) } as CSSProperties}
        data-open={isOpen || undefined}
        data-fresh={hasArrived ? undefined : isFromPile ? 'pile' : 'corner'}
      >
        {phase.kind === 'told' ? (
          <Told card={card} acts={acts} />
        ) : (
          <div
            ref={inner}
            className={styles.inner}
            data-tight={slot.isTight || undefined}
            style={slot.isTight ? { height } : undefined}
          >
            <CardHead
              card={card}
              isOpen={isOpen}
              isAllOfIt={isOpen && !hasFoot}
              guard={buttons}
              acts={acts}
              speech={speech}
            />
            {hasBody && (
              <div className={styles.rest} data-folding={!isOpen || undefined} inert={!isOpen}>
                <div ref={scroller} className={styles.scroller}>
                  <div ref={body} className={styles.body}>
                    <CardBody
                      card={card}
                      isConnected={standing.isConnected}
                      acts={acts}
                      speech={speech}
                      onWhole={setWellWhole}
                    />
                  </div>
                </div>
                <div ref={answer} className={styles.answer}>
                  <CardFoot
                    card={card}
                    presses={presses}
                    isConnected={standing.isConnected}
                    guard={buttons}
                    acts={acts}
                  />
                </div>
              </div>
            )}
          </div>
        )}
      </article>
    </div>
  );
});

/** Where a card put off waits now, the first time anyone does it. */
function Told({ card: { notice }, acts }: { card: Card; acts: DeskActs }) {
  const { t } = useTranslation();
  const [where, page] = toldWords(notice, t);
  return (
    <div className={styles.told}>
      <SourceMark
        source={notice.source}
        name={nameOf(notice)}
        tone="quiet"
        pictures={acts.pictures}
      />
      <span className={styles.toldWhere}>{where}</span>
      {page && <span className={styles.toldPage}>{page}</span>}
    </div>
  );
}

/** False until it came in, which starts only once the window is on screen. */
function useArrived(isShown: boolean): boolean {
  const [hasArrived, setArrived] = useState(false);
  useEffect(() => {
    if (!isShown || hasArrived) return;
    const timer = window.setTimeout(() => setArrived(true), ARRIVE_MS);
    return () => window.clearTimeout(timer);
  }, [isShown, hasArrived]);
  return hasArrived;
}

/** Says aloud what became of an answer: the card shows it without the focus ever moving. */
function useSaid(card: Card, isLeaving: boolean): void {
  const { t } = useTranslation();
  const said = standingOf(card, t);
  const last = useRef(said);
  useEffect(() => {
    if (said === last.current) return;
    last.current = said;
    if (said !== null && !isLeaving) announce(said);
  }, [said, isLeaving]);
}
