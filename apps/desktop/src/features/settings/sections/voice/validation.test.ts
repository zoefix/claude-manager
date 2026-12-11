import { describe, expect, it } from 'vitest';
import {
  keyProblem,
  MAX_GLOSSARY_TERMS,
  modelProblem,
  parseGlossary,
  serviceUrlProblem,
  styleNameProblem,
  stylePromptProblem,
} from './validation';

describe('voice settings checks, as cm-model makes them', () => {
  it('takes service addresses that are secure or stay on this computer', () => {
    for (const valid of [
      '',
      'https://api.openai.com/v1',
      'https://ark.cn-beijing.volces.com/api/v3',
      'https://example.com:8443/',
      'http://localhost:11434/v1',
      'http://127.0.0.1:8080',
      'http://[::1]:9000/v1',
    ]) {
      expect(serviceUrlProblem(valid, 'https', 'http'), valid).toBeNull();
    }
    expect(serviceUrlProblem('http://api.openai.com/v1', 'https', 'http')).toBe('insecure');
    for (const invalid of [
      'ftp://example.com',
      'https://user:pass@example.com',
      'https://example.com/v1?key=1',
      'https://example.com/#x',
      'https://exa mple.com',
      'https://',
      'https://example.com:',
      'https://example.com:123456',
      'api.openai.com',
      'https://例子.com',
    ]) {
      expect(serviceUrlProblem(invalid, 'https', 'http'), invalid).toBe('address');
    }
    expect(
      serviceUrlProblem('wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async', 'wss', 'ws'),
    ).toBeNull();
    expect(serviceUrlProblem('ws://127.0.0.1:9', 'wss', 'ws')).toBeNull();
    expect(serviceUrlProblem('ws://openspeech.bytedance.com', 'wss', 'ws')).toBe('insecure');
  });

  it('refuses addresses longer than cm-model takes, counted in bytes', () => {
    expect(
      serviceUrlProblem(`https://example.com/${'a'.repeat(2028)}`, 'https', 'http'),
    ).toBeNull();
    expect(serviceUrlProblem(`https://example.com/${'a'.repeat(2029)}`, 'https', 'http')).toBe(
      'address',
    );
  });

  it('takes model names without spaces', () => {
    expect(modelProblem('deepseek-chat')).toBeNull();
    expect(modelProblem('gpt 4')).toBe('spaces');
    expect(modelProblem('m'.repeat(129))).toBe('tooLong');
    // cm-model counts UTF-8 bytes: 42 of these are 126 bytes, 43 are 129.
    expect(modelProblem('模'.repeat(42))).toBeNull();
    expect(modelProblem('模'.repeat(43))).toBe('tooLong');
  });

  it('takes keys of one piece, trimmed', () => {
    expect(keyProblem('  sk-123  ')).toBeNull();
    expect(keyProblem('   ')).toBe('required');
    expect(keyProblem('sk 123')).toBe('spaces');
    expect(keyProblem('k'.repeat(4097))).toBe('tooLong');
  });

  it('checks style names and prompts', () => {
    expect(styleNameProblem('', true)).toBeNull();
    expect(styleNameProblem(' ', false)).toBe('required');
    expect(styleNameProblem('名'.repeat(41), false)).toBe('tooLong');
    // Names count characters: forty emoji fit although each is two UTF-16 units.
    expect(styleNameProblem('🎙'.repeat(40), false)).toBeNull();
    expect(styleNameProblem('a\u0007', false)).toBe('characters');
    expect(stylePromptProblem('one\n\ttwo')).toBeNull();
    expect(stylePromptProblem('a\u0007b')).toBe('characters');
    expect(stylePromptProblem('字'.repeat(8001))).toBe('tooLong');
  });

  it('tidies the glossary as the daemon does, and says which line is wrong', () => {
    expect(parseGlossary(' Tauri \n\nTauri\n火山引擎\n')).toEqual({
      terms: ['Tauri', '火山引擎'],
      problem: null,
    });
    expect(parseGlossary(`ok\n${'x'.repeat(65)}`).problem).toEqual({ kind: 'tooLong', line: 2 });
    const many = Array.from({ length: MAX_GLOSSARY_TERMS + 1 }, (_, index) => `t${index}`);
    expect(parseGlossary(many.join('\n')).problem).toEqual({ kind: 'tooMany', count: 201 });
  });
});
