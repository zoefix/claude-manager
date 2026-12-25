import { ImageOff } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './ChatImages.module.css';
import type { PastImage, SavedImages } from './chatModel';
import { useSavedImages } from './history/useSavedImages';
import { ImageViewer } from './kit/ImageViewer';
import { ICON_SM } from './kit/icons';
import { stillWhenUnseen } from './kit/stillWhenUnseen';
import { type ImageShape, noteShape, shapeOf } from './transcript/imageShapes';
import { PastImageSlot } from './transcript/PastImageSlot';

const NO_IMAGES: readonly string[] = [];

/**
 * A message's images, above its text: one at a fixed width in its own proportions, several as even
 * tiles. Pressing one opens it large; those of a saved session load here, and one whose proportions
 * its session says takes its room from the start.
 */
export function ChatImages({
  tabId,
  images = NO_IMAGES,
  past = images.map((url) => ({ id: url, url })),
  saved,
}: {
  tabId: string;
  images?: readonly string[];
  /** All of them in place of `images`, where some are still to be read: each reads itself. */
  past?: readonly PastImage[] | undefined;
  saved?: SavedImages | undefined;
}) {
  const { t } = useTranslation();
  const slots = useSavedImages(tabId, saved);
  const [openUrl, setOpenUrl] = useState<string | null>(null);
  const urls = [
    ...past.flatMap(({ url }) => url ?? []),
    ...slots.flatMap((slot) => (slot.state === 'ready' ? [slot.url] : [])),
  ];
  const openIndex = openUrl === null ? -1 : urls.indexOf(openUrl);
  const count = past.length + slots.length;

  if (count === 0) return null;
  const thumb = (url: string, shape?: ImageShape | null) => (
    <button
      key={url}
      type="button"
      className={styles.thumb}
      aria-label={t('chat.image.open')}
      onClick={() => setOpenUrl(url)}
    >
      <img
        src={url}
        alt=""
        draggable={false}
        {...(shapeOf(tabId, url) ?? shape)}
        onLoad={(event) => noteShape(tabId, url, event.currentTarget)}
      />
    </button>
  );
  return (
    <div className={styles.images} data-layout={count > 1 ? 'tiles' : 'single'}>
      {past.map(({ id, url, session }) =>
        url === null ? (
          <PastImageSlot key={id} tabId={tabId} id={id} session={session} />
        ) : (
          thumb(url)
        ),
      )}
      {slots.map((slot, index) => {
        const shape = saved?.sizes?.[index];
        if (slot.state === 'ready') return thumb(slot.url, shape);
        if (slot.state === 'failed') {
          return (
            <button key={slot.key} type="button" className={styles.failed} onClick={slot.retry}>
              <ImageOff {...ICON_SM} />
              {t('chat.image.unavailable')}
            </button>
          );
        }
        return (
          <span
            key={slot.key}
            ref={stillWhenUnseen}
            className={styles.loading}
            aria-hidden="true"
            {...(shape && {
              'data-sized': '',
              style: { aspectRatio: `${shape.width} / ${shape.height}` },
            })}
          />
        );
      })}
      {openIndex >= 0 && (
        <ImageViewer
          images={urls}
          index={openIndex}
          onIndexChange={(index) => setOpenUrl(urls[index] ?? null)}
          onClose={() => setOpenUrl(null)}
        />
      )}
    </div>
  );
}
