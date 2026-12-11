import type { TFunction } from 'i18next';
import type { VoiceBuiltinStyle, VoicePreferences, VoiceStyle } from '@/ipc/types';
import { MAX_STYLE_NAME, MAX_STYLES, newStyleId } from './validation';

// The polishing styles as a list the person edits: names shown, styles added, copied, removed
// and put back. Each answers the whole voice section, as `prefs.update` takes it.

const BUILTIN_IDS = ['prompt', 'light', 'raw'] as const;
type BuiltinId = (typeof BUILTIN_IDS)[number];

function isBuiltinId(id: string): id is BuiltinId {
  return (BUILTIN_IDS as readonly string[]).includes(id);
}

/** A built-in style's own name until the person renames it; a person's style by its name. */
export function styleName(style: VoiceStyle, t: TFunction): string {
  if (style.name.trim() !== '') return style.name;
  return isBuiltinId(style.id) ? t(`settings.voice.styles.names.${style.id}`) : style.id;
}

export function builtinName(id: string, t: TFunction): string | null {
  return isBuiltinId(id) ? t(`settings.voice.styles.names.${id}`) : null;
}

/** The built-in styles' shipped texts by id, in the app's language (`VoiceStatus.builtinStyles`). */
export type ShippedTexts = ReadonlyMap<string, string>;

export function shippedTexts(builtin: readonly VoiceBuiltinStyle[] | undefined): ShippedTexts {
  return new Map((builtin ?? []).map((style) => [style.id, style.prompt]));
}

/**
 * What the language model is told: an unedited built-in style keeps `prompt` empty and uses
 * its shipped text. Undefined while that text is still being read.
 */
export function effectivePrompt(style: VoiceStyle, shipped: ShippedTexts): string | undefined {
  if (!style.isBuiltin || style.prompt !== '') return style.prompt;
  return shipped.get(style.id);
}

/** A built-in style the person renamed or whose text differs from the shipped one. */
export function isEditedBuiltin(style: VoiceStyle, shipped: ShippedTexts): boolean {
  if (!style.isBuiltin) return false;
  if (style.name.trim() !== '') return true;
  const prompt = style.prompt.trim();
  return prompt !== '' && prompt !== shipped.get(style.id)?.trim();
}

/** 「原文」 skips the language model: it has no prompt to edit. */
export function isRawStyle(style: VoiceStyle): boolean {
  return style.id === 'raw';
}

export function canAddStyle(voice: VoicePreferences): boolean {
  return voice.styles.length < MAX_STYLES;
}

/** `base`, or `base 2`, `base 3`… whichever no style is called yet, cut to fit. */
function freeName(base: string, voice: VoicePreferences, t: TFunction): string {
  const taken = new Set(voice.styles.map((style) => styleName(style, t)));
  const clip = (name: string) => [...name].slice(0, MAX_STYLE_NAME).join('');
  if (!taken.has(clip(base))) return clip(base);
  for (let number = 2; ; number += 1) {
    const suffix = ` ${number}`;
    const name = `${[...base].slice(0, MAX_STYLE_NAME - suffix.length).join('')}${suffix}`;
    if (!taken.has(name)) return name;
  }
}

function withStyle(voice: VoicePreferences, style: VoiceStyle, after?: string): VoicePreferences {
  const index = after ? voice.styles.findIndex((item) => item.id === after) : -1;
  const styles = [...voice.styles];
  styles.splice(index < 0 ? styles.length : index + 1, 0, style);
  return { ...voice, styles };
}

/** A new empty style at the end, named so it stands apart. */
export function addStyle(
  voice: VoicePreferences,
  t: TFunction,
): { voice: VoicePreferences; id: string } {
  const style: VoiceStyle = {
    id: newStyleId(),
    name: freeName(t('settings.voice.styles.newName'), voice, t),
    prompt: '',
    isBuiltin: false,
  };
  return { voice: withStyle(voice, style), id: style.id };
}

/**
 * A copy of a style right after it; a copy of a built-in one is the person's own. None while
 * the list is full, which the daemon would refuse.
 */
export function duplicateStyle(
  voice: VoicePreferences,
  id: string,
  t: TFunction,
  shipped: ShippedTexts,
): { voice: VoicePreferences; id: string } | null {
  const source = voice.styles.find((style) => style.id === id);
  const prompt = source && effectivePrompt(source, shipped);
  if (!source || isRawStyle(source) || prompt === undefined || !canAddStyle(voice)) return null;
  const style: VoiceStyle = {
    id: newStyleId(),
    name: freeName(t('settings.voice.styles.copyName', { name: styleName(source, t) }), voice, t),
    prompt,
    isBuiltin: false,
  };
  return { voice: withStyle(voice, style, id), id: style.id };
}

/** Only a person's own styles go; the active one hands over to 「程式提示詞」. */
export function deleteStyle(voice: VoicePreferences, id: string): VoicePreferences {
  const style = voice.styles.find((item) => item.id === id);
  if (!style || style.isBuiltin) return voice;
  return {
    ...voice,
    styles: voice.styles.filter((item) => item.id !== id),
    activeStyle: voice.activeStyle === id ? 'prompt' : voice.activeStyle,
  };
}

/** A built-in style back as shipped: its own name, and its text follows the shipped one again. */
export function restoreStyle(voice: VoicePreferences, id: string): VoicePreferences {
  return {
    ...voice,
    styles: voice.styles.map((style) =>
      style.id === id && style.isBuiltin ? { ...style, name: '', prompt: '' } : style,
    ),
  };
}

/** A built-in style given its shipped text again follows it, as the daemon stores it. */
export function editStyle(
  voice: VoicePreferences,
  id: string,
  patch: Partial<Pick<VoiceStyle, 'name' | 'prompt'>>,
  shipped: ShippedTexts,
): VoicePreferences {
  return {
    ...voice,
    styles: voice.styles.map((style) => {
      if (style.id !== id) return style;
      const next = { ...style, ...patch };
      const isShipped = next.isBuiltin && next.prompt.trim() === shipped.get(id)?.trim();
      return isShipped ? { ...next, prompt: '' } : next;
    }),
  };
}
