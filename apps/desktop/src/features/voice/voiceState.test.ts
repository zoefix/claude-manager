import { describe, expect, it } from 'vitest';
import {
  IDLE_STATE,
  MAX_VOICE_TEXT,
  parseVoiceAccess,
  parseVoiceInsert,
  parseVoiceState,
} from './voiceState';

describe('voice://state', () => {
  it('reads the shell’s full state', () => {
    const state = parseVoiceState({
      session: 's1',
      phase: 'recording',
      target: 'composer',
      tab: 'tab-1',
      level: 0.4,
      elapsedMs: 1250,
      text: '幫我',
      isPolished: null,
      polishError: null,
      failure: null,
    });
    expect(state).toEqual({
      ...IDLE_STATE,
      session: 's1',
      phase: 'recording',
      target: 'composer',
      tab: 'tab-1',
      level: 0.4,
      elapsedMs: 1250,
      text: '幫我',
    });
  });

  it('drops a message without a phase it knows', () => {
    expect(parseVoiceState(null)).toBeNull();
    expect(parseVoiceState('recording')).toBeNull();
    expect(parseVoiceState([])).toBeNull();
    expect(parseVoiceState({ phase: 'listening' })).toBeNull();
    expect(parseVoiceState({ level: 1 })).toBeNull();
  });

  it('falls back field by field on a partial or malformed one', () => {
    const state = parseVoiceState({
      phase: 'recording',
      target: 'window',
      tab: 42,
      level: Number.NaN,
      elapsedMs: -5,
      text: { words: 'x' },
      isPolished: 'yes',
    });
    expect(state).toEqual({ ...IDLE_STATE, phase: 'recording' });
  });

  it('keeps the level between 0 and 1, and only while recording', () => {
    expect(parseVoiceState({ phase: 'recording', level: 7 })?.level).toBe(1);
    expect(parseVoiceState({ phase: 'recording', level: -1 })?.level).toBe(0);
    expect(parseVoiceState({ phase: 'polishing', level: 0.8 })?.level).toBe(0);
  });

  it('caps the text and refuses ids that are too long', () => {
    const state = parseVoiceState({
      phase: 'polishing',
      text: 'x'.repeat(MAX_VOICE_TEXT + 10),
      tab: 't'.repeat(500),
    });
    expect(state?.text).toHaveLength(MAX_VOICE_TEXT);
    expect(state?.tab).toBeNull();
  });

  it('reads a failure, and still says it failed when the reason is unreadable', () => {
    const service = parseVoiceState({
      phase: 'failed',
      failure: {
        reason: 'service',
        code: 'voice_unreachable',
        message: 'unreachable',
        params: { part: 'llm', count: 3 },
      },
    });
    expect(service?.failure).toEqual({
      reason: 'service',
      code: 'voice_unreachable',
      message: 'unreachable',
      params: { part: 'llm' },
    });
    expect(
      parseVoiceState({ phase: 'failed', failure: { reason: 'cosmic_rays' } })?.failure,
    ).toEqual({ reason: null, code: null, message: null, params: {} });
    expect(parseVoiceState({ phase: 'failed' })?.failure?.reason).toBeNull();
    expect(parseVoiceState({ phase: 'done', failure: { reason: 'service' } })?.failure).toBeNull();
  });
});

describe('voice://insert', () => {
  it('needs text', () => {
    expect(parseVoiceInsert({ session: 's', text: '你好', tab: null })).toEqual({
      session: 's',
      text: '你好',
      tab: null,
    });
    expect(parseVoiceInsert({ text: '   ' })).toBeNull();
    expect(parseVoiceInsert({ text: 3 })).toBeNull();
    expect(parseVoiceInsert(undefined)).toBeNull();
  });
});

describe('voice access', () => {
  it('counts anything unreadable as unknown', () => {
    expect(
      parseVoiceAccess({ microphone: 'denied', accessibility: 'notNeeded', hotkey: 'active' }),
    ).toEqual({
      microphone: 'denied',
      accessibility: 'notNeeded',
      hotkey: 'active',
    });
    expect(parseVoiceAccess({ microphone: 'maybe' })).toEqual({
      microphone: 'unknown',
      accessibility: 'unknown',
      hotkey: 'unknown',
    });
    expect(parseVoiceAccess('granted').microphone).toBe('unknown');
  });
});
