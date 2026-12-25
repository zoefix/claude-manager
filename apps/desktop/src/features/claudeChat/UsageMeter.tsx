import { useEffect } from 'react';
import { Button, Dialog, DialogTrigger, Heading, Popover } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ContextBreakdown } from './ContextBreakdown';
import { refreshContext, refreshMcp, refreshUsage } from './chatActions';
import { useChatStore } from './chatStore';
import { formatTokens } from './format';
import { ChatTooltip } from './kit/ChatTooltip';
import { McpServers } from './mcp/McpServers';
import { useTabProvider } from './tabProvider';
import styles from './UsageMeter.module.css';
import {
  contextFigures,
  limitName,
  limitReached,
  resetCountdown,
  usageAtLimit,
} from './usageLimits';
import { useNow } from './useNow';

const RING_RADIUS = 6;
const RING_LENGTH = 2 * Math.PI * RING_RADIUS;
const RING_HIGH_PERCENT = 80;
const COUNTDOWN_TICK_MS = 15_000;
/** How often the open panel reads the MCP servers again. */
const MCP_POLL_MS = 4000;

function UsageRow({
  label,
  percent,
  isLimit,
  note,
  aside,
}: {
  label: string;
  percent: number | null;
  isLimit: boolean;
  note?: string;
  aside?: string | null;
}) {
  const { t } = useTranslation();
  const value = percent === null ? null : Math.max(0, Math.min(100, percent));
  return (
    <div className={styles.row} data-limit={isLimit || undefined}>
      <div className={styles.line}>
        <span className={styles.label}>{label}</span>
        <span className={styles.value}>
          {value === null ? '—' : t('chat.usage.used', { percent: Math.round(value) })}
        </span>
      </div>
      <div
        className={styles.bar}
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={value ?? undefined}
      >
        {value ? <span className={styles.fill} style={{ width: `${value}%` }} /> : null}
      </div>
      {note && (
        <div className={styles.note}>
          <span>{note}</span>
          {aside && <span className={styles.countdown}>{aside}</span>}
        </div>
      )}
    </div>
  );
}

/** The conversation's usage, context and MCP servers; `opensMcp` shows every server at once. */
export function UsagePanel({
  tabId,
  onClose,
  opensMcp = false,
}: {
  tabId: string;
  onClose: () => void;
  opensMcp?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const provider = useTabProvider(tabId);
  const usage = useChatStore((state) => state.chats[tabId]?.usage ?? null);
  const context = useChatStore((state) => state.chats[tabId]?.context ?? null);
  const now = useNow(true, COUNTDOWN_TICK_MS);
  const figures = contextFigures(usage, context);
  const buffer = context?.categories.find((category) => category.kind === 'buffer')?.tokens;

  useEffect(() => {
    refreshUsage(tabId);
    refreshContext(tabId);
    refreshMcp(tabId);
    // A server may drop or come back while the session is idle, which nothing else tells.
    const timer = window.setInterval(() => refreshMcp(tabId), MCP_POLL_MS);
    return () => window.clearInterval(timer);
  }, [tabId]);

  const resetDate = (value: string) => {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return '';
    return new Intl.DateTimeFormat(i18n.language, {
      weekday: 'short',
      month: 'short',
      day: 'numeric',
      hour: 'numeric',
      minute: '2-digit',
    }).format(date);
  };
  return (
    <>
      <Heading slot="title" className={styles.title}>
        {t('chat.usage.title')}
      </Heading>
      {usage === null && context === null && (
        <p className={styles.status}>{t('chat.usage.loading')}</p>
      )}
      {usage?.rateLimits.map((limit) => (
        <UsageRow
          key={limit.kind}
          label={limitName(limit.kind, provider, t)}
          percent={limit.percentUsed}
          isLimit={limitReached(limit, now)}
          note={
            limit.resetsAt
              ? t('chat.usage.resets', { time: resetDate(limit.resetsAt) })
              : t('chat.usage.startsOnSend')
          }
          aside={limit.resetsAt ? resetCountdown(limit.resetsAt, now, t) : null}
        />
      ))}
      {(usage || context) && (
        <UsageRow
          label={t('chat.usage.context')}
          percent={figures.percent}
          isLimit={false}
          note={
            figures.window != null
              ? t('chat.usage.contextTokens', {
                  used: formatTokens(figures.tokens ?? 0),
                  max: formatTokens(figures.window),
                })
              : undefined
          }
          aside={buffer ? t('chat.usage.buffer', { tokens: formatTokens(buffer) }) : null}
        />
      )}
      {context && <ContextBreakdown categories={context.categories} />}
      <McpServers tabId={tabId} onClose={onClose} isOpenAtFirst={opensMcp} />
    </>
  );
}

/** How full the context is, always drawn; opens to the account's limits and what fills it. */
export function UsageMeter({
  tabId,
  isOpen,
  onOpenChange,
  opensMcp = false,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  opensMcp?: boolean;
}) {
  const { t } = useTranslation();
  const usage = useChatStore((state) => state.chats[tabId]?.usage ?? null);
  const context = useChatStore((state) => state.chats[tabId]?.context ?? null);
  const figures = contextFigures(usage, context);
  const percent = Math.min(100, Math.max(0, figures.percent ?? 0));
  const isAtLimit = usageAtLimit(usage);
  const tip =
    figures.window != null
      ? t('chat.usage.ringTip', {
          percent: Math.round(percent),
          used: formatTokens(figures.tokens ?? 0),
          max: formatTokens(figures.window),
        })
      : t('chat.usage.ringEmpty');
  return (
    <DialogTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip content={isAtLimit ? t('chat.usage.limitReached') : tip} isDisabled={isOpen}>
        <Button
          className={styles.ring}
          aria-label={t('chat.usage.ringLabel', { detail: tip })}
          data-level={isAtLimit ? 'limit' : percent >= RING_HIGH_PERCENT ? 'high' : undefined}
        >
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <circle className={styles.ringTrack} cx="7" cy="7" r={RING_RADIUS} />
            {percent > 0 && (
              <circle
                className={styles.ringValue}
                cx="7"
                cy="7"
                r={RING_RADIUS}
                strokeDasharray={RING_LENGTH}
                strokeDashoffset={RING_LENGTH * (1 - percent / 100)}
              />
            )}
          </svg>
        </Button>
      </ChatTooltip>
      <Popover placement="top end" offset={10} className={styles.popover}>
        <Dialog className={styles.panel} aria-label={t('chat.usage.title')}>
          {({ close }) => <UsagePanel tabId={tabId} onClose={close} opensMcp={opensMcp} />}
        </Dialog>
      </Popover>
    </DialogTrigger>
  );
}
