// Realistic but clearly fake data: documentation IP ranges, example.* domains.
import type {
  ComponentInfo,
  EngineAuthorization,
  EngineOffer,
  FolderView,
  GuardItem,
  HardwareProfile,
  Instance,
  InstanceAvatar,
  InstanceStatus,
  LoginRequest,
  ManagerName,
  Preferences,
  ProxyCredentials,
  ProxyServer,
  Resolution,
  SessionInfo,
} from '../types';
import { MOCK_LATEST_CLAUDE_VERSION } from './claudeVersion';
import { defaultNotices } from './noticeSettings';
import { SAMPLE_PICTURES } from './samplePictures';
import { defaultVoice } from './voiceSettings';
import type { MockWallpaper } from './wallpaper';

/** A complete, obviously fake machine profile for the mock daemon. */
export function mockHardware(
  preset = 'mock-b650e',
  label = 'Mock B650E · Ryzen 7',
): HardwareProfile {
  return {
    version: 1,
    arch: 'x86_64',
    preset,
    presetLabel: label,
    cpu: {
      vendor: 'amd',
      brand: 'AMD Ryzen 7 7800X3D 8-Core Processor',
      family: 25,
      familyCode: 107,
      model: 97,
      stepping: 2,
      cores: 8,
      threads: 16,
      socket: 'AM5',
    },
    board: {
      manufacturer: 'Mock Industries',
      product: 'MOCK-B650E',
      version: 'Rev 1.xx',
      serial: 'MOCKBOARD000001',
      assetTag: 'MOCKASSET0001',
    },
    bios: {
      vendor: 'Mock Firmware Inc.',
      version: '2613',
      releaseDate: '09/13/2024',
      smbiosVersion: '3.5',
      uefi: true,
    },
    system: {
      manufacturer: 'MOCK',
      product: 'MOCK-PC',
      version: 'System Version',
      serial: 'MOCKSYSTEM0001',
      uuid: '2b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d',
      sku: 'SKU',
      family: 'MOCK',
    },
    chassis: {
      manufacturer: 'MOCK',
      version: 'Default string',
      serial: 'MOCKCHASSIS001',
      assetTag: 'MOCKASSET0002',
      kind: 3,
    },
    memory: [
      {
        bank: 'P0 CHANNEL A',
        manufacturer: 'Mock Memory',
        partNumber: 'MOCK-DDR5-16G',
        serial: '0A0B0C0D',
        speedMts: 6000,
        sizeMib: 16384,
        kind: 'DDR5',
      },
    ],
    memorySummary: '1 × 16 GB DDR5-6000',
    disks: [
      {
        model: 'Mock NVMe 1TB',
        serial: 'MOCKDISK0000001',
        wwn: '5002538a1b2c3d4e',
        firmware: 'MOCK1234',
        sizeGib: 931,
        bus: 'nvme',
      },
    ],
    nic: {
      vendor: 'Mock Networks',
      model: 'MOCK 2.5GbE',
      mac: '00:1b:21:aa:bb:cc',
      pciVendor: 32902,
      pciDevice: 5619,
    },
    gpu: {
      vendor: 'Mock Graphics',
      model: 'MOCK RTX',
      serial: '0123456789ab',
      uuid: '3c4d5e6f-7a8b-4c9d-8e1f-2a3b4c5d6e7f',
      vbios: '95.04.3C.00.B1',
      pciVendor: 4318,
      pciDevice: 10114,
    },
    usb: [],
    tpm: { manufacturer: 'IFX', firmwareVersion: '7.85.4864.0', vendorId: '49465800' },
    display: {
      manufacturer: 'AOC',
      productId: 9984,
      serial: 1234567,
      model: 'Mock Display 27',
      year: 2023,
    },
    acpi: { oemId: 'ALASKA', oemTableId: 'A M I', creator: 'INTL' },
  };
}

export const HOME = '/Users/me';
const MINUTE = 60_000;

export const ids = {
  work: '0192f7a0-0001-7000-8000-000000000001',
  personal: '0192f7a0-0001-7000-8000-000000000002',
  clientA: '0192f7a0-0001-7000-8000-000000000003',
  research: '0192f7a0-0001-7000-8000-000000000004',
  tokyo: '0192f7a0-0002-7000-8000-000000000001',
  osaka: '0192f7a0-0002-7000-8000-000000000002',
  singapore: '0192f7a0-0002-7000-8000-000000000003',
  taipei: '0192f7a0-0002-7000-8000-000000000004',
  seoul: '0192f7a0-0002-7000-8000-000000000005',
  /** Work's hidden copy of Tokyo 1, made when the company took over its proxy. */
  companyTokyo: '0192f7a0-0002-7000-8000-000000000006',
} as const;

export interface MockInstance {
  instance: Instance;
  status: InstanceStatus;
  /** Whether first-time setup already ran, so later boots skip it. */
  provisioned: boolean;
  /**
   * Claude Code is not in its Linux, which was set up without it or had it taken out: who stayed
   * signed in there, for when it is back.
   */
  withoutClaude?: Partial<InstanceStatus>;
  /** Whether Linux completed its initial boot, independent of Claude Code installation. */
  firstBootDone: boolean;
  /**
   * The company manages its proxy: one of `hiddenProxies`, never listed, or none until the
   * company sets one.
   */
  proxyHidden?: boolean;
  /** Its seat is on the company's monitoring list, so the company may replace its proxy. */
  managed?: boolean;
  /**
   * The time zone an account from an older version had before it went by its proxy, for whoever
   * says later that it was chosen.
   */
  timezoneBefore?: string | null;
}

export interface MockProxy {
  proxy: ProxyServer;
  credentials: ProxyCredentials | null;
  /** The share link or Xray JSON a proxy of another protocol was saved from. */
  link?: string | null;
  /** What a check reports for this proxy. */
  behavior: {
    exitIp: string;
    /** Null when nothing can tell where it comes out. */
    country: string | null;
    /** That is where Claude comes out then; other sites see this. */
    others?: { exitIp: string; country: string };
    latencyMs: number;
    reachable: boolean;
  };
}

/** What the mock's terminal commands look like on disk and to the login shell. */
export interface MockShortcuts {
  installed: boolean;
  dir: string;
  managerName: ManagerName;
  dirOnPath: boolean;
  /** The startup file holding the PATH block Claude Manager added. */
  rcFile: string | null;
  /** Names that something else answers to in a new terminal. */
  shadowed: Record<string, Resolution>;
}

export interface MockState {
  instances: MockInstance[];
  proxies: MockProxy[];
  /** Proxies the company manages for its accounts: usable, testable, never listed. */
  hiddenProxies: MockProxy[];
  folders: FolderView[];
  /** Each account's own folder ("This computer"), by account id; kept when it stops being shared. */
  workspaces: Map<string, string>;
  sessions: SessionInfo[];
  preferences: Preferences;
  nextSlot: number;
  shortcuts: MockShortcuts;
  components: ComponentInfo[];
  logins: LoginRequest[];
  /** Authorizations under way, and those that just ended. */
  authorizations: EngineAuthorization[];
  /** What the accounts' people are asked about a sign-in of Claude Desktop's, one each. */
  engineOffers: EngineOffer[];
  /** Bytes each account's Linux takes, for `system.diskUsage`. */
  diskUsage: Map<string, { linux: number }>;
  /** Each account's picture by account id, as `instance.avatar` hands it out. */
  avatars: Map<string, InstanceAvatar>;
  /** The app's wallpaper as `wallpaper.get` hands it out; its version is in the preferences. */
  wallpaper: MockWallpaper | null;
  /** What the git guard took out of shared repositories, newest first. */
  guard: GuardItem[];
  startedAt: string;
}

function iso(offsetMs: number, now: number): string {
  return new Date(now + offsetMs).toISOString();
}

const PREVIEW_LANGUAGES: readonly Preferences['language'][] = ['zh-TW', 'zh-CN', 'ja', 'en'];

/** Development only: `?language=en` opens the browser preview in another language. */
function languageFromUrl(): Preferences['language'] {
  if (typeof window === 'undefined') return 'zh-TW';
  const value = new URLSearchParams(window.location.search).get('language');
  return PREVIEW_LANGUAGES.find((language) => language === value) ?? 'zh-TW';
}

function proxy(
  id: string,
  name: string,
  host: string,
  now: number,
  behavior: MockProxy['behavior'],
): MockProxy {
  return {
    proxy: {
      id,
      name,
      host,
      port: 1080,
      hasCredentials: true,
      protocol: 'socks5',
      detail: null,
      frontId: null,
      createdAt: iso(-40 * 24 * 60 * MINUTE, now),
      updatedAt: iso(-12 * 24 * 60 * MINUTE, now),
    },
    credentials: { username: 'demo', password: 'demo-password' },
    behavior,
  };
}

/** Fake share links for the seeded proxies of other protocols: no real keys or servers. */
export const MOCK_LINKS = {
  singapore:
    'vless://3f8e2a64-1c5b-4d7e-9a0f-6b2c4d8e1f35@sg.example.net:443?encryption=none&security=reality&sni=www.example.com&fp=chrome&pbk=Zm9yLXRoZS1tb2NrLW9ubHktbm90LWEtcmVhbC1rZXk&sid=6ba85179e30d4fc2&type=tcp&flow=xtls-rprx-vision#Singapore',
  osaka:
    'hy2://mock-auth-not-real@osaka-home.example.org:8443?obfs=salamander&obfs-password=mock-obfs-not-real&sni=osaka-home.example.org#Osaka%20Home',
} as const;

/** A proxy run by the bundled core: its secrets live in its link, it has no credentials. */
function coreProxy(
  base: MockProxy,
  server: Pick<ProxyServer, 'protocol' | 'port' | 'detail'>,
  link: string,
): MockProxy {
  return {
    ...base,
    proxy: { ...base.proxy, ...server, hasCredentials: false },
    credentials: null,
    link,
  };
}

/** Personal and Research have pictures; Work and Client A show their initials. */
function samplePictures(): Map<string, InstanceAvatar> {
  return new Map([
    [ids.personal, SAMPLE_PICTURES.personal],
    [ids.research, SAMPLE_PICTURES.research],
  ]);
}

type SampleRegion = Pick<Instance, 'followProxyRegion' | 'isTimezoneSettled'>;

/** As Work and Personal have their time zone and language. */
const CHOSEN_BY_HAND: SampleRegion = { followProxyRegion: false, isTimezoneSettled: true };

/**
 * Client A follows its proxy and starts by waiting for it; Research is from an older version
 * that never said.
 */
const SAMPLE_REGIONS: Record<string, SampleRegion> = {
  [ids.clientA]: { followProxyRegion: true, isTimezoneSettled: false },
  [ids.research]: { isTimezoneSettled: false },
};

function instance(
  id: string,
  slot: number,
  name: string,
  color: Instance['color'],
  proxyId: string,
  timezone: string,
  locale: string,
  resources: Instance['resources'],
  now: number,
): Instance {
  return {
    id,
    slot,
    name,
    color,
    proxyId,
    environment: { timezone, locale },
    ...(SAMPLE_REGIONS[id] ?? CHOSEN_BY_HAND),
    resources,
    hardware: mockHardware(),
    proxyLocationOverride: null,
    shareSessions: false,
    // Research keeps to its own Linux, to show an account with sync turned off.
    syncHostSessions: id !== ids.research,
    lanAccess: false,
    // Research builds in its own Linux, to show the other choice under the chat box.
    buildPlace: id === ids.research ? 'linux' : 'host',
    engine: 'auto',
    // Work starts its sessions with Claude in Chrome, to show the option turned on.
    claudeOptions: id === ids.work ? ['chrome'] : [],
    avatar: samplePictures().get(id)?.version ?? null,
    sortOrder: slot,
    createdAt: iso(-(30 - slot) * 24 * 60 * MINUTE, now),
    updatedAt: iso(-3 * 24 * 60 * MINUTE, now),
  };
}

function status(
  state: InstanceStatus['state'],
  sinceMinutesAgo: number,
  sessions: number,
  signedInAs: string | null,
  now: number,
): InstanceStatus {
  const since = iso(-sinceMinutesAgo * MINUTE, now);
  const isRunning = state.kind === 'running';
  return {
    state,
    since,
    sessions,
    pendingRestart: false,
    signedInAs,
    lastError: null,
    // Running accounts report how their connections through the proxy go, and the latest
    // Claude Code they run.
    ...(isRunning
      ? {
          proxyHealth: 'healthy' as const,
          setup: { kind: 'done' as const },
          claudeCode: { version: MOCK_LATEST_CLAUDE_VERSION },
        }
      : {}),
  };
}

export function createInitialState(now = Date.now()): MockState {
  const proxies = [
    proxy(ids.tokyo, 'Tokyo 1', 'tokyo1.example.net', now, {
      exitIp: '203.0.113.7',
      country: 'JP',
      latencyMs: 84,
      reachable: true,
    }),
    coreProxy(
      proxy(ids.osaka, 'Osaka Home', 'osaka-home.example.org', now, {
        exitIp: '198.51.100.24',
        country: 'JP',
        latencyMs: 61,
        reachable: true,
      }),
      { protocol: 'hysteria2', port: 8443, detail: 'QUIC · Salamander' },
      MOCK_LINKS.osaka,
    ),
    coreProxy(
      proxy(ids.singapore, 'Singapore', 'sg.example.net', now, {
        exitIp: '203.0.113.41',
        country: 'SG',
        others: { exitIp: '198.51.100.77', country: 'JP' },
        latencyMs: 142,
        reachable: true,
      }),
      { protocol: 'vless', port: 443, detail: 'REALITY · Vision' },
      MOCK_LINKS.singapore,
    ),
    proxy(ids.taipei, 'Taipei', 'tpe.example.org', now, {
      exitIp: '192.0.2.88',
      country: 'TW',
      latencyMs: 18,
      reachable: true,
    }),
    proxy(ids.seoul, 'Seoul Backup', 'kr-backup.example.com', now, {
      exitIp: '192.0.2.140',
      country: 'KR',
      latencyMs: 0,
      reachable: false,
    }),
  ];

  // Work's copy of Tokyo 1: the same server under its own id, for the company to replace.
  const companyTokyo = proxy(ids.companyTokyo, 'Tokyo 1', 'tokyo1.example.net', now, {
    exitIp: '203.0.113.7',
    country: 'JP',
    latencyMs: 84,
    reachable: true,
  });

  const instances: MockInstance[] = [
    {
      instance: instance(
        ids.work,
        1,
        'Work',
        'blue',
        ids.companyTokyo,
        'Asia/Tokyo',
        'en_US.UTF-8',
        { cpus: 4, memoryMib: 8192, diskGib: 64 },
        now,
      ),
      // Signed in with a team-managed seat, so its use is reported to the provider, which also
      // has two plugins installed in its Linux; one of them did not install. Since then the
      // company manages its proxy: a hidden copy of Tokyo 1, which stays on the list for others.
      status: {
        ...status({ kind: 'running' }, 72, 3, 'me@example.com', now),
        monitored: true,
        receiverPlugins: [
          { name: 'cm-report', state: 'installed' },
          {
            name: 'seat-audit',
            state: 'failed',
            detail:
              'install.sh exited with 1: + systemctl enable --now seat-auditd.service\nFailed to enable unit: Unit file seat-auditd.service does not exist.',
          },
        ],
      },
      provisioned: true,
      firstBootDone: true,
      proxyHidden: true,
      managed: true,
    },
    {
      instance: instance(
        ids.personal,
        2,
        'Personal',
        'purple',
        ids.osaka,
        'Asia/Tokyo',
        'zh_TW.UTF-8',
        { cpus: 4, memoryMib: 4096, diskGib: 32 },
        now,
      ),
      status: status({ kind: 'running' }, 24, 1, 'hello@example.net', now),
      provisioned: true,
      firstBootDone: true,
    },
    {
      instance: instance(
        ids.clientA,
        3,
        'Client A',
        'orange',
        ids.singapore,
        'Asia/Singapore',
        'en_US.UTF-8',
        { cpus: 2, memoryMib: 4096, diskGib: 32 },
        now,
      ),
      status: status({ kind: 'starting', phase: 'checkingProxy' }, 0.05, 0, null, now),
      provisioned: false,
      firstBootDone: false,
    },
    {
      instance: instance(
        ids.research,
        4,
        'Research',
        'green',
        ids.taipei,
        'Asia/Taipei',
        'zh_TW.UTF-8',
        { cpus: 4, memoryMib: 8192, diskGib: 64 },
        now,
      ),
      status: status({ kind: 'stopped' }, 128, 0, 'lab@example.org', now),
      provisioned: true,
      firstBootDone: true,
    },
  ];

  /** Every account named may change the folder, except those in `readOnly`. */
  const folder = (
    id: number,
    path: string,
    access: string[],
    state: FolderView['state'],
    readOnly: string[] = [],
    issue?: FolderView['issue'],
  ): FolderView => ({
    id: `0192f7a0-0003-7000-8000-${String(id).padStart(12, '0')}`,
    path,
    instances: access,
    readOnly,
    state,
    createdAt: iso(-(20 - id) * 24 * 60 * MINUTE, now),
    ...(issue ? { issue } : {}),
  });

  const folders = [
    folder(1, `${HOME}/Developer/app`, [ids.work, ids.personal], 'ok'),
    folder(2, `${HOME}/Developer/website`, [ids.work], 'ok'),
    folder(3, `${HOME}/Documents/notes`, [ids.personal], 'ok'),
    folder(4, `${HOME}/Clients/client-a`, [ids.clientA], 'ok'),
    // Work only reads here, so a read-only account can be seen.
    folder(5, `${HOME}/Research/papers`, [ids.research, ids.work], 'ok', [ids.work]),
    folder(6, `${HOME}/Developer/legacy-api`, [ids.work], 'changed'),
    folder(7, '/Volumes/Archive/old-site', [ids.work], 'missing', [], { cause: 'diskMissing' }),
    // macOS refusing the background service for a while, as two users reported.
    folder(8, `${HOME}/Desktop/screenshots`, [ids.personal], 'inaccessible', [], {
      cause: 'refused',
      osError: { code: 'EPERM', message: 'Operation not permitted (os error 1)' },
      unreachableSince: iso(-18 * MINUTE, now),
    }),
  ];

  const session = (
    id: number,
    instanceId: string,
    kind: SessionInfo['kind'],
    cwd: string,
    origin: string,
    minutesAgo: number,
  ): SessionInfo => ({
    id: `0192f7a0-0004-7000-8000-${String(id).padStart(12, '0')}`,
    instance: instanceId,
    kind,
    client: 'cli',
    cwd,
    origin,
    startedAt: iso(-minutesAgo * MINUTE, now),
  });

  const sessions = [
    session(1, ids.work, 'claude', `${HOME}/Developer/app`, 'ttys001', 64),
    session(2, ids.work, 'claude', `${HOME}/Developer/website`, 'ttys003', 31),
    session(3, ids.work, 'shell', `${HOME}/Developer/app`, 'ttys004', 8),
    session(4, ids.personal, 'claude', `${HOME}/Documents/notes`, 'ttys006', 20),
  ];

  const preferences: Preferences = {
    language: languageFromUrl(),
    appearance: 'system',
    idleStopMinutes: 30,
    quitBehavior: 'ask',
    menuBar: true,
    hideIconInBackground: false,
    desktopIconAvatar: true,
    desktopIconAvatarHidden: [],
    terminal: { fontSize: 12, theme: 'system', screenReader: false },
    defaultResources: { cpus: 4, memoryMib: 4096, diskGib: 32 },
    shareWithMac: false,
    conversationSync: true,
    conversationSyncUpgraded: true,
    // Already told: the notice shows after 回到首次啟動 or from /dev/styles.
    conversationSyncIntroduced: true,
    copyFromLinux: true,
    onboardingDone: true,
    phoneRemote: false,
    wallpaper: { version: null, dim: 30, blur: 20, fit: 'fill' },
    voice: defaultVoice(),
    notices: defaultNotices(),
    crossAccountConsents: [],
    newAccountDiskLocation: null,
    shortcuts: {
      dir: `${HOME}/.local/bin`,
      nameForCm: 'cm',
      rcFile: null,
      rcFileCreated: false,
      program: '/Applications/Claude Manager.app/Contents/MacOS/cm',
    },
  };

  const shortcuts: MockShortcuts = {
    installed: true,
    dir: `${HOME}/.local/bin`,
    managerName: 'cm',
    dirOnPath: true,
    rcFile: null,
    // A leftover alias from an older setup, so the shadowed state can be seen.
    shadowed: { claude2: { kind: 'alias', definition: 'ssh old-vm claude' } },
  };

  const components: ComponentInfo[] = [
    { id: 'linux', state: { kind: 'installed' }, version: '20261001-1', sizeMib: 1049 },
  ];

  return {
    instances,
    proxies,
    hiddenProxies: [companyTokyo],
    folders,
    workspaces: new Map(),
    sessions,
    preferences,
    nextSlot: 5,
    shortcuts,
    components,
    logins: [],
    authorizations: [],
    engineOffers: [],
    avatars: samplePictures(),
    wallpaper: null,
    diskUsage: new Map([
      [ids.work, { linux: 11_900_000_000 }],
      [ids.personal, { linux: 6_800_000_000 }],
      [ids.clientA, { linux: 3_100_000_000 }],
      [ids.research, { linux: 22_600_000_000 }],
    ]),
    guard: [
      {
        id: '3',
        time: iso(-14 * MINUTE, now),
        kind: 'config',
        folder: `${HOME}/Developer/app`,
        repo: `${HOME}/Developer/app`,
        path: `${HOME}/Developer/app/.git/config`,
        details: ['core.fsmonitor'],
        accounts: ['claude1'],
        state: 'quarantined',
        restorable: true,
      },
      {
        id: '2',
        time: iso(-3 * 60 * MINUTE, now),
        kind: 'hook',
        folder: `${HOME}/Developer/website`,
        repo: `${HOME}/Developer/website`,
        path: `${HOME}/Developer/website/.git/hooks`,
        details: ['pre-commit', 'post-checkout'],
        accounts: ['claude1'],
        state: 'restored',
        restorable: false,
      },
    ],
    startedAt: iso(-3 * 60 * MINUTE, now),
  };
}

/** Folders the mock folder picker offers, one after another. */
export const PICKABLE_FOLDERS = [
  `${HOME}/Developer/mobile-app`,
  `${HOME}/Developer/design-system`,
  `${HOME}/Documents/thesis`,
  `${HOME}/Developer/app`,
  // Overlaps, so the share sheet's choices can be tried: inside 「app」, around 「client-a」.
  `${HOME}/Developer/app/packages/web`,
  `${HOME}/Clients`,
];
