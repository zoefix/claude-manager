import { Check, X } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { formatElapsed } from '@/features/claudeChat/format';
import { useNow } from '@/features/claudeChat/useNow';
import type { CrewTask } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { Spinner } from '@/ui/Spinner';
import styles from './AgentList.module.css';
import { type CrewAgent, type CrewAgents, inShowOrder } from './fields';

/** Lines shown before 「顯示全部」. */
const FIRST = 6;

function elapsedOf(item: CrewAgent, now: number): string | null {
  const from = Date.parse(item.started);
  const to = item.ended ? Date.parse(item.ended) : item.state === 'running' ? now : Number.NaN;
  return Number.isNaN(from) || Number.isNaN(to) ? null : formatElapsed(to - from);
}

function AgentLine({ item, now }: { item: CrewAgent; now: number }) {
  const { t } = useTranslation();
  const title = item.title.trim() || t('crew.agents.untitled');
  const chip = item.kind ?? item.model;
  const elapsed = elapsedOf(item, now);
  const isRunning = item.state === 'running';
  return (
    <li className={styles.item} data-state={item.state}>
      <span className={styles.icon} aria-hidden="true">
        {isRunning ? <Spinner size="small" /> : item.state === 'done' ? <Check /> : <X />}
      </span>
      <span className={styles.main}>
        <span className={styles.top}>
          <span className={styles.title} title={title}>
            {title}
          </span>
          <span className="visually-hidden">{t(`crew.agents.state.${item.state}`)}</span>
          {elapsed && <span className={styles.elapsed}>{elapsed}</span>}
        </span>
        <span className={styles.below}>
          {chip && (
            <span className={styles.chip} title={item.kind && item.model ? item.model : undefined}>
              {chip}
            </span>
          )}
          {item.isBackground && (
            <span className={styles.chip} title={t('crew.agents.backgroundTip')}>
              {t('crew.agents.background')}
            </span>
          )}
          <span className={styles.steps}>{t('crew.agents.steps', { count: item.steps })}</span>
          {isRunning && item.now && (
            <span className={styles.now} title={item.now}>
              {item.now}
            </span>
          )}
        </span>
      </span>
    </li>
  );
}

/**
 * A task's subagents one per line: running ones first with what they do now, then the latest
 * ended; the first few, and the rest on request. Running ones' time goes on while it shows.
 */
export function AgentList({
  task,
  agents,
  isShown,
  isCapped = false,
  isWalked = false,
}: {
  task: CrewTask;
  agents: CrewAgents;
  isShown: boolean;
  /** Over a task's conversation: the list scrolls rather than push the conversation away. */
  isCapped?: boolean;
  /** In the rail, whose arrow keys reach its button rather than Tab. */
  isWalked?: boolean;
}) {
  const { t } = useTranslation();
  const [isWhole, setIsWhole] = useState(false);
  const items = inShowOrder(agents.items);
  const isRunning = items.some((item) => item.state === 'running');
  // Running ones' time goes on only while it shows and the window is in front.
  const now = useNow(isShown && isRunning);
  const listLabel = t('crew.agents.listLabel', {
    title: nestQuotes(task.title, wrapperIn(t('crew.agents.listLabel', { title: '' }))),
  });
  const shown = isWhole ? items : items.slice(0, FIRST);
  const unlisted = agents.running + agents.done + agents.failed - items.length;
  return (
    <div className={styles.box}>
      <ul
        className={styles.list}
        data-capped={isCapped || undefined}
        // Scrolling, it takes the keyboard as well (WebKit gives a scroller no focus of its own).
        tabIndex={isCapped ? 0 : undefined}
        aria-label={listLabel}
      >
        {shown.map((item) => (
          <AgentLine key={item.id} item={item} now={now} />
        ))}
      </ul>
      {(items.length > FIRST || unlisted > 0) && (
        <div className={styles.foot}>
          {items.length > FIRST && (
            <button
              type="button"
              className={styles.all}
              data-agents-all=""
              tabIndex={isWalked ? -1 : undefined}
              aria-expanded={isWhole}
              onClick={() => setIsWhole(!isWhole)}
            >
              {isWhole ? t('crew.agents.less') : t('crew.agents.more', { count: items.length })}
            </button>
          )}
          {unlisted > 0 && (isWhole || items.length <= FIRST) && (
            <span className={styles.older}>{t('crew.agents.older', { count: unlisted })}</span>
          )}
        </div>
      )}
    </div>
  );
}
