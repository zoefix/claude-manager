import { ChevronRight, Handshake } from 'lucide-react';
import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { writtenRule } from '@/features/crew/rules/ruleModel';
import { OriginalToggle } from '@/features/crew/ui/OriginalToggle';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import styles from './NewsRow.module.css';
import { newsBody } from './news';
import { type NewsLabel, type NewsLines, type NewsPart, newsLines } from './newsLines';
import { newsSentences } from './newsWords';

/** What programs and commands gave, in their own lines and type. */
const AS_CODE: ReadonlySet<NewsLabel> = new Set([
  'command',
  'lastLines',
  'step',
  'files',
  'scriptNew',
  'scriptSame',
  'scriptChanged',
  'scriptLines',
  'changes',
]);

/** A unified diff's line, by its first character. */
function diffKind(line: string): 'add' | 'del' | 'hunk' | undefined {
  if (line.startsWith('@@')) return 'hunk';
  if (line.startsWith('+')) return 'add';
  return line.startsWith('-') ? 'del' : undefined;
}

/**
 * What the program told 駕駛員 of its tasks: one quiet line, its words on request, in the person's
 * language where the program's words are known; as 駕駛員 read them on request too.
 */
export function NewsRow({
  id,
  text,
  isNew = false,
}: {
  id: string;
  text: string;
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  const [isOriginal, setIsOriginal] = useState(false);
  const lines = useMemo(() => newsLines(text), [text]);
  const known = lines?.entries.some((entry) => entry.said !== null) ? lines : null;
  return (
    <div className={styles.news} data-item-id={id} data-arrived={isNew || undefined}>
      <button
        type="button"
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen(!isOpen)}
      >
        <Handshake size={14} strokeWidth={1.8} aria-hidden="true" />
        {t('crew.lead.news')}
        <ChevronRight
          size={13}
          strokeWidth={2}
          className={styles.chevron}
          data-open={isOpen || undefined}
          aria-hidden="true"
        />
      </button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <div className={styles.body}>
            {known && (
              <div className={styles.tools}>
                <OriginalToggle isOriginal={isOriginal} onChange={setIsOriginal} />
              </div>
            )}
            {known && !isOriginal ? (
              <NewsWords lines={known} />
            ) : (
              <p className={styles.words} lang={known ? 'en' : undefined}>
                {newsBody(text)}
              </p>
            )}
          </div>
        </Collapse>
      </div>
    </div>
  );
}

function NewsWords({ lines }: { lines: NewsLines }) {
  const { t } = useTranslation();
  const format = useFormat();
  const clock = (at: string) => format.clock(at);
  return (
    <ul className={styles.entries}>
      {lines.entries.map((entry, index) => {
        const [first, ...more] = entry.said ? newsSentences(entry.said, t, clock) : [];
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: a message's news never change.
          <li key={index} className={styles.entry}>
            {first === undefined ? (
              <p className={styles.words}>{entry.original}</p>
            ) : (
              <>
                <p className={styles.said}>{first}</p>
                {more.map((sentence) => (
                  <p key={sentence} className={styles.aside}>
                    {sentence}
                  </p>
                ))}
                {entry.parts.map((part, at) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: as above.
                  <Part key={at} part={part} />
                ))}
              </>
            )}
          </li>
        );
      })}
      {lines.more > 0 && (
        <li className={styles.more}>{t('crew.news.more', { count: lines.more })}</li>
      )}
    </ul>
  );
}

/**
 * Words that came with the news, as they came: a member's, a program's, the person's. A script's
 * changes read as a diff; a rule as its kind in words, then its value.
 */
function Part({ part }: { part: NewsPart }) {
  const { t } = useTranslation();
  const isCode = part.label !== null && AS_CODE.has(part.label);
  const rule = part.label === 'rule' ? writtenRule(part.text) : null;
  return (
    <div className={styles.part}>
      {part.label && <span className={styles.label}>{t(`crew.news.label.${part.label}`)}</span>}
      {rule ? (
        <p className={styles.code}>
          <span className={styles.ruleKind}>{t(`crew.rules.kinds.${rule.kind}`)}</span>
          {rule.value}
        </p>
      ) : part.label === 'changes' ? (
        <p className={styles.code}>
          {part.text.split('\n').map((line, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: lines of one fixed diff.
            <span key={at} className={styles.diffLine} data-kind={diffKind(line)}>
              {line}
            </span>
          ))}
        </p>
      ) : (
        <p className={isCode ? styles.code : styles.quote}>{part.text}</p>
      )}
    </div>
  );
}
