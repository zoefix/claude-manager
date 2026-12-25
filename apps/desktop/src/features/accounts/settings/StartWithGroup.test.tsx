import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { getUiPreferences, setBothSidesReminder } from '@/app/uiPreferences';
import { resetStartChoice, shellWith } from '@/features/accounts/startChoice/startChoiceTestKit';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OverviewPage } from '../OverviewPage';
import { StartWithGroup } from './StartWithGroup';

afterEach(resetStartChoice);

describe('the account’s 啟動時使用 setting', () => {
  it('asks each time at first, and what is picked is what Start opens', async () => {
    const { bridge, connection, calls } = shellWith();
    const { user, unmount } = renderWithProviders(
      <>
        <StartWithGroup view={sampleInstance('research')} />
        <OverviewPage />
      </>,
      { connection },
    );
    const group = await screen.findByRole('group', { name: '開啟方式' });
    const select = within(group).getByRole('button', { name: /啟動時使用/ });
    expect(select).toHaveTextContent('每次詢問');

    await user.click(select);
    await user.click(await screen.findByRole('option', { name: '桌面版' }));
    expect(getUiPreferences().startWith).toEqual({ [ids.research]: 'desktop' });
    expect(select).toHaveTextContent('桌面版');

    const row = (await screen.findByRole('link', { name: /^Research/ })).closest('li');
    if (!row) throw new Error('Missing the row of Research');
    await user.click(within(row).getByRole('button', { name: '啟動' }));
    await waitFor(() => expect(bridge.open).toHaveBeenCalledWith(ids.research));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(calls('instance.start')).toHaveLength(0);

    await user.click(select);
    await user.click(await screen.findByRole('option', { name: '每次詢問' }));
    expect(getUiPreferences().startWith).toEqual({});
    unmount();
  });

  it('turns the reminder about both sides back on', async () => {
    setBothSidesReminder(ids.research, false);
    const { connection } = shellWith();
    const { user, unmount } = renderWithProviders(
      <StartWithGroup view={sampleInstance('research')} />,
      { connection },
    );
    const reminder = await screen.findByRole('switch', { name: '兩邊同時開時提醒' });
    expect(reminder).not.toBeChecked();
    await user.click(reminder);
    expect(reminder).toBeChecked();
    expect(getUiPreferences().bothSidesReminderOff).toEqual({});
    unmount();
  });

  it('is not there where 桌面版 can’t show', async () => {
    const { connection } = shellWith({ isSupported: false });
    const { unmount } = renderWithProviders(
      <>
        <StartWithGroup view={sampleInstance('research')} />
        <p>after</p>
      </>,
      { connection },
    );
    await screen.findByText('after');
    expect(screen.queryByRole('group', { name: '開啟方式' })).toBeNull();
    unmount();
  });
});
