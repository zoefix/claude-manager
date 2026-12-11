import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { type NewsEntry, postLines } from '@/features/claudeChat/crew/newsLines';
import { newsSentences } from '@/features/claudeChat/crew/newsWords';
import { useFormat } from '@/lib/useFormat';
import { OriginalToggle } from '../ui/OriginalToggle';
import styles from './SystemWords.module.css';

/** A system post as read: its sentences in the person's language when known, else its own text. */
export function useSystemPost(text: string): { entry: NewsEntry; sentences: string[] } {
  const { t } = useTranslation();
  const format = useFormat();
  return useMemo(() => {
    const entry = postLines(text);
    const sentences = entry.said
      ? newsSentences(entry.said, t, (at: string) => format.clock(at))
      : [];
    return { entry, sentences };
  }, [text, t, format]);
}

/**
 * Claude Manager's own note on the board (written in English for the members) in the person's
 * language, the words that came with it as they came, a review's comments as a list, and 「原文」
 * for the English. What is not known here shows as it came.
 */
export function SystemWords({ text }: { text: string }) {
  const { t } = useTranslation();
  const { entry, sentences } = useSystemPost(text);
  const [isOriginal, setIsOriginal] = useState(false);
  const [first, ...more] = sentences;
  if (first === undefined) return <p className={styles.original}>{text}</p>;
  const labelled = entry.parts.flatMap((part) =>
    part.label === null ? [] : [{ label: part.label, text: part.text }],
  );
  const comments = entry.parts.filter((part) => part.label === null);
  return (
    <div className={styles.words}>
      {isOriginal ? (
        <p className={styles.original} lang="en">
          {text}
        </p>
      ) : (
        <>
          <p className={styles.said}>{first}</p>
          {more.map((sentence) => (
            <p key={sentence} className={styles.aside}>
              {sentence}
            </p>
          ))}
          {labelled.map((part) => (
            <div key={`${part.label}:${part.text}`} className={styles.part}>
              <span className={styles.label}>{t(`crew.news.label.${part.label}`)}</span>
              <p className={styles.quote}>{part.text}</p>
            </div>
          ))}
          {comments.length > 0 && (
            <ul className={styles.comments}>
              {comments.map((part) => (
                <li key={part.text}>{part.text}</li>
              ))}
            </ul>
          )}
        </>
      )}
      <span className={styles.toggle}>
        <OriginalToggle isOriginal={isOriginal} onChange={setIsOriginal} />
      </span>
    </div>
  );
}
