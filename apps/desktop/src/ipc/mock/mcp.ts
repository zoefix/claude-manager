import { routeOfUrl } from '@/features/mcp/mcpServer';
import type { Methods } from '../methods';
import type { McpRoute, McpServer, NewMcpTransport } from '../types';
import { HOME, ids } from './fixtures';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const NAME = /^[A-Za-z0-9_-]{1,64}$/;
const PLUGINS = ['context7', 'discord', 'fakechat', 'imessage', 'telegram'];
const LINUX_USERS = ['mark', 'george', 'luke', 'olivia'];

/** Host settings and two account-local servers with the same name. */
export function initialMcpServers(): McpServer[] {
  return [
    {
      id: 'builtin:hostctl',
      name: 'host',
      source: 'builtIn',
      transport: {
        stdio: {
          command: '/Applications/Claude Manager.app/Contents/MacOS/cm-hostctl',
          args: ['serve'],
          envNames: [],
        },
      },
      route: 'thisComputer',
      // On until turned off.
      disabledFor: [],
    },
    {
      id: 'builtin:feedback',
      name: 'cm-feedback',
      source: 'builtIn',
      transport: {
        stdio: {
          command: '/usr/local/libexec/cm/cm-mcp',
          args: ['connect', 'builtin:feedback'],
          envNames: [],
        },
      },
      route: 'thisComputer',
      // On until turned off.
      disabledFor: [],
    },
    {
      id: 'builtin:pages',
      name: 'cm-pages',
      source: 'builtIn',
      transport: {
        stdio: {
          command: '/usr/local/libexec/cm/cm-mcp',
          args: ['connect', 'builtin:pages'],
          envNames: [],
        },
      },
      route: 'thisComputer',
      // On until turned off.
      disabledFor: [],
    },
    {
      id: 'claudeUser:chrome-devtools',
      name: 'chrome-devtools',
      source: 'claudeUser',
      transport: {
        stdio: { command: 'npx', args: ['-y', 'chrome-devtools-mcp@latest'], envNames: [] },
      },
      route: 'thisComputer',
      disabledFor: [],
    },
    {
      id: 'claudeUser:figma',
      name: 'figma',
      source: 'claudeUser',
      transport: { http: { url: 'http://127.0.0.1:3845/mcp', headerNames: [] } },
      route: 'forwarded',
      disabledFor: [ids.research],
    },
    {
      id: `claudeProject:${HOME}/Developer/space-rally:unity`,
      name: 'unity',
      source: { claudeProject: { path: `${HOME}/Developer/space-rally` } },
      transport: {
        stdio: {
          command: 'node',
          args: [
            `${HOME}/Developer/space-rally/Packages/com.gamelovers.mcp-unity/Server~/build/index.js`,
          ],
          envNames: ['UNITY_PORT'],
        },
      },
      route: 'thisComputer',
      disabledFor: [ids.personal, ids.research],
    },
    {
      id: `claudeProject:${HOME}/Developer/app:postgres`,
      name: 'postgres',
      source: { claudeProject: { path: `${HOME}/Developer/app` } },
      transport: {
        stdio: {
          command: 'uvx',
          args: ['postgres-mcp', '--access-mode=restricted'],
          envNames: ['DATABASE_URI'],
        },
      },
      route: 'thisComputer',
      disabledFor: [],
      problem: 'the command "uvx" was not found on this computer',
    },
    {
      id: 'manual:issue-tracker',
      name: 'issue-tracker',
      source: 'manual',
      transport: {
        http: { url: 'https://mcp.example.com/mcp', headerNames: ['Authorization'] },
      },
      route: 'direct',
      disabledFor: [ids.clientA],
    },
    {
      id: 'manual:home-assistant',
      name: 'home-assistant',
      source: 'manual',
      transport: {
        sse: {
          url: 'http://homeassistant.local:8123/mcp_server/sse',
          headerNames: ['Authorization'],
        },
      },
      route: 'forwarded',
      disabledFor: [ids.work, ids.clientA, ids.research],
    },
    // Claude Code plugins each account installed in its own Linux: the same five everywhere.
    ...[ids.work, ids.personal, ids.clientA, ids.research].flatMap((instance, index) =>
      PLUGINS.map(
        (name): McpServer => ({
          id: `vm:${instance}:project:${name}`,
          name,
          source: {
            vm: {
              instance,
              scope: 'project',
              path: `/home/${LINUX_USERS[index]}/.claude/plugins/marketplaces/claude-plugins-official/external_plugins/${name}`,
            },
          },
          transport: { stdio: { command: 'bun', args: ['<stored in VM>'], envNames: [] } },
          route: 'inVm',
          disabledFor: name === 'imessage' ? [instance] : [],
        }),
      ),
    ),
    ...[ids.work, ids.research].map(
      (instance): McpServer => ({
        id: `vm:${instance}:user:vm-tools`,
        name: 'vm-tools',
        source: { vm: { instance, scope: 'user', path: null } },
        transport: {
          stdio: { command: 'uvx', args: ['<stored in VM>'], envNames: ['API_KEY'] },
        },
        route: 'inVm',
        disabledFor: [],
      }),
    ),
  ];
}

function ownerOf(server: McpServer): string | null {
  return typeof server.source === 'object' && 'vm' in server.source
    ? server.source.vm.instance
    : null;
}

function routeOf(transport: NewMcpTransport): McpRoute {
  if ('stdio' in transport) return 'thisComputer';
  const { url } = 'http' in transport ? transport.http : transport.sse;
  // The same rule as the daemon's, shared with the add-server sheet.
  return routeOfUrl(url) ?? 'direct';
}

export function mcpHandlers(runtime: MockRuntime) {
  // Values of secrets are dropped: like the daemon's, answers carry only their names.
  let servers = initialMcpServers();

  const find = (id: string) =>
    servers.find((server) => server.id === id) ??
    runtime.fail('not_found', `MCP server ${id} was not found`, { reference: id });

  const requireRunningOwner = (server: McpServer) => {
    const owner = ownerOf(server);
    if (owner && runtime.findInstance(owner).status.state.kind !== 'running') {
      runtime.fail('instance_not_running', 'the source account is not running', {
        instance: owner,
      });
    }
    return owner;
  };

  const list: Handler<'mcp.list'> = () => ({
    servers: structuredClone(
      servers.filter((server) => {
        const owner = ownerOf(server);
        return !owner || runtime.state.instances.some((entry) => entry.instance.id === owner);
      }),
    ),
  });

  const setEnabled: Handler<'mcp.setEnabled'> = ({ server: id, instance, enabled }) => {
    const server = find(id);
    const account = runtime.findInstance(instance).instance.id;
    const owner = ownerOf(server);
    if (owner && owner !== account) {
      runtime.fail('invalid_request', 'this MCP server is only available to its source account');
    }
    requireRunningOwner(server);
    const others = server.disabledFor.filter((entry) => entry !== account);
    server.disabledFor = enabled ? others : [...others, account];
    if (id === 'builtin:hostctl' && !enabled) {
      controlling = controlling.filter((entry) => entry !== account);
    }
    return structuredClone(server);
  };

  const add: Handler<'mcp.add'> = ({ name, transport }) => {
    if (!NAME.test(name)) {
      runtime.fail('invalid_request', `${JSON.stringify(name)} is not a valid server name`, {
        name,
      });
    }
    if (servers.some((server) => !ownerOf(server) && server.name === name)) {
      runtime.fail('invalid_request', `an MCP server named ${name} already exists`, { name });
    }
    if ('stdio' in transport) {
      if (!transport.stdio.command.trim()) runtime.fail('invalid_request', 'the command is empty');
    } else {
      const { url } = 'http' in transport ? transport.http : transport.sse;
      let protocol = '';
      try {
        protocol = new URL(url).protocol;
      } catch {
        // Reported below.
      }
      if (protocol !== 'http:' && protocol !== 'https:') {
        runtime.fail('invalid_request', `${url} is not an http or https URL`);
      }
    }
    const server: McpServer = {
      id: `manual:${name}`,
      name,
      source: 'manual',
      transport:
        'stdio' in transport
          ? {
              stdio: {
                command: transport.stdio.command,
                args: transport.stdio.args,
                envNames: Object.keys(transport.stdio.env).sort(),
              },
            }
          : 'http' in transport
            ? {
                http: {
                  url: transport.http.url,
                  headerNames: Object.keys(transport.http.headers).sort(),
                },
              }
            : {
                sse: {
                  url: transport.sse.url,
                  headerNames: Object.keys(transport.sse.headers).sort(),
                },
              },
      route: routeOf(transport),
      disabledFor: [],
    };
    servers = [...servers, server];
    return structuredClone(server);
  };

  const remove: Handler<'mcp.remove'> = ({ server: id }) => {
    const server = find(id);
    if (server.source !== 'manual' && !ownerOf(server)) {
      runtime.fail(
        'invalid_request',
        `${server.name} is configured in Claude Code; it can only be turned off`,
      );
    }
    requireRunningOwner(server);
    servers = servers.filter((entry) => entry.id !== id);
    return null;
  };

  let controlling = [ids.work];
  const hostStatus: Handler<'host.status'> = () => ({
    available: true,
    screenRecording: true,
    accessibility: false,
    active: [...controlling],
  });
  const hostStop: Handler<'host.stop'> = () => {
    controlling = [];
    return null;
  };

  return {
    'mcp.list': list,
    'mcp.setEnabled': setEnabled,
    'mcp.add': add,
    'mcp.remove': remove,
    'host.status': hostStatus,
    'host.stop': hostStop,
  };
}
