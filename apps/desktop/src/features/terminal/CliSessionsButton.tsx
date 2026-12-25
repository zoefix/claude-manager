import { SquareTerminal, Terminal } from 'lucide-react';
import { Button as AriaButton, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { isKnownProvider, providerName } from '@/features/claudeChat/provider';
import { useSessions } from '@/ipc/queries';
import type { InstanceView, Provider, SessionInfo } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { useFormat, useNow } from '@/lib/useFormat';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import styles from './CliSessionsButton.module.css';

/** Whose own program the session runs; null for a shell and any other command. */
function programIn({ kind, provider }: SessionInfo): Provider | null {
  if (kind === 'claude') return 'claude';
  return isKnownProvider(provider) ? provider : null;
}

/** The tab bar's end: how many sessions run from the Mac's own terminals, listed on click. */
export function CliSessionsButton({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  const { data: sessions } = useSessions(view.instance.id);
  const cli = (sessions ?? []).filter((session) => session.client === 'cli');
  if (cli.length === 0) return null;
  const label = t('tabs.cliSessions', { count: cli.length });
  return (
    <DialogTrigger>
      <Tooltip content={label}>
        <AriaButton className={styles.button} aria-label={label}>
          <Terminal aria-hidden="true" />
          <span className={styles.count} aria-hidden="true">
            {cli.length}
          </span>
        </AriaButton>
      </Tooltip>
      <Popover
        placement="bottom end"
        aria-label={t('tabs.cliSessionsTitle')}
        className={styles.popover}
      >
        <h2 className={styles.title}>{t('tabs.cliSessionsTitle')}</h2>
        <ul className={styles.list}>
          {cli.map((session) => {
            const program = programIn(session);
            return (
              <li key={session.id} className={styles.session}>
                <span className={styles.icon} aria-hidden="true">
                  {program ? <ProviderIcon provider={program} /> : <SquareTerminal />}
                </span>
                <span className={styles.text}>
                  <span className={styles.path} title={tildePath(session.cwd)}>
                    {tildePath(session.cwd)}
                  </span>
                  <span className={styles.meta}>
                    {program ? providerName(program) : t('tabs.sessionKindShell')}
                    {' · '}
                    <span className="mono">{session.origin}</span>
                    {' · '}
                    {t('tabs.startedAgo', { time: format.relative(session.startedAt, now) })}
                  </span>
                </span>
              </li>
            );
          })}
        </ul>
      </Popover>
    </DialogTrigger>
  );
}
