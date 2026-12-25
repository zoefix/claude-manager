// What is on its way into a tab's message box. A file is read before it is added: one dropped on
// the window by the app, by its path; one the web view handed over (a paste, the picker) at once,
// since a pasted file is read from disk only when asked, which may fail later. Reading a path is
// also what tells a folder. The pictures of a message gone back to are read out of the old
// conversation. Each tab's reads are added one after another, so they keep their order, and a
// message waits for them: it does not go without one of them.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { HostBridge } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import type { SavedImages } from '../chatModel';
import { byteLimit, type NamedFile, sniffImageType } from '../composerFiles';
import { savedImage } from '../history/useSavedImages';
import type { DropAttachment, DropRefusal } from './fileDrop';

export interface Refused {
  name: string;
  reason: DropRefusal;
}

export interface ReadFiles {
  /** In the order they came; a photo read by its path has its type. */
  files: readonly NamedFile[];
  /** The shared folders among what was dropped, in order: each to be typed after an `@`. */
  mentions: readonly string[];
  refused: readonly Refused[];
}

type Read = NamedFile | { mention: string } | Refused;

function refusalOf(error: unknown, isUnsafeName: boolean): DropRefusal {
  const { code, params } = toApiError(error);
  const reason = code === 'invalid_request' ? params?.reason : undefined;
  // A folder in a shared folder could have been mentioned but for its name.
  if (reason === 'folder') return isUnsafeName ? 'unsafeName' : 'folder';
  if (reason === 'link') return 'link';
  return reason === 'tooLarge' ? 'tooLarge' : 'unreadable';
}

/** A file the web view handed over, its bytes now in memory. A folder pasted as one fails here. */
async function inMemory({ name, file }: NamedFile): Promise<NamedFile | Refused> {
  // One too large is refused as it is added, unread.
  if (file.size > byteLimit(file)) return { name, file };
  try {
    return { name, file: new Blob([await file.arrayBuffer()], { type: file.type }) };
  } catch {
    return { name, reason: 'unreadable' };
  }
}

async function readOne(
  host: Pick<HostBridge, 'readDroppedFile'>,
  item: DropAttachment,
): Promise<Read> {
  if ('file' in item) return inMemory(item);
  const { name, path, mention, isUnsafeName } = item;
  try {
    const bytes = await host.readDroppedFile(path);
    const type = sniffImageType(new Uint8Array(await bytes.slice(0, 12).arrayBuffer()));
    return { name, file: type ? new Blob([bytes], { type }) : bytes };
  } catch (error) {
    const reason = refusalOf(error, isUnsafeName);
    // A shared folder can't be copied into the message: the words point to it where it is.
    if (reason === 'folder' && mention !== null) return { mention };
    return { name, reason };
  }
}

async function gather(reads: readonly Promise<Read>[]): Promise<ReadFiles> {
  const read = await Promise.all(reads);
  return {
    files: read.filter((each): each is NamedFile => 'file' in each),
    mentions: read.flatMap((each) => ('mention' in each ? [each.mention] : [])),
    refused: read.filter((each): each is Refused => 'reason' in each),
  };
}

/** A drop's attachments, all read at once: the app reads only the latest drop's paths. */
export function readDrop(
  host: Pick<HostBridge, 'readDroppedFile'>,
  attach: readonly DropAttachment[],
): Promise<ReadFiles> {
  return gather(attach.map((item) => readOne(host, item)));
}

/** What a paste or the picker gave. */
export function readHandedOver(files: readonly NamedFile[]): Promise<ReadFiles> {
  return gather(files.map(inMemory));
}

/** The pictures of the message gone back to, then those that waited in the box it was left for. */
export function readSaved(
  tabId: string,
  saved: SavedImages,
  waiting: readonly Blob[],
): Promise<ReadFiles> {
  const pictures = Array.from({ length: saved.count }, async (_, index): Promise<Read> => {
    const file = await savedImage(tabId, saved, index);
    return file ? { name: '', file } : { name: '', reason: 'unreadable' };
  });
  return gather([...pictures, ...waiting.map(async (file) => ({ name: '', file }))]);
}

const arriving = new Map<string, Promise<void>>();
/** How often something did not get into each tab's box, for a waiting message to tell. */
const misses = new Map<string, number>();

function noteMiss(tabId: string): void {
  misses.set(tabId, (misses.get(tabId) ?? 0) + 1);
}

/**
 * Settles once what is on its way into the tab's box is in it, with false if some of it did not
 * get in; null with nothing on its way.
 */
export function arrivingIn(tabId: string): Promise<boolean> | null {
  const last = arriving.get(tabId);
  if (!last) return null;
  const before = misses.get(tabId);
  return last.then(() => misses.get(tabId) === before);
}

/**
 * Adds what is being read to the tab's box once it is read, after what was on its way there
 * before. `add` is false when the box left some of it out, having said why. `notAdded` hears of
 * what was not read: the refused, the first of them with why, or all of it when the tab closed
 * meanwhile.
 */
export function addInTurn(
  tabId: string,
  read: Promise<ReadFiles>,
  add: (files: readonly NamedFile[], mentions: readonly string[]) => boolean,
  notAdded: (count: number, first?: Refused) => void,
): void {
  const next: Promise<void> = Promise.all([arriving.get(tabId), read])
    .then(([, { files, mentions, refused }]) => {
      // The tab closed, or moved on to a new one, meanwhile: there is no box to add to.
      if (!useTerminalStore.getState().tabs[tabId]) {
        noteMiss(tabId);
        notAdded(files.length + mentions.length + refused.length);
        return;
      }
      if ((files.length > 0 || mentions.length > 0) && !add(files, mentions)) noteMiss(tabId);
      if (refused[0]) {
        noteMiss(tabId);
        notAdded(refused.length, refused[0]);
      }
    })
    // Caught, so a message waiting for these is answered and stays in the box.
    .catch((error: unknown) => {
      noteMiss(tabId);
      console.error('could not add files to the box', error);
    })
    .finally(() => {
      if (arriving.get(tabId) === next) arriving.delete(tabId);
    });
  arriving.set(tabId, next);
}
