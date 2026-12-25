import { useContext } from 'react';
import { useTranslation } from 'react-i18next';
import { type DialogRequest, useDialogs } from '@/app/dialogs';
import { awaitsCodexSignIn } from '@/features/codexAccount/codexModel';
import { enginesOf, needOf, resolveEngine } from '@/features/engines/engineModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView, Provider } from '@/ipc/types';
import { ChatButton } from '../kit/ChatButton';
import { providerName } from '../provider';
import { ReadOnlyContext } from '../stopped/readOnly';
import styles from './SessionCard.module.css';

/** Where the person signs in to each agent of an account; null once somebody has. */
const WAYS: Record<Provider, (view: InstanceView) => DialogRequest | null> = {
  claude: ({ instance, status }) => {
    const engines = enginesOf(status);
    const engine = resolveEngine(engines, undefined, instance.engine);
    return needOf(engines, engine) && { kind: 'engineSignIn', instanceId: instance.id, engine };
  },
  codex: (view) =>
    awaitsCodexSignIn(view) ? { kind: 'codexSignIn', instanceId: view.instance.id } : null,
};

/** The way to sign in to the agent a sub-session could not start for, as long as that is needed. */
export function SignInWay({ tabId, agent }: { tabId: string; agent: Provider }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const isReadOnly = useContext(ReadOnlyContext);
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const view = useInstanceBySlot(slot ?? -1);
  const way = view && !isReadOnly ? WAYS[agent](view) : null;
  if (!way) return null;
  return (
    <span className={styles.recordEnd}>
      <ChatButton size="small" onPress={() => dialogs.open(way)}>
        {t('subSession.record.signIn', { agent: providerName(agent) })}
      </ChatButton>
    </span>
  );
}
