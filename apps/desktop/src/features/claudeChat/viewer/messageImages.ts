// The pictures of a message on its way to the daemon. One that does not go keeps the message back,
// and the conversation says so: with an agent that itself would tell only its model of one it
// cannot read (`provider.ts`, `triesImages`), which of them it is, and why.
import { MAX_IMAGE_BYTES, type PendingImage } from '../composerFiles';
import { drawnImage } from '../kit/drawnImage';
import { triesImages } from '../provider';
import { tabProvider } from '../tabProvider';
import { addImage, type ImageProblem } from './daemonContent';
import { withNotice } from './daemonState';
import { changeDaemonChat } from './daemonStore';

/** What this window can tell of a picture by itself. */
async function problemOf({ file, preview }: PendingImage): Promise<ImageProblem | null> {
  if (file.size > MAX_IMAGE_BYTES) return 'size';
  return (await drawnImage(preview)) ? null : 'format';
}

/** Hands them over; the id of each, or null when one of them does not go. */
export async function addImages(
  tabId: string,
  images: readonly PendingImage[],
): Promise<string[] | null> {
  const isTried = triesImages(tabProvider(tabId));
  const refuse = (at: number, reason: ImageProblem) => {
    // Named as the daemon's own notice names them.
    const params = { image: String(at + 1), images: String(images.length), reason };
    const notice = { code: 'image_failed', detail: '', ...(isTried ? { params } : {}) } as const;
    changeDaemonChat(tabId, (state) => withNotice(state, notice));
    return null;
  };
  for (const [at, image] of isTried ? images.entries() : []) {
    const problem = await problemOf(image);
    if (problem) return refuse(at, problem);
  }
  const ids: string[] = [];
  for (const image of images) {
    const added = await addImage(tabId, image);
    if (added.id === null) return refuse(ids.length, added.problem);
    ids.push(added.id);
  }
  return ids;
}
