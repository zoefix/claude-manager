// The pictures of what was said before in a conversation whose record only its own program reads
// (`provider.ts`, `readsImagesOnSight`): each is asked for once it is about to be seen, and one at
// a time, since every one is a walk through that record.
import type { PastImage } from '../chatModel';
import { imageExtension } from '../composerFiles';
import { isPreviewImageRead, showPreviewImage } from '../history/previewImages';
import { drawnImage } from '../kit/drawnImage';
import { imageUrl, releaseImage } from '../kit/imageBlobs';
import { noteShape } from '../transcript/imageShapes';
import { originalOf } from './daemonContent';
import { type DaemonLink, readerOf } from './daemonLink';
import { withView } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { oneAtATime } from './oneAtATime';
import { noteSentImage } from './viewState';

/** Waits before each try: a conversation that is being opened again answers nothing for a while. */
const TRIES_MS: readonly number[] = [0, 2_000, 10_000, 60_000];

const inTurn = oneAtATime<DaemonLink>();

const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** A picture as its message names it. */
type Sought = Pick<PastImage, 'id' | 'session'>;

/** What came of reading one: it is there, it cannot be had, or not before its account runs. */
export type ImageOutcome = 'read' | 'missing' | 'asleep';

function isShown(tabId: string, { id, session }: Sought): boolean {
  if (session !== undefined) return isPreviewImageRead(tabId, session, id);
  return daemonChatOf(tabId)?.view.sentImages[id] !== undefined;
}

/** Puts it in its place, drawn from `preview`; false where that is there no more. */
function show(tabId: string, { id, session }: Sought, file: Blob, preview: string): boolean {
  if (session !== undefined) return showPreviewImage(tabId, session, id, preview);
  const shown = { preview, file, ext: imageExtension(file.type) ?? 'png' };
  changeDaemonChat(tabId, (state) => withView(state, (view) => noteSentImage(view, id, shown)));
  return true;
}

/** One try; null when the conversation cannot answer just now. */
async function tryOnce(
  link: DaemonLink,
  sought: Sought,
  signal: AbortSignal,
): Promise<ImageOutcome | null> {
  const { tabId } = link;
  if (signal.aborted || isShown(tabId, sought)) return 'read';
  const file = await originalOf(link, sought.id, sought.session);
  if (typeof file === 'string') {
    if (file === 'missing') return 'missing';
    // Where nothing runs in the tab, a stopped account stays so until somebody starts it.
    return file === 'asleep' && link.isReader ? 'asleep' : null;
  }
  const preview = imageUrl(file);
  const image = await drawnImage(preview);
  // The tab let go meanwhile: nothing would release the preview later.
  if (!image || readerOf(tabId) !== link) {
    releaseImage(preview);
    return image ? null : 'missing';
  }
  // Of known proportions, it takes its room as it comes in, and not once more as it loads.
  noteShape(tabId, preview, image);
  if (!show(tabId, sought, file, preview)) releaseImage(preview);
  return 'read';
}

/**
 * Reads picture `sought` of a message for the tab's rows, until `signal` says that nobody looks at
 * it any more.
 */
export async function readPastImage(
  tabId: string,
  sought: Sought,
  signal: AbortSignal,
): Promise<ImageOutcome> {
  for (const wait of TRIES_MS) {
    if (wait > 0) await pause(wait);
    const link = readerOf(tabId);
    if (!link) return 'missing';
    const outcome = await inTurn(link, () => tryOnce(link, sought, signal));
    if (outcome !== null) return outcome;
  }
  return 'missing';
}
