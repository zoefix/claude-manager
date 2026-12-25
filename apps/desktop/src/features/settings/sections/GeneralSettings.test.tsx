import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GeneralSettings } from './GeneralSettings';

describe('general settings', () => {
  it('speaks of the system tray and this computer on Windows', async () => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(<GeneralSettings />);

    expect(await screen.findByText('系統匣圖示')).toBeVisible();
    expect(screen.getByRole('switch', { name: '系統匣圖示' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: '登入時開啟' })).toBeInTheDocument();
    expect(
      screen.getByText('這台電腦的剪貼簿只在你貼上、或程式助手控制它時，才會進沙箱'),
    ).toBeVisible();

    expect(screen.queryByText('選單列圖示')).toBeNull();
    expect(screen.queryByRole('switch', { name: '選單列圖示' })).toBeNull();
    // Closing the window takes its taskbar button away already.
    expect(screen.queryByRole('switch', { name: /Dock|工作列/ })).toBeNull();
    const text = document.body.textContent;
    expect(text).not.toContain('Mac');
    expect(text).not.toContain('選單列');
    expect(text).not.toContain('⌘');
    unmount();
  });

  it('keeps the menu bar and the Mac on macOS', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<GeneralSettings />);

    expect(await screen.findByText('選單列圖示')).toBeVisible();
    expect(screen.getByRole('switch', { name: '選單列圖示' })).toBeInTheDocument();
    expect(
      screen.getByText('Mac 的剪貼簿只在你貼上、或程式助手控制這台電腦時，才會進沙箱'),
    ).toBeVisible();

    // 控制這台電腦 is what the feature is called, on a Mac too.
    const text = document.body.textContent?.replace('控制這台電腦', '');
    expect(text).not.toContain('系統匣');
    expect(text).not.toContain('Windows');
    expect(text).not.toContain('這台電腦');
    expect(text).not.toContain('Ctrl');
    unmount();
  });

  it('hides the Dock icon only while the menu bar icon is there to come back by', async () => {
    pretendPlatform('mac');
    const { user, connection, unmount } = renderWithProviders(<GeneralSettings />);
    const menuBar = await screen.findByRole('switch', { name: '選單列圖示' });
    const dock = screen.getByRole('switch', { name: '在背景執行時隱藏 Dock 圖示' });
    expect(dock).not.toBeChecked();
    expect(dock).toHaveAccessibleDescription(
      '關閉視窗後，或登入時自動開啟時，只留選單列圖示，從那裡或再次打開 Claude Manager 回來。開啟這項會一併打開選單列圖示。',
    );

    await user.click(menuBar);
    await waitFor(() => expect(menuBar).not.toBeChecked());
    // Turning it on brings the menu bar icon back with it.
    await user.click(dock);
    await waitFor(() => expect(dock).toBeChecked());
    expect(menuBar).toBeChecked();
    expect(await connection.client.call('prefs.get', null)).toMatchObject({
      hideIconInBackground: true,
      menuBar: true,
    });

    // Without the menu bar icon, the Dock icon stays.
    await user.click(menuBar);
    await waitFor(() => expect(menuBar).not.toBeChecked());
    expect(dock).not.toBeChecked();
    expect(await connection.client.call('prefs.get', null)).toMatchObject({
      hideIconInBackground: false,
      menuBar: false,
    });
    unmount();
  });

  it('leaves the menu bar icon on when the Dock icon comes back', async () => {
    pretendPlatform('mac');
    const { user, connection, unmount } = renderWithProviders(<GeneralSettings />, {
      language: 'en',
    });
    const dock = await screen.findByRole('switch', { name: 'Hide Dock icon in the background' });
    await user.click(dock);
    await waitFor(() => expect(dock).toBeChecked());
    await user.click(dock);
    await waitFor(() => expect(dock).not.toBeChecked());
    expect(screen.getByRole('switch', { name: 'Menu bar icon' })).toBeChecked();
    expect(await connection.client.call('prefs.get', null)).toMatchObject({
      hideIconInBackground: false,
      menuBar: true,
    });
    unmount();
  });

  it('says when idle time counts, and nothing more', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<GeneralSettings />);

    expect(
      await screen.findByText('帳號沒有任何工作階段（包括插件開的對話）時才會計時'),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: /閒置自動停止/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /結束 App 時/ })).toBeInTheDocument();
    // Rows whose label says it all carry no description.
    expect(document.body.textContent).not.toContain('自動開啟 Claude Manager');
    unmount();
  });

  it('turns copying from Linux off and on', async () => {
    pretendPlatform('mac');
    const { user, connection, unmount } = renderWithProviders(<GeneralSettings />);
    const copying = await screen.findByRole('switch', { name: '從沙箱拷貝到剪貼簿' });
    expect(copying).toBeChecked();

    await user.click(copying);
    await waitFor(() => expect(copying).not.toBeChecked());
    const saved = await connection.client.call('prefs.get', null);
    expect(saved.copyFromLinux).toBe(false);
    await user.click(copying);
    await waitFor(() => expect(copying).toBeChecked());
    unmount();
  });

  it('says 複製 and this computer on Windows', async () => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(<GeneralSettings />);
    expect(await screen.findByRole('switch', { name: '從沙箱複製到剪貼簿' })).toBeChecked();
    expect(document.body.textContent).toContain('這台電腦的剪貼簿');
    unmount();
  });

  it('speaks of Windows in English too', async () => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(<GeneralSettings />, { language: 'en' });

    expect(await screen.findByText('System tray icon')).toBeVisible();
    expect(screen.getByRole('switch', { name: 'System tray icon' })).toBeInTheDocument();
    expect(
      screen.getByText(
        'This PC’s clipboard goes in only when you paste, or when a coding agent controls it',
      ),
    ).toBeVisible();
    expect(screen.queryByText('Menu bar icon')).toBeNull();
    expect(document.body.textContent).not.toContain('Mac');
    unmount();
  });

  it('chooses where new sandboxes go, but not for another computer', async () => {
    pretendPlatform('mac');
    const own = renderWithProviders(<GeneralSettings />);
    expect(await screen.findByRole('region', { name: '儲存空間' })).toBeVisible();
    own.unmount();

    const linked = renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <GeneralSettings />
      </LinkedWindowProvider>,
    );
    expect(await screen.findByRole('switch', { name: '從沙箱拷貝到剪貼簿' })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: '儲存空間' })).toBeNull();
    linked.unmount();
  });
});
