// What is said of a sign-in that came to nothing: by the way that was used, and why.
import { screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { CodexSignInWay, ErrorCode } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CodexSignInFailure } from './CodexSignInFailure';

const ALLOW_FIRST = '要先在 ChatGPT 的安全性設定裡允許用代碼登入；公司或學校的帳號由管理員開啟。';
const TOO_LONG = '登入 Codex 等得太久，已經停了。請再試一次。';

it.each<[CodexSignInWay, ErrorCode, string]>([
  ['browser', 'codex_sign_in_timed_out', TOO_LONG],
  [
    'browser',
    'login_callback_failed',
    '無法完成「claude2」的登入。請再試一次。如果一直失敗，請改用驗證碼登入。',
  ],
  // Whoever used a code is not sent to use one, but told what lets them.
  ['deviceCode', 'login_callback_failed', ALLOW_FIRST],
  ['deviceCode', 'codex_sign_in_timed_out', TOO_LONG + ALLOW_FIRST],
  [
    'deviceCode',
    'codex_device_code_off',
    '現在不能用代碼登入。請先在 ChatGPT 的安全性設定裡允許；公司或學校的帳號由管理員開啟。',
  ],
])('says once what helps (%s, %s)', async (way, code, said) => {
  const error = apiError(code, 'as the service put it', { account: 'claude2' });
  const signIn = { way, step: null, error, isStopped: false };
  const { unmount } = renderWithProviders(
    <CodexSignInFailure
      view={sampleInstance('personal')}
      signIn={{ ...signIn, start: vi.fn(), openPage: vi.fn(), cancel: vi.fn() }}
      onCancel={vi.fn()}
    />,
  );
  const title = await screen.findByText('沒能登入 Codex');
  expect(title.nextElementSibling?.textContent).toBe(said);
  unmount();
});
