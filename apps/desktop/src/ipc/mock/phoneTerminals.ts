// Phones with a conversation's terminal open (docs/daemon-chat/remote.md, 第三期契約), as the app
// sees them on chat hosts (`phoneTerminals`). `?phoneTerminal=watching` (with
// `?phoneRemote=connected`) previews the phone in use looking at every running chat tab's
// terminal, `=typing` has it type there every few seconds, `=fit` has it open each at its own
// size (`terminalFit`) until the window takes the size back; tests use
// `scenarios.phoneAtTerminal` and `scenarios.phoneTypes`. Turning its switch off, removing it or
// sending it away (`remote.phoneTerminalEnd`) ends its look, as the daemon's would.
import type { ChatHostPhone, TtySize } from '../types';
import type { MockChatHosts } from './chatHosts';
import type { MockRemote, MockTerminalSide } from './remote';
import type { MockRuntime } from './runtime';

export type MockPhoneTerminal = 'off' | 'watching' | 'typing' | 'fit';

const SCENARIOS: readonly MockPhoneTerminal[] = ['off', 'watching', 'typing', 'fit'];
/** The terminal of a phone held upright, in cells. */
const PHONE_SIZE: TtySize = { cols: 46, rows: 32 };
/** How often the phone types in the preview's `typing`. */
const TYPES_EVERY_MS = 4_000;

export function phoneTerminalFromUrl(): MockPhoneTerminal {
  if (typeof window === 'undefined') return 'off';
  const value = new URLSearchParams(window.location.search).get('phoneTerminal');
  return SCENARIOS.find((scenario) => scenario === value) ?? 'off';
}

export class MockPhoneTerminals implements MockTerminalSide {
  private scenario: MockPhoneTerminal = 'off';
  private phone: { phone: string; name: string } | null = null;
  /** Hosts the phone was sent away from: it stays away until the scenario starts again. */
  private readonly sentAway = new Set<string>();
  private stopTyping: (() => void) | null = null;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly hosts: MockChatHosts,
    private readonly remote: MockRemote,
    initial: MockPhoneTerminal,
  ) {
    runtime.subscribe((event) => {
      // A tab's terminal that starts running is one the phone opens too.
      if (event.event === 'chatHost.changed') this.runtime.schedule(0, () => this.look());
    });
    if (initial !== 'off') this.runtime.schedule(0, () => this.play(initial));
  }

  /** Development: the phone in use opens every running terminal, and types or only looks. */
  play(scenario: MockPhoneTerminal): void {
    this.stopTyping?.();
    this.stopTyping = null;
    this.sentAway.clear();
    this.scenario = scenario;
    if (scenario === 'off') {
      if (this.phone) this.switchedOff(this.phone.phone);
      this.phone = null;
      return;
    }
    this.phone = this.remote.letConnectedPhoneUseTerminal();
    this.look();
    if (scenario === 'typing' && this.runtime.options.live) this.keepTyping();
  }

  /** The phone presses a key at every terminal it has open. */
  types(): void {
    const phone = this.phone;
    if (!phone) return;
    const typedAt = this.runtime.timestamp();
    for (const id of this.hosts.terminalHosts()) {
      const phones = this.hosts.phonesOf(id);
      if (!phones.some((entry) => entry.phone === phone.phone)) continue;
      this.hosts.setPhones(
        id,
        phones.map((entry) => (entry.phone === phone.phone ? { ...entry, typedAt } : entry)),
      );
    }
  }

  switchedOff(phone: string): void {
    for (const id of this.hosts.terminalHosts()) this.leave(id, phone);
  }

  end(phone: string, host: string): void {
    this.sentAway.add(host);
    this.leave(host, phone);
  }

  private leave(host: string, phone: string): void {
    const phones = this.hosts.phonesOf(host);
    if (!phones.some((entry) => entry.phone === phone)) return;
    this.hosts.fitPhone(host, phone, null);
    this.hosts.setPhones(
      host,
      phones.filter((entry) => entry.phone !== phone),
    );
  }

  /** Opens every running terminal the phone does not have open yet and may. */
  private look(): void {
    const phone = this.phone;
    if (this.scenario === 'off' || !phone || !this.remote.mayUseTerminal(phone.phone)) return;
    for (const id of this.hosts.terminalHosts()) {
      const phones = this.hosts.phonesOf(id);
      if (this.sentAway.has(id) || phones.some((entry) => entry.phone === phone.phone)) continue;
      const entry: ChatHostPhone = { phone: phone.phone, name: phone.name };
      this.hosts.setPhones(id, [...phones, entry]);
      if (this.scenario === 'fit') this.hosts.fitPhone(id, phone.phone, PHONE_SIZE);
    }
  }

  private keepTyping(): void {
    let isOn = true;
    const tick = () => {
      if (!isOn) return;
      this.types();
      this.runtime.schedule(TYPES_EVERY_MS, tick);
    };
    this.runtime.schedule(TYPES_EVERY_MS / 2, tick);
    this.stopTyping = () => {
      isOn = false;
    };
  }
}
