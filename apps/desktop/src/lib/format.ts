import type { TFunction } from 'i18next';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** A span of time such as an account's uptime: "1 小時 12 分" / "1 hr 12 min". */
export function formatDuration(milliseconds: number, t: TFunction): string {
  const span = Math.max(0, milliseconds);
  if (span < MINUTE) return t('time.underAMinute');
  if (span < HOUR) return t('time.minutes', { minutes: Math.floor(span / MINUTE) });
  if (span < DAY) {
    const hours = Math.floor(span / HOUR);
    const minutes = Math.floor((span % HOUR) / MINUTE);
    return minutes === 0 ? t('time.hours', { hours }) : t('time.hoursMinutes', { hours, minutes });
  }
  const days = Math.floor(span / DAY);
  const hours = Math.floor((span % DAY) / HOUR);
  return hours === 0 ? t('time.days', { days }) : t('time.daysHours', { days, hours });
}

/** Remaining time for a download: "約 2 分鐘" / "about 2 min". */
export function formatEta(seconds: number, t: TFunction): string {
  if (seconds < 60) return t('time.etaUnderAMinute');
  return t('time.eta', { minutes: Math.round(seconds / 60) });
}

const relativeUnits: [Intl.RelativeTimeFormatUnit, number][] = [
  ['day', DAY],
  ['hour', HOUR],
  ['minute', MINUTE],
];

/**
 * "5 分鐘前" / "5 minutes ago"; anything under a minute is "剛剛" / "just now". `style` shortens
 * the unit where room is scarce ("5m ago").
 */
export function formatRelativeTime(
  timestamp: string | number | Date,
  now: number,
  locale: string,
  t: TFunction,
  style: Intl.RelativeTimeFormatStyle = 'long',
): string {
  const elapsed = now - new Date(timestamp).getTime();
  if (Math.abs(elapsed) < MINUTE) return t('time.justNow');
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: 'auto', style });
  for (const [unit, size] of relativeUnits) {
    if (Math.abs(elapsed) >= size) {
      return spacedCjk(formatter.format(-Math.round(elapsed / size), unit), locale);
    }
  }
  return t('time.justNow');
}

const CJK = '[\\u3040-\\u30ff\\u3400-\\u4dbf\\u4e00-\\u9fff]';
const DIGIT_THEN_CJK = new RegExp(`(\\d)(?=${CJK})`, 'g');
const CJK_THEN_DIGIT = new RegExp(`(${CJK})(?=\\d)`, 'g');

/**
 * Chinese and Japanese text puts a space between characters and digits (「2 小時前」), which
 * some engines' relative-time data leaves out (WebKit writes 「2小時前」).
 */
export function spacedCjk(text: string, locale: string): string {
  if (!/^(zh|ja)/i.test(locale)) return text;
  return text.replace(DIGIT_THEN_CJK, '$1 ').replace(CJK_THEN_DIGIT, '$1 ');
}

const CJK_SPACE_CJK = new RegExp(`(${CJK}) (?=${CJK})`, 'g');

/**
 * No space belongs between two Chinese or Japanese characters, which a phrase that spaces its
 * placeholder for a Latin name leaves when the name it gets ends in one: 「正在 Work 的桌面版 使用中」.
 */
export function joinedCjk(text: string): string {
  return text.replace(CJK_SPACE_CJK, '$1');
}

/** The same words on one line, wherever the text around them wraps: 「410 GB」. */
export function unbroken(text: string): string {
  return text.replaceAll(' ', '\u00a0');
}

const KILO = 1000;

/** Decimal units, as Finder shows them: "412 MB", "1.1 GB". */
export function formatBytes(bytes: number, locale: string): string {
  const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte', 'terabyte'] as const;
  let value = Math.max(0, bytes);
  let index = 0;
  while (value >= KILO && index < units.length - 1) {
    value /= KILO;
    index += 1;
  }
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit: units[index],
    unitDisplay: 'short',
    maximumFractionDigits: value >= 100 || index === 0 ? 0 : 1,
  }).format(value);
}

/** A download's speed in decimal units: "3.6 MB/秒" / "3.6 MB/s". */
export function formatRate(bytesPerSecond: number, locale: string): string {
  const units = ['kilobyte-per-second', 'megabyte-per-second', 'gigabyte-per-second'] as const;
  let value = Math.max(0, bytesPerSecond) / KILO;
  let index = 0;
  while (value >= KILO && index < units.length - 1) {
    value /= KILO;
    index += 1;
  }
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit: units[index],
    unitDisplay: 'short',
    minimumFractionDigits: value >= 100 ? 0 : 1,
    maximumFractionDigits: value >= 100 ? 0 : 1,
  }).format(value);
}

const RATE_UNITS = ['KB/s', 'MB/s', 'GB/s'] as const;

/**
 * A live network rate as a number and its unit, kept apart so a meter can line them up:
 * "0.4" "KB/s", "48" "KB/s", "2.1" "MB/s". One decimal under 10, none above; never "1000".
 */
export function formatTrafficRate(
  bytesPerSecond: number,
  locale: string,
): { value: string; unit: string } {
  let value = Math.max(0, bytesPerSecond) / KILO;
  let index = 0;
  while (value >= 999.5 && index < RATE_UNITS.length - 1) {
    value /= KILO;
    index += 1;
  }
  // Under 50 bytes a second reads as nothing, not "0.0".
  const digits = value >= 0.05 && value < 9.95 ? 1 : 0;
  return {
    value: new Intl.NumberFormat(locale, {
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
    }).format(value),
    unit: RATE_UNITS[index] ?? 'KB/s',
  };
}

const SIZE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

/** How much an account sent or received, in the same units as its rates: "512 B", "12.3 MB". */
export function formatTrafficTotal(bytes: number, locale: string): string {
  let value = Math.max(0, bytes);
  let index = 0;
  while (value >= 999.5 && index < SIZE_UNITS.length - 1) {
    value /= KILO;
    index += 1;
  }
  const digits = index > 0 && value < 99.95 ? 1 : 0;
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value);
  return `${number} ${SIZE_UNITS[index] ?? 'B'}`;
}

/** Round trip time to a proxy: "84 毫秒" / "84 ms". */
export function formatLatency(milliseconds: number, locale: string): string {
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit: 'millisecond',
    unitDisplay: 'short',
    maximumFractionDigits: 0,
  }).format(milliseconds);
}

/** The same time in a compact label, where the word for it would crowd the name: "84 ms". */
export function formatLatencyCompact(milliseconds: number, locale: string): string {
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }).format(milliseconds);
  return `${number} ms`;
}

/** Localized name of an ISO 3166 region code; the code itself if the engine has no name. */
export function formatCountry(code: string, locale: string): string {
  try {
    return new Intl.DisplayNames([locale], { type: 'region' }).of(code.toUpperCase()) ?? code;
  } catch {
    return code;
  }
}

/**
 * Joins names for running text. Chinese uses 「、」 only, because Intl.ListFormat glues
 * 「和」 to Latin names without the space Taiwanese typography needs.
 */
export function formatList(items: readonly string[], locale: string): string {
  if (locale.startsWith('zh')) return items.join('、');
  return new Intl.ListFormat(locale, { type: 'conjunction' }).format(items);
}

/**
 * A few names with 「和」 or 「或」 said before the last, for a sentence short enough to say it.
 * Intl.ListFormat glues a Chinese or Japanese word to a Latin name: the space goes back in.
 */
export function formatNames(
  names: readonly string[],
  locale: string,
  type: 'conjunction' | 'disjunction',
): string {
  return new Intl.ListFormat(locale, { type })
    .formatToParts(names)
    .map((part) =>
      part.type === 'element'
        ? part.value
        : part.value.replace(/^\p{L}/u, ' $&').replace(/\p{L}$/u, '$& '),
    )
    .join('');
}

export function formatNumber(value: number, locale: string): string {
  return new Intl.NumberFormat(locale).format(value);
}

/**
 * A time later today as just its time, such as 「下午7:00」; another day with its date too, such
 * as 「11月20日 下午5:00」.
 */
export function formatClockTime(
  timestamp: string | number | Date,
  now: number,
  locale: string,
): string {
  const at = new Date(timestamp);
  const isToday = at.toDateString() === new Date(now).toDateString();
  return new Intl.DateTimeFormat(locale, {
    ...(isToday ? {} : { month: 'short', day: 'numeric' }),
    hour: 'numeric',
    minute: '2-digit',
  }).format(at);
}

/** A calendar date without the time, such as 「2027年1月18日」 / "January 18, 2027". */
export function formatDate(timestamp: string | number | Date, locale: string): string {
  return new Intl.DateTimeFormat(locale, { year: 'numeric', month: 'long', day: 'numeric' }).format(
    new Date(timestamp),
  );
}

/** A calendar date and time, such as 「2026年10月14日 上午5:41」. */
export function formatDateTime(timestamp: string | number | Date, locale: string): string {
  // Explicit fields rather than timeStyle, which picks day periods like 「清晨」 in zh-TW.
  return new Intl.DateTimeFormat(locale, {
    year: 'numeric',
    month: 'long',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  }).format(new Date(timestamp));
}

const BINARY = 1024;

/**
 * Memory or disk space as the system counts it (1 GB is 1024³ bytes, so a 4 GB allotment reads
 * "4"), split for styling: `{ value: "1.2", unit: "GB" }`.
 */
export function formatMeterSize(bytes: number, locale: string): { value: string; unit: string } {
  let value = Math.max(0, bytes);
  let index = 0;
  while (value >= 999.5 && index < SIZE_UNITS.length - 1) {
    value /= BINARY;
    index += 1;
  }
  const digits = index > 0 && value < 9.95 ? 1 : 0;
  return {
    value: new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value),
    unit: SIZE_UNITS[index] ?? 'B',
  };
}

/** A share from 0 to 1 as a percent number without the sign: "3.2" under ten, "12" above. */
export function formatPercent(share: number, locale: string): string {
  const percent = Math.min(100, Math.max(0, share * 100));
  const digits = percent > 0 && percent < 9.95 ? 1 : 0;
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(percent);
}
