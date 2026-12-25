import type { Provider } from '@/ipc/types';

/** Sections of the account settings sheet, in display order. */
export const ACCOUNT_SETTINGS_SECTIONS = [
  'general',
  'personalization',
  'connection',
  'linux',
  'hardware',
  'ports',
  'conversations',
  'folders',
  'transfer',
] as const;

export type AccountSettingsSection = (typeof ACCOUNT_SETTINGS_SECTIONS)[number];

/** The parts of an agent's settings that somebody can be led to. */
export type ProviderPart = 'signIn' | 'version';

/** One of an account's agents, and which part of its settings. */
export interface ProviderPlace {
  provider: Provider;
  part: ProviderPart;
}

/** The agents' fields: each one's own name stands for its sign-in. */
const PROVIDER_FIELDS = {
  claude: { provider: 'claude', part: 'signIn' },
  claudeVersion: { provider: 'claude', part: 'version' },
  codex: { provider: 'codex', part: 'signIn' },
  codexVersion: { provider: 'codex', part: 'version' },
} as const satisfies Record<string, ProviderPlace>;

type ProviderField = keyof typeof PROVIDER_FIELDS;

/** A field the sheet can open at, for whoever came for just that one. */
export type AccountSettingsField = 'timezone' | ProviderField;

export function providerPlace(field: AccountSettingsField | undefined): ProviderPlace | null {
  return field && Object.hasOwn(PROVIDER_FIELDS, field)
    ? PROVIDER_FIELDS[field as ProviderField]
    : null;
}
