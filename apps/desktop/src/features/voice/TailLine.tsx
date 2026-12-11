import { useLayoutEffect, useRef, useState } from 'react';
import styles from './TailLine.module.css';

/** How much of a long text is laid out at all: the line only ever shows its end. */
const MAX_SHOWN_CHARS = 600;

/** Text on one line, whitespace and line breaks as single spaces. */
export function oneLine(text: string): string {
  const tail = text.length > MAX_SHOWN_CHARS ? text.slice(-MAX_SHOWN_CHARS) : text;
  return tail.replace(/\s+/g, ' ').trim();
}

/**
 * Words still coming in, on one line: the newest stay in view at the end, and what no longer
 * fits fades out at the start.
 */
export function TailLine({ text, className }: { text: string; className?: string }) {
  const line = useRef<HTMLSpanElement>(null);
  const words = useRef<HTMLSpanElement>(null);
  const [isCut, setIsCut] = useState(false);
  const shown = oneLine(text);

  // biome-ignore lint/correctness/useExhaustiveDependencies: measured again whenever the text changes.
  useLayoutEffect(() => {
    const outer = line.current;
    const inner = words.current;
    if (!outer || !inner) return;
    const measure = () => setIsCut(inner.offsetWidth > outer.clientWidth + 1);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(outer);
    return () => observer.disconnect();
  }, [shown]);

  return (
    <span
      ref={line}
      className={className ? `${styles.line} ${className}` : styles.line}
      data-cut={isCut || undefined}
    >
      <span ref={words} className={styles.words}>
        {shown}
      </span>
    </span>
  );
}
