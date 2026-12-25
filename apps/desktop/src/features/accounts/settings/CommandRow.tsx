import { useTranslation } from 'react-i18next';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { useHost } from '@/ipc/DaemonProvider';
import { Chip } from '@/ui/Chip';
import { CopyButton } from '@/ui/CopyButton';
import { SettingsRow } from '@/ui/SettingsGroup';
import type { AccountCommand } from '../accountCommands';
import styles from './CommandRow.module.css';

/** What opens the account in this computer's terminal. Several are told apart by whose they are. */
export function CommandRow({ commands }: { commands: readonly AccountCommand[] }) {
  const { t } = useTranslation();
  const host = useHost();
  if (commands.length === 0) return null;
  const isOne = commands.length === 1;
  return (
    <SettingsRow label={t('accountSettings.command')}>
      <ul className={styles.commands}>
        {commands.map(({ provider, command }) => (
          <li key={provider} className={styles.command}>
            <Chip
              variant="command"
              icon={isOne ? undefined : <ProviderIcon provider={provider} isTinted />}
            >
              {command}
            </Chip>
            <CopyButton
              size="small"
              label={isOne ? t('account.copyCommand') : t('account.copyNamedCommand', { command })}
              onCopy={() => host.copyText(command)}
            />
          </li>
        ))}
      </ul>
    </SettingsRow>
  );
}
