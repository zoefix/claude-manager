import { CircleAlert, Hourglass } from 'lucide-react';
import { type ComponentType, type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { Provider } from '@/ipc/types';
import transcript from '../ChatTranscript.module.css';
import type { ChatItem } from '../chatModel';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { useLimitWords } from '../limit/useLimit';
import { programName, providerName, takesCommands } from '../provider';
import { useAgentName, useTabProvider } from '../tabProvider';
import { ExpandButton } from '../tools/ExpandButton';
import styles from './TurnErrorRow.module.css';
import { isKeyRefused, passes, type TurnErrorKind } from './turnErrors';
import { useCodexSignInAgain } from './useCodexSignInAgain';
import { useGoOn } from './useGoOn';
import { type SignInAgain, useSignInAgain } from './useSignInAgain';

interface RowProps {
  tabId?: string | undefined;
  item: Extract<ChatItem, { kind: 'notice' }>;
  /** Left out where the conversation has no terminal. */
  onShowTerminal?: (() => void) | undefined;
}

/**
 * A turn that ended in an error this app knows: what it means and what to do, with the program's
 * own words folded away. Trouble that passes can be gone on from right here.
 */
export function TurnErrorRow({ kind, ...props }: RowProps & { kind: TurnErrorKind }) {
  const SignInRow = SIGN_IN_ROWS[useTabProvider(props.tabId)];
  return kind === 'signIn' ? <SignInRow {...props} /> : <PlainRow {...props} kind={kind} />;
}

function PlainRow({
  tabId,
  item,
  kind,
}: Omit<RowProps, 'onShowTerminal'> & { kind: Exclude<TurnErrorKind, 'signIn'> }) {
  const { t } = useTranslation();
  const hint = useId();
  const limit = useLimitWords(item.limit ?? null, tabId);
  const { isOffered, isAsked, goOn } = useGoOn(tabId, item.id);
  const canGoOn = isOffered && passes(kind);
  const provider = useTabProvider(tabId);
  const names = { name: providerName(provider), program: programName(provider) };
  const said = () => {
    if (kind === 'limit') return limit;
    const isShortened = kind === 'overLength' && !takesCommands(provider);
    return isShortened
      ? t('codex.chat.turnFailed.overLength', names)
      : t(`chat.turnFailed.${kind}`, names);
  };
  return (
    <Row item={item} kind={kind} said={said()} hint={canGoOn ? hint : null}>
      {canGoOn && (
        <button
          type="button"
          className={transcript.errorAction}
          data-primary
          aria-describedby={hint}
          disabled={isAsked}
          onClick={() => void goOn()}
        >
          {t('common.continue')}
        </button>
      )}
    </Row>
  );
}

type GoOn = ReturnType<typeof useGoOn>;

function ClaudeSignInRow(props: RowProps) {
  const goOn = useGoOn(props.tabId, props.item.id);
  const tabId = isKeyRefused(props.item.detail) ? undefined : props.tabId;
  return <SignInRow {...props} goOn={goOn} again={useSignInAgain(tabId, goOn.isLast)} />;
}

function CodexSignInRow(props: RowProps) {
  const goOn = useGoOn(props.tabId, props.item.id);
  return <SignInRow {...props} goOn={goOn} again={useCodexSignInAgain(props.tabId, goOn.isLast)} />;
}

/** Each agent is signed in on its own, and one may well be while the other is not. */
const SIGN_IN_ROWS: Readonly<Record<Provider, ComponentType<RowProps>>> = {
  claude: ClaudeSignInRow,
  codex: CodexSignInRow,
};

/** Its sign-in ended: signing in again right here, and then on from here. */
function SignInRow({
  tabId,
  item,
  onShowTerminal,
  goOn: { isLast, isOffered, isAsked, goOn },
  again,
}: RowProps & { goOn: GoOn; again: SignInAgain | null }) {
  const { t } = useTranslation();
  const hint = useId();
  const name = useAgentName(tabId);
  const isReady = again?.isReady === true;
  const asksSignIn = isLast && again?.isNeeded === true;
  const canGoOn = isOffered && isReady;
  const offersTerminal = onShowTerminal !== undefined && (isLast || !isReady);
  return (
    <Row
      item={item}
      kind="signIn"
      said={t(isReady ? 'chat.turnFailed.signedIn' : 'chat.turnFailed.signIn', { name })}
      hint={canGoOn ? hint : null}
    >
      {(asksSignIn || canGoOn || offersTerminal) && (
        <>
          {/* One button for both: the keyboard is still on it as the sign-in sheet goes. */}
          {(asksSignIn || canGoOn) && (
            <button
              type="button"
              className={transcript.errorAction}
              data-primary
              aria-describedby={canGoOn ? hint : undefined}
              disabled={isAsked}
              onClick={() => (asksSignIn ? again?.signIn() : void goOn())}
            >
              {t(asksSignIn ? 'chat.turnFailed.signInAgain' : 'common.continue')}
            </button>
          )}
          {offersTerminal && (
            <button type="button" className={transcript.errorAction} onClick={onShowTerminal}>
              {t('chat.showTerminal')}
            </button>
          )}
        </>
      )}
    </Row>
  );
}

function Row({
  item,
  kind,
  said,
  hint,
  children,
}: {
  item: RowProps['item'];
  kind: TurnErrorKind;
  said: ReactNode;
  /** The id of the line on how to go on, where that is offered. */
  hint: string | null;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const words = useId();
  useOpenOnFind(() => setIsOpen(true), item.id);
  const Glyph = kind === 'limit' ? Hourglass : CircleAlert;
  return (
    <div className={styles.row} data-item-id={item.id} data-kind={kind}>
      <Glyph {...ICON_SM} className={styles.glyph} />
      <div className={styles.words}>
        <p className={styles.said} role="alert">
          {said}
        </p>
        {hint && (
          <p id={hint} className={styles.hint}>
            {t('chat.turnFailed.goOnHint')}
          </p>
        )}
        {item.detail && (
          <div className={styles.fold}>
            <ExpandButton
              label={t('common.details')}
              isExpanded={isOpen}
              controls={words}
              onPress={() => setIsOpen((open) => !open)}
            />
          </div>
        )}
        {isOpen && item.detail && (
          <p id={words} className={styles.detail} lang="en">
            {item.detail}
          </p>
        )}
      </div>
      {children && <div className={styles.actions}>{children}</div>}
    </div>
  );
}
