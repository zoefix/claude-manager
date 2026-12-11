import type { TFunction } from 'i18next';
import type { VoiceHotkey } from '@/ipc/types';

// The voice hotkey (`Preferences.voice.hotkey`, names from cm-model's hotkey.rs) as the person
// knows it on this platform: 「右 Option」, ⌥⌘Space, Ctrl+Alt+Space.

type Side = 'left' | 'right' | null;

const SINGLE_MODIFIERS: Readonly<Record<string, { side: Side; mac: string; windows: string }>> = {
  LeftOption: { side: 'left', mac: 'Option', windows: 'Alt' },
  RightOption: { side: 'right', mac: 'Option', windows: 'Alt' },
  RightAlt: { side: 'right', mac: 'Option', windows: 'Alt' },
  LeftCommand: { side: 'left', mac: 'Command', windows: 'Win' },
  RightCommand: { side: 'right', mac: 'Command', windows: 'Win' },
  LeftControl: { side: 'left', mac: 'Control', windows: 'Ctrl' },
  RightControl: { side: 'right', mac: 'Control', windows: 'Ctrl' },
  LeftShift: { side: 'left', mac: 'Shift', windows: 'Shift' },
  RightShift: { side: 'right', mac: 'Shift', windows: 'Shift' },
  Fn: { side: null, mac: 'Fn', windows: 'Fn' },
};

/** Each platform's modifier names, the other platform's included, in the order each writes them. */
const MAC_ORDER: readonly [string, string][] = [
  ['⌃', 'control'],
  ['⌥', 'option'],
  ['⇧', 'shift'],
  ['⌘', 'command'],
];
const WINDOWS_ORDER: readonly [string, string][] = [
  ['Ctrl', 'control'],
  ['Alt', 'option'],
  ['Shift', 'shift'],
  ['Win', 'command'],
];
const MODIFIER_ROLES: Readonly<Record<string, string>> = {
  command: 'command',
  win: 'command',
  option: 'option',
  alt: 'option',
  control: 'control',
  ctrl: 'control',
  shift: 'shift',
};

const KEY_SIGNS: Readonly<Record<string, string>> = {
  ArrowUp: '↑',
  ArrowDown: '↓',
  ArrowLeft: '←',
  ArrowRight: '→',
  Minus: '-',
  Equal: '=',
  LeftBracket: '[',
  RightBracket: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backquote: '`',
};
const MAC_KEYS: Readonly<Record<string, string>> = {
  Enter: '↩',
  Backspace: '⌫',
  Delete: '⌦',
  Tab: '⇥',
  PageUp: '⇞',
  PageDown: '⇟',
  Home: '↖',
  End: '↘',
};

function keyName(key: string, isWindows: boolean): string {
  return KEY_SIGNS[key] ?? (isWindows ? undefined : MAC_KEYS[key]) ?? key;
}

/** The hotkey's label, or null for one this version cannot name. */
export function hotkeyLabel(
  hotkey: VoiceHotkey | null | undefined,
  t: TFunction,
  isWindows: boolean,
): string | null {
  if (!hotkey || typeof hotkey.key !== 'string' || hotkey.key === '') return null;
  if (hotkey.kind === 'single') {
    const modifier = SINGLE_MODIFIERS[hotkey.key];
    if (!modifier) return keyName(hotkey.key, isWindows);
    const name = isWindows ? modifier.windows : modifier.mac;
    if (modifier.side === 'left') return t('voice.hotkey.left', { key: name });
    if (modifier.side === 'right') return t('voice.hotkey.right', { key: name });
    return name;
  }
  const roles = new Set(
    (Array.isArray(hotkey.modifiers) ? hotkey.modifiers : []).map(
      (name) => MODIFIER_ROLES[name.toLowerCase()],
    ),
  );
  const order = isWindows ? WINDOWS_ORDER : MAC_ORDER;
  const held = order.filter(([, role]) => roles.has(role)).map(([sign]) => sign);
  const key = keyName(hotkey.key, isWindows);
  return isWindows ? [...held, key].join('+') : `${held.join('')}${key}`;
}
