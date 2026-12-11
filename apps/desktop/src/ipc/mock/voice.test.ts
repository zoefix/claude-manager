import { describe, expect, it } from 'vitest';
import type { DaemonClient } from '../client';
import type { DaemonEvent } from '../types';
import { createMockConnection } from '.';

const SESSION = '6f1c7a52-8a83-4d4c-9b0e-0d6c2f4b1a10';

function connect() {
  const connection = createMockConnection({ live: false, latency: 0 });
  return connection.client;
}

function collect(client: DaemonClient): DaemonEvent[] {
  const events: DaemonEvent[] = [];
  client.subscribe((event) => events.push(event));
  return events;
}

async function setUp(client: DaemonClient) {
  await client.call('voice.setKey', { part: 'asr', key: 'asr-key' });
  await client.call('voice.setKey', { part: 'llm', key: ' sk-llm ' });
  const preferences = await client.call('prefs.get', null);
  await client.call('prefs.update', {
    voice: { ...preferences.voice, llm: { ...preferences.voice.llm, model: 'doubao-seed' } },
  });
}

describe('the mock voice input', () => {
  it('keeps only whether keys are stored', async () => {
    const client = connect();
    const status = await client.call('voice.status', null);
    expect(status).toMatchObject({ hasAsrKey: false, hasLlmKey: false });
    expect(status.builtinStyles.map((style) => style.id)).toEqual(['prompt', 'light', 'raw']);
    expect(status.builtinStyles[0]?.prompt).toContain('程式設計代理');
    expect(await client.call('voice.setKey', { part: 'llm', key: 'sk-1' })).toMatchObject({
      hasAsrKey: false,
      hasLlmKey: true,
    });
    await expect(client.call('voice.setKey', { part: 'asr', key: 'a b' })).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    expect(await client.call('voice.setKey', { part: 'llm', key: null })).toMatchObject({
      hasAsrKey: false,
      hasLlmKey: false,
    });
  });

  it('refuses tests until the keys are stored', async () => {
    const client = connect();
    const refused = await client.call('voice.test', { part: 'asr' });
    expect(refused.ok).toBe(false);
    expect(refused.message).not.toBe('');
    await setUp(client);
    expect(await client.call('voice.test', { part: 'asr' })).toMatchObject({ ok: true });
    const llm = await client.call('voice.test', { part: 'llm' });
    expect(llm.ok).toBe(true);
    expect(llm.message).not.toBe('');
  });

  it('streams a transcript and answers a polished text', async () => {
    const client = connect();
    const events = collect(client);
    await setUp(client);
    await client.call('voice.start', { session: SESSION });
    await expect(client.call('voice.start', { session: SESSION })).rejects.toMatchObject({
      apiError: { code: 'busy' },
    });
    await client.call('voice.audio', { session: SESSION, seq: 0, pcm: 'AAAA' });
    await expect(
      client.call('voice.audio', { session: SESSION, seq: 2, pcm: 'AAAA' }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request' } });
    await new Promise((resolve) => setTimeout(resolve, 1000));
    const result = await client.call('voice.finish', { session: SESSION });
    expect(result.isPolished).toBe(true);
    expect(result.transcript).toContain('useVoice');
    expect(result.text).toContain('`useVoice`');
    const partials = events.filter((event) => event.event === 'voice.partial');
    expect(partials.length).toBeGreaterThan(1);
    expect(partials.at(-1)).toMatchObject({ data: { session: SESSION, isFinal: true } });
    expect(events.some((event) => event.event === 'voice.polishing')).toBe(true);
    await expect(
      client.call('voice.audio', { session: SESSION, seq: 1, pcm: 'AAAA' }),
    ).rejects.toMatchObject({ apiError: { code: 'not_found' } });
  });

  it('fills in the transcript when unpolished', async () => {
    const client = connect();
    await client.call('voice.setKey', { part: 'asr', key: 'asr-key' });
    await client.call('voice.start', { session: SESSION });
    const raw = await client.call('voice.finish', { session: SESSION, style: 'raw' });
    expect(raw).toMatchObject({ isPolished: false, text: raw.transcript });
    expect(raw.polishError).toBeUndefined();
    await client.call('voice.start', { session: SESSION });
    const missing = await client.call('voice.finish', { session: SESSION });
    expect(missing).toMatchObject({ isPolished: false, polishError: 'notConfigured' });
  });

  it('lists models, or says the service lists none', async () => {
    const client = connect();
    await expect(
      client.call('voice.models', { protocol: 'openai', baseUrl: '' }),
    ).rejects.toMatchObject({ apiError: { code: 'voice_not_configured' } });
    await client.call('voice.setKey', { part: 'llm', key: 'sk-1' });
    const openai = await client.call('voice.models', {
      protocol: 'openai',
      baseUrl: 'https://api.deepseek.com',
    });
    expect(openai.models.map((model) => model.id)).toContain('deepseek-chat');
    const anthropic = await client.call('voice.models', { protocol: 'anthropic', baseUrl: '' });
    expect(anthropic.models[0]).toMatchObject({ id: 'claude-opus-5-5', name: 'Claude Opus 5.5' });
    await expect(
      client.call('voice.models', {
        protocol: 'openai',
        baseUrl: 'https://ark.cn-beijing.volces.com/api/v3',
      }),
    ).rejects.toMatchObject({ apiError: { code: 'voice_models_unsupported' } });
  });

  it('drops a cancelled recording', async () => {
    const client = connect();
    await setUp(client);
    await client.call('voice.start', { session: SESSION });
    const finishing = client.call('voice.finish', { session: SESSION });
    await client.call('voice.cancel', { session: SESSION });
    await expect(finishing).rejects.toMatchObject({ apiError: { code: 'cancelled' } });
    await client.call('voice.cancel', { session: SESSION });
    await client.call('voice.start', { session: SESSION });
  });

  it('keeps a built-in prompt empty until it is edited', async () => {
    const client = connect();
    const { voice } = await client.call('prefs.get', null);
    expect(voice.styles.every((style) => style.prompt === '')).toBe(true);
    const { builtinStyles } = await client.call('voice.status', null);
    const shown = builtinStyles[1]?.prompt ?? '';
    const edited = voice.styles.map((style) =>
      style.id === 'prompt' ? { ...style, prompt: 'Only fix typos.' } : { ...style, prompt: shown },
    );
    const saved = await client.call('prefs.update', { voice: { ...voice, styles: edited } });
    expect(saved.voice.styles.map((style) => style.prompt)).toEqual(['Only fix typos.', '', '']);
  });

  it('restores the built-in styles a client left out', async () => {
    const client = connect();
    const { voice } = await client.call('prefs.get', null);
    const saved = await client.call('prefs.update', {
      voice: { ...voice, styles: [], activeStyle: 'gone', glossary: [' Tauri ', 'Tauri', ''] },
    });
    expect(saved.voice.styles.map((style) => style.id)).toEqual(['prompt', 'light', 'raw']);
    expect(saved.voice.activeStyle).toBe('prompt');
    expect(saved.voice.glossary).toEqual(['Tauri']);
  });
});
