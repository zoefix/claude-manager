import { ChevronRight, CornerDownLeft } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import type { FileTarget } from '../fileLinks';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { Markdown } from '../Markdown';
import { ProviderTag } from '../ProviderTag';
import { useTabProvider } from '../tabProvider';
import { type ReportPart, reportBody, reportParts } from './reportParts';
import styles from './SessionCard.module.css';
import { named, openSubSession, SLOT } from './SessionRecord';
import { useConversationTitle } from './subSessionActions';
import { ownTabsOf } from './subSessionIds';
import { otherAgent } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';

/** Lines past this fold away until the person asks for the rest. */
const FOLDED_LINES = 6;
const MAX_LINKS = 4;

/**
 * The ids a report names in its own words, not in a reply it quotes (which a sub-session wrote):
 * the sessions they were started under, as Claude knows them.
 */
export function namedIds(text: string): string[] {
  const own = text
    .split('\n')
    .filter((line) => !line.startsWith('>'))
    .join('\n');
  const ids = [...own.matchAll(/\(id ([\w-]{1,64})\)/g)].flatMap((match) => match[1] ?? []);
  return [...new Set(ids)];
}

/** The conversation's own sub-sessions a report names, as tabs still open. */
function useNamedTabs(tabId: string, text: string): string[] {
  const ids = useMemo(() => namedIds(text), [text]);
  const find = () => ownTabsOf(tabId, ids).slice(0, MAX_LINKS);
  // Each store's change may move one: a tab opened or closed, a session said, a link kept.
  useTerminalStore(useShallow(find));
  useChatStore(useShallow(find));
  return useSubSessionStore(useShallow(find));
}

function NamedTab({ id }: { id: string }) {
  const { t } = useTranslation();
  const title = useConversationTitle(id);
  return (
    <ChatButton
      size="small"
      variant="ghost"
      aria-label={t('subSession.report.open', { title })}
      onPress={() => openSubSession(id)}
    >
      <span className={styles.linkName}>{title}</span>
      <ChevronRight {...ICON_XS} />
    </ChatButton>
  );
}

interface Links {
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
}

/** One sub-session's turn that ended with something said: the card's head says the rest. */
const isPlain = ({ said, reply }: ReportPart) => said?.outcome === 'answer' && reply !== '';

/**
 * What the report says of one sub-session: how its turn ended, in the person's language, and what
 * it said last. `isAlone`: it is the only one, whose name and agent stand in the card's head.
 */
function Part({
  tabId,
  part,
  isAlone,
  onLink,
  onPath,
}: Links & { tabId: string; part: ReportPart; isAlone: boolean }) {
  const { t } = useTranslation();
  const own = useTabProvider(tabId);
  const { sentence, reply, said } = part;
  const other = isAlone ? null : otherAgent(said?.agent, own);
  if (!said) return <Markdown text={`${sentence}\n${reply}`} onLink={onLink} onPath={onPath} />;
  return (
    <div className={styles.part}>
      {!(isAlone && isPlain(part)) && (
        <p className={styles.partSaid}>
          {named(t(`subSession.report.outcome.${said.outcome}`, { title: SLOT }), said.title)}
          {other && (
            <>
              {' '}
              <span className={styles.recordWith}>
                <ProviderTag provider={other} />
              </span>
            </>
          )}
        </p>
      )}
      {/* As the agent was told, out of sight: the card says it in the person's language. */}
      <p
        className={`visually-hidden ${styles.asTold}`}
        aria-hidden="true"
        lang="en"
        data-find-skip=""
      >
        {sentence}
      </p>
      {reply !== '' && <Markdown text={reply} onLink={onLink} onPath={onPath} />}
    </div>
  );
}

/**
 * A report from sub-sessions, as the parent conversation got it: quiet, its quoted replies drawn
 * as the conversation draws text, folded when long.
 */
export function ReportRow({
  tabId,
  itemId,
  text,
  onLink,
  onPath,
}: Links & {
  /** The conversation the report is in: only its own sub-sessions get a way there. */
  tabId: string;
  itemId: string;
  text: string;
}) {
  const { t } = useTranslation();
  const own = useTabProvider(tabId);
  const body = reportBody(text);
  const isLong = body.split('\n').length > FOLDED_LINES || body.length > 600;
  const [isOpen, setIsOpen] = useState(false);
  const tabs = useNamedTabs(tabId, body);
  const parts = useMemo(() => reportParts(body), [body]);
  const alone = parts.length === 1 ? parts[0] : undefined;
  const only = alone?.said;
  const isNamedBelow = !alone || !isPlain(alone);
  return (
    <div className={styles.report} data-item-id={itemId}>
      <div className={styles.reportHead}>
        <CornerDownLeft {...ICON_SM} />
        <span className={styles.reportTitle} data-find-skip="">
          {t('subSession.report.title')}
          {only && <ProviderTag provider={otherAgent(only.agent, own)} />}
        </span>
        <span className={styles.reportLinks} data-find-skip={isNamedBelow ? '' : undefined}>
          {tabs.map((id) => (
            <NamedTab key={id} id={id} />
          ))}
          {only && tabs.length === 0 && <span className={styles.closedName}>{only.title}</span>}
        </span>
      </div>
      <div className={styles.reportBody} data-folded={(isLong && !isOpen) || undefined}>
        {parts.some(({ said }) => said) ? (
          parts.map((part, index) => (
            <Part
              // biome-ignore lint/suspicious/noArrayIndexKey: what a report says never changes.
              key={index}
              tabId={tabId}
              part={part}
              isAlone={parts.length === 1}
              onLink={onLink}
              onPath={onPath}
            />
          ))
        ) : (
          <Markdown text={body} onLink={onLink} onPath={onPath} />
        )}
      </div>
      {isLong && (
        <div className={styles.reportFoot}>
          <ChatButton
            size="small"
            variant="ghost"
            aria-expanded={isOpen}
            onPress={() => setIsOpen((open) => !open)}
          >
            {t(isOpen ? 'subSession.report.hide' : 'subSession.report.show')}
          </ChatButton>
        </div>
      )}
    </div>
  );
}
