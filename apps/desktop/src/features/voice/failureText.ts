import type { TFunction } from 'i18next';
import { describeError } from '@/i18n/errorText';
import { isErrorCode } from '@/ipc/errors';
import type { Language } from '@/ipc/types';
import type { VoiceFailure } from './voiceState';

const TITLES = {
  microphone_requested: 'voice.failure.microphoneRequested',
  microphone_denied: 'voice.failure.microphoneDenied',
  microphone_missing: 'voice.failure.microphoneMissing',
  microphone_silent: 'voice.failure.microphoneSilent',
  microphone_failed: 'voice.failure.microphoneFailed',
  secure_input: 'voice.failure.secureInput',
  elevated_target: 'voice.failure.elevatedTarget',
  target_gone: 'voice.failure.targetGone',
  accessibility_denied: 'voice.failure.accessibilityDenied',
  paste_failed: 'voice.failure.pasteFailed',
} as const;

/** What the failure card says: what happened, and how to go on where the catalog knows. */
export function failureText(
  failure: VoiceFailure | null,
  t: TFunction,
  language: Language,
): { title: string; hint: string } {
  const reason = failure?.reason;
  if (reason && reason !== 'service') return { title: t(TITLES[reason]), hint: '' };
  const code = failure?.code;
  if (reason === 'service' && isErrorCode(code)) {
    return describeError(
      { code, message: failure?.message ?? '', params: failure?.params ?? {} },
      language,
    );
  }
  return { title: t('voice.failure.generic'), hint: '' };
}
