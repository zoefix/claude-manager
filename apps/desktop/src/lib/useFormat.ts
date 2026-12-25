import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage, languageTag } from '@/i18n';
import {
  formatBytes,
  formatClockTime,
  formatCountry,
  formatDateTime,
  formatDuration,
  formatEta,
  formatLatency,
  formatLatencyCompact,
  formatList,
  formatMeterSize,
  formatNames,
  formatNumber,
  formatPercent,
  formatRate,
  formatRelativeTime,
  formatTrafficRate,
  formatTrafficTotal,
} from './format';

/** Formatters bound to the current interface language. */
export function useFormat() {
  const { t } = useTranslation();
  const locale = languageTag(currentLanguage());
  return useMemo(
    () => ({
      locale,
      duration: (milliseconds: number) => formatDuration(milliseconds, t),
      eta: (seconds: number) => formatEta(seconds, t),
      relative: (timestamp: string | number | Date, now = Date.now()) =>
        formatRelativeTime(timestamp, now, locale, t),
      bytes: (bytes: number) => formatBytes(bytes, locale),
      rate: (bytesPerSecond: number) => formatRate(bytesPerSecond, locale),
      trafficRate: (bytesPerSecond: number) => formatTrafficRate(bytesPerSecond, locale),
      trafficTotal: (bytes: number) => formatTrafficTotal(bytes, locale),
      meterSize: (bytes: number) => formatMeterSize(bytes, locale),
      percent: (share: number) => formatPercent(share, locale),
      /** Busy cores: two decimals under one, so a quiet account doesn't read "0". */
      cores: (cores: number) =>
        new Intl.NumberFormat(locale, { maximumFractionDigits: cores < 1 ? 2 : 1 }).format(cores),
      mebibytes: (mebibytes: number) => formatBytes(mebibytes * 1024 * 1024, locale),
      latency: (milliseconds: number) => formatLatency(milliseconds, locale),
      latencyCompact: (milliseconds: number) => formatLatencyCompact(milliseconds, locale),
      country: (code: string) => formatCountry(code, locale),
      dateTime: (timestamp: string | number | Date) => formatDateTime(timestamp, locale),
      clock: (timestamp: string | number | Date, now = Date.now()) =>
        formatClockTime(timestamp, now, locale),
      list: (items: readonly string[]) => formatList(items, locale),
      /** 「Claude 和 Codex」 */
      allOf: (names: readonly string[]) => formatNames(names, locale, 'conjunction'),
      /** 「claude1 或 codex1」 */
      oneOf: (names: readonly string[]) => formatNames(names, locale, 'disjunction'),
      number: (value: number) => formatNumber(value, locale),
    }),
    [t, locale],
  );
}

export type Format = ReturnType<typeof useFormat>;

/**
 * The current time, refreshed on an interval so durations and "5 分鐘前" stay true. With
 * `isActive` false the clock stands still, so nothing re-renders while the time is not shown.
 */
export function useNow(intervalMs = 30_000, isActive = true): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!isActive) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs, isActive]);
  return now;
}
