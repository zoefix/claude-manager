import { describe, expect, it } from 'vitest';
import {
  credentialsProblem,
  instanceNameProblem,
  isValidLocale,
  isValidPort,
  isValidTimezone,
  normalizeHost,
  proxyNameProblem,
} from './validation';

describe('validation mirrors cm-model', () => {
  it('rejects account names that could be confused with other references', () => {
    expect(instanceNameProblem('  Work ')).toBeNull();
    expect(instanceNameProblem('工作 帳號')).toBeNull();
    expect(instanceNameProblem('claude')).toBeNull();
    expect(instanceNameProblem('')).toBe('empty');
    expect(instanceNameProblem('a'.repeat(41))).toBe('too_long');
    expect(instanceNameProblem('a\u0007b')).toBe('control_character');
    expect(instanceNameProblem('0042')).toBe('only_digits');
    expect(instanceNameProblem('CLAUDE07')).toBe('looks_like_command');
    expect(instanceNameProblem('codex2')).toBe('looks_like_command');
    expect(instanceNameProblem('0192f7a0-0000-7000-8000-000000000000')).toBe('looks_like_id');
  });

  it('only asks proxy names to be displayable', () => {
    expect(proxyNameProblem(' tokyo ')).toBeNull();
    expect(proxyNameProblem('claude2')).toBeNull();
    expect(proxyNameProblem('')).toBe('empty');
  });

  it('accepts addresses and host names, normalized', () => {
    expect(normalizeHost('127.0.0.1')).toBe('127.0.0.1');
    expect(normalizeHost('[::1]')).toBe('::1');
    expect(normalizeHost('Proxy.Example.COM.')).toBe('proxy.example.com');
    expect(normalizeHost('例え.jp')).toBe('xn--r8jz45g.jp');
  });

  it('rejects malformed hosts', () => {
    for (const input of [
      '',
      '1.2.3',
      '999.1.1.1',
      '[1.2.3.4]',
      'a..b',
      '-a.com',
      'a-.com',
      'under_score.com',
      'space here.com',
      'fe80::1%en0',
      'http://example.com',
      'example.com:1080',
    ]) {
      expect(normalizeHost(input), input).toBeNull();
    }
  });

  it('checks ports, credentials, locales, and time zones', () => {
    expect(isValidPort(1080)).toBe(true);
    expect(isValidPort(0)).toBe(false);
    expect(isValidPort(65536)).toBe(false);
    expect(credentialsProblem('user', 'secret')).toBeNull();
    expect(credentialsProblem('', 'secret')).toBe('usernameLength');
    expect(credentialsProblem('user', '')).toBe('passwordLength');
    expect(isValidLocale('zh_TW.utf8')).toBe(true);
    expect(isValidLocale('C.UTF-8')).toBe(true);
    expect(isValidLocale('en_US')).toBe(false);
    expect(isValidLocale('EN_us.UTF-8')).toBe(false);
    expect(isValidTimezone('Asia/Taipei')).toBe(true);
    expect(isValidTimezone('Mars/Olympus')).toBe(false);
  });
});
