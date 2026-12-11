/** Settings pages, in the order the settings sidebar lists them. */
export const SETTINGS_SECTIONS = [
  'account',
  'general',
  'appearance',
  'voice',
  'commands',
  'ssh',
  'phone',
  'conversations',
  'sharePages',
  'components',
  'backup',
  'about',
] as const;

export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

export function isSettingsSection(value: unknown): value is SettingsSection {
  return typeof value === 'string' && (SETTINGS_SECTIONS as readonly string[]).includes(value);
}
