import { useNavigate } from '@tanstack/react-router';
import { BotMessageSquare, Bug, FolderSearch, Lightbulb, ShieldCheck } from 'lucide-react';
import { type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { ClaudeFeedback, ClaudeFeedbackImage } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { InlineError } from '@/ui/InlineError';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import styles from './ClaudeReportSheet.module.css';
import { SentFileList } from './SentFileList';
import { useClaudeReport } from './useClaudeReports';

/** Exactly what an account's Claude sent by itself: its text, screenshots and files. Read-only. */
export function ClaudeReportSheet({ isOpen, onOpenChange, id }: ModalProps & { id: string }) {
  const { t } = useTranslation();
  const format = useFormat();
  const navigate = useNavigate();
  const report = useClaudeReport(id);
  const data = report.data;
  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="large"
      leading={
        <span className={styles.badge} aria-hidden="true">
          <BotMessageSquare />
        </span>
      }
      title={t('feedback.claude.sheet.title')}
      description={
        data
          ? t('feedback.claude.sheet.description', {
              account: data.summary.account,
              time: format.dateTime(data.summary.sentAt),
            })
          : undefined
      }
      footer={(close) => (
        <>
          <Button
            variant="plain"
            onPress={() => {
              close();
              void navigate({ to: '/mcp' });
            }}
          >
            {t('feedback.claude.sheet.manage')}
          </Button>
          <Button variant="primary" onPress={close} autoFocus>
            {t('common.done')}
          </Button>
        </>
      )}
    >
      {data ? (
        <Report report={data} />
      ) : report.isError ? (
        <InlineError
          tone="warn"
          title={t('feedback.claude.sheet.missing')}
          details={(() => {
            const error = toApiError(report.error);
            return { code: error.code, message: error.message };
          })()}
        />
      ) : (
        <div className={styles.loading} role="status">
          <Spinner size="small" />
          <span>{t('feedback.claude.sheet.loading')}</span>
        </div>
      )}
    </Sheet>
  );
}

function Report({ report }: { report: ClaudeFeedback }) {
  const { t } = useTranslation();
  const host = useHost();
  const { data: instances = [] } = useInstances();
  const { summary } = report;
  const account = instances.find((view) => view.instance.id === summary.instance);
  const grouped = `${summary.reference.slice(0, 4)} ${summary.reference.slice(4)}`;
  return (
    <div className={styles.report}>
      <dl className={styles.meta}>
        <div className={styles.fact}>
          <dt className={styles.factLabel}>{t('feedback.kind.label')}</dt>
          <dd className={styles.kind} data-kind={summary.kind}>
            {summary.kind === 'bug' ? <Bug aria-hidden="true" /> : <Lightbulb aria-hidden="true" />}
            {t(`feedback.kind.${summary.kind}`)}
          </dd>
        </div>
        <div className={styles.fact}>
          <dt className={styles.factLabel}>{t('feedback.claude.sheet.account')}</dt>
          <dd className={styles.factValue}>
            {account
              ? t('feedback.account.option', {
                  name: summary.account,
                  command: commandOf(account),
                })
              : summary.account}
          </dd>
        </div>
        <div className={styles.fact}>
          <dt className={styles.factLabel}>{t('feedback.sent.reference')}</dt>
          <dd className={styles.reference}>
            <span className={`${styles.referenceValue} selectable`}>
              <span aria-hidden="true">{grouped}</span>
              <span className="visually-hidden">{summary.reference.split('').join(' ')}</span>
            </span>
            <CopyButton
              size="small"
              variant="plain"
              label={t('feedback.sent.copy')}
              onCopy={async () => {
                await host.copyText(summary.reference);
                showToast({ title: t('feedback.sent.copied'), tone: 'success' });
              }}
            />
          </dd>
        </div>
      </dl>

      <Section title={t('feedback.summaryLabel')}>
        <p className={`${styles.summary} selectable`}>{summary.title}</p>
      </Section>
      <Section title={t('feedback.detailsLabel')}>
        <div className={`${styles.description} selectable`}>{report.description}</div>
      </Section>
      {report.images.length > 0 && (
        <Section
          title={t('feedback.screenshots.label')}
          aside={t('feedback.claude.sheet.count', { count: report.images.length })}
        >
          <ul className={styles.shots}>
            {report.images.map((image, index) => (
              <Shot key={image.path} image={image} index={index} />
            ))}
          </ul>
        </Section>
      )}
      <Section title={t('feedback.claude.sheet.files')}>
        {report.items.length > 0 ? (
          <SentFileList items={report.items} instances={instances} />
        ) : (
          <p className={styles.none}>{t('feedback.claude.sheet.noFiles')}</p>
        )}
      </Section>
      <div className={styles.privacy}>
        <ShieldCheck aria-hidden="true" className={styles.shield} />
        <p>{t('feedback.claude.sheet.privacy')}</p>
      </div>
    </div>
  );
}

function Section({
  title,
  aside,
  children,
}: {
  title: string;
  aside?: string;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className={styles.section} aria-labelledby={id}>
      <div className={styles.sectionHeader}>
        <h3 id={id} className={styles.sectionTitle}>
          {title}
        </h3>
        {aside && <span className={styles.aside}>{aside}</span>}
      </div>
      {children}
    </section>
  );
}

function Shot({ image, index }: { image: ClaudeFeedbackImage; index: number }) {
  const { t } = useTranslation();
  const host = useHost();
  const format = useFormat();
  const size = t('feedback.claude.sheet.dimensions', {
    width: image.width,
    height: image.height,
  });
  return (
    <li className={styles.shot}>
      <figure className={styles.figure}>
        <div className={styles.frame} style={{ aspectRatio: `${image.width} / ${image.height}` }}>
          {image.preview ? (
            <img
              className={styles.picture}
              src={image.preview}
              alt={t('feedback.claude.sheet.screenshotAlt', { number: index + 1, size })}
              draggable={false}
            />
          ) : (
            <span className={styles.unavailable}>{t('feedback.claude.sheet.noPreview')}</span>
          )}
        </div>
        <figcaption className={styles.caption}>
          <span>
            {size} · {format.bytes(image.size)}
          </span>
          <Button
            size="small"
            variant="plain"
            icon={<FolderSearch />}
            onPress={() => void host.revealInFinder(image.path)}
          >
            {t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder')}
          </Button>
        </figcaption>
      </figure>
    </li>
  );
}
