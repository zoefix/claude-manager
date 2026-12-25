import { ImageIcon, ImageOff } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import styles from '../ChatImages.module.css';
import { ICON_SM } from '../kit/icons';
import { watchNear } from '../kit/nearView';
import { stillWhenUnseen } from '../kit/stillWhenUnseen';
import { type ImageOutcome, readPastImage } from '../viewer/pastImages';

/** Whether the tab's account runs, and its sandbox, where the record is, can be read. */
function useIsAccountUp(tabId: string): boolean {
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  return useInstanceBySlot(slot ?? -1)?.status.state.kind === 'running';
}

/**
 * The room of a picture that is still in the conversation's record. Read, it takes this place; one
 * that cannot be read says so, and pressing it tries again. One that waits for its account to run
 * says that instead, and is read by itself once it does.
 */
export function PastImageSlot({
  tabId,
  id,
  session,
}: {
  tabId: string;
  id: string;
  /** The conversation it is in, where that is not the tab's own. */
  session?: string | undefined;
}) {
  const { t } = useTranslation();
  const [miss, setMiss] = useState<Exclude<ImageOutcome, 'read'> | null>(null);
  const place = useRef<HTMLSpanElement>(null);
  const isUp = useIsAccountUp(tabId);
  const [wasUp, setWasUp] = useState(isUp);
  if (isUp !== wasUp) {
    setWasUp(isUp);
    if (isUp) setMiss(null);
  }

  useEffect(() => {
    const element = place.current;
    if (miss !== null || !element) return;
    // Ends the reading that is under way once the picture is out of sight; back, it begins anew.
    let looking: AbortController | null = null;
    const look = (isNear: boolean) => {
      if (isNear === (looking !== null)) return;
      looking?.abort();
      looking = isNear ? new AbortController() : null;
      if (!looking) return;
      const { signal } = looking;
      void readPastImage(tabId, { id, session }, signal).then((outcome) => {
        if (outcome !== 'read' && !signal.aborted) setMiss(outcome);
      });
    };
    const settle = stillWhenUnseen(element);
    const stop = watchNear(element, look);
    return () => {
      stop();
      look(false);
      settle?.();
    };
  }, [tabId, id, session, miss]);

  // An account that started while the answer was on its way leaves the button: it runs already.
  if (miss === 'asleep' && !isUp) {
    return (
      <span className={styles.asleep}>
        <ImageIcon {...ICON_SM} />
        {t('chat.image.asleep')}
      </span>
    );
  }
  if (miss !== null) {
    return (
      <button type="button" className={styles.failed} onClick={() => setMiss(null)}>
        <ImageOff {...ICON_SM} />
        {t('chat.image.unavailable')}
      </button>
    );
  }
  return <span ref={place} className={styles.loading} aria-hidden="true" />;
}
