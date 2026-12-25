import { describe, expect, it } from 'vitest';
import {
  describeError,
  fillPlaceholders,
  hasCatalogEntry,
  placeholderNames,
} from '@/i18n/errorText';
import { resources } from '@/i18n/resources';
import { ERROR_CODES } from '@/ipc/types';
import { actionsFor, actionsForError, ERROR_ACTION_IDS, ERROR_ACTIONS } from './errorActions';

describe('error actions', () => {
  it('cover exactly the protocol error codes', () => {
    expect(Object.keys(ERROR_ACTIONS).sort()).toEqual([...ERROR_CODES].sort());
  });

  it('only use known actions, each at most once per error', () => {
    for (const code of ERROR_CODES) {
      const actions = actionsFor(code);
      expect(new Set(actions).size, code).toBe(actions.length);
      for (const action of actions) expect(ERROR_ACTION_IDS, code).toContain(action);
    }
  });

  it('offer a fix for the errors people can resolve themselves', () => {
    expect(actionsFor('proxy_unreachable')).toEqual(['startAgain', 'checkProxy']);
    expect(actionsFor('proxy_auth_failed')).toEqual(['editProxy']);
    expect(actionsFor('proxy_front_unreachable')).toEqual(['editProxy']);
    expect(actionsFor('proxy_exit_unreachable')).toEqual(['editProxy']);
    expect(actionsFor('proxy_exit_no_internet')).toEqual(['editProxy']);
    expect(actionsFor('folder_not_shared')).toEqual(['shareFolder']);
    expect(actionsFor('folder_changed')).toEqual(['reshareFolder']);
    expect(actionsFor('folder_access_denied')).toEqual(['openPrivacySettings']);
    expect(actionsFor('shortcut_dir_not_on_path')).toEqual(['addToPath']);
    expect(actionsFor('component_missing')).toEqual(['openComponents']);
    expect(actionsFor('proxy_in_use')).toEqual(['chooseProxy']);
    expect(actionsFor('claude_version_unavailable')).toEqual(['chooseClaudeVersion']);
    expect(actionsFor('keychain_denied')).toEqual(['retry', 'editProxy']);
    expect(actionsFor('not_enough_disk')).toEqual(['openStorageSettings']);
    expect(actionsFor('timezone_not_set')).toEqual(['startAgain', 'showLogs']);
    expect(actionsFor('conversations_not_mounted')).toEqual(['retry']);
    expect(actionsFor('name_taken')).toEqual([]);
    // Another one is chosen right where it was refused.
    expect(actionsFor('proxy_front_invalid')).toEqual([]);
    // The gate in front of the app takes care of this.
    expect(actionsFor('auth_required')).toEqual([]);
  });

  it('put the proxy before another try only when nothing is stored for it', () => {
    const failed = (params?: Record<string, string>) =>
      actionsForError({ code: 'keychain_failed', message: 'private', ...(params && { params }) });
    expect(failed({ reason: 'not_stored', proxy: 'Tokyo' })).toEqual(['editProxy', 'retry']);
    expect(failed()).toEqual(['retry', 'editProxy']);
    expect(failed({ reason: 'phone_pairings' })).toEqual(['retry', 'editProxy']);
  });

  it('move an app that can’t update where it runs, or show it in Finder', () => {
    expect(actionsFor('update_location_read_only')).toEqual(['moveToApplications', 'revealApp']);
    expect(actionsFor('app_move_failed')).toEqual(['revealApp']);
  });

  it('leave SSH host key and sign-in problems to the place that shows them', () => {
    // The server's sheet, row or terminal tab asks about the host key and offers editing.
    expect(actionsFor('ssh_host_key_unknown')).toEqual([]);
    expect(actionsFor('ssh_host_key_changed')).toEqual([]);
    expect(actionsFor('ssh_auth_failed')).toEqual([]);
    expect(actionsFor('ssh_key_invalid')).toEqual([]);
    expect(actionsFor('ssh_key_passphrase_required')).toEqual([]);
    expect(actionsFor('ssh_server_in_use')).toEqual([]);
    expect(actionsFor('ssh_connect_failed')).toEqual(['retry']);
    expect(actionsFor('ssh_key_install_failed')).toEqual(['retry']);
  });

  it('have a label in every language', () => {
    for (const language of ['zh-TW', 'zh-CN', 'ja', 'en'] as const) {
      const labels = resources[language].translation.errorAction as Record<string, string>;
      for (const id of ERROR_ACTION_IDS) expect(labels[id], `${language} ${id}`).toBeTruthy();
    }
  });
});

describe('error text from the shared catalog', () => {
  it('exists for every code in both languages', () => {
    for (const code of ERROR_CODES) {
      expect(hasCatalogEntry(code, 'zh-TW'), code).toBe(true);
      expect(hasCatalogEntry(code, 'en'), code).toBe(true);
    }
  });

  it('fills parameters like the command line tool does', () => {
    expect(fillPlaceholders('{a} and {b}', { a: '1' })).toBe('1 and {b}');
    expect(placeholderNames('「{proxy}」 {accounts}')).toEqual(['proxy', 'accounts']);
    const text = describeError(
      { code: 'proxy_timeout', message: 'timeout', params: { proxy: 'Singapore' } },
      'zh-TW',
    );
    expect(text.title).toBe('代理伺服器「Singapore」沒有及時回應');
  });

  it('shows paths from the home folder with ~ and joins lists the language’s way', () => {
    const error = {
      code: 'folder_inside_shared' as const,
      message: 'inside',
      params: {
        path: '/Users/me/Developer/app/web',
        folder: '/Users/me/Developer/app',
        accounts: 'claude3, claude4',
      },
    };
    expect(describeError(error, 'zh-TW')).toEqual({
      title: '「~/Developer/app/web」位於共用資料夾「~/Developer/app」裡',
      hint: '共用資料夾不能重疊。若要讓 claude3、claude4 使用，請把「~/Developer/app」共用給它們。',
    });
    expect(describeError(error, 'en').hint).toContain('claude3 and claude4');
  });

  it('falls back to the raw message for codes it does not know', () => {
    const text = describeError({ code: 'not_a_code' as never, message: 'something odd' }, 'en');
    expect(text).toEqual({ title: 'something odd', hint: '' });
  });
});
