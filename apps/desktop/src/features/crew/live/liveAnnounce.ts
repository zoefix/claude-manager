import type { TFunction } from 'i18next';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { toolTitle } from '@/features/claudeChat/toolActivity';
import type { TeamJobEvent } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';

/** Assistive technology hears at most one summary in this long. */
export const ANNOUNCE_MS = 5000;

/**
 * One sentence for what happened in `events`: how a turn ended, a teammate's words from the
 * board, a reply, or the latest step.
 */
export function announcementOf(
  events: readonly TeamJobEvent[],
  helper: string,
  t: TFunction,
): string | null {
  const items = events.map((event) => event.item);
  const finished = items.findLast((item) => item.kind === 'finished');
  if (finished) {
    return t(finished.isError ? 'crewLive.announce.failed' : 'crewLive.announce.finished', {
      helper,
    });
  }
  if (items.some((item) => item.kind === 'message' && item.from === 'helper')) {
    return tightenPunctuation(t('crew.board.peer.announce', { helper: spacedName(helper) }));
  }
  if (items.some((item) => item.kind === 'text' && item.parent === undefined)) {
    return t('crewLive.announce.said', { helper });
  }
  const tool = items.findLast((item) => item.kind === 'tool');
  if (tool) {
    const call = { id: tool.id, tool: tool.name, input: tool.input, output: '' };
    return t('crewLive.announce.step', {
      helper,
      step: toolTitle({ ...call, state: 'running' }, true, t),
    });
  }
  if (items.some((item) => item.kind === 'output'))
    return t('crewLive.announce.output', { helper });
  return null;
}

/**
 * What a polite live region says about a task at work: a summary of what came since it last
 * spoke, at most every ANNOUNCE_MS. What was there before it started following is not news.
 */
export function useLiveAnnouncement(
  events: readonly TeamJobEvent[],
  helper: string,
  isActive: boolean,
): string {
  const { t } = useTranslation();
  const [message, setMessage] = useState('');
  const heard = useRef<number | null>(null);
  const spokeAt = useRef(0);
  const timer = useRef<number | null>(null);
  const latest = useRef(events);
  latest.current = events;
  const last = events[events.length - 1]?.seq ?? 0;

  useEffect(() => {
    if (heard.current === null || !isActive) {
      heard.current = last;
      return;
    }
    if (last <= heard.current || timer.current !== null) return;
    const wait = Math.max(0, spokeAt.current + ANNOUNCE_MS - Date.now());
    timer.current = window.setTimeout(() => {
      timer.current = null;
      const since = heard.current ?? 0;
      const fresh = latest.current.filter((event) => event.seq > since);
      heard.current = latest.current[latest.current.length - 1]?.seq ?? since;
      spokeAt.current = Date.now();
      const words = announcementOf(fresh, helper, t);
      if (words) setMessage(words);
    }, wait);
  }, [last, isActive, helper, t]);

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );
  return message;
}
