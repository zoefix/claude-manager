import { Check, CheckCheck, CircleAlert, Clock, ImageIcon } from 'lucide-react';
import { useCallback, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_XS } from '@/features/claudeChat/kit/icons';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useHost } from '@/ipc/DaemonProvider';
import type { TeamImage } from '@/ipc/types';
import { plainPost } from '../board/digest';
import { PeerCard } from '../board/PeerCard';
import { answerCame, peerWords } from '../task/frames';
import type { Delivery, LiveOwn } from './liveModel';
import styles from './MessageRow.module.css';

const FOLD_CHARS = 900;
const FOLD_LINES = 12;

type Message = Extract<LiveOwn, { kind: 'message' }>;

function Images({ images }: { images: readonly TeamImage[] }) {
  const { t } = useTranslation();
  if (images.length === 0) return null;
  return (
    <ul
      className={styles.images}
      aria-label={t('crewLive.message.images', { count: images.length })}
    >
      {images.map((image, index) => {
        const size =
          image.width !== undefined && image.height !== undefined
            ? t('crewLive.message.imageSize', { width: image.width, height: image.height })
            : null;
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: a message's images never change.
          <li key={index} className={styles.image}>
            {image.thumbnail ? (
              <img
                src={image.thumbnail}
                alt={size ? `${t('crewLive.message.image')} ${size}` : t('crewLive.message.image')}
                width={image.width}
                height={image.height}
              />
            ) : (
              <span className={styles.chip}>
                <ImageIcon {...ICON_XS} />
                {t('crewLive.message.image')}
                {size && <span className={styles.size}>{size}</span>}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * How far a message from the person got, in one quiet line under it. A message still waiting
 * with a reason is one the member finished before reading: it goes with the next reply.
 */
function DeliveryLine({ delivery, helper }: { delivery: Delivery; helper: string }) {
  const { t } = useTranslation();
  const { state, reason } = delivery;
  const isHeld = state === 'queued' && reason !== null;
  const icon =
    state === 'pending' ? (
      <DotsSpinner isSmall />
    ) : state === 'queued' ? (
      <Clock {...ICON_XS} />
    ) : state === 'sent' ? (
      <Check {...ICON_XS} />
    ) : state === 'delivered' ? (
      <CheckCheck {...ICON_XS} />
    ) : (
      <CircleAlert {...ICON_XS} />
    );
  return (
    <p
      className={styles.delivery}
      data-state={state}
      role={state === 'failed' ? 'alert' : undefined}
    >
      {icon}
      <span>
        {state === 'failed' && reason
          ? t('crewLive.delivery.failedBecause', { reason })
          : isHeld
            ? t('crewLive.delivery.held', { helper })
            : t(`crewLive.delivery.${state}`)}
      </span>
    </p>
  );
}

/** Who wrote: the person, 駕駛員, or Claude Manager. */
function Speaker({ from }: { from: Message['from'] }) {
  const { t } = useTranslation();
  return (
    <p className={styles.speaker}>
      <span>
        {from === 'user'
          ? t('crewLive.message.you')
          : from === 'leader'
            ? t('crew.lead.name')
            : 'Claude Manager'}
      </span>
    </p>
  );
}

/**
 * A message to the member: what 駕駛員 and the person wrote, on the right; a teammate's words from
 * the board (`helper`, a member speaking), on the member's own side as a card that says whose
 * they are, never as the person's. A long one opens on request.
 */
export function MessageRow({
  id,
  message,
  name,
  project,
}: {
  id: string;
  message: Message;
  name: string;
  project: string;
}) {
  const { t } = useTranslation();
  const text = useId();
  const [isWhole, setIsWhole] = useState(false);
  const host = useHost();
  const openWebLink = useOpenWebLink();
  const openLink = useCallback((url: string) => openWebLink(url), [openWebLink]);
  const copy = useCallback((code: string) => void host.copyText(code), [host]);
  const words = message.text.trim();
  if (message.from === 'helper') {
    const digest = peerWords(message.text) ?? {
      posts: [plainPost(words)],
      isAnswerCame: false,
      more: 0,
    };
    return <PeerCard id={id} project={project} digest={digest} />;
  }
  // How earlier versions woke it: 駕駛員's words as an agent's transcript keeps them.
  const woken = message.from === 'leader' ? answerCame(message.text) : null;
  if (woken) return <PeerCard id={id} project={project} digest={woken} />;
  const isLong = words.length > FOLD_CHARS || words.split('\n').length > FOLD_LINES;
  return (
    <div className={styles.message} data-from={message.from} data-item-id={id}>
      <Speaker from={message.from} />
      <Images images={message.images} />
      {words && (
        <div id={text} className={styles.bubble} data-folded={(isLong && !isWhole) || undefined}>
          {message.from === 'leader' ? (
            <Markdown text={words} onLink={openLink} onCopy={copy} />
          ) : (
            message.text
          )}
        </div>
      )}
      {isLong && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isWhole}
          aria-controls={text}
          onClick={() => setIsWhole((whole) => !whole)}
        >
          {isWhole ? t('crewLive.message.less') : t('crewLive.message.more')}
        </button>
      )}
      {message.delivery && <DeliveryLine delivery={message.delivery} helper={name} />}
    </div>
  );
}
