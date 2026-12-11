// What the app knows of phones at chat hosts' terminals, by host: kept apart from the follower
// (`phonesAtTerminal.ts`), so the terminals themselves can read it outside React.
import { create } from 'zustand';
import type { ChatHost, ChatHostFit, ChatHostPhone } from '@/ipc/types';

type PhonesByHost = Readonly<Record<string, readonly ChatHostPhone[]>>;
type FitsByHost = Readonly<Record<string, ChatHostFit>>;

const NO_PHONES: readonly ChatHostPhone[] = [];

/** The phones with each chat host's terminal open, by host; hosts without any are left out. */
export const usePhonesAtTerminals = create<{ byHost: PhonesByHost }>(() => ({ byHost: {} }));

/**
 * The phone each chat host's terminal has the size of, with that size, by host; hosts whose
 * terminal has the window's size, or nobody's, are left out.
 */
export const useTerminalFits = create<{ byHost: FitsByHost }>(() => ({ byHost: {} }));

function phonesOf(host: ChatHost): readonly ChatHostPhone[] {
  return host.state.kind === 'live' ? (host.phoneTerminals ?? NO_PHONES) : NO_PHONES;
}

function fitOf(host: ChatHost): ChatHostFit | null {
  return host.state.kind === 'live' ? (host.terminalFit ?? null) : null;
}

function isSameFit(one: ChatHostFit | undefined, other: ChatHostFit | null): boolean {
  return (
    one !== undefined &&
    other !== null &&
    one.phone === other.phone &&
    one.cols === other.cols &&
    one.rows === other.rows
  );
}

function setPhones(id: string, phones: readonly ChatHostPhone[]): void {
  usePhonesAtTerminals.setState(({ byHost }) => {
    if (phones.length === 0) {
      if (!(id in byHost)) return { byHost };
      const { [id]: _gone, ...rest } = byHost;
      return { byHost: rest };
    }
    return { byHost: { ...byHost, [id]: phones } };
  });
}

function setFit(id: string, fit: ChatHostFit | null): void {
  useTerminalFits.setState(({ byHost }) => {
    if (fit === null) {
      if (!(id in byHost)) return { byHost };
      const { [id]: _gone, ...rest } = byHost;
      return { byHost: rest };
    }
    // `chatHost.changed` comes for every change of a host: an unchanged size changes nothing.
    if (isSameFit(byHost[id], fit)) return { byHost };
    return { byHost: { ...byHost, [id]: fit } };
  });
}

/** One host as the background service now says it is. */
export function takeHost(host: ChatHost): void {
  setPhones(host.id, phonesOf(host));
  setFit(host.id, fitOf(host));
}

/** A host that is gone: no phone is at its terminal any more. */
export function forgetHost(id: string): void {
  setPhones(id, NO_PHONES);
  setFit(id, null);
}

/** Every host as `chatHost.list` has them, in place of what was known. */
export function takeEveryHost(hosts: readonly ChatHost[]): void {
  const phones: Record<string, readonly ChatHostPhone[]> = {};
  const fits: Record<string, ChatHostFit> = {};
  for (const host of hosts) {
    const at = phonesOf(host);
    if (at.length > 0) phones[host.id] = at;
    const fit = fitOf(host);
    if (fit) fits[host.id] = fit;
  }
  usePhonesAtTerminals.setState({ byHost: phones });
  const was = useTerminalFits.getState().byHost;
  const isSame =
    Object.keys(was).length === Object.keys(fits).length &&
    Object.entries(fits).every(([id, fit]) => isSameFit(was[id], fit));
  if (!isSame) useTerminalFits.setState({ byHost: fits });
}

/** The phone whose size this host's terminal has, and that size; null while none has it. */
export function terminalFitOf(host: string): ChatHostFit | null {
  return useTerminalFits.getState().byHost[host] ?? null;
}

/** Whether a phone has this host's terminal open, or its size. */
export function isPhoneAtTerminal(host: string): boolean {
  return host in usePhonesAtTerminals.getState().byHost || terminalFitOf(host) !== null;
}
