import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { VoiceHotkey } from '@/ipc/types';
import { hotkeyLabel } from './hotkeyLabel';

const zh = i18n.getFixedT('zh-TW');
const en = i18n.getFixedT('en');
const single = (key: string): VoiceHotkey => ({ kind: 'single', key, modifiers: [] });
const combo = (key: string, ...modifiers: string[]): VoiceHotkey => ({
  kind: 'combo',
  key,
  modifiers,
});

describe('hotkeyLabel', () => {
  it('names a single modifier by its side, in each platform’s words', () => {
    const rightOption = single('RightOption');
    expect(hotkeyLabel(rightOption, zh, false)).toBe('右 Option');
    expect(hotkeyLabel(rightOption, en, false)).toBe('Right Option');
    expect(hotkeyLabel(rightOption, en, true)).toBe('Right Alt');
    expect(hotkeyLabel(single('RightControl'), zh, true)).toBe('右 Ctrl');
    expect(hotkeyLabel(single('Fn'), zh, false)).toBe('Fn');
    expect(hotkeyLabel(single('F13'), zh, false)).toBe('F13');
  });

  it('writes a combination the platform’s way, the other platform’s names included', () => {
    const space = combo('Space', 'command', 'shift');
    expect(hotkeyLabel(space, en, false)).toBe('⇧⌘Space');
    expect(hotkeyLabel(space, en, true)).toBe('Shift+Win+Space');
    const windows = combo('Period', 'alt', 'ctrl');
    expect(hotkeyLabel(windows, en, true)).toBe('Ctrl+Alt+.');
    expect(hotkeyLabel(windows, en, false)).toBe('⌃⌥.');
    expect(hotkeyLabel(combo('Enter', 'option'), en, false)).toBe('⌥↩');
  });

  it('names nothing without a key', () => {
    expect(hotkeyLabel(null, en, false)).toBeNull();
    expect(hotkeyLabel(single(''), en, false)).toBeNull();
  });
});
