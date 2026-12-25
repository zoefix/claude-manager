// A past conversation to read, with an agent whose past is read at any time (`provider.ts`): no
// bridge reads it, as Claude's is, but the daemon says what it holds of it, as it does for a tab
// that only shows one. Nothing is started for it, and nothing that comes later is watched.
import { toApiError } from '@/ipc/errors';
import type { ChatRef } from '@/ipc/types';
import type { ChatItem } from '../chatModel';
import {
  applyViewerInput,
  type ChatViewer,
  createViewer,
  type ViewerInput,
} from '../viewer/chatViewer';
import { type DaemonLink, readerOf } from '../viewer/daemonLink';
import { shownItems } from '../viewer/daemonStore';
import { pastBlockOf } from '../viewer/pastBlock';
import { isTalk } from '../viewer/viewerItems';
import { answerPreview, type PreviewAnswer, stopWith } from './historyStore';

/** Pages asked for at most, while what came has nothing said in it: as of one just taken up. */
const MAX_PAGES = 4;

const UNREAD: PreviewAnswer = { state: 'failed', items: [], isPartial: false };

/** The first the daemon says of it, for as long as somebody waits for the preview. */
function openingOf(link: DaemonLink, chat: ChatRef, requestId: string): Promise<ViewerInput> {
  let close = () => {};
  const opening = new Promise<ViewerInput>((resolve) => {
    const watch = link.calls.watch(
      { chat, place: 'preview' },
      {
        onOpened: (opened) => resolve({ kind: 'opened', opened }),
        onEvents: () => {},
        onEnd: ({ code }) => resolve({ kind: 'unopened', code }),
      },
    );
    close = () => watch.close();
    stopWith(requestId, () => resolve({ kind: 'unopened', code: 'cancelled' }));
  });
  return opening.finally(() => close());
}

async function pageBefore(link: DaemonLink, chat: ChatRef, cursor: string): Promise<ViewerInput> {
  try {
    return { kind: 'earlier', cursor, page: await link.calls.items({ chat, cursor }) };
  } catch (error) {
    return { kind: 'earlierFailed', cursor, code: toApiError(error).code };
  }
}

/**
 * The row as it is only looked at, beside the tab's own conversation: nothing in it goes on, and
 * nothing leads to where only the tab's own is found.
 */
function lookedAt(item: ChatItem, session: string): ChatItem {
  // The tab's own may be a copy of it, whose rows go by the same ids.
  const id = `${session}:${item.id}`;
  switch (item.kind) {
    case 'user': {
      const { pastImages } = item;
      const own = pastImages?.map((image) => ({ ...image, session }));
      return { ...item, id, ...(own ? { pastImages: own } : {}) };
    }
    case 'tool': {
      // A call like any other: work of its own opens from the tab's panel and the tab's record.
      const { isTask: _own, ...call } = item;
      return { ...call, id, state: call.state === 'running' ? 'stopped' : call.state };
    }
    case 'notice':
      // What a stopped turn had left running is in the panel, too.
      return { ...item, id, ...(item.code === 'turn_stopped' ? { detail: '' } : {}) };
    default:
      return { ...item, id };
  }
}

function previewOf(viewer: ChatViewer): PreviewAnswer {
  const { chat, entries, earlier, isCut, kept } = viewer;
  const isMissing = pastBlockOf(viewer) === 'missing';
  const items = shownItems(viewer);
  // Asides alone are nothing to read, while what was said in it lies further back.
  const isAway = earlier !== null && !entries.some(({ item }) => isTalk(item));
  if (items.length === 0 || isAway) return { ...UNREAD, ...(isMissing ? { isMissing } : {}) };
  return {
    state: 'ready',
    items: items.map((item) => lookedAt(item, chat.session)),
    isPartial: earlier !== null || isCut || kept?.isCut === true,
    ...(kept ? { keptUntil: kept.until } : {}),
    ...(isMissing ? { isMissing } : {}),
  };
}

/** Reads the preview `requestId` waits for: the latest of what was said in `session`. */
export async function readPastPreview(
  tabId: string,
  requestId: string,
  session: string,
): Promise<void> {
  const link = readerOf(tabId);
  if (!link) {
    answerPreview(requestId, UNREAD);
    return;
  }
  const chat = { instance: link.instance, session };
  let { viewer } = applyViewerInput(createViewer(chat), await openingOf(link, chat, requestId));
  for (let page = 0; page < MAX_PAGES && viewer.loadingEarlier !== null; page += 1) {
    ({ viewer } = applyViewerInput(viewer, await pageBefore(link, chat, viewer.loadingEarlier)));
  }
  answerPreview(requestId, previewOf(viewer));
}
