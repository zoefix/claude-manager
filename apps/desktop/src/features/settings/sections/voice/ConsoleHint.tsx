import { ExternalLink } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { Button } from '@/ui/Button';
import styles from './VoiceSettings.module.css';

/** Where the new Volcengine console makes speech API keys. */
export const VOLCENGINE_KEYS_PAGE = 'https://console.volcengine.com/speech/new/setting/apikeys';

/** Under the recognition key: where to get one, and a link that opens it in the browser. */
export function ConsoleHint() {
  const { t } = useTranslation();
  const host = useHost();
  return (
    <span className={styles.hint}>
      <span>{t('settings.voice.asr.keyHint')}</span>
      <Button
        variant="plain"
        size="small"
        className={styles.externalLink}
        aria-label={t('settings.voice.asr.openConsoleLabel')}
        onPress={() => void host.openExternal(VOLCENGINE_KEYS_PAGE)}
      >
        {t('settings.voice.asr.openConsole')}
        <ExternalLink aria-hidden="true" />
      </Button>
    </span>
  );
}
