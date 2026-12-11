import { describe, expect, it } from 'vitest';
import {
  defaultHotkey,
  heldHotkey,
  heldNames,
  hotkeyFromCapture,
  isSameHotkey,
  plainKeyName,
} from './hotkey';

const single = (key: string) => ({ hotkey: { kind: 'single', key, modifiers: [] } });
const combo = (key: string, modifiers: string[]) => ({
  hotkey: { kind: 'combo', key, modifiers },
});

describe('the hotkey a press means', () => {
  it('takes a lone modifier by its side', () => {
    const lone = (code: string, platform: 'mac' | 'windows' = 'mac') =>
      hotkeyFromCapture({ key: null, modifiers: [code] }, platform);
    expect(lone('AltRight')).toEqual(single('RightOption'));
    expect(lone('AltLeft')).toEqual(single('LeftOption'));
    expect(lone('MetaRight')).toEqual(single('RightCommand'));
    expect(lone('MetaLeft')).toEqual(single('LeftCommand'));
    expect(lone('ControlRight')).toEqual(single('RightControl'));
    expect(lone('ShiftLeft')).toEqual(single('LeftShift'));
    expect(lone('ShiftRight')).toEqual(single('RightShift'));
    expect(lone('OSRight')).toEqual(single('RightCommand'));
    expect(lone('Fn')).toEqual(single('Fn'));
  });

  it('names the right Alt key the Windows way, and has no Fn there', () => {
    expect(hotkeyFromCapture({ key: null, modifiers: ['AltRight'] }, 'windows')).toEqual(
      single('RightAlt'),
    );
    expect(hotkeyFromCapture({ key: null, modifiers: ['ControlRight'] }, 'windows')).toEqual(
      single('RightControl'),
    );
    expect(hotkeyFromCapture({ key: null, modifiers: ['Fn'] }, 'windows')).toEqual({
      problem: 'unsupported',
    });
  });

  it('reads AltGr, left Ctrl with right Alt, as the one key on Windows only', () => {
    const altGraph = { key: null, modifiers: ['ControlLeft', 'AltRight'] };
    expect(hotkeyFromCapture(altGraph, 'windows')).toEqual(single('RightAlt'));
    expect(hotkeyFromCapture(altGraph, 'mac')).toEqual({ problem: 'needsKey' });
  });

  it('asks for a key when modifiers alone were pressed together', () => {
    expect(hotkeyFromCapture({ key: null, modifiers: ['MetaLeft', 'ShiftLeft'] }, 'mac')).toEqual({
      problem: 'needsKey',
    });
  });

  it('makes a combination of modifiers and a key, whichever side, in platform order', () => {
    expect(
      hotkeyFromCapture({ key: 'Space', modifiers: ['MetaRight', 'ControlLeft'] }, 'mac'),
    ).toEqual(combo('Space', ['control', 'command']));
    expect(
      hotkeyFromCapture(
        { key: 'KeyD', modifiers: ['MetaLeft', 'AltLeft', 'ShiftRight'] },
        'windows',
      ),
    ).toEqual(combo('D', ['alt', 'shift', 'win']));
    expect(hotkeyFromCapture({ key: 'Digit9', modifiers: ['AltLeft'] }, 'mac')).toEqual(
      combo('9', ['option']),
    );
    expect(
      hotkeyFromCapture({ key: 'BracketLeft', modifiers: ['ControlLeft'] }, 'windows'),
    ).toEqual(combo('LeftBracket', ['ctrl']));
  });

  it('takes a key that types nothing on its own, such as F13', () => {
    expect(hotkeyFromCapture({ key: 'F13', modifiers: [] }, 'mac')).toEqual(single('F13'));
    expect(hotkeyFromCapture({ key: 'Pause', modifiers: [] }, 'windows')).toEqual(single('Pause'));
    expect(hotkeyFromCapture({ key: 'F5', modifiers: ['ShiftLeft'] }, 'mac')).toEqual(
      combo('F5', ['shift']),
    );
  });

  it('refuses keys that would block typing', () => {
    for (const capture of [
      { key: 'KeyA', modifiers: [] },
      { key: 'Space', modifiers: [] },
      { key: 'Enter', modifiers: [] },
      { key: 'ArrowUp', modifiers: [] },
      { key: 'KeyA', modifiers: ['ShiftLeft'] },
      { key: 'Tab', modifiers: ['ShiftRight'] },
    ]) {
      expect(hotkeyFromCapture(capture, 'mac'), capture.key).toEqual({ problem: 'blocksTyping' });
    }
  });

  it('refuses keys the shell cannot watch', () => {
    for (const key of ['CapsLock', 'Numpad1', 'NumpadEnter', 'IntlBackslash', 'ContextMenu']) {
      expect(hotkeyFromCapture({ key, modifiers: ['MetaLeft'] }, 'mac'), key).toEqual({
        problem: 'unsupported',
      });
    }
    // A Mac's shell watches up to F20.
    expect(hotkeyFromCapture({ key: 'F21', modifiers: [] }, 'mac')).toEqual({
      problem: 'unsupported',
    });
    expect(hotkeyFromCapture({ key: 'F24', modifiers: [] }, 'windows')).toEqual(single('F24'));
  });

  it('only ever answers names cm-model takes', () => {
    expect(plainKeyName('KeyZ', 'mac')).toBe('Z');
    expect(plainKeyName('Digit0', 'mac')).toBe('0');
    expect(plainKeyName('Help', 'mac')).toBe('Insert');
    expect(plainKeyName('BracketRight', 'mac')).toBe('RightBracket');
    expect(plainKeyName('Escape', 'mac')).toBeNull();
    expect(plainKeyName('F0', 'windows')).toBeNull();
    expect(plainKeyName('F25', 'windows')).toBeNull();
  });
});

describe('the hotkey on screen', () => {
  it('defaults to right Option on the Mac and right Ctrl on Windows', () => {
    expect(defaultHotkey('mac')).toEqual(single('RightOption').hotkey);
    expect(defaultHotkey('windows')).toEqual(single('RightControl').hotkey);
  });

  it('treats the two names of the right Alt key, and modifier order, as the same', () => {
    expect(isSameHotkey(defaultHotkey('mac'), defaultHotkey('windows'))).toBe(false);
    expect(
      isSameHotkey(
        { kind: 'single', key: 'RightAlt', modifiers: [] },
        { kind: 'single', key: 'RightOption', modifiers: [] },
      ),
    ).toBe(true);
    expect(
      isSameHotkey(
        { kind: 'combo', key: 'Space', modifiers: ['command', 'shift'] },
        { kind: 'combo', key: 'Space', modifiers: ['shift', 'win'] },
      ),
    ).toBe(true);
  });

  it('shows the modifiers held so far as a combination waiting for its key', () => {
    expect(heldHotkey(['ShiftLeft', 'MetaRight'], 'mac')).toEqual({
      kind: 'combo',
      key: '…',
      modifiers: ['shift', 'command'],
    });
    expect(heldHotkey(['AltLeft', 'ControlRight'], 'windows')?.modifiers).toEqual(['ctrl', 'alt']);
    expect(heldHotkey([], 'mac')).toBeNull();
  });

  it('names the modifiers held for a screen reader, in the platform order', () => {
    expect(heldNames(['MetaRight', 'ShiftLeft'], 'mac')).toEqual(['Shift', 'Command']);
    expect(heldNames(['MetaLeft', 'ControlRight'], 'windows')).toEqual(['Ctrl', 'Win']);
  });
});
