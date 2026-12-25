// The words around a usage bar: its label (「5 小時」「Fable 每週」), how full, when it resets, when
// it runs out at this rate, when it was read, where the number came from, and the sentence a
// screen reader hears for it.
import type { TFunction } from 'i18next';
import { clockText } from '@/features/crew/model/when';
import type { TeamQuotaSource } from '@/ipc/types';
import { type QuotaBar, resetTiming, runOutTiming, type WindowSpan } from './quotaBars';

/** 「5 小時」「每週」「3 天」. */
export function spanWords(t: TFunction, span: WindowSpan): string {
  return 'count' in span
    ? t(`quota.span.${span.kind}`, { count: span.count })
    : t(`quota.span.${span.kind}`);
}

/** The window's name on its bar: its length, with the model it covers first. */
export function windowLabel(t: TFunction, bar: Pick<QuotaBar, 'span' | 'name'>): string {
  const span = spanWords(t, bar.span);
  return bar.name ? t('quota.named', { name: bar.name, span }) : span;
}

/** The figure at the bar's end: 「62%」, 「已滿」, or a dash when the share is not known. */
export function valueWords(t: TFunction, bar: Pick<QuotaBar, 'percent' | 'tone'>): string {
  if (bar.tone === 'full') return t('quota.full');
  if (bar.percent === null) return t('quota.unknown');
  return t('quota.percent', { percent: bar.percent });
}

const pad = (minutes: number) => String(minutes).padStart(2, '0');

/** As short as a card has room for: 「2:14 後恢復」, 「週四 09:00 恢復」; empty with no reset. */
export function resetShort(
  t: TFunction,
  bar: Pick<QuotaBar, 'resetsAt' | 'hasReset'>,
  now: number,
  locale: string,
): string {
  if (bar.hasReset) return t('quota.reset.passed');
  if (bar.resetsAt === null) return '';
  const timing = resetTiming(bar.resetsAt, now);
  switch (timing.kind) {
    case 'passed':
      return t('quota.reset.passed');
    case 'soon':
      return t('quota.reset.soon');
    case 'minutes':
      return t('quota.reset.minutes', { minutes: timing.minutes });
    case 'hours':
      return t('quota.reset.hours', {
        hours: timing.hours,
        minutes: pad(timing.minutes),
      });
    case 'at':
      return t('quota.reset.at', {
        time: clockText(timing.at, now, locale),
      });
  }
}

/** Said in full: 「2 小時 14 分後恢復」, 「週四 09:00 恢復」. */
export function resetLong(
  t: TFunction,
  bar: Pick<QuotaBar, 'resetsAt' | 'hasReset'>,
  now: number,
  locale: string,
): string {
  if (bar.hasReset) return t('quota.resetLong.passed');
  if (bar.resetsAt === null) return '';
  const timing = resetTiming(bar.resetsAt, now);
  switch (timing.kind) {
    case 'passed':
      return t('quota.resetLong.passed');
    case 'soon':
      return t('quota.resetLong.soon');
    case 'minutes':
      return t('quota.resetLong.minutes', { minutes: timing.minutes });
    case 'hours':
      return timing.minutes === 0
        ? t('quota.resetLong.hoursOnly', { hours: timing.hours })
        : t('quota.resetLong.hours', {
            hours: timing.hours,
            minutes: timing.minutes,
          });
    case 'at':
      return t('quota.resetLong.at', {
        time: clockText(timing.at, now, locale),
      });
  }
}

/** As short as a card has room for: 「約 3 小時後用完」; empty when it is not said to run out. */
export function runOutShort(t: TFunction, bar: Pick<QuotaBar, 'runsOutAt'>, now: number): string {
  if (bar.runsOutAt === null) return '';
  const { kind, count } = runOutTiming(bar.runsOutAt, now);
  return t(`quota.runsOut.${kind}`, { count });
}

/** Said in full: 「照目前速度約 3 小時後用完（恢復前）」. */
export function runOutLong(t: TFunction, bar: Pick<QuotaBar, 'runsOutAt'>, now: number): string {
  if (bar.runsOutAt === null) return '';
  const { kind, count } = runOutTiming(bar.runsOutAt, now);
  return t(`quota.runsOutLong.${kind}`, { count });
}

export function sourceWords(t: TFunction, source: TeamQuotaSource): string {
  return t(`quota.source.${source}`);
}

/** When the reading was taken, on a line of its own: 「20 小時前讀取」. */
export function readWords(
  t: TFunction,
  bar: Pick<QuotaBar, 'observedAt'>,
  relative: (at: number) => string,
): string {
  return t('quota.read', { time: relative(bar.observedAt) });
}

/**
 * The words in a bar's reset place: for a stale reading when it was read, since more may be used
 * by now; else when the window resets.
 */
export function noteShort(
  t: TFunction,
  bar: Pick<QuotaBar, 'resetsAt' | 'hasReset' | 'observedAt' | 'isStale'>,
  now: number,
  locale: string,
  relative: (at: number) => string,
): string {
  return bar.isStale ? readWords(t, bar, relative) : resetShort(t, bar, now, locale);
}

/**
 * What one bar says, for a screen reader and the card's name: 「5 小時額度已用 62%，2 小時 14 分後
 * 恢復，3 分鐘前讀取」, with 「快滿了」 past the nearly-full line, when it runs out at this rate if
 * that is before it resets, and its age said as old once the reading is stale.
 */
export function meterSentence(
  t: TFunction,
  bar: QuotaBar,
  now: number,
  locale: string,
  relative: (at: number) => string,
): string {
  const label = windowLabel(t, bar);
  const join = t('quota.join');
  const read = t(bar.isStale ? 'quota.stale' : 'quota.fresh', {
    time: relative(bar.observedAt),
  });
  if (bar.hasReset) return [t('quota.meterReset', { label }), read].join(join);
  const parts = [
    bar.tone === 'full'
      ? t('quota.meterFull', { label })
      : bar.percent === null
        ? t('quota.meterOpen', { label })
        : t('quota.meter', { label, percent: bar.percent }),
  ];
  if (bar.tone === 'warn') parts.push(t('quota.nearlyFull'));
  const runOut = runOutLong(t, bar, now);
  if (runOut) parts.push(runOut);
  const reset = resetLong(t, bar, now, locale);
  if (reset) parts.push(reset);
  parts.push(read);
  return parts.join(join);
}
