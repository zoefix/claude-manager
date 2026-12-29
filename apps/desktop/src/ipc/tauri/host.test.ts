import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FileDropEvent } from '../client';
import { createTauriHost } from './host';

const webview = vi.hoisted(() => ({
  handler: null as ((event: { payload: unknown }) => void) | null,
  unlisten: vi.fn(),
}));

vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent(handler: (event: { payload: unknown }) => void) {
      webview.handler = handler;
      return Promise.resolve(webview.unlisten);
    },
  }),
}));

afterEach(() => {
  clearMocks();
});

describe('the Tauri host bridge', () => {
  it('asks the shell for dialogs and System Settings by the commands it grants', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      if (command === 'account_archive_destination') {
        return { path: '/Users/me/Documents/Work.cmaccount', replaces: false };
      }
      return null;
    });
    const host = createTauriHost();
    expect(await host.chooseAccountArchiveDestination('Work.cmaccount')).toEqual({
      path: '/Users/me/Documents/Work.cmaccount',
      replaces: false,
    });
    await host.revealInFinder('/Users/me/Documents/Work.cmaccount');
    await host.openSystemSettings('storage');
    expect(calls).toEqual([
      { command: 'account_archive_destination', payload: { suggestedName: 'Work.cmaccount' } },
      { command: 'reveal_path', payload: { path: '/Users/me/Documents/Work.cmaccount' } },
      { command: 'open_system_settings', payload: { pane: 'storage' } },
    ]);
  });

  it('reads a picture by its account and its path there, and hands one over as bytes', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      return command === 'shared_image_read' ? Uint8Array.from([1, 2, 3]).buffer : null;
    });
    const host = createTauriHost();
    const picture = await host.readSharedImage('account-1', '/home/me/shot.png');
    expect(new Uint8Array(await picture.arrayBuffer())).toEqual(Uint8Array.from([1, 2, 3]));
    const png = Uint8Array.from([0x89, 0x50]);
    await host.copyImage(png);
    expect(calls).toEqual([
      {
        command: 'shared_image_read',
        payload: { instance: 'account-1', path: '/home/me/shot.png' },
      },
      { command: 'image_copy', payload: png },
    ]);
  });

  it('asks where the app runs from and about a background service, and moves it into the Applications folder', async () => {
    const location = {
      path: '/Users/me/Downloads/Claude Manager.app',
      isTranslocated: true,
      isWritable: false,
      applications: '/Applications/Claude Manager.app',
      settle: 'move',
    };
    const calls: string[] = [];
    mockIPC((command) => {
      calls.push(command);
      if (command === 'app_location') return location;
      if (command === 'app_launch_blocked_service') return { state: 'running', accounts: 2 };
      if (command === 'app_move_to_applications') {
        throw {
          code: 'app_move_failed',
          message: 'moving failed',
          params: { detail: 'Operation not permitted', path: location.path },
        };
      }
      return null;
    });
    const host = createTauriHost();
    expect(await host.appLocation()).toEqual(location);
    expect(await host.launchBlockedService()).toEqual({ state: 'running', accounts: 2 });
    await expect(host.moveToApplications()).rejects.toMatchObject({
      apiError: { code: 'app_move_failed', params: { path: location.path } },
    });
    expect(calls).toEqual([
      'app_location',
      'app_launch_blocked_service',
      'app_move_to_applications',
    ]);
  });

  it('opens the license texts the app carries by a command that takes no path', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      return null;
    });
    await createTauriHost().openLicenses();
    expect(calls.map(({ command }) => command)).toEqual(['licenses_open']);
    expect(calls[0]?.payload ?? {}).toEqual({});
  });

  it('restarts a stuck background service, shows the logs and gathers diagnostics by the commands it grants', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      return command === 'diagnostics_collect' ? 'Claude Manager 0.1.31\nmacOS 26.1' : null;
    });
    const host = createTauriHost();
    await expect(host.restartBackgroundService()).resolves.toBeNull();
    await host.revealLogs();
    expect(await host.collectDiagnostics()).toBe('Claude Manager 0.1.31\nmacOS 26.1');
    expect(calls.map(({ command }) => command)).toEqual([
      'daemon_restart',
      'logs_reveal',
      'diagnostics_collect',
    ]);
    // None of them takes arguments.
    for (const { payload } of calls) expect(payload ?? {}).toEqual({});
  });

  it('takes where the notice window leads and bounces the Dock by commands without arguments', async () => {
    const place = { kind: 'goal', project: 'p1', goal: 'g1' };
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      return command === 'notice_open_take' ? place : null;
    });
    const host = createTauriHost();
    expect(await host.takeNoticePlace()).toEqual(place);
    await host.requestAttention();
    expect(calls.map(({ command }) => command)).toEqual(['notice_open_take', 'attention_request']);
    for (const { payload } of calls) expect(payload ?? {}).toEqual({});
  });

  it('tells the menu bar whether there is a closed conversation to open again', async () => {
    const calls: unknown[] = [];
    mockIPC((command, payload) => {
      calls.push([command, payload]);
      return null;
    });
    await createTauriHost().setCanReopen(true);
    expect(calls).toEqual([['menu_can_reopen', { canReopen: true }]]);
  });

  it('tells the menu bar whom a new conversation is with', async () => {
    const calls: unknown[] = [];
    mockIPC((command, payload) => {
      calls.push([command, payload]);
      return null;
    });
    await createTauriHost().setNewTab('codex');
    expect(calls).toEqual([['menu_new_tab', { provider: 'codex' }]]);
  });

  it('hears that the notice window leads somewhere', async () => {
    mockIPC(() => null, { shouldMockEvents: true });
    const heard = vi.fn();
    const stop = createTauriHost().onNoticeOpen(heard);
    await vi.waitFor(async () => {
      await emit('cm://notice-open');
      expect(heard).toHaveBeenCalled();
    });
    stop();
    heard.mockClear();
    await emit('cm://notice-open');
    expect(heard).not.toHaveBeenCalled();
  });

  it('hands over why the background service could not be restarted', async () => {
    mockIPC((command) => {
      if (command === 'daemon_restart') {
        throw { code: 'busy', message: 'another restart is in progress' };
      }
      return null;
    });
    await expect(createTauriHost().restartBackgroundService()).rejects.toMatchObject({
      apiError: { code: 'busy', message: 'another restart is in progress' },
    });
  });

  it('reads a dropped picture back by its path, as its bytes', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      if (command === 'dropped_image_read') return new Uint8Array([0x89, 0x50, 0x4e, 0x47]).buffer;
      throw { code: 'invalid_request', message: 'unexpected' };
    });
    const picture = await createTauriHost().readDroppedImage('/Users/me/Desktop/cat.png');
    expect([...new Uint8Array(await picture.arrayBuffer())]).toEqual([0x89, 0x50, 0x4e, 0x47]);
    expect(calls).toEqual([
      { command: 'dropped_image_read', payload: { path: '/Users/me/Desktop/cat.png' } },
    ]);
    await createTauriHost().readDroppedImage('/Users/me/Pictures/8k.png', 'wallpaper');
    expect(calls[1]).toEqual({
      command: 'dropped_image_read',
      payload: { path: '/Users/me/Pictures/8k.png', purpose: 'wallpaper' },
    });
  });

  it('decodes byte-array responses from Tauri’s postMessage fallback', async () => {
    mockIPC((command) => {
      if (command === 'dropped_image_read') return [0x89, 0x50, 0x4e, 0x47];
      if (command === 'dropped_file_read') return [0x25, 0x50, 0x44, 0x46];
      if (command === 'shared_image_read') return [1, 2, 3];
      return null;
    });
    const host = createTauriHost();
    expect([
      ...new Uint8Array(await (await host.readDroppedImage('/a.png')).arrayBuffer()),
    ]).toEqual([0x89, 0x50, 0x4e, 0x47]);
    expect([...new Uint8Array(await (await host.readDroppedFile('/a.pdf')).arrayBuffer())]).toEqual(
      [0x25, 0x50, 0x44, 0x46],
    );
    expect([
      ...new Uint8Array(await (await host.readSharedImage('account-1', '/a.png')).arrayBuffer()),
    ]).toEqual([1, 2, 3]);
  });

  it('reads any dropped file back by its path, as its bytes', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      if (command === 'dropped_file_read') return new Uint8Array([0x25, 0x50, 0x44, 0x46]).buffer;
      throw { code: 'invalid_request', message: 'unexpected' };
    });
    const file = await createTauriHost().readDroppedFile('/Users/me/Desktop/report.pdf');
    expect([...new Uint8Array(await file.arrayBuffer())]).toEqual([0x25, 0x50, 0x44, 0x46]);
    expect(calls).toEqual([
      { command: 'dropped_file_read', payload: { path: '/Users/me/Desktop/report.pdf' } },
    ]);
  });

  it('hands over why a dropped file could not be read', async () => {
    mockIPC(() => {
      throw { code: 'invalid_request', message: 'a folder', params: { reason: 'folder' } };
    });
    await expect(createTauriHost().readDroppedFile('/Users/me/Documents')).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { reason: 'folder' } },
    });
  });

  it('hands over why a dropped file could not be read as a picture', async () => {
    mockIPC(() => {
      throw { code: 'avatar_invalid', message: 'not a picture', params: { field: 'image' } };
    });
    await expect(createTauriHost().readDroppedImage('/Users/me/notes.txt')).rejects.toMatchObject({
      apiError: { code: 'avatar_invalid', params: { field: 'image' } },
    });
  });

  it('hands the app the folders a file must really be in', async () => {
    const calls: { command: string; payload: unknown }[] = [];
    mockIPC((command, payload) => {
      calls.push({ command, payload });
      return null;
    });
    const host = createTauriHost();
    await host.revealInFinder('/Users/me/app/a.md', ['/Users/me/app']);
    await host.openInEditor('account', '/Users/me/app/a.md', 3, ['/Users/me/app']);
    await host.openInEditor('account', '/Users/me/app/a.md');
    const path = '/Users/me/app/a.md';
    expect(calls).toEqual([
      { command: 'reveal_path', payload: { path, within: ['/Users/me/app'] } },
      {
        command: 'open_in_editor',
        payload: { instance: 'account', path, line: 3, within: ['/Users/me/app'] },
      },
      { command: 'open_in_editor', payload: { instance: 'account', path } },
    ]);
  });

  it('turns a refused command into the shell’s error', async () => {
    mockIPC(() => {
      throw { code: 'invalid_request', message: 'expected an absolute path' };
    });
    const host = createTauriHost();
    await expect(host.revealInFinder('relative')).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
  });
});

describe('asked to quit', () => {
  it('says which request it heard first, and only then lets the app decide', async () => {
    const happened: unknown[] = [];
    mockIPC((command, payload) => happened.push([command, payload]), { shouldMockEvents: true });
    const stop = createTauriHost().onQuitRequested((request) => happened.push(request));
    await emit('cm://quit', { number: 3, stopAll: true });
    expect(happened).toEqual([['app_quit_heard', { number: 3 }], { stopAll: true }]);
    stop();
    await emit('cm://quit', { number: 4, stopAll: false });
    expect(happened).toHaveLength(2);
  });

  it('says so ahead of each of several listeners, one that fails too', async () => {
    const happened: unknown[] = [];
    mockIPC((_, payload) => happened.push(payload), { shouldMockEvents: true });
    const host = createTauriHost();
    host.onQuitRequested(() => happened.push('asks'));
    host.onQuitRequested(() => {
      throw new Error('broken');
    });
    await expect(emit('cm://quit', { number: 5, stopAll: false })).rejects.toThrow('broken');
    expect(happened).toEqual([{ number: 5 }, 'asks', { number: 5 }]);
  });

  it('lets the app decide all the same when the shell will not hear it', async () => {
    mockIPC(
      (command) => {
        if (command === 'app_quit_heard') throw new Error('app_quit_heard not allowed');
      },
      { shouldMockEvents: true },
    );
    const asked = vi.fn();
    createTauriHost().onQuitRequested(asked);
    await emit('cm://quit', { number: 6, stopAll: false });
    expect(asked).toHaveBeenCalledExactlyOnceWith({ stopAll: false });
  });
});

describe('files dragged onto the window', () => {
  const position = { x: 1, y: 2 };

  it('hears the web view’s drag and drop as enter, moves, leave and drop, paths only', async () => {
    vi.spyOn(window, 'devicePixelRatio', 'get').mockReturnValue(2);
    const heard: FileDropEvent[] = [];
    const stop = createTauriHost().onFileDrop((event) => heard.push(event));
    webview.handler?.({ payload: { type: 'enter', paths: ['/a'], position } });
    webview.handler?.({ payload: { type: 'over', position: { x: 300, y: 81 } } });
    webview.handler?.({ payload: { type: 'over', position: { x: 'far', y: 0 } } });
    webview.handler?.({ payload: { type: 'leave' } });
    webview.handler?.({
      payload: {
        type: 'drop',
        paths: ['/Users/me/app/src/auth.rs', 'C:\\Users\\me\\shot.png', 7, ''],
        position,
      },
    });
    // Physical pixels become the page's CSS pixels; a move without a usable position is left out.
    expect(heard).toEqual([
      { phase: 'enter', position: { x: 0.5, y: 1 } },
      { phase: 'over', position: { x: 150, y: 40.5 } },
      { phase: 'leave' },
      {
        phase: 'drop',
        files: [
          { path: '/Users/me/app/src/auth.rs', file: null, name: 'auth.rs' },
          { path: 'C:\\Users\\me\\shot.png', file: null, name: 'shot.png' },
        ],
        position: { x: 0.5, y: 1 },
      },
    ]);
    stop();
    await Promise.resolve();
    expect(webview.unlisten).toHaveBeenCalled();
    webview.handler?.({ payload: { type: 'enter', paths: [], position } });
    expect(heard).toHaveLength(4);
  });

  it('hands over the first 64 paths of a drop', () => {
    const heard: FileDropEvent[] = [];
    createTauriHost().onFileDrop((event) => heard.push(event));
    const paths = Array.from({ length: 70 }, (_, index) => `/f${index}`);
    webview.handler?.({ payload: { type: 'drop', paths, position } });
    const [drop] = heard;
    expect(drop?.phase === 'drop' ? drop.files : []).toHaveLength(64);
  });
});
