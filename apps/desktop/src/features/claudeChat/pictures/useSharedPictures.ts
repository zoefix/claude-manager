import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { ApiError, InstanceId } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { sniffImageType } from '../composerFiles';

/** A picture of an account's, by its path in Linux. */
export interface SharedPicture {
  account: InstanceId;
  path: string;
  /** How large it was as Claude read it. */
  bytes: number | null;
}

export interface SharedPictures {
  open: (picture: SharedPicture) => void;
  /** The one being read. */
  opening: SharedPicture | null;
}

const TOLD = ['tooLarge', 'notPicture', 'unreadable'] as const;
const isTold = (reason: unknown): reason is (typeof TOLD)[number] =>
  TOLD.some((told) => told === reason);

/**
 * Pictures read from the shared folder they are in when asked for, the last one asked for only.
 * What keeps one from opening is told here; `agent` is the one that can put it where it opens.
 */
export function useSharedPictures(
  onRead: (picture: Blob, isChanged: boolean) => void,
  agent: string,
): SharedPictures {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const { data: accounts } = useInstances();
  const [opening, setOpening] = useState<SharedPicture | null>(null);
  const asked = useRef<SharedPicture | null>(null);
  useEffect(
    () => () => {
      asked.current = null;
    },
    [],
  );

  const refuse = ({ account, path }: SharedPicture, error: ApiError) => {
    const name = accounts?.find((view) => view.instance.id === account)?.instance.name ?? '';
    const reason = error.params?.reason;
    if (error.code === 'folder_not_shared') {
      showToast({
        title: t('chat.picture.notSharedTitle'),
        description: t('chat.picture.notShared', { name, agent }),
        tone: 'error',
      });
    } else if (error.code === 'not_found') {
      showToast({
        title: t('chat.links.notFoundTitle'),
        description: t('chat.links.notFound', { path }),
        tone: 'error',
      });
    } else if (isTold(reason)) {
      showToast({ title: t(`chat.picture.${reason}`), tone: 'error' });
    } else {
      showError(error, { instanceId: account });
    }
  };

  const read = async (picture: SharedPicture) => {
    const isWanted = () => asked.current === picture;
    asked.current = picture;
    setOpening(picture);
    try {
      const file = await host.readSharedImage(picture.account, picture.path);
      const head = new Uint8Array(await file.slice(0, 12).arrayBuffer());
      const isChanged = picture.bytes !== null && picture.bytes !== file.size;
      if (isWanted()) onRead(file.slice(0, file.size, sniffImageType(head) ?? ''), isChanged);
    } catch (error) {
      if (isWanted()) refuse(picture, toApiError(error));
    } finally {
      if (isWanted()) {
        asked.current = null;
        setOpening(null);
      }
    }
  };
  const latest = useRef(read);
  latest.current = read;
  const open = useCallback((picture: SharedPicture) => void latest.current(picture), []);

  return { open, opening };
}
