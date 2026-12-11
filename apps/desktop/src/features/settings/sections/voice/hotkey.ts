import type { VoiceHotkey } from '@/ipc/types';
import type { KeyCapture } from '@/ui/HotkeyRecorder';

// The voice hotkey in cm-model's key names (`docs/voice-input.md`〈快捷鍵的鍵名〉) from the keys a
// person pressed in the recorder. `features/voice/hotkeyLabel` shows it.

export type HotkeyPlatform = 'mac' | 'windows';

type Role = 'control' | 'option' | 'shift' | 'command';
type Side = 'left' | 'right';

/** `KeyboardEvent.code` of a modifier, by what it does and which side it sits on. */
const MODIFIER_CODES: Readonly<Record<string, { role: Role; side: Side }>> = {
  ControlLeft: { role: 'control', side: 'left' },
  ControlRight: { role: 'control', side: 'right' },
  AltLeft: { role: 'option', side: 'left' },
  AltRight: { role: 'option', side: 'right' },
  ShiftLeft: { role: 'shift', side: 'left' },
  ShiftRight: { role: 'shift', side: 'right' },
  MetaLeft: { role: 'command', side: 'left' },
  MetaRight: { role: 'command', side: 'right' },
  OSLeft: { role: 'command', side: 'left' },
  OSRight: { role: 'command', side: 'right' },
};

const SINGLE_NAMES: Readonly<Record<Role, Record<Side, string>>> = {
  control: { left: 'LeftControl', right: 'RightControl' },
  option: { left: 'LeftOption', right: 'RightOption' },
  shift: { left: 'LeftShift', right: 'RightShift' },
  command: { left: 'LeftCommand', right: 'RightCommand' },
};

/** A single modifier key's name, read back: `RightAlt` is the right Option key too. */
const SINGLE_KEYS: Readonly<Record<string, { role: Role; side: Side }>> = {
  LeftControl: { role: 'control', side: 'left' },
  RightControl: { role: 'control', side: 'right' },
  LeftOption: { role: 'option', side: 'left' },
  RightOption: { role: 'option', side: 'right' },
  RightAlt: { role: 'option', side: 'right' },
  LeftShift: { role: 'shift', side: 'left' },
  RightShift: { role: 'shift', side: 'right' },
  LeftCommand: { role: 'command', side: 'left' },
  RightCommand: { role: 'command', side: 'right' },
};

/** Each platform's names for a combination's modifiers, in the order it writes them. */
const COMBO_NAMES: Readonly<Record<HotkeyPlatform, readonly [Role, string][]>> = {
  mac: [
    ['control', 'control'],
    ['option', 'option'],
    ['shift', 'shift'],
    ['command', 'command'],
  ],
  windows: [
    ['control', 'ctrl'],
    ['option', 'alt'],
    ['shift', 'shift'],
    ['command', 'win'],
  ],
};

/** Either platform's names, so settings restored from the other one still read. */
const COMBO_ROLES: Readonly<Record<string, Role>> = {
  control: 'control',
  ctrl: 'control',
  option: 'option',
  alt: 'option',
  shift: 'shift',
  command: 'command',
  win: 'command',
};

/** Keys whose `KeyboardEvent.code` is their name in cm-model. */
const SAME_NAMES = new Set([
  'Space',
  'Tab',
  'Enter',
  'Backspace',
  'Delete',
  'Insert',
  'Home',
  'End',
  'PageUp',
  'PageDown',
  'ArrowUp',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'Minus',
  'Equal',
  'Backslash',
  'Semicolon',
  'Quote',
  'Comma',
  'Period',
  'Slash',
  'Backquote',
  'PrintScreen',
  'ScrollLock',
  'Pause',
]);

const RENAMED: Readonly<Record<string, string>> = {
  BracketLeft: 'LeftBracket',
  BracketRight: 'RightBracket',
  // The Mac's Help key sits where Insert is, and cm-model calls it that.
  Help: 'Insert',
};

/** Keys that neither type nor move the caret: alone, or with only Shift, they block no typing. */
const QUIET_KEYS = new Set(['Insert', 'PrintScreen', 'ScrollLock', 'Pause']);

const FUNCTION_KEY = /^F([1-9]|1\d|2[0-4])$/;

/** The highest function key each platform's shell can watch. */
const LAST_FUNCTION_KEY: Readonly<Record<HotkeyPlatform, number>> = { mac: 20, windows: 24 };

/** Why a set of keys can't be the hotkey. */
export type HotkeyProblem =
  /** Only modifiers, more than one: a combination needs a key that is not a modifier. */
  | 'needsKey'
  /** A key the shell can't watch here, such as Caps Lock or the number pad. */
  | 'unsupported'
  /** A key that types or moves the caret, alone or with only Shift: it would block typing. */
  | 'blocksTyping';

export type HotkeyResult = { hotkey: VoiceHotkey } | { problem: HotkeyProblem };

/** cm-model's name for a key that is not a modifier, or null where it has none. */
export function plainKeyName(code: string, platform: HotkeyPlatform): string | null {
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter?.[1]) return letter[1];
  const digit = /^Digit(\d)$/.exec(code);
  if (digit?.[1]) return digit[1];
  const functionKey = FUNCTION_KEY.exec(code);
  if (functionKey) return Number(functionKey[1]) <= LAST_FUNCTION_KEY[platform] ? code : null;
  if (SAME_NAMES.has(code)) return code;
  return RENAMED[code] ?? null;
}

function isQuiet(key: string): boolean {
  return FUNCTION_KEY.test(key) || QUIET_KEYS.has(key);
}

function singleModifier(code: string, platform: HotkeyPlatform): string | null {
  if (code === 'Fn') return platform === 'mac' ? 'Fn' : null;
  const modifier = MODIFIER_CODES[code];
  if (!modifier) return null;
  // Windows writes the right Alt key by its own name; both are the same key to the shell.
  if (platform === 'windows' && modifier.role === 'option' && modifier.side === 'right') {
    return 'RightAlt';
  }
  return SINGLE_NAMES[modifier.role][modifier.side];
}

function comboModifiers(codes: readonly string[], platform: HotkeyPlatform): string[] {
  const roles = new Set(codes.map((code) => MODIFIER_CODES[code]?.role));
  return COMBO_NAMES[platform].filter(([role]) => roles.has(role)).map(([, name]) => name);
}

/**
 * The hotkey a press in the recorder means, in cm-model's names, or why it can't be one. One
 * modifier let go alone is that key by its side; a key held with modifiers is a combination,
 * whose modifiers count whichever side.
 */
export function hotkeyFromCapture(capture: KeyCapture, platform: HotkeyPlatform): HotkeyResult {
  if (capture.key === null) {
    const codes = [...new Set(capture.modifiers)];
    // AltGr on Windows arrives as left Ctrl with right Alt: the person pressed one key.
    const isAltGraph =
      platform === 'windows' &&
      codes.length === 2 &&
      codes.includes('ControlLeft') &&
      codes.includes('AltRight');
    const code = isAltGraph ? 'AltRight' : codes.length === 1 ? codes[0] : undefined;
    if (code === undefined) return { problem: 'needsKey' };
    const key = singleModifier(code, platform);
    return key ? { hotkey: { kind: 'single', key, modifiers: [] } } : { problem: 'unsupported' };
  }
  const key = plainKeyName(capture.key, platform);
  if (!key) return { problem: 'unsupported' };
  const modifiers = comboModifiers(capture.modifiers, platform);
  const isShiftOnly = modifiers.length === 1 && modifiers[0] === 'shift';
  if ((modifiers.length === 0 || isShiftOnly) && !isQuiet(key)) return { problem: 'blocksTyping' };
  if (modifiers.length === 0) return { hotkey: { kind: 'single', key, modifiers: [] } };
  return { hotkey: { kind: 'combo', key, modifiers } };
}

/** Right Option on the Mac, right Ctrl on Windows, as cm-model's default. */
export function defaultHotkey(platform: HotkeyPlatform): VoiceHotkey {
  return {
    kind: 'single',
    key: platform === 'windows' ? 'RightControl' : 'RightOption',
    modifiers: [],
  };
}

function canonical(hotkey: VoiceHotkey): string {
  const single = SINGLE_KEYS[hotkey.key];
  const key = single ? `${single.role}:${single.side}` : hotkey.key;
  const roles = hotkey.modifiers.map((name) => COMBO_ROLES[name.toLowerCase()] ?? name).sort();
  return `${hotkey.kind}|${key}|${roles.join('+')}`;
}

export function isSameHotkey(a: VoiceHotkey, b: VoiceHotkey): boolean {
  return canonical(a) === canonical(b);
}

const ROLE_NAMES: Readonly<Record<HotkeyPlatform, Record<Role, string>>> = {
  mac: { control: 'Control', option: 'Option', shift: 'Shift', command: 'Command' },
  windows: { control: 'Ctrl', option: 'Alt', shift: 'Shift', command: 'Win' },
};

/** The modifiers held so far by name, in the platform's order, for a screen reader to say. */
export function heldNames(codes: readonly string[], platform: HotkeyPlatform): string[] {
  const roles = new Set(codes.map((code) => MODIFIER_CODES[code]?.role));
  const names = COMBO_NAMES[platform]
    .filter(([role]) => roles.has(role))
    .map(([role]) => ROLE_NAMES[platform][role]);
  return codes.includes('Fn') ? ['Fn', ...names] : names;
}

/**
 * The modifiers held so far in the recorder as a combination still waiting for its key, for
 * `hotkeyLabel` to show (⌃⌥…, Ctrl+Alt+…); null while none is held.
 */
export function heldHotkey(codes: readonly string[], platform: HotkeyPlatform): VoiceHotkey | null {
  const modifiers = comboModifiers(codes, platform);
  return modifiers.length > 0 ? { kind: 'combo', key: '…', modifiers } : null;
}
