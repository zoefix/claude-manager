import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot, type StatusTone } from '@/ui/StatusDot';
import type { PermissionKind, VoiceAccess } from './shell';
import type { useVoiceAccess } from './useVoiceAccess';
import styles from './VoiceSettings.module.css';

type MicrophoneAccess = VoiceAccess['microphone'];
type AccessibilityAccess = VoiceAccess['accessibility'];

const MICROPHONE_TONE: Record<MicrophoneAccess, StatusTone> = {
  granted: 'ok',
  notDetermined: 'off',
  denied: 'danger',
  restricted: 'danger',
  unknown: 'off',
};

type Fix = 'grant' | 'openSettings' | null;

function microphoneFix(access: MicrophoneAccess): Fix {
  if (access === 'granted') return null;
  // Windows asks nothing itself: the privacy page is the only way.
  if (access === 'notDetermined' && !isWindows()) return 'grant';
  return 'openSettings';
}

const ACCESSIBILITY_TONE: Record<Exclude<AccessibilityAccess, 'notNeeded'>, StatusTone> = {
  granted: 'ok',
  denied: 'warn',
  unknown: 'off',
};

interface PermissionRowProps {
  kind: PermissionKind;
  label: string;
  status: string;
  tone: StatusTone;
  fix: Fix;
  isPending: boolean;
  onFix: (fix: 'grant' | 'openSettings') => void;
}

function PermissionRow({ label, status, tone, fix, isPending, onFix }: PermissionRowProps) {
  const { t } = useTranslation();
  const labelId = useId();
  const statusId = useId();
  const openSettings = t(
    isWindows()
      ? 'settings.voice.access.windows.openSettings'
      : 'settings.voice.access.openSettings',
  );
  return (
    <SettingsRow
      label={label}
      labelId={labelId}
      description={
        <span id={statusId} key={status} className={styles.state} data-tone={tone}>
          <StatusDot tone={tone} size="small" />
          {status}
        </span>
      }
    >
      {fix && (
        <Button
          size="small"
          variant={fix === 'grant' ? 'primary' : 'secondary'}
          className={styles.fix}
          aria-describedby={`${labelId} ${statusId}`}
          isPending={isPending}
          onPress={() => onFix(fix)}
        >
          {fix === 'grant' ? t('settings.voice.access.grant') : openSettings}
        </Button>
      )}
    </SettingsRow>
  );
}

export interface AccessGroupProps {
  access: ReturnType<typeof useVoiceAccess>;
}

/**
 * What voice input needs from the system: the microphone everywhere, and on the Mac
 * Accessibility, for the hotkey and for pasting into other apps.
 */
export function AccessGroup({
  access: { access, query, request, openSettings },
}: AccessGroupProps) {
  const { t } = useTranslation();
  const asking = request.isPending ? request.variables : null;
  const fix = (kind: PermissionKind) => (choice: 'grant' | 'openSettings') => {
    if (choice === 'grant') request.mutate(kind);
    else openSettings(kind);
  };

  if (!access) {
    return (
      <SettingsGroup title={t('settings.voice.access.title')}>
        <SettingsRow label={t('settings.voice.access.microphone')} aria-busy={!query.error}>
          {query.error ? (
            <span className={styles.state} data-tone="danger">
              {t('settings.voice.access.loadFailed')}
            </span>
          ) : (
            <span className={styles.placeholder} />
          )}
        </SettingsRow>
      </SettingsGroup>
    );
  }

  const { accessibility } = access;
  // macOS asks only the first time; after that, and when unknown, the settings page is the way.
  const accessibilityFix: Fix =
    accessibility === 'granted'
      ? null
      : accessibility === 'unknown' || (request.isSuccess && request.variables === 'accessibility')
        ? 'openSettings'
        : 'grant';
  return (
    <SettingsGroup title={t('settings.voice.access.title')}>
      <PermissionRow
        kind="microphone"
        label={t('settings.voice.access.microphone')}
        status={t(`settings.voice.access.microphoneStates.${access.microphone}`)}
        tone={MICROPHONE_TONE[access.microphone]}
        fix={microphoneFix(access.microphone)}
        isPending={asking === 'microphone'}
        onFix={fix('microphone')}
      />
      {/* Windows needs no such permission, whatever the shell said. */}
      {!isWindows() && accessibility !== 'notNeeded' && (
        <PermissionRow
          kind="accessibility"
          label={t('settings.voice.access.accessibility')}
          status={
            accessibility === 'denied'
              ? t('settings.voice.access.accessibilityMissing')
              : t(`settings.voice.access.microphoneStates.${accessibility}`)
          }
          tone={ACCESSIBILITY_TONE[accessibility]}
          fix={accessibilityFix}
          isPending={asking === 'accessibility'}
          onFix={fix('accessibility')}
        />
      )}
    </SettingsGroup>
  );
}
