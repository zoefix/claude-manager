import { useSyncExternalStore } from 'react';
import { readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { planInsert, typeIntoField } from './insertText';
import { MAX_VOICE_TEXT } from './voiceState';

// The message boxes on the page that dictated text can go into, each under its draft's key, and
// which of them had the caret last. A box whose tab is not shown has no field on the page: its
// draft still takes the text.

export interface VoiceComposer {
  field(): HTMLTextAreaElement | null;
  /** Sets the box's whole text and caret, where typing into the field itself did not work. */
  put(next: { text: string; caret: number }): void;
}

export type InsertOutcome = 'inserted' | 'stored' | 'empty' | 'readOnly' | 'tooLong' | 'missing';

const composers = new Map<string, VoiceComposer>();
const listeners = new Set<() => void>();
let lastFocused: string | null = null;

function changed(): void {
  for (const listener of listeners) listener();
}

/** Adds a box while it is on the page; the returned function forgets it again. */
export function registerVoiceComposer(key: string, composer: VoiceComposer): () => void {
  composers.set(key, composer);
  changed();
  return () => {
    if (composers.get(key) !== composer) return;
    composers.delete(key);
    if (lastFocused === key) lastFocused = null;
    changed();
  };
}

export function noteComposerFocus(key: string): void {
  if (composers.has(key)) lastFocused = key;
}

export function isComposerMounted(key: string | null): boolean {
  return key !== null && composers.has(key);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Whether the box `key` names is on the page, kept current. */
export function useComposerMounted(key: string | null): boolean {
  return useSyncExternalStore(
    subscribe,
    () => isComposerMounted(key),
    () => false,
  );
}

/** The box that has the caret right now. */
export function focusedComposer(): string | null {
  const active = typeof document === 'undefined' ? null : document.activeElement;
  if (!active) return null;
  for (const [key, composer] of composers) if (composer.field() === active) return key;
  return null;
}

/**
 * The box a session the window started by the hotkey fills: the one with the caret, else the one
 * on the page that had it last. Null when no box is on the page.
 */
export function composerAtStart(): string | null {
  return focusedComposer() ?? (isComposerMounted(lastFocused) ? lastFocused : null);
}

/** Puts `text` at the caret of the box `key` names, on the page, without sending it. */
export function insertIntoComposer(key: string, text: string): InsertOutcome {
  const composer = composers.get(key);
  const field = composer?.field();
  if (!composer || !field) return 'missing';
  if (field.readOnly || field.disabled) return 'readOnly';
  const end = field.value.length;
  const plan = planInsert(
    field.value,
    field.selectionStart ?? end,
    field.selectionEnd ?? end,
    text,
  );
  if (!plan) return 'empty';
  const limit = field.maxLength > 0 ? field.maxLength : MAX_VOICE_TEXT;
  if (plan.value.length > limit) return 'tooLong';
  // Set without the focus where it could not be typed: the caret stays where the person is.
  if (!typeIntoField(field, plan)) composer.put({ text: plan.value, caret: plan.caret });
  return 'inserted';
}

/** Adds `text` to the end of the draft `key` names, for a box that is not on the page now. */
export function insertIntoDraft(key: string, text: string): InsertOutcome {
  const current = readDraft(key).text;
  const plan = planInsert(current, current.length, current.length, text);
  if (!plan) return 'empty';
  if (plan.value.length > MAX_VOICE_TEXT) return 'tooLong';
  setDraftText(key, plan.value);
  return 'stored';
}

/** Tests: forgets every box. */
export function forgetVoiceComposers(): void {
  composers.clear();
  lastFocused = null;
  changed();
}
