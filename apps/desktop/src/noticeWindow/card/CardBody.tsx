import { ChevronLeft, ChevronRight, Clock } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { plainParagraphs } from '@/lib/plainText';
import { type Card, isOver } from '../model/desk';
import { isGiven, pageOf, questionsOf } from '../model/entry';
import { isCut } from '../model/presses';
import type { DeskActs } from '../useDesk';
import { readAs } from '../words/asked';
import { MOST_TEXT, reminderLine, sayOf } from '../words/say';
import type { Speech } from '../words/words';
import styles from './CardBody.module.css';
import { Ending } from './Ending';
import { Options } from './Options';
import { isShort } from './short';
import { contentOf, Well } from './Well';

export interface CardBodyProps {
  card: Card;
  isConnected: boolean;
  acts: DeskActs;
  speech: Speech;
  onWhole: (isWhole: boolean) => void;
}

/** What a card says, in the same order for every kind: a title, words, and what it is about. */
export function CardBody({ card, isConnected, acts, speech, onWhole }: CardBodyProps) {
  const { notice } = card;
  const { body } = notice;
  if (questionsOf(notice).length > 0) {
    return <Asked card={card} isConnected={isConnected} acts={acts} speech={speech} />;
  }
  const { title, lines } = sayOf(notice, speech);
  const content = contentOf(notice);
  const reminder = reminderLine(notice.reminder, speech);
  const isEnding = notice.group === 'finished';
  return (
    <>
      <div className={styles.said}>
        {title !== '' && <Title text={title} />}
        {reminder && <Reminder>{reminder}</Reminder>}
        {lines.map((line, index) =>
          isEnding ? (
            <Ending key={line} text={line} />
          ) : (
            <p
              key={line}
              className={styles.text}
              data-short={isShort(line) || undefined}
              data-strong={(body.kind === 'subSession' && index === 0) || undefined}
            >
              {line}
            </p>
          ),
        )}
      </div>
      {content && (
        <Well content={content} isCut={isCut(notice)} isRoomy={notice.canAllow} onWhole={onWhole} />
      )}
    </>
  );
}

function Title({ text }: { text: string }) {
  return (
    <h2 className={styles.title} data-short={isShort(text) || undefined}>
      {text}
    </h2>
  );
}

function Reminder({ children }: { children: string }) {
  return (
    <p className={styles.reminder}>
      <Clock size={12} strokeWidth={2.4} aria-hidden="true" />
      {children}
    </p>
  );
}

/** Questions, one at a time. */
function Asked({ card, isConnected, acts, speech }: Omit<CardBodyProps, 'onWhole'>) {
  const { id, notice, entry } = card;
  const { phase } = entry;
  const questions = questionsOf(notice);
  const question = questions[entry.page];
  if (!question) return null;
  const read = readAs(notice, speech.t);
  const reminder = reminderLine(notice.reminder, speech);
  const isDecided = ['counting', 'sending', 'sent'].includes(phase.kind);
  const isOut = phase.kind === 'sending' || phase.kind === 'sent';
  return (
    <div key={entry.page} className={styles.asked}>
      <div className={styles.titleRow}>
        <Title text={plainParagraphs(read(question.text), MOST_TEXT)} />
        {questions.length > 1 && <Steps card={card} isStill={isDecided} acts={acts} />}
      </div>
      {reminder && <Reminder>{reminder}</Reminder>}
      {question.options.length > 0 && !isOver(card) && notice.answer && (
        <Options
          question={question}
          read={read}
          picked={pageOf(entry).picked}
          isDecided={isDecided}
          isDisabled={!isConnected || isOut}
          onPick={(label) => acts.pick(id, label)}
        />
      )}
    </div>
  );
}

function Steps({ card, isStill, acts }: { card: Card; isStill: boolean; acts: DeskActs }) {
  const { t } = useTranslation();
  const { id, entry } = card;
  const { page, pages } = entry;
  const total = pages.length;
  return (
    <span className={styles.steps}>
      {page > 0 && !isStill && (
        <button
          type="button"
          className={styles.step}
          aria-label={t('notices.action.back')}
          onClick={() => acts.turn(id, -1)}
        >
          <ChevronLeft size={12} strokeWidth={2.6} aria-hidden="true" />
        </button>
      )}
      <span className={styles.count}>
        <span aria-hidden="true">{t('notices.step', { current: page + 1, total })}</span>
        <span className="visually-hidden">
          {t('notices.stepLabel', { current: page + 1, total })}
        </span>
      </span>
      {page < total - 1 && isGiven(pageOf(entry)) && !isStill && (
        <button
          type="button"
          className={styles.step}
          aria-label={t('notices.action.next')}
          onClick={() => acts.turn(id, 1)}
        >
          <ChevronRight size={12} strokeWidth={2.6} aria-hidden="true" />
        </button>
      )}
    </span>
  );
}
