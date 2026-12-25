import { ShieldAlert, Undo2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { isWindows } from '@/lib/platform';
import { fieldStyles } from '@/ui/FieldParts';
import { IconButton } from '@/ui/IconButton';
import styles from './ProxyLinkSummary.module.css';
import { ProxyProtocolTag } from './ProxyProtocolTag';
import { proxyAddress } from './proxyLink';
import { useProxyDetail } from './useProxyDetail';
import type { ProxyLinkSummary as Summary } from './useProxyDraft';

export interface ProxyLinkSummaryProps {
  summary: Summary;
  /** A saved proxy: a new link replaces its saved one. */
  editing: boolean;
  /** The saved one's link is not on this computer. */
  isNotStored?: boolean;
  size?: 'regular' | 'large';
  /** Drops the link pasted now; absent for the saved one. */
  onRemove?: () => void;
}

/**
 * Where the SOCKS5 fields would be: the server a link describes, never its secrets. A link
 * pasted now can be dropped again; a saved one stays with the background service.
 */
export function ProxyLinkSummary({
  summary,
  editing,
  isNotStored,
  size,
  onRemove,
}: ProxyLinkSummaryProps) {
  const { t } = useTranslation();
  const detail =
    useProxyDetail(summary.detail) ??
    (summary.hasCredentials ? t('proxies.editor.withCredentials') : null);
  const replacesSaved = editing && summary.isNew;
  let note: string | null = null;
  if (replacesSaved) note = t('proxies.editor.linkReplaced');
  else if (isNotStored) note = t('proxies.editor.linkNotStored');
  else if (!summary.isNew) {
    note = t(isWindows() ? 'proxies.editor.windows.linkStored' : 'proxies.editor.linkStored');
  }

  return (
    <div className={styles.server}>
      <span className={fieldStyles.label}>{t('proxies.editor.server')}</span>
      <div
        className={styles.card}
        data-size={size}
        data-new={summary.isNew || undefined}
        data-removable={onRemove ? true : undefined}
      >
        <ProxyProtocolTag protocol={summary.protocol} size="regular" />
        <div className={styles.text}>
          <span className={styles.address}>{proxyAddress(summary.host, summary.port)}</span>
          {detail && <span className={styles.detail}>{detail}</span>}
        </div>
        {onRemove && (
          <IconButton
            size="small"
            className={styles.remove}
            label={t(replacesSaved ? 'proxies.editor.keepSavedLink' : 'proxies.editor.removeLink')}
            icon={replacesSaved ? <Undo2 /> : <X />}
            onPress={onRemove}
          />
        )}
      </div>
      {note && <p className={styles.note}>{note}</p>}
      {summary.unencrypted && (
        <p className={styles.warning}>
          <ShieldAlert aria-hidden="true" />
          <span>{t('proxies.editor.insecure')}</span>
        </p>
      )}
    </div>
  );
}
