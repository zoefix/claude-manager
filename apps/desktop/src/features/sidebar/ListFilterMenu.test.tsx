// What the filter says that conversations out of the list ran with: what the account has, each
// program with the command of its own.
import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ListFilterMenu } from './ListFilterMenu';

type Has = Pick<InstanceView['instance'], 'hasClaude' | 'hasCodex'>;

describe('ListFilterMenu', () => {
  it.each<[Has, string]>([
    [{}, '以 claude -p 執行的對話，例如腳本'],
    [{ hasCodex: true }, '以 claude -p、codex exec 執行的對話，例如腳本'],
    [{ hasClaude: false, hasCodex: true }, '以 codex exec 執行的對話，例如腳本'],
  ])('says what runs a conversation headless where the account has %o', async (has, hint) => {
    const account = { ...sampleInstance('work').instance, ...has };
    const { user, unmount } = renderWithProviders(
      <ListFilterMenu account={account} showHeadless={false} hiddenHeadless={0} />,
    );
    await user.click(await screen.findByRole('button', { name: '篩選對話' }));
    const option = await screen.findByRole('menuitemcheckbox', { name: /顯示背景對話/ });
    expect(option).toHaveTextContent(hint);
    unmount();
  });
});
