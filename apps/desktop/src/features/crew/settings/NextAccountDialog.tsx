import { ArrowRightLeft } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import styles from './NextAccountDialog.module.css';

/**
 * Asked before work goes on with the next Codex account by itself: what then happens, what OpenAI's
 * terms say of it, and what it may cost. Leaving it changes nothing.
 */
export function NextAccountDialog({
  isOpen,
  onOpenChange,
  onConfirm,
}: {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  const aboutId = useId();
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      icon={<ArrowRightLeft />}
      title={t('crewLineup.project.nextAccount.ask')}
      describedBy={aboutId}
      hasFixedActions
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            onPress={() => {
              close();
              onConfirm();
            }}
          >
            {t('crewLineup.project.nextAccount.confirm')}
          </Button>
        </>
      )}
    >
      <div id={aboutId} className={styles.about}>
        <dl className={styles.does}>
          <dt>{t('crewLineup.leads')}</dt>
          <dd>{t('crewLineup.project.nextAccount.leads')}</dd>
          <dt>{t('crewLineup.members')}</dt>
          <dd>{t('crewLineup.project.nextAccount.members')}</dd>
        </dl>
        <p>{t('crewLineup.project.nextAccount.within')}</p>
        <p className={styles.terms}>{t('crewLineup.project.nextAccount.terms')}</p>
        <p>{t('crewLineup.project.nextAccount.yours')}</p>
      </div>
    </AlertDialog>
  );
}
