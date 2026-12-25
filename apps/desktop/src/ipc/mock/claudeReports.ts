import { commandOf } from '@/features/accounts/accountStatus';
import type { Methods } from '../methods';
import type { ClaudeFeedback, FeedbackItem } from '../types';
import { HOME } from './fixtures';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const REFERENCE_ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

function reference(): string {
  let text = '';
  for (let index = 0; index < 8; index += 1) {
    text += REFERENCE_ALPHABET[Math.floor(Math.random() * REFERENCE_ALPHABET.length)];
  }
  return text;
}

/** A screenshot as Claude might take one: a page that failed, in the account browser. */
function screenshot(): string {
  const svg = `
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1600 1000">
  <rect width="1600" height="1000" fill="#f6f6f7"/>
  <rect width="1600" height="64" fill="#e8e8ec"/>
  <circle cx="36" cy="32" r="9" fill="#ff5f57"/><circle cx="64" cy="32" r="9" fill="#febc2e"/>
  <circle cx="92" cy="32" r="9" fill="#28c840"/>
  <rect x="160" y="16" width="980" height="32" rx="16" fill="#ffffff"/>
  <text x="186" y="38" font-family="Helvetica, Arial" font-size="17" fill="#5f6368">https://app.example.com/dashboard</text>
  <g transform="translate(800 470)" text-anchor="middle" font-family="Helvetica, Arial">
    <circle cy="-150" r="56" fill="#fde7e7"/>
    <path d="M-20 -170 L20 -130 M20 -170 L-20 -130" stroke="#d93025" stroke-width="9" stroke-linecap="round"/>
    <text y="-40" font-size="40" font-weight="600" fill="#202124">This site can’t be reached</text>
    <text y="10" font-size="22" fill="#5f6368">The connection was reset.</text>
    <text y="60" font-size="18" fill="#80868b">ERR_CONNECTION_RESET</text>
  </g>
</svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg.replace(/\s*\n\s*/g, ' '))}`;
}

function item(name: string, kind: FeedbackItem['kind'], size: number, redactions = 0) {
  return { name, kind, size, truncated: false, redactions } satisfies FeedbackItem;
}

/**
 * Reports the accounts' Claude sent with `cm-feedback`, kept as the daemon keeps them. One went
 * out two days ago; `send` adds another and announces it, as `feedback.claudeSent` does.
 */
export class MockClaudeReports {
  private readonly reports: ClaudeFeedback[] = [];

  constructor(private readonly runtime: MockRuntime) {
    const research = runtime.sortedInstances().find((entry) => entry.instance.slot === 4);
    if (research) {
      this.reports.push({
        summary: {
          id: crypto.randomUUID(),
          reference: reference(),
          kind: 'suggestion',
          title: '讓帳號瀏覽器的分頁可以在帳號之間移動',
          instance: research.instance.id,
          account: research.instance.name,
          sentAt: new Date(Date.now() - 2 * 86_400_000 - 3_600_000).toISOString(),
          items: 0,
          images: 0,
        },
        description:
          '使用者想把在 Research 開的研究資料分頁直接交給 Work 帳號繼續處理，現在只能複製網址再重新登入。\n\n希望在分頁的選單加上「移到其他帳號」，並保留各帳號自己的登入狀態。\n\n— 由帳號「Research」沙箱裡的程式助手透過 Claude Manager 內建的 cm-feedback 工具送出。',
        items: [],
        images: [],
      });
    }
  }

  /** The account in `slot` sends a bug report with logs and a screenshot. */
  send(slot: number): void {
    const entry = this.runtime.sortedInstances().find((each) => each.instance.slot === slot);
    if (!entry) return;
    const today = new Date().toISOString().slice(0, 10);
    const folder = `accounts/${commandOf(entry)}`;
    const items = [
      item('diagnostics.txt', 'summary', 188),
      item('system.json', 'system', 3_204, 2),
      item('doctor.json', 'doctor', 2_406),
      { ...item(`logs/daemon/daemon.${today}.log`, 'daemonLog', 2_871_200, 6), date: today },
      { ...item('logs/app/gui.log', 'appLog', 286_720, 1), date: today },
      {
        ...item(`${folder}/linux/console.log`, 'linuxConsole', 96_256),
        instance: entry.instance.id,
        date: today,
      },
    ];
    const report: ClaudeFeedback = {
      summary: {
        id: crypto.randomUUID(),
        reference: reference(),
        kind: 'bug',
        title: '換了代理伺服器之後，帳號的 Chrome 一直回報 ECONNRESET',
        instance: entry.instance.id,
        account: entry.instance.name,
        sentAt: new Date().toISOString(),
        items: items.length,
        images: 1,
      },
      description: [
        '使用者在 Claude Manager 把這個帳號的代理從 SOCKS5 換成 VLESS 之後，帳號的 Chrome 每開一個網頁都失敗，錯誤是 net::ERR_CONNECTION_RESET。同一時間沙箱裡的 curl 經代理可以正常連線，所以應該不是網站的問題。',
        '',
        '試過：關掉再開啟帳號的 Chrome，沒有改善。Claude Code 2.1.330。',
        '',
        '重現步驟：',
        '1. 在 Claude Manager 把帳號的代理換成 VLESS 節點',
        '2. 不重新啟動帳號，直接請 Claude 用 Chrome 開任何網頁',
        '',
        '預期結果：',
        'Chrome 改用新的代理，網頁正常開啟。',
        '',
        `— 由帳號「${entry.instance.name}」沙箱裡的程式助手透過 Claude Manager 內建的 cm-feedback 工具送出。`,
      ].join('\n'),
      items,
      images: [
        {
          width: 1600,
          height: 1000,
          size: 184_320,
          preview: screenshot(),
          path: `${HOME}/Library/Application Support/dev.zoe.claude-manager.dev/feedback/claude/01.png`,
        },
      ],
    };
    this.reports.unshift(report);
    this.runtime.emit({ event: 'feedback.claudeSent', data: report.summary });
  }

  handlers() {
    return {
      'feedback.claudeList': () => this.reports.map((report) => report.summary),
      'feedback.claudeGet': ({ id }) =>
        this.reports.find((report) => report.summary.id === id) ??
        this.runtime.fail('not_found', `report ${id}`),
    } satisfies {
      [M in keyof Methods as M extends `feedback.claude${string}` ? M : never]: Handler<M>;
    };
  }
}

const kept = new WeakMap<MockRuntime, MockClaudeReports>();

export function claudeReportsOf(runtime: MockRuntime): MockClaudeReports {
  let reports = kept.get(runtime);
  if (!reports) {
    reports = new MockClaudeReports(runtime);
    kept.set(runtime, reports);
  }
  return reports;
}
