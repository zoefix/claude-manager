import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { PendingImage } from '@/features/claudeChat/composerFiles';
import { readDraft, restoreDraft, takeDraft } from '@/features/claudeChat/draft/draftStore';
import { releaseImage } from '@/features/claudeChat/kit/imageBlobs';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { CrewGoal } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { putGoal } from '../crewMutations';
import { toBase64, utf8Length } from '../task/steerImages';
import { useRefusal } from '../useRefusal';
import { forgetSaid, noteSaid } from './outbox';

/** The most one message may say, in UTF-8 bytes (`MAX_GOAL_TEXT_BYTES`). */
export const MAX_GOAL_BYTES = 64 * 1024;

/** Hands `owner`'s next message its pictures, one at a time (one frame holds one); their ids. */
async function addPictures(
  client: DaemonClient,
  owner: string,
  images: readonly PendingImage[],
): Promise<{ images?: string[] }> {
  const ids: string[] = [];
  for (const image of images) {
    const data = await toBase64(image.file);
    ids.push((await client.call('crew.addImage', { job: owner, data })).id);
  }
  return ids.length > 0 ? { images: ids } : {};
}

/**
 * Starts a goal of `project` with what the box `draftKey` holds, from the local branch it is
 * given (`base`), or from the folder's when that is null.
 */
export function useStartGoal(project: string, draftKey: string) {
  const client = useDaemon();
  const queryClient = useQueryClient();
  return useMutation<CrewGoal, Error, string | null>({
    mutationFn: async (base) => {
      const { text, images } = readDraft(draftKey);
      const pictures = await addPictures(client, project, images);
      const from = base ? { base } : {};
      return client.call('crew.startGoal', { project, text: text.trim(), ...pictures, ...from });
    },
    onSuccess: (goal) => putGoal(queryClient, goal),
  });
}

/**
 * Sends the box's words and pictures to a goal's 駕駛員 at once (`crew.sendGoal`), whether its
 * conversation runs or not. They leave the box as they go and show in the conversation; refused,
 * they come back. Sent again as they were, they go under the same key: what did arrive is not
 * said twice.
 */
export function useSendGoal(goal: CrewGoal | null, draftKey: string) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const unsure = useRef<{ said: string; key: string } | null>(null);
  // One after another: pictures on their way must not let later words past.
  const before = useRef<Promise<void>>(Promise.resolve());
  return (): Promise<void> => {
    if (!goal) return Promise.resolve();
    const draft = takeDraft(draftKey);
    const text = draft.text.trim();
    const { images } = draft;
    if (text === '' && images.length === 0) return Promise.resolve();
    if (utf8Length(text) > MAX_GOAL_BYTES) {
      restoreDraft(draftKey, draft);
      showToast({ title: t('crew.box.tooLong'), tone: 'warn' });
      return Promise.resolve();
    }
    const said = [text, ...images.map((image) => image.id)].join('\n');
    const key = unsure.current?.said === said ? unsure.current.key : crypto.randomUUID();
    noteSaid(goal.id, { key, text, photos: images.length, at: Date.now() });
    const send = async () => {
      try {
        const pictures = await addPictures(client, goal.id, images);
        putGoal(
          queryClient,
          await client.call('crew.sendGoal', { goal: goal.id, key, text, ...pictures }),
        );
        unsure.current = null;
        for (const image of images) releaseImage(image.preview);
        announce(t('crew.composer.sent', { name: goal.lead?.name ?? t('crew.lead.name') }));
      } catch (error) {
        unsure.current = { said, key };
        forgetSaid(goal.id, [key]);
        restoreDraft(draftKey, draft);
        refuse(error);
      }
    };
    before.current = before.current.then(send);
    return before.current;
  };
}
