import { describe, expect, it } from 'vitest';
import { createInitialState, ids } from './fixtures';
import { mcpHandlers } from './mcp';
import { MockRuntime } from './runtime';

function fixture() {
  const runtime = new MockRuntime(createInitialState(), { live: false, latency: 0 });
  return { runtime, handlers: mcpHandlers(runtime) };
}

const workServer = `vm:${ids.work}:user:vm-tools`;
const researchServer = `vm:${ids.research}:user:vm-tools`;

describe('the mock VM MCP settings', () => {
  it('keeps same-named servers separate and retains stopped account settings', async () => {
    const { runtime, handlers } = fixture();
    const { servers } = await handlers['mcp.list'](null);
    expect(
      servers.filter((server) => server.name === 'vm-tools').map((server) => server.id),
    ).toEqual([workServer, researchServer]);
    expect(runtime.findInstance(ids.research).status.state.kind).toBe('stopped');
    const cached = servers.find((server) => server.id === researchServer);
    expect(cached).toMatchObject({
      source: { vm: { instance: ids.research, scope: 'user', path: null } },
      route: 'inVm',
    });
  });

  it('only allows the source account to change access and removes only its entry', async () => {
    const { handlers } = fixture();
    expect(() =>
      handlers['mcp.setEnabled']({ server: workServer, instance: ids.personal, enabled: true }),
    ).toThrowError(
      expect.objectContaining({ apiError: expect.objectContaining({ code: 'invalid_request' }) }),
    );
    const disabled = await handlers['mcp.setEnabled']({
      server: workServer,
      instance: ids.work,
      enabled: false,
    });
    expect(disabled.disabledFor).toEqual([ids.work]);
    await handlers['mcp.remove']({ server: workServer });
    const { servers } = await handlers['mcp.list'](null);
    expect(servers.find((server) => server.id === workServer)).toBeUndefined();
    expect(servers.find((server) => server.id === researchServer)?.disabledFor).toEqual([]);
  });

  it('keeps control of this computer on by default and lets each account turn it off', async () => {
    const { handlers } = fixture();
    const { servers } = await handlers['mcp.list'](null);
    expect(servers.find((server) => server.id === 'builtin:hostctl')?.disabledFor).toEqual([]);
    const disabled = await handlers['mcp.setEnabled']({
      server: 'builtin:hostctl',
      instance: ids.work,
      enabled: false,
    });
    expect(disabled.disabledFor).toEqual([ids.work]);
    expect((await handlers['host.status'](null)).active).not.toContain(ids.work);
    const reenabled = await handlers['mcp.setEnabled']({
      server: 'builtin:hostctl',
      instance: ids.work,
      enabled: true,
    });
    expect(reenabled.disabledFor).toEqual([]);
  });

  it('refuses offline changes without starting the source account', () => {
    const { runtime, handlers } = fixture();
    const notRunning = expect.objectContaining({
      apiError: expect.objectContaining({ code: 'instance_not_running' }),
    });
    expect(() =>
      handlers['mcp.setEnabled']({
        server: researchServer,
        instance: ids.research,
        enabled: false,
      }),
    ).toThrowError(notRunning);
    expect(() => handlers['mcp.remove']({ server: researchServer })).toThrowError(notRunning);
    expect(runtime.findInstance(ids.research).status.state.kind).toBe('stopped');
  });

  it('allows a separate shared server with the same VM name and keeps host rules', async () => {
    const { handlers } = fixture();
    const added = await handlers['mcp.add']({
      name: 'vm-tools',
      transport: { stdio: { command: 'npx', args: ['example-tools'], env: {} } },
    });
    expect(added.source).toBe('manual');
    const disabled = await handlers['mcp.setEnabled']({
      server: added.id,
      instance: ids.research,
      enabled: false,
    });
    expect(disabled.disabledFor).toEqual([ids.research]);
    await handlers['mcp.remove']({ server: added.id });
    expect(() => handlers['mcp.remove']({ server: 'claudeUser:chrome-devtools' })).toThrowError(
      expect.objectContaining({ apiError: expect.objectContaining({ code: 'invalid_request' }) }),
    );
    const { servers } = await handlers['mcp.list'](null);
    expect(servers.filter((server) => server.name === 'vm-tools')).toHaveLength(2);
  });
});
