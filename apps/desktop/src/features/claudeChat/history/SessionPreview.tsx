import { ArrowUpRight, CircleAlert, CornerDownLeft } from 'lucide-react';
import { useEffect, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useConversationLabel } from '@/features/terminal/conversationLabel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { shortcutLabel } from '@/lib/platform';
import { useFormat, useNow } from '@/lib/useFormat';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import { ChatButton } from '../kit/ChatButton';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM } from '../kit/icons';
import { isShown } from '../kit/isShown';
import { ReadOnlyContext } from '../stopped/readOnly';
import { useAgentName, useHasTabTerminal } from '../tabProvider';
import { closePreview, previewSession, tabHolding } from './historyActions';
import { NO_SESSIONS, type SessionPreview, useHistoryStore } from './historyStore';
import { InUseDialog } from './InUseDialog';
import { OriginLabel } from './OriginLabel';
import styles from './SessionPreview.module.css';
import { sessionTimeLabel } from './SessionTime';
import { useContinueSession } from './useContinueSession';
import { useOrigins } from './useOrigins';

const noTerminal = () => {};

function barId(tabId: string): string {
  return `history-bar-${tabId}`;
}

/** The bar itself rather than its button: a stray Enter should not start Claude. */
export function focusPreviewBar(tabId: string): void {
  document.getElementById(barId(tabId))?.focus({ preventScroll: true });
}

/**
 * Where a conversation will appear while it is read: bubbles and lines waiting to be filled,
 * under `note` where there is something to say of it.
 */
export function HistoryLoading({ note }: { note?: string }) {
  const { t } = useTranslation();
  return (
    <div
      className={styles.loading}
      role="status"
      aria-label={note ? undefined : t('chat.history.loading')}
    >
      {note && <p className={styles.loadingNote}>{note}</p>}
      <div className={styles.loadingColumn} aria-hidden="true">
        <span className={styles.bubble} />
        <span className={styles.line} style={{ width: '92%' }} />
        <span className={styles.line} style={{ width: '84%' }} />
        <span className={styles.line} style={{ width: '48%' }} />
        <span className={styles.bubble} style={{ width: '34%' }} />
        <span className={styles.line} style={{ width: '88%' }} />
        <span className={styles.line} style={{ width: '66%' }} />
      </div>
    </div>
  );
}

/** A past session to read, in the place the conversation usually goes. */
export function SessionPreviewView({ tabId, preview }: { tabId: string; preview: SessionPreview }) {
  const { t } = useTranslation();
  const format = useFormat();
  const rows = useMemo(() => groupRows(preview.items), [preview.items]);
  const hasTerminal = useHasTabTerminal(tabId);
  if (preview.state === 'loading') return <HistoryLoading />;
  if (preview.state === 'failed') {
    const { isMissing = false } = preview;
    return (
      <div className={styles.failed}>
        <CircleAlert {...ICON_SM} />
        <p>{t(isMissing ? 'chat.history.past.missingDetail' : 'chat.history.previewFailed')}</p>
        {/* Asking again brings back nothing its agent has no more; the bar says that. */}
        {!isMissing && (
          <ChatButton variant="secondary" onPress={() => previewSession(tabId, preview.session)}>
            {t('chat.history.retry')}
          </ChatButton>
        )}
      </div>
    );
  }
  return (
    // What a row would send goes to the tab's own conversation, not to this one.
    <ReadOnlyContext.Provider value={true}>
      <TranscriptFrame
        tabId={tabId}
        rows={rows}
        isRunning={false}
        isLive={false}
        onShowTerminal={hasTerminal ? noTerminal : undefined}
        header={
          <p className={styles.when}>
            {format.dateTime(preview.session.updatedAt)}
            {preview.isPartial && (
              <span className={styles.partial}>{t('chat.history.partial')}</span>
            )}
          </p>
        }
      />
    </ReadOnlyContext.Provider>
  );
}

/** Stands where the message box goes. Only its main button ever starts Claude. */
export function PreviewBar({ tabId, preview }: { tabId: string; preview: SessionPreview }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  const { session } = preview;
  const { place } = useConversationLabel(useTerminalStore((state) => state.tabs[tabId] ?? null));
  const title = session.title || place;
  const holder = tabHolding(tabId, session.id);
  const name = useAgentName(tabId);
  const { keptUntil, isMissing = false } = preview;
  const isOver = isMissing && holder === null;
  const canContinue = preview.state !== 'loading' && !isOver;
  const continuing = useContinueSession(tabId, session);
  const sessions = useHistoryStore((state) => state.tabs[tabId]?.sessions ?? NO_SESSIONS);
  const origin = useOrigins(tabId, sessions).get(session.id);
  const { request } = continuing;
  const isAsking = continuing.places !== null;

  // biome-ignore lint/correctness/useExhaustiveDependencies: only on the way in.
  useEffect(() => {
    // The row that opened this may be gone, and the keyboard would be left with nothing.
    const active = document.activeElement;
    if (active === document.body || active?.closest('[inert]')) focusPreviewBar(tabId);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || isAsking) return;
      if (!isShown(document.getElementById(barId(tabId)))) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        closePreview(tabId);
      } else if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && canContinue) {
        event.preventDefault();
        request();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [tabId, canContinue, isAsking, request]);

  return (
    <section id={barId(tabId)} className={styles.bar} aria-label={title} tabIndex={-1}>
      <div className={styles.info}>
        <span className={styles.title}>{title}</span>
        <span className={styles.meta}>
          {t('chat.history.readOnly')}
          <span aria-hidden="true">·</span>
          {sessionTimeLabel(format, session.updatedAt, now)}
          {origin && (
            <>
              <span aria-hidden="true">·</span>
              <OriginLabel origin={origin} className={styles.origin} />
            </>
          )}
        </span>
        {(isMissing || keptUntil) && (
          <div className={styles.notes} role="status">
            {isMissing && <span>{t('chat.stopped.missing', { name })}</span>}
            {keptUntil && <span>{t('chat.stopped.kept', { time: format.clock(keptUntil) })}</span>}
          </div>
        )}
      </div>
      <div className={styles.actions}>
        <ChatTooltip content={t('chat.history.back')} keys="Esc">
          <ChatButton variant="ghost" onPress={() => closePreview(tabId)}>
            {t('chat.history.back')}
          </ChatButton>
        </ChatTooltip>
        {!isOver && (
          <ChatTooltip
            content={holder ? t('chat.history.goToTab') : t('chat.history.continue')}
            keys={shortcutLabel('⌘↩')}
          >
            <ChatButton
              variant="primary"
              isDisabled={!canContinue}
              isPending={continuing.isChecking}
              onPress={request}
            >
              {holder ? <ArrowUpRight {...ICON_SM} /> : <CornerDownLeft {...ICON_SM} />}
              {holder ? t('chat.history.goToTab') : t('chat.history.continue')}
            </ChatButton>
          </ChatTooltip>
        )}
      </div>
      <InUseDialog
        places={continuing.places}
        onFork={continuing.fork}
        onTakeOver={continuing.takeOver}
        onDismiss={continuing.dismiss}
      />
    </section>
  );
}
