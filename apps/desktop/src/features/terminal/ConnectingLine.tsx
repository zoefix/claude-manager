import { type RefObject, useEffect } from 'react';
import { Spinner } from '@/ui/Spinner';
import { isBrowsingConversations } from './listFocus';
import styles from './TabContent.module.css';

/**
 * What a tab waits for while it covers its terminal. One without a terminal gives `rest`: the
 * keyboard stays on this line until the chat takes it, and the next Tab goes on from here.
 */
export function ConnectingLine({
  words,
  rest,
}: {
  words: string;
  rest?: RefObject<HTMLDivElement | null>;
}) {
  // It may come in the place of another, which had the keyboard.
  useEffect(() => {
    if (document.activeElement !== document.body || isBrowsingConversations()) return;
    rest?.current?.focus({ preventScroll: true });
  }, [rest]);
  return (
    <div ref={rest} tabIndex={rest ? -1 : undefined} className={styles.connecting} role="status">
      <Spinner />
      <span>{words}</span>
    </div>
  );
}
