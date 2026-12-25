import { useNavigate } from '@tanstack/react-router';
import { Check, ChevronDown, ChevronRight, Copy, RotateCw, SquareTerminal } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { Trans, useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { showToast } from '@/ui/Toast';
import { reconnectMcp, showChatPane } from '../chatActions';
import { useChatStore } from '../chatStore';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_XS } from '../kit/icons';
import { reconnectsInTurn } from '../provider';
import { useHasTabTerminal, useTabProvider } from '../tabProvider';
import styles from './McpServers.module.css';
import type { McpServerState } from './mcpProtocol';
import { canReconnect, countByStatus, errorDetail, isProblem, sortServers } from './mcpView';

const COPIED_MS = 1600;
/** An error past this many characters, or of several lines, opens on request. */
const LONG_ERROR_CHARS = 120;
const ALL = 'all';

interface Reconnects {
  /** The servers, or `all`, a reconnect is under way for. */
  busy: ReadonlySet<string>;
  start(server: string): void;
}

function useReconnects(tabId: string): Reconnects {
  const { t } = useTranslation();
  const hasTerminal = useHasTabTerminal(tabId);
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const isMounted = useRef(true);
  useEffect(() => {
    isMounted.current = true;
    return () => {
      isMounted.current = false;
    };
  }, []);
  const start = (server: string) => {
    setBusy((current) => new Set(current).add(server));
    const settle = () => {
      if (!isMounted.current) return;
      setBusy((current) => {
        const next = new Set(current);
        next.delete(server);
        return next;
      });
    };
    // How the server then stands comes with the desktop's next frame.
    void reconnectMcp(tabId, server).then(settle, () => {
      settle();
      // The tab closed meanwhile: nobody waits for it any more.
      if (!useChatStore.getState().chats[tabId]) return;
      showToast({
        title:
          server === ALL
            ? t('chat.mcp.reconnectAllFailed')
            : t('chat.mcp.reconnectFailed', { server }),
        description: t(
          hasTerminal ? 'chat.mcp.reconnectFailedLead' : 'codex.chat.mcp.reconnectFailedLead',
        ),
        tone: 'warn',
      });
    });
  };
  return { busy, start };
}

/** Copies `text`: a glyph with its name in a tooltip, or beside it where the name is shown. */
function CopyButton({
  text,
  label,
  showLabel = false,
}: {
  text: string;
  label: string;
  showLabel?: boolean;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const [isCopied, setIsCopied] = useState(false);
  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setIsCopied(false), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);
  const name = isCopied ? t('common.copied') : label;
  const button = (
    <Button
      className={styles.action}
      data-icon={!showLabel || undefined}
      aria-label={name}
      onPress={() => {
        void host.copyText(text);
        setIsCopied(true);
      }}
    >
      {isCopied ? <Check {...ICON_XS} /> : <Copy {...ICON_XS} />}
      {showLabel && name}
    </Button>
  );
  return showLabel ? button : <ChatTooltip content={name}>{button}</ChatTooltip>;
}

function Problem({
  server,
  isBusy,
  waitsForTurn,
  onReconnect,
  onShowTerminal,
}: {
  server: McpServerState;
  isBusy: boolean;
  waitsForTurn: boolean;
  onReconnect: () => void;
  onShowTerminal: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const [isFull, setIsFull] = useState(false);
  const detail = errorDetail(server);
  const isLong = detail.length > LONG_ERROR_CHARS || detail.includes('\n');
  const errorId = useId();
  const needsSignIn = server.status === 'needs_auth';
  const signIn = `codex mcp login ${server.name}`;
  return (
    <div className={styles.problem}>
      {needsSignIn && (
        <p className={styles.hint}>
          {onShowTerminal ? (
            t('chat.mcp.authHint')
          ) : (
            <Trans
              i18nKey="codex.chat.mcp.authHint"
              values={{ command: signIn }}
              components={{ code: <code className={styles.command} /> }}
            />
          )}
        </p>
      )}
      {detail && (
        <div className={styles.error}>
          <p
            id={errorId}
            className={styles.errorText}
            data-clamped={(isLong && !isFull) || undefined}
          >
            {detail}
          </p>
        </div>
      )}
      <div className={styles.actions}>
        {canReconnect(server.status) && (
          <Button className={styles.action} isDisabled={isBusy} onPress={onReconnect}>
            <RotateCw {...ICON_XS} className={styles.spin} data-spinning={isBusy || undefined} />
            {isBusy
              ? t(waitsForTurn ? 'chat.mcp.reconnectAfterTurn' : 'chat.mcp.reconnecting')
              : t('chat.mcp.reconnect')}
          </Button>
        )}
        {needsSignIn &&
          (onShowTerminal ? (
            <Button className={styles.action} onPress={onShowTerminal}>
              <SquareTerminal {...ICON_XS} />
              {t('chat.mcp.openTerminal')}
            </Button>
          ) : (
            <CopyButton text={signIn} label={t('codex.chat.mcp.copyCommand')} showLabel />
          ))}
        {isLong && (
          <Button
            className={styles.action}
            aria-expanded={isFull}
            aria-controls={errorId}
            onPress={() => setIsFull((current) => !current)}
          >
            {isFull ? t('chat.showLess') : t('chat.showMore')}
          </Button>
        )}
        {server.error && <CopyButton text={server.error} label={t('chat.mcp.copy')} />}
      </div>
    </div>
  );
}

function ServerRow({
  server,
  reconnects,
  waitsForTurn,
  onShowTerminal,
}: {
  server: McpServerState;
  reconnects: Reconnects;
  waitsForTurn: boolean;
  onShowTerminal: (() => void) | undefined;
}) {
  const { t } = useTranslation();
  const status = t(`chat.mcp.status.${server.status}`);
  const isBusy = reconnects.busy.has(server.name) || reconnects.busy.has(ALL);
  return (
    <li className={styles.server} data-status={server.status}>
      <div className={styles.line}>
        <span className={styles.dot} data-status={server.status} aria-hidden="true" />
        <span className={styles.name} title={server.name}>
          {server.name}
        </span>
        {server.source && (
          <span className={styles.source} title={t(`chat.mcp.sourceTitle.${server.source}`)}>
            {t(`chat.mcp.source.${server.source}`)}
          </span>
        )}
        {server.status === 'connected' ? (
          <span className={styles.state}>
            <span className={styles.hidden}>{status} </span>
            {server.tools === null ? status : t('chat.mcp.tools', { count: server.tools })}
          </span>
        ) : (
          <span className={styles.state} data-status={server.status}>
            {status}
          </span>
        )}
      </div>
      {isProblem(server.status) && (
        <Problem
          server={server}
          isBusy={isBusy}
          waitsForTurn={waitsForTurn}
          onReconnect={() => reconnects.start(server.name)}
          onShowTerminal={onShowTerminal}
        />
      )}
    </li>
  );
}

/**
 * The session's MCP servers in the usage panel: a count of each state, and, open, every server
 * with how it stands, where it is set and how many tools it gives. A server that failed shows
 * the CLI's own error and can be reconnected with the CLI's own `/mcp reconnect`.
 */
export function McpServers({
  tabId,
  onClose,
  isOpenAtFirst = false,
}: {
  tabId: string;
  onClose: () => void;
  /** Asked for by name (`/mcp`): every server shows, not only one that needs a look. */
  isOpenAtFirst?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const servers = useChatStore((state) => state.chats[tabId]?.mcpServers ?? null);
  const isRunning = useChatStore((state) => state.chats[tabId]?.isRunning === true);
  const waitsForTurn = !reconnectsInTurn(useTabProvider(tabId)) && isRunning;
  const reconnects = useReconnects(tabId);
  const hasTerminal = useHasTabTerminal(tabId);
  // Null until the person opens or closes it: it opens by itself while a server needs a look.
  const [choice, setChoice] = useState<boolean | null>(isOpenAtFirst ? true : null);
  const bodyId = useId();
  const sorted = sortServers(servers ?? []);
  const counts = countByStatus(sorted);
  const hasProblem = sorted.some((server) => isProblem(server.status));
  const isOpen = servers !== null && (choice ?? hasProblem);
  const retryable = sorted.filter((server) => canReconnect(server.status));
  const summary =
    servers === null
      ? t('chat.mcp.loading')
      : counts.length === 0
        ? t('chat.mcp.none')
        : new Intl.ListFormat(i18n.language, { type: 'conjunction' }).format(
            counts.map(({ status, count }) => t(`chat.mcp.count.${status}`, { count })),
          );

  const showTerminal = () => {
    onClose();
    showChatPane(tabId, 'terminal');
  };
  const manage = () => {
    onClose();
    void navigate({ to: '/mcp' });
  };

  return (
    <section className={styles.section} aria-label={t('chat.mcp.title')}>
      <Button
        className={styles.toggle}
        aria-label={t('chat.mcp.toggle', { summary })}
        aria-expanded={isOpen}
        aria-controls={isOpen ? bodyId : undefined}
        isDisabled={servers === null}
        onPress={() => setChoice(!isOpen)}
      >
        <span className={styles.heading}>
          <span className={styles.title}>{t('chat.mcp.title')}</span>
          {servers !== null && (
            <ChevronDown {...ICON_XS} className={styles.chevron} data-open={isOpen || undefined} />
          )}
        </span>
        <span className={styles.summary}>
          {counts.length === 0 && summary}
          {counts.map(({ status, count }) => (
            <span key={status} className={styles.count} data-status={status}>
              <span className={styles.dot} data-status={status} aria-hidden="true" />
              {t(`chat.mcp.count.${status}`, { count })}
            </span>
          ))}
        </span>
      </Button>
      {isOpen && (
        <div id={bodyId} className={styles.body}>
          {sorted.length > 0 && (
            <ul className={styles.list}>
              {sorted.map((server) => (
                <ServerRow
                  key={server.name}
                  server={server}
                  reconnects={reconnects}
                  waitsForTurn={waitsForTurn}
                  onShowTerminal={hasTerminal ? showTerminal : undefined}
                />
              ))}
            </ul>
          )}
          <div className={styles.footer}>
            {retryable.length > 1 && (
              <Button
                className={styles.action}
                isDisabled={reconnects.busy.has(ALL)}
                onPress={() => reconnects.start(ALL)}
              >
                <RotateCw
                  {...ICON_XS}
                  className={styles.spin}
                  data-spinning={reconnects.busy.has(ALL) || undefined}
                />
                {t('chat.mcp.reconnectAll')}
              </Button>
            )}
            <Button className={styles.manage} onPress={manage}>
              {t('chat.mcp.manage')}
              <ChevronRight {...ICON_XS} />
            </Button>
          </div>
        </div>
      )}
    </section>
  );
}
