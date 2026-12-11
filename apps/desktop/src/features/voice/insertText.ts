// Putting dictated text into a message box at its caret, as typing would: what is selected is
// replaced, a space or a line break is added only where the words would otherwise run together,
// and the caret ends right after what came in.

export interface InsertPlan {
  /** What replaces `value.slice(start, end)`: the text with any separators around it. */
  insertion: string;
  start: number;
  end: number;
  /** The whole value afterwards. */
  value: string;
  /** Right after the inserted text, before a separator that follows it. */
  caret: number;
}

const WHITESPACE = /\s/;
/** Scripts written without spaces between words, and their punctuation. */
const UNSPACED =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Bopomofo}，。、；：！？「」『』（）【】《》〈〉…—～・]/u;
/** Punctuation that leans on the word before it, or on the word after it. */
const CLOSING = /[,.;:!?%)\]}]/;
const OPENING = /[([{/@#$]/;

/** Line endings as the field keeps them, and no blank edges. */
export function cleanDictation(text: string): string {
  return text.replace(/\r\n?/g, '\n').trim();
}

function needsSpace(before: string | undefined, after: string | undefined): boolean {
  if (before === undefined || after === undefined) return false;
  if (WHITESPACE.test(before) || WHITESPACE.test(after)) return false;
  if (UNSPACED.test(before) || UNSPACED.test(after)) return false;
  return !CLOSING.test(after) && !OPENING.test(before);
}

/**
 * Where `raw` goes in a field holding `value` with `start`–`end` selected. Text of more than one
 * line starts and ends a line of its own. Null when there is nothing to put in.
 */
export function planInsert(
  value: string,
  start: number,
  end: number,
  raw: string,
): InsertPlan | null {
  const text = cleanDictation(raw);
  if (text === '') return null;
  const from = clamp(start, value.length);
  const to = Math.max(from, clamp(end, value.length));
  const before = value.slice(0, from);
  const after = value.slice(to);
  let lead = '';
  let trail = '';
  if (text.includes('\n')) {
    if (before !== '' && !before.endsWith('\n')) lead = '\n';
    if (after !== '' && !after.startsWith('\n')) trail = '\n';
  } else {
    if (needsSpace(before.at(-1), text[0])) lead = ' ';
    if (needsSpace(text.at(-1), after[0])) trail = ' ';
  }
  const insertion = `${lead}${text}${trail}`;
  return {
    insertion,
    start: from,
    end: to,
    value: `${before}${insertion}${after}`,
    caret: from + lead.length + text.length,
  };
}

function clamp(offset: number, length: number): number {
  return Number.isFinite(offset) ? Math.min(Math.max(0, Math.trunc(offset)), length) : length;
}

/** Somewhere the person types: a text field, a box, or editable content. */
function isWritable(element: Element | null): boolean {
  if (!element) return false;
  if (element instanceof HTMLTextAreaElement || element instanceof HTMLSelectElement) return true;
  if (element instanceof HTMLInputElement) {
    return !['button', 'checkbox', 'radio', 'submit', 'reset', 'range', 'color', 'file'].includes(
      element.type,
    );
  }
  return element instanceof HTMLElement && element.isContentEditable;
}

/**
 * Types the plan into `field` through the editing commands, so Undo takes it back in one step.
 * False when the field took it some other way or not at all; the caller then sets the value
 * itself. The field takes the focus only from something nobody types into (its microphone, the
 * page): someone writing in another box keeps the caret there.
 */
export function typeIntoField(field: HTMLTextAreaElement, plan: InsertPlan): boolean {
  if (field.readOnly || field.disabled) return false;
  const document = field.ownerDocument;
  if (document.activeElement !== field) {
    if (isWritable(document.activeElement)) return false;
    field.focus({ preventScroll: true });
    if (document.activeElement !== field) return false;
  }
  field.setSelectionRange(plan.start, plan.end);
  let isTyped = false;
  try {
    isTyped = document.execCommand('insertText', false, plan.insertion);
  } catch {
    isTyped = false;
  }
  if (!isTyped || field.value !== plan.value) return false;
  field.setSelectionRange(plan.caret, plan.caret);
  return true;
}
