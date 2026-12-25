import { commandOf } from '@/features/accounts/accountStatus';
import type { Methods } from '../methods';
import type { FeedbackDraft, FeedbackItem, FeedbackPhase, FeedbackReceipt } from '../types';
import { HOME } from './fixtures';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** The daemon's limits (`feedback::limits`). */
const LIMITS = {
  maxBundleBytes: 25 * 1024 * 1024,
  maxImages: 6,
  maxImageBytes: 12 * 1024 * 1024,
  maxTitleChars: 120,
  maxDescriptionChars: 20_000,
};
/** Crockford base32, as the server writes references. */
const REFERENCE_ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

interface MockDraft {
  items: FeedbackItem[];
  images: Map<string, number>;
  /** Bytes the server already has, after a failed send. */
  sent: number;
}

function isoDay(daysAgo: number): string {
  const date = new Date(Date.now() - daysAgo * 86_400_000);
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function reference(): string {
  let text = '';
  for (let index = 0; index < 8; index += 1) {
    text += REFERENCE_ALPHABET[Math.floor(Math.random() * REFERENCE_ALPHABET.length)];
  }
  return text;
}

/** What the daemon gathers on a Mac with a few accounts, as `feedback.prepare` lists it. */
function items(runtime: MockRuntime): FeedbackItem[] {
  const base = (name: string, kind: FeedbackItem['kind'], size: number): FeedbackItem => ({
    name,
    kind,
    size,
    truncated: false,
    redactions: 0,
  });
  const list: FeedbackItem[] = [
    { ...base('diagnostics.txt', 'summary', 412) },
    { ...base('system.json', 'system', 3_184), redactions: 2 },
    { ...base('doctor.json', 'doctor', 2_406) },
    {
      ...base(`logs/daemon/daemon.${isoDay(0)}.log`, 'daemonLog', 8_388_608),
      date: isoDay(0),
      truncated: true,
      redactions: 14,
    },
    {
      ...base(`logs/daemon/daemon.${isoDay(1)}.log`, 'daemonLog', 2_871_200),
      date: isoDay(1),
      redactions: 3,
    },
    { ...base(`logs/daemon/daemon.${isoDay(2)}.log`, 'daemonLog', 640_512), date: isoDay(2) },
    { ...base('logs/app/gui.log', 'appLog', 286_720), date: isoDay(0), redactions: 1 },
  ];
  for (const entry of runtime.sortedInstances().slice(0, 3)) {
    const folder = `accounts/${commandOf(entry)}`;
    list.push({
      ...base(`${folder}/linux/console.log`, 'linuxConsole', 96_256 + entry.instance.slot * 4096),
      instance: entry.instance.id,
      date: isoDay(0),
    });
    list.push({
      ...base(`${folder}/linux/helper.log`, 'linuxHelper', 12_288),
      instance: entry.instance.id,
      date: isoDay(1),
    });
  }
  list.push({
    ...base('crash/dumps/cm-daemon.exe.4120.dmp', 'crashDump', 1_843_200),
    date: isoDay(1),
    process: 'cm-daemon',
  });
  list.push({
    ...base('crash/reports/cm-daemon-2026-11-15-221408.ips', 'crashReport', 61_440),
    date: isoDay(1),
    process: 'cm-daemon',
    redactions: 4,
  });
  return list;
}

/**
 * Reports as the daemon handles them: a draft of cleaned files, screenshots, and a send that
 * reports its progress. A title containing "offline" fails once halfway, as a lost network
 * would, so the retry path can be seen.
 */
export function feedbackHandlers(runtime: MockRuntime) {
  const drafts = new Map<string, MockDraft>();
  const failedOnce = new Set<string>();
  const draftOf = (id: string): MockDraft =>
    drafts.get(id) ?? runtime.fail('not_found', `feedback draft ${id}`, { reference: id });
  const progress = (draft: string, phase: FeedbackPhase, sentBytes: number, totalBytes: number) =>
    runtime.emit({ event: 'feedback.progress', data: { draft, phase, sentBytes, totalBytes } });

  const prepare: Handler<'feedback.prepare'> = async () => {
    await runtime.sleep(runtime.options.live ? 1400 : 0);
    const id = crypto.randomUUID();
    drafts.set(id, { items: items(runtime), images: new Map(), sent: 0 });
    const draft: FeedbackDraft = {
      id,
      folder: `${HOME}/Library/Caches/dev.zoe.claude-manager/feedback/${id}/files`,
      items: structuredClone(drafts.get(id)?.items ?? []),
      limits: LIMITS,
    };
    return draft;
  };

  const addImage: Handler<'feedback.addImage'> = async ({ draft, data, path }) => {
    const entry = draftOf(draft);
    if (entry.images.size >= LIMITS.maxImages) {
      runtime.fail('invalid_request', 'too many images', { limit: String(LIMITS.maxImages) });
    }
    await runtime.sleep(runtime.options.live ? 300 : 0);
    if (!data) {
      runtime.fail('invalid_request', `the mock reads no files (${path ?? ''})`, {
        field: 'image',
      });
    }
    const size = Math.round((data.length * 3) / 4);
    const id = crypto.randomUUID().replaceAll('-', '');
    entry.images.set(id, size);
    return { id, width: 1600, height: 1000, size, thumbnail: `data:image/png;base64,${data}` };
  };

  const submit: Handler<'feedback.submit'> = async (params) => {
    const entry = draftOf(params.draft);
    if (!params.title.trim()) runtime.fail('invalid_request', 'title', { field: 'title' });
    const chosen = entry.items.filter((item) => params.items.includes(item.name));
    if (!params.includeCrashDumps && chosen.some((item) => item.kind === 'crashDump')) {
      runtime.fail('invalid_request', 'raw crash dumps need consent', {
        field: 'includeCrashDumps',
      });
    }
    const raw =
      chosen.reduce((sum, item) => sum + item.size, 0) +
      params.images.reduce((sum, image) => sum + (entry.images.get(image) ?? 0), 0);
    // Logs shrink to about a tenth; screenshots hardly at all.
    const total = Math.max(
      0,
      Math.round(chosen.reduce((sum, item) => sum + item.size, 0) / 9) +
        params.images.reduce((sum, image) => sum + (entry.images.get(image) ?? 0), 0),
    );
    const live = runtime.options.live;
    if (total > 0) {
      progress(params.draft, 'packing', 0, 0);
      await runtime.sleep(live ? 700 : 0);
      if (total > LIMITS.maxBundleBytes) {
        runtime.fail('feedback_too_large', 'too large', {
          size: `${(raw / 1048576).toFixed(1)} MB`,
          limit: '25 MB',
        });
      }
      const step = 1024 * 1024;
      for (let sent = entry.sent; sent < total; ) {
        await runtime.sleep(live ? 260 : 0);
        sent = Math.min(total, sent + step / 2);
        entry.sent = sent;
        progress(params.draft, 'uploading', sent, total);
        if (
          params.title.toLowerCase().includes('offline') &&
          !failedOnce.has(params.draft) &&
          sent >= total / 2
        ) {
          failedOnce.add(params.draft);
          runtime.fail('server_unreachable', 'the network went away');
        }
      }
      progress(params.draft, 'finishing', total, total);
      await runtime.sleep(live ? 600 : 0);
    }
    drafts.delete(params.draft);
    const receipt: FeedbackReceipt = { id: crypto.randomUUID(), reference: reference() };
    return receipt;
  };

  return {
    'feedback.prepare': prepare,
    'feedback.addImage': addImage,
    'feedback.removeImage': ({ draft, image }) => {
      draftOf(draft).images.delete(image);
      return null;
    },
    'feedback.submit': submit,
    'feedback.discard': ({ draft }) => {
      drafts.delete(draft);
      return null;
    },
  } satisfies {
    [M in keyof Methods as M extends `feedback.claude${string}`
      ? never
      : M extends `feedback.${string}`
        ? M
        : never]: Handler<M>;
  };
}
