import {
  Building2,
  CreditCard,
  EyeOff,
  Folder,
  Gauge,
  Power,
  ShieldAlert,
  Sparkle,
  Tag,
} from 'lucide-react';
import { useId } from 'react';
import { Button, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import type { InstanceStatus, ReceiverPluginStatus } from '@/ipc/types';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import { DesktopAppIcon } from './desktop/desktopIcon';
import styles from './MonitoredBadge.module.css';
import { failedPlugins, ReceiverPlugins } from './ReceiverPlugins';

type MonitoredScope = 'account' | 'desktop';

/**
 * What of the account is reported: the whole of it as a seat's, only the conversations of a Claude
 * Desktop on a seat (Claude Code being signed in to an account that is none), or nothing.
 */
export function monitoredScope(
  status: Pick<InstanceStatus, 'monitored' | 'desktopMonitored'>,
): MonitoredScope | null {
  if (status.monitored) return 'account';
  return status.desktopMonitored ? 'desktop' : null;
}

const REPORTED = [
  { key: 'power', Icon: Power },
  { key: 'work', Icon: Sparkle },
  { key: 'refusals', Icon: ShieldAlert },
  { key: 'folders', Icon: Folder },
  { key: 'usage', Icon: Gauge },
  { key: 'plan', Icon: CreditCard },
  { key: 'versions', Icon: Tag },
] as const;
/** Of one conversation there is no more than this to report. */
const REPORTED_OF_DESKTOP: ReadonlySet<string> = new Set(['work', 'refusals', 'folders', 'usage']);

/**
 * 「團隊納管」 beside the name of an account whose Claude seat reports its use to the account
 * provider; pressing it says exactly what goes to the provider and what does not, and which
 * plugins the provider has installed. A failed plugin turns the badge a quiet amber. Where only
 * Claude Desktop's conversations are reported it says that instead. Nothing of Codex is.
 */
export function MonitoredBadge({
  status,
}: {
  status: Pick<InstanceStatus, 'monitored' | 'desktopMonitored' | 'receiverPlugins' | 'codex'>;
}) {
  const { t } = useTranslation();
  const scope = monitoredScope(status);
  if (scope === null) return null;
  const plugins = status.receiverPlugins ?? [];
  const isDesktop = scope === 'desktop';
  const title = isDesktop ? t('monitoring.desktopOnly.title') : t('monitoring.title');
  const Icon = isDesktop ? DesktopAppIcon : Building2;
  const failed = failedPlugins(plugins);
  const separator = t('common.listSeparator');
  const summary = [
    title,
    ...(failed > 0 ? [t('monitoring.plugins.problem', { count: failed })] : []),
  ].join(separator);
  return (
    <DialogTrigger>
      <Tooltip content={summary}>
        <Button
          className={styles.badge}
          data-warn={failed > 0 || undefined}
          aria-label={`${summary}${separator}${t('monitoring.show')}`}
        >
          <Icon aria-hidden="true" className={styles.icon} />
          <span className={styles.text}>
            {isDesktop ? t('monitoring.desktopOnly.badge') : t('monitoring.badge')}
          </span>
        </Button>
      </Tooltip>
      <Popover placement="bottom start" aria-label={title} className={styles.popover}>
        <MonitoringDetails
          title={title}
          isDesktop={isDesktop}
          hasCodex={status.codex !== undefined}
          plugins={plugins}
        />
      </Popover>
    </DialogTrigger>
  );
}

function MonitoringDetails({
  title,
  isDesktop,
  hasCodex,
  plugins,
}: {
  title: string;
  isDesktop: boolean;
  hasCodex: boolean;
  plugins: readonly ReceiverPluginStatus[];
}) {
  const { t } = useTranslation();
  const reportedId = useId();
  const Icon = isDesktop ? DesktopAppIcon : Building2;
  const reported = REPORTED.filter(({ key }) => !isDesktop || REPORTED_OF_DESKTOP.has(key));
  return (
    <div className={styles.details}>
      <header className={styles.heading}>
        <span className={styles.glyph} aria-hidden="true">
          <Icon className={styles.glyphIcon} />
        </span>
        <div className={styles.headingText}>
          <h2 className={styles.title}>{title}</h2>
          <p className={styles.lead}>
            {isDesktop ? t('monitoring.desktopOnly.managedBy') : t('monitoring.managedBy')}
          </p>
        </div>
      </header>
      <section className={styles.reported} aria-labelledby={reportedId}>
        <h3 id={reportedId} className={styles.listLabel}>
          {isDesktop ? t('monitoring.desktopOnly.reported') : t('monitoring.reported')}
        </h3>
        <ul className={styles.list}>
          {reported.map(({ key, Icon }) => (
            <li key={key} className={styles.item}>
              <Icon aria-hidden="true" className={styles.itemIcon} />
              <span>{t(`monitoring.${key}`)}</span>
            </li>
          ))}
        </ul>
      </section>
      <p className={styles.private}>
        <EyeOff aria-hidden="true" className={styles.privateIcon} />
        <span>
          {isDesktop ? t('monitoring.desktopOnly.notReported') : t('monitoring.notReported')}
        </span>
      </p>
      {!isDesktop && (
        <p className={styles.note}>
          <DesktopAppIcon aria-hidden="true" className={styles.privateIcon} />
          <span>{t('monitoring.desktopApp')}</span>
        </p>
      )}
      {hasCodex && (
        <p className={styles.note}>
          <ProviderIcon provider="codex" className={styles.privateIcon} />
          <span>{t('monitoring.codex')}</span>
        </p>
      )}
      <ReceiverPlugins plugins={plugins} />
    </div>
  );
}

/** The quiet mark a sidebar row has room for; the row's accessible name says the rest. */
export function MonitoredMark() {
  return (
    <span className={styles.mark}>
      <Building2 aria-hidden="true" className={styles.markIcon} />
    </span>
  );
}
