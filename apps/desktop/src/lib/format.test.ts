import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import {
  formatBytes,
  formatCountry,
  formatDuration,
  formatEta,
  formatLatency,
  formatList,
  formatMeterSize,
  formatNames,
  formatPercent,
  formatRate,
  formatRelativeTime,
  formatTrafficRate,
  formatTrafficTotal,
  joinedCjk,
  spacedCjk,
  unbroken,
} from './format';

const MINUTE = 60_000;

describe('format', () => {
  const zh = i18n.getFixedT('zh-TW');
  const en = i18n.getFixedT('en');

  it('formats uptime with Taiwanese spacing', () => {
    expect(formatDuration(30_000, zh)).toBe('不到 1 分鐘');
    expect(formatDuration(24 * MINUTE, zh)).toBe('24 分鐘');
    expect(formatDuration(72 * MINUTE, zh)).toBe('1 小時 12 分');
    expect(formatDuration(120 * MINUTE, zh)).toBe('2 小時');
    expect(formatDuration(27 * 60 * MINUTE, zh)).toBe('1 天 3 小時');
    expect(formatDuration(72 * MINUTE, en)).toBe('1 hr 12 min');
    expect(formatDuration(48 * 60 * MINUTE, en)).toBe('2 days');
  });

  it('formats download speeds with a steady number of digits', () => {
    expect(formatRate(3_640_000, 'zh-Hant-TW')).toBe('3.6 MB/秒');
    expect(formatRate(3_000_000, 'en-US')).toBe('3.0 MB/s');
    expect(formatRate(512_000, 'en-US')).toBe('512 kB/s');
    expect(formatRate(0, 'en-US')).toBe('0.0 kB/s');
  });

  it('formats live traffic as a steady number and its unit', () => {
    const zh = 'zh-Hant-TW';
    expect(formatTrafficRate(0, zh)).toEqual({ value: '0', unit: 'KB/s' });
    expect(formatTrafficRate(30, zh)).toEqual({ value: '0', unit: 'KB/s' });
    expect(formatTrafficRate(420, zh)).toEqual({ value: '0.4', unit: 'KB/s' });
    expect(formatTrafficRate(2_140, zh)).toEqual({ value: '2.1', unit: 'KB/s' });
    expect(formatTrafficRate(9_970, zh)).toEqual({ value: '10', unit: 'KB/s' });
    expect(formatTrafficRate(48_300, zh)).toEqual({ value: '48', unit: 'KB/s' });
    // Never "1000 KB/s": the next unit takes over first.
    expect(formatTrafficRate(999_700, zh)).toEqual({ value: '1.0', unit: 'MB/s' });
    expect(formatTrafficRate(24_600_000, 'en-US')).toEqual({ value: '25', unit: 'MB/s' });
    expect(formatTrafficRate(3_200_000_000, 'en-US')).toEqual({ value: '3.2', unit: 'GB/s' });
  });

  it('formats traffic totals in the same units', () => {
    expect(formatTrafficTotal(512, 'zh-Hant-TW')).toBe('512 B');
    expect(formatTrafficTotal(450_200, 'zh-Hant-TW')).toBe('450 KB');
    expect(formatTrafficTotal(12_340_000, 'zh-Hant-TW')).toBe('12.3 MB');
    expect(formatTrafficTotal(340_000_000, 'en-US')).toBe('340 MB');
    expect(formatTrafficTotal(999_800_000, 'en-US')).toBe('1 GB');
  });

  it('formats download estimates', () => {
    expect(formatEta(130, zh)).toBe('約 2 分鐘');
    expect(formatEta(20, en)).toBe('less than a minute left');
  });

  it('uses decimal units like Finder', () => {
    expect(formatBytes(412_000_000, 'zh-Hant-TW')).toBe('412 MB');
    expect(formatBytes(1_100_000_000, 'zh-Hant-TW')).toBe('1.1 GB');
    expect(formatBytes(512, 'en-US')).toBe('512 byte');
    expect(unbroken(formatBytes(1_100_000_000, 'en-US'))).toBe('1.1\u00a0GB');
  });

  it('formats latency, countries, and lists per language', () => {
    expect(formatLatency(84, 'zh-Hant-TW')).toBe('84 毫秒');
    expect(formatLatency(84, 'en-US')).toBe('84 ms');
    expect(formatCountry('JP', 'zh-Hant-TW')).toBe('日本');
    expect(formatCountry('jp', 'en-US')).toBe('Japan');
    expect(formatList(['Work', 'Personal'], 'zh-Hant-TW')).toBe('Work、Personal');
    expect(formatList(['Work', 'Personal'], 'en-US')).toBe('Work and Personal');
  });

  it('says the word before the last of a few names, a space away from Latin letters', () => {
    const three = ['Work', 'Personal', 'Lab'];
    const two = three.slice(0, 2);
    expect(formatNames(two, 'zh-Hans-CN', 'conjunction')).toBe('Work 和 Personal');
    expect(formatNames(two, 'zh-Hant-TW', 'disjunction')).toBe('Work 或 Personal');
    expect(formatNames(three, 'zh-Hant-TW', 'conjunction')).toBe('Work、Personal 和 Lab');
    expect(formatNames(two, 'en-US', 'disjunction')).toBe('Work or Personal');
    expect(formatNames(two, 'ja-JP', 'conjunction')).toBe('Work、Personal');
    expect(formatNames(three, 'ja-JP', 'disjunction')).toBe('Work、Personal、または Lab');
    expect(formatNames(['Work'], 'zh-Hans-CN', 'disjunction')).toBe('Work');
  });

  it('says just now for anything under a minute', () => {
    const now = Date.parse('2026-10-14T10:00:00Z');
    expect(formatRelativeTime(now - 20_000, now, 'zh-Hant-TW', zh)).toBe('剛剛');
    expect(formatRelativeTime(now - 5 * MINUTE, now, 'zh-Hant-TW', zh)).toBe('5 分鐘前');
    expect(formatRelativeTime(now - 2 * 60 * MINUTE, now, 'en-US', en)).toBe('2 hours ago');
    expect(formatRelativeTime(now - 5 * MINUTE, now, 'en-US', en, 'narrow')).toMatch(
      /^5 ?m.* ago$/,
    );
    expect(formatRelativeTime(now - 5 * MINUTE, now, 'ja-JP', zh, 'narrow')).toBe('5 分前');
  });
});

describe('relative times in Chinese and Japanese', () => {
  it('keep a space between digits and characters whatever the engine wrote', () => {
    expect(spacedCjk('2小時前', 'zh-Hant-TW')).toBe('2 小時前');
    expect(spacedCjk('17分钟前', 'zh-Hans-CN')).toBe('17 分钟前');
    expect(spacedCjk('3時間前', 'ja-JP')).toBe('3 時間前');
    expect(spacedCjk('2 小時前', 'zh-Hant-TW')).toBe('2 小時前');
    expect(spacedCjk('2 hours ago', 'en-US')).toBe('2 hours ago');
  });

  it('close the gap a phrase leaves around a name that ends in a character', () => {
    expect(joinedCjk('這段對話正在 Work 的桌面版 使用中')).toBe('這段對話正在 Work 的桌面版使用中');
    expect(joinedCjk('この会話は Work のデスクトップ版 で使用中です')).toBe(
      'この会話は Work のデスクトップ版で使用中です',
    );
    expect(joinedCjk('這段對話正在 Work 使用中')).toBe('這段對話正在 Work 使用中');
    expect(joinedCjk('open in Claude Desktop for Work')).toBe('open in Claude Desktop for Work');
  });

  it('shows memory and disk the way the system counts them, so allotments read round', () => {
    expect(formatMeterSize(4 * 1024 ** 3, 'en')).toEqual({ value: '4', unit: 'GB' });
    expect(formatMeterSize(1.25 * 1024 ** 3, 'en')).toEqual({ value: '1.3', unit: 'GB' });
    expect(formatMeterSize(860 * 1024 ** 2, 'en')).toEqual({ value: '860', unit: 'MB' });
    expect(formatMeterSize(32 * 1024 ** 3, 'en')).toEqual({ value: '32', unit: 'GB' });
    expect(formatMeterSize(0, 'en')).toEqual({ value: '0', unit: 'B' });
  });

  it('gives a percent one decimal under ten and none above, held between 0 and 100', () => {
    expect(formatPercent(0.032, 'en')).toBe('3.2');
    expect(formatPercent(0.12, 'en')).toBe('12');
    expect(formatPercent(0, 'en')).toBe('0');
    expect(formatPercent(1.4, 'en')).toBe('100');
  });
});
