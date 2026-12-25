import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { ImageViewer } from '../kit/ImageViewer';
import { imageUrl, releaseImage } from '../kit/imageBlobs';
import { useAgentName } from '../tabProvider';
import { type SharedPictures, useSharedPictures } from './useSharedPictures';

interface Pictures extends SharedPictures {
  show: (picture: Blob) => void;
}

const PicturesContext = createContext<Pictures>({
  show: () => {},
  open: () => {},
  opening: null,
});

/** How the rows of a conversation show a picture large. */
export const usePictures = () => useContext(PicturesContext);

/**
 * Around the rows of a conversation: the picture looked at is shown from here. A row is drawn anew
 * as `tabId`'s agent reads one more, and would take a viewer of its own away with it.
 */
export function PictureStage({ tabId, children }: { tabId?: string; children: ReactNode }) {
  const { t } = useTranslation();
  const name = useAgentName(tabId);
  const [shown, setShown] = useState<{ url: string; isChanged: boolean } | null>(null);
  const show = useCallback(
    (picture: Blob, isChanged = false) => setShown({ url: imageUrl(picture), isChanged }),
    [],
  );
  const { open, opening } = useSharedPictures(show, name);
  const pictures = useMemo(() => ({ show, open, opening }), [show, open, opening]);
  useEffect(() => {
    if (shown) return () => releaseImage(shown.url);
  }, [shown]);
  return (
    <PicturesContext.Provider value={pictures}>
      {children}
      {shown && (
        <ImageViewer
          images={[shown.url]}
          captions={[shown.isChanged ? t('chat.picture.changed', { name }) : null]}
          index={0}
          onIndexChange={() => {}}
          onClose={() => setShown(null)}
        />
      )}
    </PicturesContext.Provider>
  );
}
