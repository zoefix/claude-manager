// The pictures of a conversation that is previewed, where its messages name whose they are
// (`PastImage.session`): each is drawn from the preview's own items, and goes with the preview.
import type { ChatItem, PastImage } from '../chatModel';
import { releaseImage } from '../kit/imageBlobs';
import { type SessionPreview, useHistoryStore } from './historyStore';

function picturesOf(item: ChatItem): readonly PastImage[] {
  return item.kind === 'user' ? (item.pastImages ?? []) : [];
}

function previewOf(tabId: string, session: string): SessionPreview | null {
  const preview = useHistoryStore.getState().tabs[tabId]?.preview;
  return preview?.session.id === session ? preview : null;
}

/** The message with its picture `id` drawn from `url`; the same one where that is not to be. */
function withPicture(item: ChatItem, id: string, url: string): ChatItem {
  const isWanted = (image: PastImage) => image.id === id && image.url === null;
  if (item.kind !== 'user' || !item.pastImages?.some(isWanted)) return item;
  const pastImages = item.pastImages.map((image) => (isWanted(image) ? { ...image, url } : image));
  return { ...item, pastImages };
}

export function isPreviewImageRead(tabId: string, session: string, id: string): boolean {
  const pictures = previewOf(tabId, session)?.items.flatMap(picturesOf) ?? [];
  return pictures.some((image) => image.id === id && image.url !== null);
}

/** Draws it from `url`, which is the preview's from then on; false where nothing waits for it. */
export function showPreviewImage(tabId: string, session: string, id: string, url: string): boolean {
  const preview = previewOf(tabId, session);
  if (!preview) return false;
  const items = preview.items.map((item) => withPicture(item, id, url));
  if (items.every((item, at) => item === preview.items[at])) return false;
  useHistoryStore
    .getState()
    .update(tabId, (history) => ({ ...history, preview: { ...preview, items } }));
  return true;
}

useHistoryStore.subscribe((state, before) => {
  if (state.tabs === before.tabs) return;
  for (const [tabId, { preview }] of Object.entries(before.tabs)) {
    if (!preview || state.tabs[tabId]?.preview?.requestId === preview.requestId) continue;
    for (const { url } of preview.items.flatMap(picturesOf)) if (url !== null) releaseImage(url);
  }
});
