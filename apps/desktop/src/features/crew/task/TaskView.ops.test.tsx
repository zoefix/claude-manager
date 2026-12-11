import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { MockCrew } from '@/ipc/mock/crew';
import { FOLDER } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { resetChanges } from '../changes/changesStore';
import { crewMock, findTask } from '../crewTestKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetChanges();
  dispose?.();
  dispose = null;
});

/** One task of the sample project, with every state the showcase adds. */
function open(task: string, { at, prepare }: Setup = {}) {
  const { connection, crew } = crewMock();
  crew.showOps();
  dispose = connection.dispose;
  prepare?.(crew);
  const call = vi.spyOn(connection.client, 'call');
  const path = `/team?project=g1cmdv&task=${task}${at ? `&at=${at}` : ''}`;
  const rendered = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  return { ...rendered, connection, crew, call };
}

interface Setup {
  at?: 'middle';
  prepare?: (crew: MockCrew) => void;
}

const region = (view: HTMLElement, name: string | RegExp) =>
  within(view).findByRole('region', { name });

describe('a command to approve', () => {
  it('shows the whole of it and runs it by one press', async () => {
    const { user, call } = open('th0009');
    const view = await findTask('部署登入頁預覽');
    const card = await region(view, '要執行這個指令嗎？');
    expect(card).toHaveTextContent('pnpm run deploy:preview -- --site sign-in');
    expect(card).toHaveTextContent('想把登入頁部署到預覽站台給你看。');
    expect(within(card).queryByRole('button', { name: '顯示完整指令' })).toBeNull();
    await user.click(within(card).getByRole('button', { name: '核准執行' }));
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q2',
      approve: true,
    });
    expect(await screen.findByText('已核准，前端會執行')).toBeInTheDocument();
  });

  it('waits for 駕駛員 until the person decides it', async () => {
    const { user, call } = open('th0009', {
      prepare: (crew) => {
        const { question } = crew.task('th0009');
        if (question) question.to = 'lead';
      },
    });
    const card = await region(await findTask('部署登入頁預覽'), '在等駕駛員核准指令');
    expect(within(card).queryByRole('button', { name: '核准執行' })).toBeNull();
    await user.click(within(card).getByRole('button', { name: '我來決定' }));
    await user.type(within(card).getByRole('textbox', { name: '附註（可不填）' }), '先別部署');
    await user.click(within(card).getByRole('button', { name: '不核准' }));
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q2',
      approve: false,
      note: '先別部署',
    });
  });
});

describe('a command with the member’s summary', () => {
  const summary = '只把 dist/ 上傳到預覽站台，不動正式站。風險低。';

  it('leads with the summary and 駕駛員’s advice, the whole command a press away', async () => {
    const { user } = open('th0009', {
      prepare: (crew) => {
        const { question } = crew.task('th0009');
        if (!question) return;
        question.to = 'lead';
        question.summary = summary;
        question.passedOn = {
          at: new Date(crew.runtime.now()).toISOString(),
          advice: { approve: true, note: '預覽站台本來就是給人看的' },
        };
      },
    });
    const card = await region(await findTask('部署登入頁預覽'), '要執行這個指令嗎？');
    expect(card).toHaveTextContent('前端的說明');
    expect(card).toHaveTextContent(summary);
    expect(card).toHaveTextContent('駕駛員建議核准預覽站台本來就是給人看的');
    expect(card).not.toHaveTextContent('pnpm run deploy:preview');
    expect(within(card).getByRole('button', { name: '核准執行' })).toBeInTheDocument();
    const reveal = within(card).getByRole('button', { name: '顯示完整指令' });
    expect(reveal).toHaveAttribute('aria-expanded', 'false');
    await user.click(reveal);
    expect(card).toHaveTextContent('pnpm run deploy:preview -- --site sign-in');
    const words = card.textContent ?? '';
    expect(words.indexOf('駕駛員建議核准')).toBeLessThan(words.indexOf('pnpm run deploy:preview'));
    expect(within(card).getByRole('button', { name: '收起指令' })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
  });

  it('says so when 駕駛員 did not decide in time', async () => {
    open('th0009', {
      prepare: (crew) => {
        const { question } = crew.task('th0009');
        if (!question) return;
        question.to = 'lead';
        question.passedOn = { at: new Date(crew.runtime.now()).toISOString() };
      },
    });
    const card = await region(await findTask('部署登入頁預覽'), '要執行這個指令嗎？');
    expect(card).toHaveTextContent('駕駛員 10 分鐘內沒有決定，改由你決定');
    expect(card).toHaveTextContent('pnpm run deploy:preview -- --site sign-in');
    expect(within(card).queryByRole('button', { name: '顯示完整指令' })).toBeNull();
  });

  it('keeps what cannot be seen in sight, open from the start and when folded', async () => {
    const { user } = open('th0009', {
      prepare: (crew) => {
        const { question } = crew.task('th0009');
        if (!question) return;
        question.command = 'pnpm run deploy:preview\u202e -- --site sign-in';
        question.summary = summary;
      },
    });
    const card = await region(await findTask('部署登入頁預覽'), '要執行這個指令嗎？');
    expect(card).toHaveTextContent('pnpm run deploy:preview⟨U+202E⟩ -- --site sign-in');
    await user.click(within(card).getByRole('button', { name: '收起指令' }));
    expect(card).not.toHaveTextContent('pnpm run deploy:preview');
    expect(card).toHaveTextContent('指令裡有看不見的字元，已經標出來，請看清楚。');
  });

  it('approves the same command for the rest of the task only along with a yes', async () => {
    const { user, call } = open('th0009');
    const card = await region(await findTask('部署登入頁預覽'), '要執行這個指令嗎？');
    const always = within(card).getByRole('checkbox', { name: /^這個任務之後再跑同一條指令/ });
    expect(card).toHaveTextContent('只限一字不差的同一條指令，到任務收掉為止。');
    await user.click(always);
    await user.click(within(card).getByRole('button', { name: '核准執行' }));
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q2',
      approve: true,
      always: true,
    });
    expect(
      await screen.findByText('已核准，前端會執行；這個任務再跑同一條指令也直接核准'),
    ).toBeInTheDocument();
  });

  it('never stands a no for the rest of the task', async () => {
    const { user, call } = open('th0009');
    const card = await region(await findTask('部署登入頁預覽'), '要執行這個指令嗎？');
    await user.click(within(card).getByRole('checkbox', { name: /^這個任務之後再跑同一條指令/ }));
    await user.click(within(card).getByRole('button', { name: '不核准' }));
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0009',
      question: 'q2',
      approve: false,
    });
  });
});

describe('a command that runs a script', () => {
  it('shows what changed since the goal approved it, and its whole text on request', async () => {
    const { user, call } = open('th0014');
    const card = await region(await findTask('登入頁檢查腳本'), '要執行這個指令嗎？');
    const script = within(card).getByRole('region', { name: '腳本' });
    expect(script).toHaveTextContent('scripts/check-sign-in.sh');
    expect(script).toHaveTextContent('核准後改過');
    expect(script).toHaveTextContent('這個目標核准過它，但之後內容改了，請看看改了什麼。');
    const changes = await within(script).findByRole('region', { name: /核准的版本相比$/ });
    expect(changes).toHaveTextContent('curl -fsS "$PREVIEW_URL/healthz" > /dev/null');
    expect(script).toHaveTextContent('+7−1');
    expect(call).toHaveBeenCalledWith('crew.commandScript', { task: 'th0014', question: 'q3' });

    expect(within(script).queryByRole('region', { name: '腳本內容' })).toBeNull();
    await user.click(within(script).getByRole('button', { name: '顯示完整腳本（14 行）' }));
    const text = within(script).getByRole('region', { name: '腳本內容' });
    expect(text).toHaveTextContent('#!/usr/bin/env bash');
    expect(text).toHaveTextContent('14echo "sign-in checks passed"');
  });

  it('approves the script for the goal while its text stays the same', async () => {
    const { user, call } = open('th0014');
    const card = await region(await findTask('登入頁檢查腳本'), '要執行這個指令嗎？');
    await user.click(
      within(card).getByRole('checkbox', {
        name: /^在這個目標裡，只要腳本內容不變，之後都直接核准/,
      }),
    );
    await user.click(within(card).getByRole('button', { name: '核准執行' }));
    expect(call).toHaveBeenCalledWith('crew.approve', {
      task: 'th0014',
      question: 'q3',
      approve: true,
      always: true,
    });
    expect(
      await screen.findByText('已核准，前端會執行；這個目標裡腳本內容不變就不再問'),
    ).toBeInTheDocument();
  });
});

describe('a prompt of the program’s own', () => {
  it('is answered where it shows, not through the box', async () => {
    open('th0009', {
      prepare: (crew) => {
        const { question } = crew.task('th0009');
        if (question) Object.assign(question, { kind: 'permission', to: 'you', options: [] });
      },
    });
    const view = await findTask('部署登入頁預覽');
    const card = await region(view, '在等你允許一個操作');
    expect(card).toHaveTextContent('用上面的卡片回答。');
    expect(within(view).getByRole('textbox', { name: '傳話給前端' })).toBeInTheDocument();
    expect(within(view).queryByRole('textbox', { name: '回答前端的問題' })).toBeNull();
  });
});

describe('a hand-in', () => {
  it('says where it stands, holds the box, and lets later tasks start', async () => {
    const { user, call } = open('th0001');
    const view = await findTask('忘記密碼信件範本');
    const card = await region(view, '已交件，排第 2');
    expect(card).toHaveTextContent('MQ-142 · 提交 9f1c2ab');
    expect(card).toHaveTextContent('「登入頁無障礙檢查」在等它併完');
    expect(within(view).getByText('交件中，暫時不能傳話。要改的話先撤回。')).toBeInTheDocument();
    expect(within(view).queryByRole('textbox')).toBeNull();
    expect(within(view).queryByRole('button', { name: '合併' })).toBeNull();
    await user.click(within(card).getByRole('button', { name: '不用等' }));
    const dialog = await screen.findByRole('alertdialog', { name: '讓後面的任務先開始？' });
    await user.click(within(dialog).getByRole('button', { name: '不用等' }));
    expect(call).toHaveBeenCalledWith('crew.handIn', { task: 'th0001', step: 'dont_wait' });
    await waitFor(() => expect(card).toHaveTextContent('不再等它'));
  });

  it('is taken back once asked', async () => {
    const { user, call } = open('th0001');
    const view = await findTask('忘記密碼信件範本');
    const card = await region(view, '已交件，排第 2');
    await user.click(within(card).getByRole('button', { name: '撤回' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '撤回「忘記密碼信件範本」的交件？',
    });
    await user.click(within(dialog).getByRole('button', { name: '撤回' }));
    expect(call).toHaveBeenCalledWith('crew.handIn', { task: 'th0001', step: 'withdraw' });
    await region(view, '已撤回，還沒併');
    expect(await within(view).findByRole('textbox')).toBeInTheDocument();
  });

  it('is marked by hand where no command tells how it went', async () => {
    const { user, call } = open('th0003');
    const card = await region(await findTask('帳號鎖定通知'), '已交件，等你或駕駛員標記結果');
    await user.click(within(card).getByRole('button', { name: '標記為已併' }));
    await user.type(within(card).getByRole('textbox'), 'abc1234{Enter}');
    expect(call).toHaveBeenCalledWith('crew.handIn', {
      task: 'th0003',
      step: 'mark_merged',
      commit: 'abc1234',
    });
  });

  it('says why a merge is not finished here, and takes the commit it became', async () => {
    const { user, call } = open('th0001', {
      prepare: (crew) => {
        const task = crew.task('th0001');
        task.next = 'you';
        task.handIn = {
          state: 'merged',
          at: new Date().toISOString(),
          commit: '9f1c2ab',
          reason: 'main does not have commit 9f1c2ab here yet',
        };
      },
    });
    const view = await findTask('忘記密碼信件範本');
    const card = await region(view, '佇列已併入，這裡還沒收尾');
    expect(card).toHaveTextContent('常見原因：還沒 pull');
    expect(card).toHaveTextContent('main does not have commit 9f1c2ab here yet');
    expect(within(view).getByText(/要傳話請先撤回/)).toBeInTheDocument();
    expect(within(card).getByRole('button', { name: '不用等' })).toBeInTheDocument();
    expect(within(card).getByRole('button', { name: '撤回' })).toBeInTheDocument();
    expect(within(card).queryByRole('button', { name: '標記為退回' })).toBeNull();
    await user.click(within(card).getByRole('button', { name: '標記為已併' }));
    const confirm = within(card).getByRole('button', { name: '確認已併' });
    expect(confirm).toBeDisabled();
    const field = within(card).getByRole('textbox', { name: /併成的提交/ });
    await user.type(field, 'xyz');
    expect(card).toHaveTextContent('至少 7 個十六進位字元');
    await user.clear(field);
    await user.type(field, '51d0e3cab{Enter}');
    expect(call).toHaveBeenCalledWith('crew.handIn', {
      task: 'th0001',
      step: 'mark_merged',
      commit: '51d0e3cab',
    });
  });

  it('goes in again after it was turned down, which is no refusal', async () => {
    const { user, call } = open('th0002');
    const view = await findTask('登入紀錄寫入稽核表');
    expect(await region(view, '被退回')).toHaveTextContent('整合測試失敗：audit_log_keeps_the_ip');
    await user.click(within(view).getByRole('button', { name: '再交一次' }));
    expect(call).toHaveBeenCalledWith('crew.mergeTasks', { tasks: ['th0002'] });
    expect(await screen.findByText('已交件「登入紀錄寫入稽核表」')).toBeInTheDocument();
    expect(within(view).queryByRole('alert')).toBeNull();
  });
});

describe('a report', () => {
  it('says how it stands, what to decide, and opens its evidence in the changes', async () => {
    const { user } = open('t00006', { at: 'middle' });
    const view = await findTask('登入失敗次數限制');
    const head = await within(view).findByRole('button', { name: /^做完了，還沒驗證/ });
    expect(view).toHaveTextContent('連續失敗 5 次會鎖 15 分鐘');
    expect(view).toHaveTextContent('鎖定 15 分鐘是否符合客服規定？');
    await user.click(head);
    expect(await within(view).findByRole('button', { name: '打開：lockout.md' })).toBeVisible();
    await user.click(within(view).getByRole('button', { name: 'src/auth/limit.rs' }));
    const changes = await region(view, '改動');
    const file = within(changes).getByRole('option', { name: /limit\.rs/ });
    expect(file).toHaveAttribute('aria-selected', 'true');
  });

  it('finds what was delivered by a relative path in the goal’s folder', async () => {
    const { user, crew, connection } = open('t00006', {
      prepare: (crew) => {
        const card = crew.cards.get('t00006');
        if (card) card.files = ['.claude/crew-files/t00006/lockout.md'];
      },
    });
    const reveal = vi.spyOn(connection.host, 'revealInFinder');
    const view = await findTask('登入失敗次數限制');
    await user.click(await within(view).findByRole('button', { name: /^做完了，還沒驗證/ }));
    const name = '在 Finder 中顯示：lockout.md';
    await user.click(await within(view).findByRole('button', { name }));
    const { folder } = crew.goal(crew.task('t00006').goal);
    expect(reveal).toHaveBeenCalledWith(
      `${folder}/.claude/crew-files/t00006/lockout.md`,
      expect.arrayContaining([folder]),
    );
  });

  it('names what lies outside the project but never opens or shows it', async () => {
    const { user, connection } = open('t00006', {
      prepare: (crew) => {
        const card = crew.cards.get('t00006');
        if (card) {
          card.files = ['/Users/me/.ssh/id_rsa'];
          card.evidence = ['/etc/hosts.txt'];
        }
        crew.task('t00006').summary = '細節見 [金鑰](/Users/me/.ssh/key.txt)';
      },
    });
    const reveal = vi.spyOn(connection.host, 'revealInFinder');
    const editor = vi.spyOn(connection.host, 'openInEditor');
    const view = await findTask('登入失敗次數限制');
    await user.click(await within(view).findByRole('button', { name: /^做完了，還沒驗證/ }));
    expect(await within(view).findByText('在專案之外 · ~/.ssh')).toBeInTheDocument();
    expect(within(view).queryByRole('button', { name: '打開：id_rsa' })).toBeNull();
    expect(within(view).queryByRole('button', { name: '在 Finder 中顯示：id_rsa' })).toBeNull();
    expect(within(view).getByText('/etc/hosts.txt')).toBeInTheDocument();
    expect(within(view).queryByRole('button', { name: '/etc/hosts.txt' })).toBeNull();
    await user.click(await within(view).findByRole('button', { name: '金鑰' }));
    expect(await screen.findByText('key.txt 在專案資料夾之外，沒有開啟')).toBeInTheDocument();
    expect(reveal).not.toHaveBeenCalled();
    expect(editor).not.toHaveBeenCalled();
  });

  it('says so when the app finds that a file leads outside the project', async () => {
    const { user, connection } = open('t00006', { at: 'middle' });
    const outside = () => Promise.reject(apiError('folder_not_shared', 'outside'));
    vi.spyOn(connection.host, 'openInEditor').mockImplementation(outside);
    const reveal = vi.spyOn(connection.host, 'revealInFinder').mockImplementation(outside);
    const view = await findTask('登入失敗次數限制');
    await user.click(await within(view).findByRole('button', { name: /^做完了，還沒驗證/ }));
    await user.click(await within(view).findByRole('button', { name: '打開：lockout.md' }));
    expect(await screen.findByText('lockout.md 在專案資料夾之外，沒有開啟')).toBeInTheDocument();
    expect(reveal).toHaveBeenCalledOnce();
  });

  it('shows a review’s comments and sends back those picked', async () => {
    const { user, call } = open('th0012');
    const view = await findTask('審查：登入失敗次數限制');
    expect(await within(view).findByText('修了再放行')).toBeInTheDocument();
    const second = await within(view).findByRole('checkbox', { name: '選第 2 則意見' });
    expect(second).toBeChecked();
    await user.click(second);
    await user.click(within(view).getByRole('button', { name: '退回給作者（1）' }));
    expect(call).toHaveBeenCalledWith('crew.sendBack', { task: 'th0012', comments: [0] });
    expect(await screen.findByText('已退回給後端')).toBeInTheDocument();
    expect(await within(view).findByText('已退回給作者，修好後再審')).toBeInTheDocument();
  });

  it('goes from a comment to its line in what was reviewed', async () => {
    const { user } = open('th0012');
    const view = await findTask('審查：登入失敗次數限制');
    await user.click(await within(view).findByRole('button', { name: 'src/auth/limit.rs:6' }));
    const author = await findTask('登入失敗次數限制');
    const changes = await region(author, '改動');
    await waitFor(() =>
      expect(within(changes).getByRole('button', { name: '在第 6 行寫意見' })).toHaveFocus(),
    );
  });
});

describe('what a task changed', () => {
  it('says when a comment’s line is not part of the change', async () => {
    const { user } = open('th0012');
    const view = await findTask('審查：登入失敗次數限制');
    await user.click(await within(view).findByRole('button', { name: 'src/auth/session.rs:52' }));
    const changes = await region(await findTask('登入失敗次數限制'), '改動');
    expect(await within(changes).findByText(/^第 52 行不在改動的範圍裡/)).toBeInTheDocument();
  });

  it('takes a comment on a line and sends the comments back as one message', async () => {
    const { user, call } = open('t00006', { at: 'middle' });
    const view = await findTask('登入失敗次數限制');
    const toggle = await within(view).findByRole('button', { name: '改動，4 個檔案' });
    await user.click(toggle);
    const changes = await region(view, '改動');
    await user.click(await within(changes).findByRole('option', { name: /limit\.rs/ }));
    await user.click(await within(changes).findByRole('button', { name: '在第 6 行寫意見' }));
    const box = within(changes).getByRole('textbox', { name: '第 6 行的意見' });
    expect(box).toHaveFocus();
    await user.type(box, '改用設定值{Enter}');
    expect(within(changes).getByRole('button', { name: '在第 6 行寫意見' })).toHaveFocus();
    expect(changes).toHaveTextContent('改用設定值');
    await user.click(within(changes).getByRole('button', { name: '退回（1）' }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.send', {
        task: 't00006',
        text: expect.stringContaining('src/auth/limit.rs 第 6 行'),
      }),
    );
    expect(await screen.findByText('意見已退回給後端')).toBeInTheDocument();
    expect(within(view).queryByRole('region', { name: '改動' })).toBeNull();
  });

  it('goes back to the conversation by Escape, the keyboard on the way in', async () => {
    const { user } = open('t00006', { at: 'middle' });
    const view = await findTask('登入失敗次數限制');
    const toggle = await within(view).findByRole('button', { name: '改動，4 個檔案' });
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await region(view, '改動');
    await user.keyboard('{Escape}');
    expect(within(view).queryByRole('region', { name: '改動' })).toBeNull();
    expect(toggle).toHaveFocus();
  });
});

describe('what a stopped or waiting task needs', () => {
  it('says why it stopped and hands it over, saying so once the card is gone', async () => {
    const { user, call, crew } = open('t00005');
    const view = await findTask(crew.task('t00005').title);
    const stop = await region(view, /^對話太長/);
    await user.click(within(stop).getByRole('button', { name: '換人' }));
    await user.click(await screen.findByRole('menuitem', { name: /^調研/ }));
    expect(call).toHaveBeenCalledWith('crew.moveTask', {
      task: 't00005',
      member: expect.any(String),
    });
    expect(await screen.findByText('已交給調研')).toBeInTheDocument();
  });

  it('leads with reassigning where going on would stop again, as the list does', async () => {
    const { crew } = open('t00005', {
      prepare: (crew) => {
        crew.task('t00005').stop = { reason: 'error', cause: 'open_elsewhere' };
      },
    });
    const view = await findTask(crew.task('t00005').title);
    const stop = await region(view, /^這段對話正在別的地方開著/);
    expect(within(stop).getByRole('button', { name: '換人' })).toBeInTheDocument();
    expect(within(stop).queryByRole('button', { name: '繼續' })).toBeNull();
  });

  it('says what it waits for outside, and stops waiting by one press', async () => {
    const { user, call } = open('th0005');
    const card = await region(await findTask('等設計稿匯出後切圖'), '在等');
    expect(card).toHaveTextContent('design/sign-in@2x.png 出現或改變');
    expect(card).toHaveTextContent('等設計稿');
    await user.click(within(card).getByRole('button', { name: '不等了' }));
    expect(call).toHaveBeenCalledWith('crew.cancelWatch', { watch: 'w00001' });
    expect(await screen.findByText('不再等了')).toBeInTheDocument();
  });

  it('names every file of a wait that any of several may end', async () => {
    open('th0005', {
      prepare: (crew) => {
        const watch = crew.watches.find((each) => each.id === 'w00001');
        if (!watch) throw new Error('no watch w00001');
        watch.condition = {
          kind: 'files',
          paths: [`${FOLDER}/design/sign-in@2x.png`, `${FOLDER}/design/sign-in@3x.png`],
        };
      },
    });
    const card = await region(await findTask('等設計稿匯出後切圖'), '在等');
    expect(card).toHaveTextContent(
      'design/sign-in@2x.png，design/sign-in@3x.png 其中一個出現或改變',
    );
  });

  it('notes a long silence and its limits', async () => {
    open('t00004');
    const view = await findTask('第三方登入');
    expect(await within(view).findByText(/寫入權限受限/)).toBeInTheDocument();
    expect(view).toHaveTextContent('沒有新動靜，最後在做：讀取 oauth.rs');
  });

  it('starts another try of it by the way the person says', async () => {
    const { user, call } = open('t00003');
    const view = await findTask('登入狀態與權杖更新');
    expect(view).toHaveTextContent('在排隊等建置名額，第 2 位');
    await user.click(within(view).getByRole('button', { name: '另試一版' }));
    const dialog = await screen.findByRole('dialog', { name: '另試一版' });
    await user.type(
      within(dialog).getByRole('textbox', { name: '這次想怎麼試？' }),
      '改成分步驟填寫',
    );
    await user.click(within(dialog).getByRole('radio', { name: /^調研/ }));
    await user.click(within(dialog).getByRole('button', { name: '開始試' }));
    expect(call).toHaveBeenCalledWith('crew.forkTask', {
      task: 't00003',
      direction: '改成分步驟填寫',
      member: expect.any(String),
    });
    expect(await screen.findByText('已開出另一版')).toBeInTheDocument();
  });
});
