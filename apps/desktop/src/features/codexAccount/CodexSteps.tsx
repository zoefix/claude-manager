import { ExternalLink } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { type StartupStep, StartupSteps, stepStatus } from '@/features/workspace/StartupPanel';
import { useHost } from '@/ipc/DaemonProvider';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { classNames } from '@/ui/classNames';
import styles from './CodexSteps.module.css';
import type { CodexSignInFlow } from './useCodexSignIn';

/** Read out one character at a time, not as a word. */
const spelled = (code: string) => [...code].join(' ');

/** The code to type into OpenAI's page, and the way to that page. */
function CodeToEnter({ code, onOpenPage }: { code: string; onOpenPage: () => void }) {
  const { t } = useTranslation();
  const host = useHost();
  return (
    <div className={styles.extra}>
      <div className={styles.code}>
        <span className={classNames(styles.characters, 'selectable')} aria-hidden="true">
          {code}
        </span>
        <span className="visually-hidden">
          {t('codex.account.signIn.codeIs', { code: spelled(code) })}
        </span>
        <CopyButton
          size="small"
          label={t('codex.account.signIn.copyCode')}
          onCopy={() => host.copyText(code)}
        />
      </div>
      <Button size="small" variant="primary" icon={<ExternalLink />} onPress={onOpenPage}>
        {t('codex.account.signIn.openCodePage')}
      </Button>
      <p className={styles.note}>{t('codex.account.signIn.codeFirst')}</p>
    </div>
  );
}

/**
 * Signing Codex in, step by step: OpenAI's page opens in the account's Chrome inside its sandbox,
 * which is installed first where it is missing, and the person signs in there. Where that page
 * can't find its way back, a code does it.
 */
export function CodexSteps({
  view,
  signIn,
  onCancel,
}: {
  view: InstanceView;
  signIn: CodexSignInFlow;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const { way, step } = signIn;
  const isCode = way === 'deviceCode';
  const isWaiting = step?.kind === 'waiting';
  const code = isWaiting ? step.userCode : undefined;
  const isStarting = view.status.state.kind !== 'running';
  const preparing =
    step?.kind === 'starting' && step.isPreparingBrowser
      ? t('engine.auth.preparingBrowser')
      : isStarting
        ? t('phaseDetail.startingLinux')
        : null;
  const current = isWaiting && (!isCode || code !== undefined) ? 1 : 0;
  const labels = isCode
    ? [t('codex.account.signIn.getCode'), t('codex.account.signIn.enterCode')]
    : [t('engine.auth.openCli'), t('codex.account.signIn.finish')];
  const steps: StartupStep[] = [
    {
      id: 'open',
      label: labels[0] ?? '',
      status: stepStatus(0, current),
      extra: preparing ? <p className={styles.note}>{preparing}</p> : undefined,
    },
    {
      id: 'finish',
      label: labels[1] ?? '',
      status: stepStatus(1, current),
      extra:
        code !== undefined ? (
          <CodeToEnter code={code} onOpenPage={signIn.openPage} />
        ) : (
          <p className={styles.note}>{t('codex.account.signIn.byItself')}</p>
        ),
    },
  ];
  const said =
    code !== undefined
      ? t('codex.account.signIn.codeIs', { code: spelled(code) })
      : (preparing ?? labels[current]);
  return (
    <div className={styles.steps}>
      <StartupSteps steps={steps} label={t('codex.account.signIn.steps')} />
      <div className={styles.actions}>
        {isWaiting && !isCode && (
          <Button size="small" variant="plain" icon={<ExternalLink />} onPress={signIn.openPage}>
            {t('engine.auth.reopen')}
          </Button>
        )}
        {isWaiting && (
          <Button
            size="small"
            variant="plain"
            onPress={() => signIn.start(isCode ? 'browser' : 'deviceCode')}
          >
            {t(isCode ? 'codex.account.signIn.useChrome' : 'codex.account.signIn.useCode')}
          </Button>
        )}
        <Button size="small" variant="plain" onPress={onCancel}>
          {t('common.cancel')}
        </Button>
      </div>
      <p className="visually-hidden" role="status">
        {said}
      </p>
    </div>
  );
}
