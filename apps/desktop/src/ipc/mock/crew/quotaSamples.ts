// The workers' live usage readings as the browser preview shows them: Personal near its 5-hour limit with a Fable window too, Research with
// room, Client A at its weekly limit (a reading two hours old), Work at its 5-hour limit; Codex
// from its records, Gemini's model families by the day from Google, Antigravity's model groups
// from `agy` (its Claude/GPT 5 hours used up), Qoder's credit pool. Agents with no source
// (Aider, Goose) have none. At the rate they are used, Personal's 5 hours run out within the
// hour and Research's in about 3, both before they reset.
import type { TeamQuotaReading } from '../../types';
import { ids } from '../fixtures';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

const PERSONAL_RESET = 2 * HOUR;

type Sample = Omit<TeamQuotaReading, 'observedAt' | 'resetsAt' | 'runsOutAt'> & {
  /** From now. */
  resetsIn?: number;
  /** Before now. */
  readAgo: number;
  /** From now. */
  runsOutIn?: number;
};

const five = (usedPercent: number, resetsIn: number, readAgo: number): Sample => ({
  window: 'five_hour',
  minutes: 300,
  source: 'claude_code',
  usedPercent,
  resetsIn,
  readAgo,
});

const week = (usedPercent: number, resetsIn: number, readAgo: number): Sample => ({
  window: 'weekly',
  minutes: 10_080,
  source: 'claude_code',
  usedPercent,
  resetsIn,
  readAgo,
});

const SAMPLES: Readonly<Record<string, readonly Sample[]>> = {
  [`account:${ids.personal}`]: [
    { ...five(93, PERSONAL_RESET, 4 * MINUTE), runsOutIn: 25 * MINUTE },
    week(71, 4 * DAY + 3 * HOUR, 4 * MINUTE),
    { ...week(48, 4 * DAY + 3 * HOUR, 4 * MINUTE), name: 'Fable' },
  ],
  [`account:${ids.research}`]: [
    { ...five(35, 3 * HOUR + 20 * MINUTE, 6 * MINUTE), runsOutIn: 3 * HOUR + 5 * MINUTE },
    week(82, 3 * DAY, 6 * MINUTE),
  ],
  [`account:${ids.work}`]: [five(100, 115 * MINUTE, 2 * MINUTE), week(58, 3 * DAY, 2 * MINUTE)],
  [`account:${ids.clientA}`]: [
    five(64, 40 * MINUTE, 2 * HOUR + 10 * MINUTE),
    week(100, 3 * DAY, 2 * HOUR + 10 * MINUTE),
  ],
  'agent:a1cx': [
    { ...five(41, 2 * HOUR + 14 * MINUTE, 3 * MINUTE), source: 'codex_records' },
    { ...week(63, 3 * DAY + 5 * HOUR, 3 * MINUTE), source: 'codex_records' },
  ],
  'agent:a5gm': ['Pro', 'Flash', 'Flash Lite'].map((name, index) => ({
    window: 'five_hour',
    minutes: 1440,
    name,
    source: 'vendor',
    usedPercent: [92, 35, 6][index],
    resetsIn: 9 * HOUR + 40 * MINUTE,
    readAgo: 4 * MINUTE,
  })),
  'agent:a6ag': [
    { ...five(20, 3 * HOUR, 2 * MINUTE), name: 'Gemini', source: 'agent_command' },
    { ...week(45, 5 * DAY, 2 * MINUTE), name: 'Gemini', source: 'agent_command' },
    {
      ...five(100, 65 * MINUTE, 2 * MINUTE),
      name: 'Claude/GPT',
      source: 'agent_command',
      isLimited: true,
    },
    { ...week(77, 5 * DAY, 2 * MINUTE), name: 'Claude/GPT', source: 'agent_command' },
  ],
  'agent:a7qd': [
    {
      window: 'weekly',
      source: 'vendor',
      usedPercent: 37,
      resetsIn: 12 * DAY,
      readAgo: 9 * MINUTE,
    },
  ],
};

const readAt = (samples: readonly Sample[], now: number): TeamQuotaReading[] =>
  samples.map(({ resetsIn, readAgo, runsOutIn, ...reading }) => ({
    ...reading,
    ...(reading.usedPercent !== undefined && reading.usedPercent >= 100 ? { isLimited: true } : {}),
    ...(resetsIn === undefined ? {} : { resetsAt: new Date(now + resetsIn).toISOString() }),
    observedAt: new Date(now - readAgo).toISOString(),
    ...(runsOutIn === undefined ? {} : { runsOutAt: new Date(now + runsOutIn).toISOString() }),
  }));

/** A member's readings at `now`, by worker key; none for one with no source. */
export function sampleWindows(key: string, now: number): TeamQuotaReading[] | undefined {
  const samples = SAMPLES[key];
  return samples && readAt(samples, now);
}

/** What an account's Codex says of its own usage; `isFull`: its five hours are used up. */
export function codexWindows(now: number, isFull = false): TeamQuotaReading[] {
  const own = { source: 'agent_command' } as const;
  const fiveHour = isFull ? five(100, 47 * MINUTE, MINUTE) : five(64, 3 * HOUR, MINUTE);
  return readAt(
    [
      { ...fiveHour, ...own },
      { ...week(41, 75 * HOUR, MINUTE), ...own },
    ],
    now,
  );
}
