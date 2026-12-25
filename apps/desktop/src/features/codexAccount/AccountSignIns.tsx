import { useNavigate } from '@tanstack/react-router';
import { CircleAlert, CircleUser } from 'lucide-react';
import { Fragment, type ReactNode, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountLogin } from '@/features/accounts/AccountLogin';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView, Provider } from '@/ipc/types';
import { useShortOfRoom } from '@/lib/useShortOfRoom';
import { Tooltip } from '@/ui/Tooltip';
import styles from './AccountSignIns.module.css';
import { codexStage, codexStatusOf } from './codexModel';
import { codexStanding, codexWho } from './codexText';

const SIGN_INS: Record<Provider, (view: InstanceView) => ReactNode> = {
  claude: ({ status }) => <AccountLogin status={status} />,
  codex: (view) => <CodexLogin view={view} />,
};

/** Who an account is signed in as: with more than one agent, a line for each under its name. */
export function AccountSignIns({ view }: { view: InstanceView }) {
  const providers = providersOf(view.instance);
  const [only] = providers;
  if (only && providers.length === 1) return SIGN_INS[only](view);
  return <SeveralSignIns view={view} providers={providers} />;
}

/** The names leave their room to whoever is signed in, together, before anybody is cut. */
function SeveralSignIns({
  view,
  providers,
}: {
  view: InstanceView;
  providers: readonly Provider[];
}) {
  const list = useRef<HTMLDListElement>(null);
  useShortOfRoom(list);
  return (
    <dl ref={list} className={styles.several}>
      {providers.map((provider) => (
        <Fragment key={provider}>
          <dt className={styles.provider}>
            <ProviderMark provider={provider} slot={view.instance.slot} />
            <span className={styles.name}>{providerName(provider)}</span>
          </dt>
          <dd className={styles.signIn}>{SIGN_INS[provider](view)}</dd>
        </Fragment>
      ))}
    </dl>
  );
}

/**
 * Says whose it is where the name gave way. It stands above the row's own link, or the mouse would
 * never reach it, and leads to the same place.
 */
function ProviderMark({ provider, slot }: { provider: Provider; slot: number }) {
  const navigate = useNavigate();
  const mark = useRef<HTMLButtonElement>(null);
  const [isNamed, setIsNamed] = useState(false);
  const name = (isOpen: boolean) =>
    setIsNamed(isOpen && mark.current?.closest('[data-short]') !== null);
  return (
    <span className={styles.mark} aria-hidden="true">
      <Tooltip content={providerName(provider)} isOpen={isNamed} onOpenChange={name}>
        <Button
          ref={mark}
          className={styles.open}
          excludeFromTabOrder
          onPress={() => void navigate({ to: '/accounts/$slot', params: { slot } })}
        >
          <ProviderIcon provider={provider} isTinted />
        </Button>
      </Tooltip>
    </span>
  );
}

function CodexLogin({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const who = codexWho(t, codexStatusOf(view).signIn);
  const standing = codexStanding(t, view, false);
  const hasEnded = codexStage(view) === 'ended';
  const said = who ?? standing.title;
  const title = hasEnded ? `${said}${t('common.listSeparator')}${standing.state?.text}` : said;
  return (
    <p
      className={styles.login}
      data-signed-in={who !== null || undefined}
      data-ended={hasEnded || undefined}
      title={title}
    >
      {hasEnded ? <CircleAlert aria-hidden="true" /> : <CircleUser aria-hidden="true" />}
      <span className={styles.who} aria-hidden="true">
        {said}
      </span>
      <span className="visually-hidden">{title}</span>
    </p>
  );
}
