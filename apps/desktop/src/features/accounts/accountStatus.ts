import type { TFunction } from 'i18next';
import { defaultProvider, programName } from '@/features/claudeChat/provider';
import type { DiskMoveReading } from '@/ipc/diskMoves';
import type {
  ApiError,
  DiskMissing,
  DiskMoveStage,
  InstanceState,
  InstanceStatus,
  InstanceView,
  Language,
  Progress,
  ProxyServer,
} from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';
import { type AccountSetup, accountSetup } from './accountSetup';
import { isCopyBlocked } from './copyRestriction';
import { describeAccountError } from './hiddenProxy';
import { awaitsTimezone } from './proxyRegion';

export function stateTone(state: InstanceState): StatusTone {
  switch (state.kind) {
    case 'running':
      return 'ok';
    case 'starting':
    case 'stopping':
    case 'moving':
    case 'deleting':
      return 'warn';
    case 'failed':
      return 'danger';
    case 'stopped':
      return 'off';
  }
}

export function stateLabel(state: InstanceState, t: TFunction): string {
  return t(`status.${state.kind}`);
}

/**
 * Why a running account has no network: its proxy can't be used (for example its new
 * settings couldn't be read), so the daemon cut the account off rather than let it go
 * around the proxy. Null while the network works.
 */
export function networkCutBy(status: InstanceStatus): ApiError | null {
  return status.state.kind === 'running' ? status.lastError : null;
}

/** Whether the account is up or on its way up, so Stop is the useful action. */
export function isActive(state: InstanceState): boolean {
  return state.kind === 'starting' || state.kind === 'running' || state.kind === 'stopping';
}

/** Its sandbox is being deleted or moved: the account is out of the person's hands until then. */
export function isHeld({ kind }: InstanceState): boolean {
  return kind === 'deleting' || kind === 'moving';
}

/** Whether the account is on its way somewhere, so neither Start nor Stop means anything now. */
export function isBusy(state: InstanceState): boolean {
  return state.kind === 'stopping' || isHeld(state);
}

/**
 * Why a stopped account's sandbox can't be reached, so it can't start; undefined while it can. A
 * copy the company keeps stopped here says that instead.
 */
export function missingDisk(status: InstanceStatus): DiskMissing | undefined {
  const { kind } = status.state;
  if ((kind !== 'stopped' && kind !== 'failed') || isCopyBlocked(status)) return undefined;
  return status.diskMissing;
}

/** Nothing in its sandbox can be opened now: it is held, or on a disk that is missing. */
export function isOutOfReach(status: InstanceStatus): boolean {
  return isHeld(status.state) || missingDisk(status) !== undefined;
}

/** What an account goes by: its number, after the agent a new conversation there is with. */
export function commandOf({ instance }: Pick<InstanceView, 'instance'>): string {
  return `${defaultProvider(instance)}${instance.slot}`;
}

/**
 * What is being installed, or why it was not: a version that doesn't exist won't install on a
 * retry; a failed switch leaves the version installed before; other failures will be retried.
 */
function setupText(t: TFunction, { provider, error }: AccountSetup): string {
  const program = programName(provider);
  if (!error) return t('status.settingUp', { program });
  const version = error.params?.version ?? '';
  switch (error.code) {
    case 'claude_version_unavailable':
      return t('status.claudeVersionUnavailable', { version });
    case 'claude_version_switch_failed':
      return t('status.claudeVersionSwitchFailed', { version });
    default:
      return t('status.setupFailed', { program });
  }
}

export interface StatusContext {
  t: TFunction;
  language: Language;
  proxy: ProxyServer | undefined;
  progress: Progress | undefined;
  /** How moving its sandbox goes, while it does. */
  move?: DiskMoveReading;
  now: number;
  duration: (milliseconds: number) => string;
  relative: (timestamp: string) => string;
}

/** A start that waits for the proxy, and why when that is for the account's time zone. */
export function checkingProxyText(
  { instance }: InstanceView,
  { t, proxy }: Pick<StatusContext, 't' | 'proxy'>,
): string {
  if (awaitsTimezone(instance)) {
    return proxy
      ? t('phaseDetail.locatingProxy', { proxy: proxy.name })
      : t('phaseDetail.locatingProxyUnnamed');
  }
  return proxy
    ? t('phaseDetail.checkingProxy', { proxy: proxy.name })
    : t('phaseDetail.checkingProxyUnnamed');
}

/** The step a move is at, and how far through it once its size is known. */
function moveDetail(
  stage: DiskMoveStage,
  move: DiskMoveReading | undefined,
  t: TFunction,
): string[] {
  if (stage === 'waiting') return [t('disks.move.waitingShort')];
  if (stage === 'preparing') return [t('disks.move.preparing')];
  const step = t(`disks.move.stage.${stage}`);
  if (move?.stage !== stage || move.total <= 0) return [step];
  return [step, `${Math.floor((Math.min(move.done, move.total) / move.total) * 100)}%`];
}

/** What the account is doing right now, after the state label: phase, sessions, uptime. */
export function statusDetail(view: InstanceView, context: StatusContext): string[] {
  const { t } = context;
  const { state, since, sessions } = view.status;
  switch (state.kind) {
    case 'running': {
      // "0 sessions" says nothing; an account without any just leaves the count out.
      const count = sessions > 0 ? [t('status.sessions', { count: sessions })] : [];
      if (networkCutBy(view.status)) return [t('status.networkPaused'), ...count];
      const setup = accountSetup(view.instance, view.status);
      if (setup) return [setupText(t, setup), ...count];
      return [
        ...count,
        t('status.uptime', { duration: context.duration(context.now - Date.parse(since)) }),
      ];
    }
    case 'starting': {
      const { phase } = state;
      if (phase === 'checkingProxy') return [checkingProxyText(view, context)];
      const percent = context.progress?.phase === phase ? context.progress.percent : null;
      if (phase === 'firstTimeSetup' && percent !== null) {
        return [t('phaseDetail.firstTimeSetupPercent', { percent })];
      }
      return [t(`phaseDetail.${phase}`)];
    }
    case 'failed':
      return [describeAccountError(state.error, view, context.language).title];
    case 'stopped':
      return [context.relative(since)];
    case 'moving':
      return moveDetail(state.stage, context.move, t);
    case 'stopping':
    case 'deleting':
      return [];
  }
}

/**
 * "Work，claude1，執行中，2 個工作階段": the name a screen reader reads for an account. An
 * account that can't start says why (`cantStart`): "Research，claude4，已停止，公司不允許在這裡使用";
 * `status` is the label shown in place of its state: "Research，claude4，磁碟未連接".
 */
export function accessibleName(
  view: InstanceView,
  t: TFunction,
  cantStart?: string,
  status = stateLabel(view.status.state, t),
): string {
  const { state, sessions } = view.status;
  const base = t('account.accessibleName', {
    name: view.instance.name,
    command: commandOf(view),
    status,
  });
  const separator = t('common.listSeparator');
  if (cantStart) return `${base}${separator}${cantStart}`;
  if (state.kind !== 'running') return base;
  const network = networkCutBy(view.status) ? `${separator}${t('status.networkPaused')}` : '';
  const count = sessions > 0 ? `${separator}${t('status.sessions', { count: sessions })}` : '';
  return `${base}${network}${count}`;
}
