import type { TFunction } from 'i18next';
import type { VoicePolishError } from '@/ipc/types';

const CODES: readonly VoicePolishError[] = [
  'notConfigured',
  'keychainFailed',
  'authFailed',
  'quotaExceeded',
  'unreachable',
  'timeout',
  'serviceFailed',
  'emptyOutput',
];

/**
 * Why a result came back as heard, in words, or null when it was not meant to be polished (the
 * 「原文」 style): only a `polishError` says polishing failed. A code this version does not know
 * reads as the service's error, as the settings page's 「試試看」 does.
 */
export function polishReason(code: string | null, t: TFunction): string | null {
  if (code === null) return null;
  const known = CODES.find((each) => each === code) ?? 'serviceFailed';
  return t(`settings.voice.polishErrors.${known}`);
}
