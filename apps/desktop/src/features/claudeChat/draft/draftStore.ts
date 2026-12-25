// What is written in a tab's message box, kept outside React so it survives the box being
// unmounted (chat and terminal switches, tab switches, a reopened session). It belongs to the tab
// and goes when the tab closes. Previews are object URLs: whoever drops an image releases it.
// Files have none: they are only their bytes.
import { create } from 'zustand';
import type { Draft } from '../branch/branchActions';
import type { QueuedPrompt } from '../chatModel';
import {
  MAX_FILES,
  MAX_IMAGES,
  MAX_PROMPT_CHARS,
  type PendingFile,
  type PendingImage,
} from '../composerFiles';
import { releaseImage } from '../kit/imageBlobs';

/** How a message went. */
export interface Went {
  /** Sent again under this key, the daemon does it once. */
  key: string;
  /** Its words as they went, the files it names included. */
  sent: string;
  /** From when on the conversation may show it (epoch milliseconds): about when it went. */
  at: number;
  /** The log it went to (`ChatViewer.epoch`), which alone knows its key; null for none known. */
  epoch: string | null;
}

/** A message in the box again that may have gone all the same: the connection dropped under it. */
export interface UnsureSend extends Went {
  /** What of the box is its own: the words the box starts with, and its pictures and files by id. */
  text: string;
  images: readonly string[];
  files: readonly string[];
  /** The daemon was asked, and never had it. */
  isMissing?: boolean;
}

export interface ComposerDraft {
  text: string;
  images: readonly PendingImage[];
  files: readonly PendingFile[];
  unsure?: UnsureSend;
}

export const EMPTY_DRAFT: ComposerDraft = { text: '', images: [], files: [] };

export const useDraftStore = create<{ drafts: Record<string, ComposerDraft> }>()(() => ({
  drafts: {},
}));

/** Lets go of previews nothing shows any more: a message that went shows from copies of its own. */
export function release(images: readonly PendingImage[]): void {
  for (const image of images) releaseImage(image.preview);
}

function write(tabId: string, draft: ComposerDraft): void {
  useDraftStore.setState((state) => {
    const { [tabId]: _previous, ...others } = state.drafts;
    const isEmpty = draft.text === '' && draft.images.length === 0 && draft.files.length === 0;
    return { drafts: isEmpty ? others : { ...others, [tabId]: draft } };
  });
}

export function useDraft(tabId: string): ComposerDraft {
  return useDraftStore((state) => state.drafts[tabId] ?? EMPTY_DRAFT);
}

export function readDraft(tabId: string): ComposerDraft {
  return useDraftStore.getState().drafts[tabId] ?? EMPTY_DRAFT;
}

/**
 * Cut at `MAX_PROMPT_CHARS`, as the box itself cuts. Words put back past that only get fewer: cut
 * for what an input method writes among them, they would lose their end.
 */
export function setDraftText(tabId: string, text: string): void {
  const current = readDraft(tabId);
  const isLonger = current.text.length > MAX_PROMPT_CHARS;
  if (isLonger && text.length > current.text.length) return;
  const next = isLonger ? text : text.slice(0, MAX_PROMPT_CHARS);
  if (next !== current.text) write(tabId, { ...current, text: next });
}

/** Adds images after those already there; returns how many found no room (their previews released). */
export function addDraftImages(tabId: string, images: readonly PendingImage[]): number {
  const current = readDraft(tabId);
  const room = Math.max(0, MAX_IMAGES - current.images.length);
  const refused = images.slice(room);
  release(refused);
  if (refused.length < images.length) {
    write(tabId, { ...current, images: [...current.images, ...images.slice(0, room)] });
  }
  return refused.length;
}

/** Adds files after those already there; returns how many found no room. */
export function addDraftFiles(tabId: string, files: readonly PendingFile[]): number {
  const current = readDraft(tabId);
  const room = Math.max(0, MAX_FILES - current.files.length);
  const added = files.slice(0, room);
  if (added.length > 0) write(tabId, { ...current, files: [...current.files, ...added] });
  return files.length - added.length;
}

export function removeDraftFile(tabId: string, id: string): void {
  const current = readDraft(tabId);
  const files = current.files.filter((file) => file.id !== id);
  if (files.length < current.files.length) write(tabId, { ...current, files });
}

export function removeDraftImage(tabId: string, id: string): void {
  const current = readDraft(tabId);
  const removed = current.images.filter((image) => image.id === id);
  if (removed.length === 0) return;
  release(removed);
  write(tabId, { ...current, images: current.images.filter((image) => image.id !== id) });
}

/** Empties the box and releases every preview in it. */
export function forgetDraft(tabId: string): void {
  release(readDraft(tabId).images);
  write(tabId, EMPTY_DRAFT);
}

/** Empties the box without releasing anything: the caller now holds the images and files. */
export function takeDraft(tabId: string): ComposerDraft {
  const draft = readDraft(tabId);
  write(tabId, EMPTY_DRAFT);
  return draft;
}

/**
 * Puts text, images and files back ahead of whatever the box holds now: the text before it,
 * joined by `separator`, the images and files before its own. Images past the limit are released;
 * returns how many. Text and files all stay, past their limits too, so nothing goes unseen: the
 * box does not send more than the limits.
 */
export function restoreDraft(tabId: string, draft: ComposerDraft, separator = '\n'): number {
  const current = readDraft(tabId);
  const text = [draft.text, current.text].filter((part) => part !== '').join(separator);
  const images = [...draft.images, ...current.images];
  const unsure = draft.unsure ?? current.unsure;
  release(images.slice(MAX_IMAGES));
  write(tabId, {
    text,
    images: images.slice(0, MAX_IMAGES),
    files: [...draft.files, ...current.files],
    ...(unsure ? { unsure } : {}),
  });
  return Math.max(0, images.length - MAX_IMAGES);
}

/**
 * Puts messages that can no longer wait back in the box: their texts, joined by blank lines,
 * ahead of what is there; their photos while there is room, the rest released.
 */
export function restoreWaiting(tabId: string, waiting: readonly QueuedPrompt[]): void {
  if (waiting.length === 0) return;
  const text = waiting
    .map((entry) => entry.text)
    .filter((part) => part !== '')
    .join('\n\n');
  const images = waiting.flatMap((entry) => entry.images);
  // What waits holds no files: a file is a path in its words by then.
  restoreDraft(tabId, { text, images, files: [] }, '\n\n');
}

const isEachOf = (held: readonly { id: string }[], ids: readonly string[]) =>
  held.length === ids.length && held.every(({ id }, at) => id === ids[at]);

/** The message `draft` is once more, which may have gone already; none once anything in it changed. */
export function unsureSendOf({ text, images, files, unsure }: ComposerDraft): UnsureSend | null {
  const isAsItWent =
    text === unsure?.text && isEachOf(images, unsure.images) && isEachOf(files, unsure.files);
  return isAsItWent ? unsure : null;
}

/** `text` without the message it starts with; null when the person changed that. */
export function withoutMessage(text: string, message: string): string | null {
  if (message === '') return text;
  if (text === message) return '';
  return text.startsWith(`${message}\n`) ? text.slice(message.length + 1) : null;
}

/** The message that may have gone did: it leaves the box, and what was added since stays. */
export function dropUnsure(tabId: string): void {
  const { unsure, ...draft } = readDraft(tabId);
  if (!unsure) return;
  const text = withoutMessage(draft.text, unsure.text);
  if (text === null) {
    write(tabId, draft);
    return;
  }
  const images = draft.images.filter(({ id }) => !unsure.images.includes(id));
  const files = draft.files.filter(({ id }) => !unsure.files.includes(id));
  release(draft.images.filter((image) => !images.includes(image)));
  write(tabId, { text, images, files });
}

/** What is known now of the message that may have gone; null once the box is but its words. */
export function markUnsure(tabId: string, unsure: UnsureSend | null): void {
  const { unsure: _before, ...draft } = readDraft(tabId);
  write(tabId, unsure ? { ...draft, unsure } : draft);
}

/** Whether nothing was typed, attached or taken out between the two. */
export function isSameDraft(one: ComposerDraft, other: ComposerDraft): boolean {
  return one.text === other.text && one.images === other.images && one.files === other.files;
}

/** The box's contents as a hand-over to another tab carries them: no previews. */
export function asDraft(draft: ComposerDraft): Draft {
  return { text: draft.text, images: draft.images.map((image) => image.file), files: draft.files };
}
