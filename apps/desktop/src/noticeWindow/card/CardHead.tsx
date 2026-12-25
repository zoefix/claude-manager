import { ArrowUpRight, PencilLine, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatRelativeTime } from '@/lib/format';
import { quotableLine } from '@/lib/plainText';
import { type Card, isWaiting } from '../model/desk';
import { hasWords } from '../model/entry';
import type { DeskActs } from '../useDesk';
import { type Line, lineOf } from '../words/line';
import { MOST_PLACE, nameOf, namePartsOf, placeOf, spokenNameOf, toneOf } from '../words/who';
import type { Speech } from '../words/words';
import styles from './CardHead.module.css';
import { SourceMark } from './SourceMark';
import { standingOf } from './standing';
import type { GuardProps } from './useGuard';

export interface CardHeadProps {
  card: Card;
  isOpen: boolean;
  /** Nothing on the card has to be pressed, so all of it leads there. */
  isAllOfIt: boolean;
  guard: GuardProps;
  acts: DeskActs;
  speech: Speech;
}

/**
 * Whose card it is, always in the same place: folded it is the whole card and opens it, open it
 * leads to where it came from in the app.
 */
export function CardHead({ card, isOpen, isAllOfIt, guard, acts, speech }: CardHeadProps) {
  const { t } = useTranslation();
  const { id, notice, entry } = card;
  const { own, which } = namePartsOf(notice);
  const place = placeOf(notice.source);
  const standing = standingOf(card, t);
  const line = standing === null ? lineOf(notice, speech) : { words: standing, back: '' };
  const what = line.words + line.back;
  const when = formatRelativeTime(notice.at, speech.now, speech.locale, t, 'narrow');
  const isDraft = !isOpen && hasWords(entry);
  const isDone = entry.phase.kind === 'sent';
  const isPutOff = isWaiting(card);
  const leads = place
    ? t('notices.openPlace', { place: quotableLine(place, MOST_PLACE) })
    : t('notices.openApp');
  return (
    <header {...guard} className={styles.head} data-open={isOpen || undefined}>
      <button
        type="button"
        className={styles.who}
        data-all={isAllOfIt || undefined}
        data-stop={isOpen && !isAllOfIt ? undefined : ''}
        aria-label={isOpen ? leads : t('notices.card', { who: spokenNameOf(notice, t), what })}
        aria-expanded={isOpen ? undefined : false}
        onClick={() => (isOpen ? acts.go(id) : acts.expand(id))}
        onFocus={(event) => {
          // The keyboard moved here: that opens it, as pressing its line does.
          const isMoved = event.currentTarget.matches(':root[data-keyboard] :focus-visible');
          if (!isOpen && isMoved) acts.expand(id);
        }}
      >
        <SourceMark
          source={notice.source}
          name={nameOf(notice)}
          tone={toneOf(notice)}
          pictures={acts.pictures}
        />
        <span className={styles.from}>
          <span className={styles.name}>{own}</span>
          {which && <span className={styles.which}>{which}</span>}
          {notice.source.plugin && <span className={styles.kind}>{t('notices.plugin')}</span>}
          {isOpen ? place && <span className={styles.place}>{place}</span> : <About {...line} />}
          {isDraft && (
            <PencilLine
              size={12}
              strokeWidth={2.2}
              className={styles.draft}
              role="img"
              aria-label={t('notices.draft')}
            />
          )}
          <time className={styles.time} dateTime={notice.at}>
            {when}
          </time>
          {isOpen && (
            <ArrowUpRight size={13} strokeWidth={2.2} className={styles.leads} aria-hidden="true" />
          )}
        </span>
      </button>
      {isOpen && !isDone && (
        <button
          type="button"
          className={styles.away}
          data-cross={isPutOff ? undefined : ''}
          aria-label={isPutOff ? undefined : t('notices.dismiss')}
          disabled={entry.phase.kind === 'sending'}
          onClick={() => acts.putAway(id)}
        >
          {isPutOff ? t('notices.later') : <X size={12} strokeWidth={2.6} aria-hidden="true" />}
        </button>
      )}
    </header>
  );
}

/** What a folded card is about. */
function About({ words, back }: Line) {
  return (
    <>
      {words !== '' && <span className={styles.what}>{words}</span>}
      {back !== '' && <span className={styles.back}>{back}</span>}
    </>
  );
}
