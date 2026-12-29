import { useTranslation } from 'react-i18next';
import { programName, providersOf, terminalTakesKeys } from '@/features/claudeChat/provider';
import type { InstanceView, McpServer } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import {
  describeTransport,
  hasProblem,
  isClaudeFeedback,
  isClaudePages,
  isEnabledFor,
  isHostControl,
  isManual,
  pluginMarketplace,
  projectPath,
  shortPath,
  type TransportView,
  vmSource,
} from './mcpServer';

/** VM servers keep their arguments in the VM; the daemon sends this in their place. */
const STORED_IN_VM = '<stored in VM>';

/**
 * What the row, the sheet, and the removal dialog say about a server: how accounts reach it,
 * where it is configured, and which accounts it concerns.
 */
export function useServerView(server: McpServer, accounts: readonly InstanceView[]) {
  const { t } = useTranslation();
  const windows = isWindows();
  const vm = vmSource(server);
  const project = projectPath(server);
  let transport: TransportView = describeTransport(server.transport);
  if (vm && 'stdio' in server.transport) {
    const { stdio } = server.transport;
    transport = describeTransport({
      stdio: { ...stdio, args: stdio.args.filter((arg) => arg !== STORED_IN_VM) },
    });
  }
  // A server from an account's VM concerns only that account.
  const candidates = vm ? accounts.filter((view) => view.instance.id === vm.instance) : accounts;
  const owner = vm ? candidates[0] : undefined;
  const ownerRunning = !vm || owner?.status.state.kind === 'running';

  const route = isClaudeFeedback(server)
    ? t('mcp.route.claudeManager')
    : isClaudePages(server)
      ? t('mcp.route.claudeManagerPages')
      : {
          thisComputer: t(windows ? 'mcp.route.windows.thisComputer' : 'mcp.route.thisComputer'),
          forwarded: t(windows ? 'mcp.route.windows.forwarded' : 'mcp.route.forwarded'),
          direct: t('mcp.route.direct'),
          inVm: t('mcp.route.inVm'),
        }[server.route];

  const source = vm
    ? t(`mcp.vm.source.${vm.scope}`, { name: owner?.instance.name ?? vm.instance })
    : server.source === 'claudeUser'
      ? t('mcp.source.claudeUser')
      : server.source === 'manual'
        ? t('mcp.source.manual')
        : server.source === 'builtIn'
          ? t('mcp.source.builtIn')
          : t('mcp.source.claudeProject', { name: baseName(project ?? '') });

  // One short line for the list: where it is set up, never a whole path.
  const marketplace = pluginMarketplace(project);
  const where = marketplace
    ? t('mcp.vm.plugin', { marketplace })
    : project
      ? shortPath(project)
      : null;
  const brief = vm
    ? [t(`mcp.vm.scope.${vm.scope}`), where].filter(Boolean).join(' · ')
    : [source, where].filter(Boolean).join(' · ');

  // What turning it on hands an account, said once where the switches are.
  const security = isClaudeFeedback(server)
    ? t('mcp.security.claudeFeedback')
    : isClaudePages(server)
      ? t('mcp.security.claudePages')
      : server.route === 'thisComputer'
        ? t(windows ? 'mcp.security.windows.thisComputer' : 'mcp.security.thisComputer')
        : server.route === 'forwarded'
          ? t(windows ? 'mcp.security.windows.forwarded' : 'mcp.security.forwarded')
          : server.route === 'direct'
            ? t('mcp.security.direct')
            : null;

  // Whose program has it in the app's conversations alone: a web server that needs a key.
  const needsKey = !vm && transport.kind === 'http' && transport.secretNames.length > 0;
  const inAppOnly = candidates
    .flatMap((view) => providersOf(view.instance))
    .find((provider) => needsKey && !terminalTakesKeys(provider));

  return {
    name: isHostControl(server)
      ? t('mcp.host.title')
      : isClaudeFeedback(server)
        ? t('mcp.claudeFeedback.name')
        : isClaudePages(server)
          ? t('mcp.claudePages.name')
          : server.name,
    vm,
    project,
    transport,
    route,
    source,
    brief,
    security,
    /** Which programs can't use it when the person runs them in a terminal. */
    terminalHint: inAppOnly && t('mcp.terminalHint', { program: programName(inAppOnly) }),
    hasProblem: hasProblem(server),
    /** A VM server the last scan of its account's Linux did not reach in time. */
    isStale: Boolean(server.isStale),
    staleHint: t('mcp.vm.stale.hint', { name: owner?.instance.name ?? vm?.instance ?? '' }),
    problemHint: t(
      vm
        ? 'mcp.vm.problemHint'
        : server.source === 'builtIn'
          ? 'mcp.problem.builtInHint'
          : server.source === 'manual'
            ? 'mcp.problem.manualHint'
            : 'mcp.problem.claudeHint',
    ),
    /** The accounts that could have it: all of them, or a VM server's own account. */
    candidates,
    enabled: candidates.filter((view) => isEnabledFor(server, view.instance.id)),
    owner,
    ownerRunning,
    /** Servers from Claude Code on this computer can only be turned off, not removed. */
    isRemovable: isManual(server) || Boolean(vm),
  };
}

export type ServerView = ReturnType<typeof useServerView>;
