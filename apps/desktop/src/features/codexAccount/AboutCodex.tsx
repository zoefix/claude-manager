import { Trans, useTranslation } from 'react-i18next';
import { InfoTip } from '@/ui/InfoTip';

/** What Codex is, whose account and quota it uses, and how to use an API key instead. */
export function AboutCodex() {
  const { t } = useTranslation();
  return (
    <InfoTip label={t('codex.account.aboutLabel')}>
      <p>{t('codex.account.about.what')}</p>
      <p>{t('codex.account.about.login')}</p>
      <p>
        <Trans i18nKey="codex.account.about.key" components={{ code: <code /> }} />
      </p>
    </InfoTip>
  );
}
