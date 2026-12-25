import { useTranslation } from 'react-i18next';
import type { Provider } from '@/ipc/types';
import { ICON_XS } from '../kit/icons';
import { ProviderIcon } from '../ProviderIcon';
import { providerName } from '../provider';
import styles from './SessionCard.module.css';

/** Whom a sub-session is handed to, said only where that is not its parent's agent (`otherAgent`). */
export function WithAgent({ agent }: { agent: Provider }) {
  const { t } = useTranslation();
  return (
    <span className={styles.chip}>
      <ProviderIcon {...ICON_XS} provider={agent} isTinted />
      {t('subSession.with', { agent: providerName(agent) })}
    </span>
  );
}
