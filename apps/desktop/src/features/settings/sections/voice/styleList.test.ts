import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import type { VoicePreferences, VoiceStyle } from '@/ipc/types';
import {
  duplicateStyle,
  editStyle,
  effectivePrompt,
  isEditedBuiltin,
  restoreStyle,
  shippedTexts,
} from './styleList';
import { MAX_STYLES } from './validation';

const t = ((key: string, values?: { name?: string }) =>
  values?.name ? `${values.name} copy` : key) as unknown as TFunction;

const builtin = (id: string, prompt = '', name = ''): VoiceStyle => ({
  id,
  name,
  prompt,
  isBuiltin: true,
});
const custom = (index: number): VoiceStyle => ({
  id: `style-${index}`,
  name: `Mine ${index}`,
  prompt: 'Write it as a haiku.',
  isBuiltin: false,
});
const shipped = shippedTexts([
  { id: 'prompt', prompt: 'Shipped prompt.' },
  { id: 'light', prompt: 'Shipped light.' },
  { id: 'raw', prompt: '' },
]);

function voiceWith(styles: VoiceStyle[]): VoicePreferences {
  return { styles, activeStyle: 'prompt' } as VoicePreferences;
}

describe('the style list', () => {
  it('uses the shipped text for an unedited built-in style', () => {
    expect(effectivePrompt(builtin('light'), shipped)).toBe('Shipped light.');
    expect(effectivePrompt(builtin('light', 'Mine.'), shipped)).toBe('Mine.');
    expect(effectivePrompt(builtin('light'), shippedTexts(undefined))).toBeUndefined();
    expect(effectivePrompt(custom(1), shipped)).toBe('Write it as a haiku.');
  });

  it('counts a built-in style as edited only when it differs from what shipped', () => {
    expect(isEditedBuiltin(builtin('light'), shipped)).toBe(false);
    expect(isEditedBuiltin(builtin('light', 'Shipped light.'), shipped)).toBe(false);
    expect(isEditedBuiltin(builtin('light', 'Mine.'), shipped)).toBe(true);
    expect(isEditedBuiltin(builtin('raw', '', 'Plain'), shipped)).toBe(true);
    expect(isEditedBuiltin(custom(1), shipped)).toBe(false);
  });

  it('stores a built-in style given its shipped text back as unedited', () => {
    const voice = voiceWith([builtin('light', 'Mine.')]);
    expect(editStyle(voice, 'light', { prompt: 'Shipped light.' }, shipped).styles[0]?.prompt).toBe(
      '',
    );
    expect(
      restoreStyle(voiceWith([builtin('light', 'Mine.', 'Light')]), 'light').styles[0],
    ).toEqual(builtin('light'));
  });

  it('copies the text a style really uses, right after it', () => {
    const voice = voiceWith([builtin('prompt'), builtin('light'), builtin('raw')]);
    const copied = duplicateStyle(voice, 'light', t, shipped);
    expect(copied?.voice.styles.map((style) => style.id)).toEqual([
      'prompt',
      'light',
      copied?.id,
      'raw',
    ]);
    expect(copied?.voice.styles[2]).toMatchObject({ prompt: 'Shipped light.', isBuiltin: false });
    expect(duplicateStyle(voice, 'raw', t, shipped)).toBeNull();
  });

  it('copies nothing once the list is full', () => {
    const full = voiceWith([
      builtin('prompt'),
      builtin('light'),
      builtin('raw'),
      ...Array.from({ length: MAX_STYLES - 3 }, (_, index) => custom(index)),
    ]);
    expect(full.styles).toHaveLength(MAX_STYLES);
    expect(duplicateStyle(full, 'style-0', t, shipped)).toBeNull();
  });
});
