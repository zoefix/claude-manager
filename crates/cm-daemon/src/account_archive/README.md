# Account environment archives

`account.archive.create`, `account.archive.inspect`, and `account.archive.import`
copy one stopped account. The source account remains in place and can be used
again after export. This is independent of the settings-only `.cmbackup` format.

Supported pairs are macOS/aarch64 to macOS/aarch64 and Windows/x86_64 to
Windows/x86_64. The App accepts archive schemas 1 to 6 made by an App of the same
major and minor version at most ten releases older or newer (0.1.18 to 0.1.38 for
0.1.28). A change that an older App cannot import bumps the schema or the minor
version. Schema 4 is schema 3 whose proxy is not SOCKS5, and schema 5 is schema 3 whose
proxy is a SOCKS5 server behind a front node (see "Proxies that run in Xray"); copies with
any other SOCKS5 proxy or none stay schema 2 or 3. Schema 6 is an account with Codex alone,
whatever its proxy (see "Codex"). A prepared Linux account already contains its complete
raw disk and does not need its original base-image download to be present during
import.

## Included scope

- The full account configuration and its proxy credentials, or the proxy's Xray node. The
  saved proxies it goes through first are a part of that node (see "Proxies that run in Xray").
  A hidden proxy, or any proxy of a company-managed account (see below), travels with its
  real address and credentials (or node), read from the secret store, and `"hidden": true`
  on the archived proxy; older archives leave the flag out.
- `instance.json`, SSH keys, Linux disk and seed, EFI variables and machine id.
- The password of Claude Desktop's keyring in that Linux, when it was ever opened (see
  "Claude Desktop sign-in").
- The time zone, locale and proxy location correction, and whether the time zone and locale
  follow the proxy (`followProxyRegion`) when the person said so. That the proxy confirmed the
  time zone (`isTimezoneSettled`) counts for nothing in a copy: only a time zone the person
  chose is right on arrival. Archives from before import with nothing said.
- App state and other persistent data inside those virtual disks, excluding the
  Linux Claude Code conversation stores described below, and of Codex all but what the
  person wrote (see "Codex").
- Which agents the account has (`hasClaude`, `hasCodex`); archives from before there was a
  choice have Claude alone.

New archives keep `external_folders: []` for reader compatibility and omit all
external host-folder references and contents. Older archives
with `external_folders` remain readable, but those references are not displayed
or restored. Import starts without the source's project associations or Claude workspace
tabs; files and software already inside the Linux disk are retained. Source
folder permissions and files are not changed. Conversation sharing and host
synchronization do not prevent export. Their settings are retained on import, so the imported
account may see conversations already shared on the destination computer.
Source host conversations, shared pools and per-account host synchronization
caches are never included or modified.

The host-control MCP grant belongs to the destination computer. It is not included
in the archive and must be enabled again for the imported account. This does not turn
off every MCP server inside Linux or replace the destination computer's existing
MCP configuration.

LAN access (`lanAccess`, Linux reaching private addresses directly from the
computer) is recorded with the account like its service ports, but an imported
account always starts with it off; the user turns it on again on the destination
computer.

Claude launch options (`claudeOptions`, flags such as `--chrome` added to the
account's new `claude` sessions) travel with the account and stay as they were.
Archives from before they existed import with none.

## Where the Linux disk is

An account's Linux disk may be in a folder on another disk (`docs/data-model.md`,
〈帳號磁碟的位置〉). Export reads the `vm/` entries from wherever that folder is and everything
else from the account's own folder. The entries keep their names, so a copy looks the same
from either place, says nothing about where the disk was, and needs no new schema. Files still
in the account's own `vm/` then are left over from before the disk moved and stay out.

The folder has to be there, still be the one the account's disk was put in, and hold the disk
of an account that has started before (one with an `instance.json`). Otherwise export fails with
`disk_missing` before it writes anything, because a copy without its Linux would look complete.
That holds in the data folder too, where the disk may have been moved away by hand. The same is
checked again when no disk is found, in case the folder went away meanwhile. An account that
never started has no disk and is copied without one, as before.

A copy cannot be saved among accounts' own files: not in the data folder's accounts, and not
in any folder for accounts' disks, whether this computer uses it or only another one does. The
latter fails with `folder_access_denied`, reason `archive_destination`.

Import always extracts into the data folder. When disks of new accounts go elsewhere
(`newAccountDiskLocation`), the imported account's disk is moved there afterwards like any
other; if that fails, the account stays in the data folder and works from there.

## Account picture

The account's avatar (`instances/<id>/avatar.png`, see `docs/protocol.md`, 「帳號頭像」)
travels as `avatarImage`, base64 of the PNG, inside the archived account record next to its
`avatar` version. It is not a file entry and not a top-level manifest field: the manifest
denies unknown fields and the entry list accepts only the persistent paths above, so either
would make an older App refuse the copy. Every App reads the account record leniently, so
Apps without pictures (within the version window) import such a copy and simply leave the
picture out; the schema does not change. Export reads the file the version names and leaves
the picture out (with a log line) when it is missing or unreadable. Import never trusts the
archived version: it decodes the carried picture with the same limits as
`instance.setAvatar`, writes it again as a 512-pixel PNG into the extracted account folder
before it is published, and records the new version in the same transaction as the account;
a picture that can't be used is left out and the account arrives with its initial. Copies
without a picture import as before. Company deliveries are account copies, so they carry it
too.

Schemas 2 and 3 declare the `excluded` conversation scope. A private maintenance VM
boots a verified base image without a network gateway. Its only host shares
are a read-only private copy of the source disk and a private output directory
containing a new sparse disk. The host creates that disk exclusively and retains
its file identity; the worker opens only that prepared file, and the host rejects
replacement, links or unexpected size after completion. This also prevents Windows
SFTP from allocating the entire logical disk before copying begins.
Input and output copies use a newly created private workspace. If the account's
Linux disk is in a folder on another, writable disk that has the room, it is a
`.cm-export-<uuid>` folder there, beside the account's own; otherwise it is in
local App data. On Windows, a destination on a local fixed volume outside folders
that account VMs may share comes before both. The worker's boot disk stays in App
data. Workspace parents are created with a private DACL atomically and refuse an
existing path. Read-only ancestor and root handles prevent path replacement while
remaining compatible with the guest's directory pins. Cleanup retains unexpected
inner directories, reopens the root with delete access, checks its original identity
and deletes only the empty directory by that handle. Worker shutdown waits for the
QEMU runner and held files; private worker cleanup retries briefly while service
handles are released, and refuses a replaced directory. A worker directory that
still cannot be removed stays for the next time and is only logged: the export
ends as it would have. What a daemon that was killed left of either is removed at
the next start, or before the next export.
It reconstructs GPT and fresh supported ext4/FAT/swap filesystems,
preserving file data, owners, modes, ACLs, extended attributes and filesystem
identities while omitting the Linux Claude Code conversation stores. It never
copies source filesystem journals, free blocks or file slack. Socket files are
left out: they hold no data, their servers make them again, and a forced stop
leaves some behind (e.g. the MCP hub's `~/.cache/cm-mcp/hub.sock`). The application
uses UEFI; a legacy BIOS partition entry is retained with zeroed contents.
Unsupported filesystems, inconsistent metadata, unresolved conversation-store
links or failed verification abort export rather than falling back to the
original disk. The original disk is checked again before publishing the archive.

A Linux that was forced off (the stop budget ran out, or it crashed) leaves its
root ext4 marked `needs_recovery` and often `orphan_present`: its journal and
orphan list still hold changes. Export makes no one start that Linux. The worker
reads the root as Linux would find it at its next boot: it lays a transient
device-mapper snapshot over the read-only source partition, with the changes in
a sparse file on the worker's own disk, mounts it once
(`errors=remount-ro`) so the kernel replays the journal and orphan list, and
unmounts it. The copy then requires a clean superblock and a clean
`e2fsck -f -n` before reading from that view. The sign-in check, a separate
worker run before the copy, replays the source the same way into its own view
and reads that, without the e2fsck pass.

Before replaying, the worker refuses a file system with mount options stored in
its superblock (they could switch the replay off), a journal that is not the
internal one, or a store with less free room than twice the journal plus
64 MiB. `dmsetup` and the `dm-snapshot` module come with the base image on
both architectures (`grub-common` needs `libdevmapper1.02.1`, which needs `dmsetup`;
the worker runs it as root from `/usr/sbin`, which an account user's PATH lacks);
without them the export refuses with `source_recovery_unavailable`. Neither the
source disk nor its private clone is ever written, and the proof's
`sourceReadOnly` still holds; it adds `journalReplayed`, which the daemon logs.

Only proof of damage reads as damage: a file system that records errors
(`source_filesystem_errors`) or one in which e2fsck finds errors (exit 4,
`source_filesystem_damaged`) aborts export as `account_archive_unsupported` with
`reason: linux_disk_damaged`. A replay that ran out of room
(`source_recovery_no_room`), failed for another reason, or an e2fsck that could
not run, is refused without that reason. A disk that was stopped cleanly takes
the same path as before. Every source ext4 mount carries `errors=remount-ro`, and
a folder the walk cannot list refuses the copy (`filesystem_read_failed`) rather
than dropping out of both the exclusions and the listing. With `dir_index`,
which the base images use, a directory block that fails its checksum fails the
listing (checked); in a directory without an index the kernel may skip such a
block without telling the reader.

The host logs the copier's refusal code and the tool whose failure it is only
when they are in the copier's own lists (`archive_export/vocabulary.rs`, kept
equal to the script's `CODES` and `TOOLS` by a test), and `other` otherwise;
nothing else the worker prints is logged. `examples/e2e export` in cm-instance
checks all of this on a real VM.

The exclusions cover recognized Claude configuration roots, their `projects`,
prompt history, debug output and related conversation artifacts. Other
application data remains part of the environment. A working Linux component
installation is needed for the temporary maintenance VM; the original account is
not started by export.

Schema 1 archives remain readable and retain their original `guest-disk-only`
scope: they may contain native guest conversations. The import preview labels
this legacy scope explicitly. Host WebKit browser data is not included, and
source conversation stores are never moved or deleted.
Only the files listed above are included; anything else in the account folder,
such as runtime sockets, locks and logs, is omitted.

## Claude sign-in

A copy records who Claude Code in the copied Linux was signed in as, so the computer that
imports it can refuse a company-managed seat its user may not copy (`docs/monitoring.md`,
「帳號副本」). Like the picture, the address travels inside the archived account record, as
`claudeEmail` (normalized); the manifest and the schema do not change, and Apps within the
version window that don't know the field read the record leniently and import the copy as
before. Only the isolated worker's reading of the Linux disk is recorded: before it copies
anything it mounts the source's Linux file system read-only and reads `oauthAccount.emailAddress`
from `~/.claude.json` the way the running account's reader does (no link followed, at most
32 MiB, anything unusual reads as nobody). A copy without a Linux disk, or of a Linux signed in
to nobody, leaves the field out.

The worker asks the daemon before copying; a seat this user may not copy ends the export with
`account_copy_restricted`, cleaned up as for a cancel. Export also refuses before starting when
the account's live or last-seen sign-in is such a seat; once Linux reads as signed in to nobody,
the last-seen sign-in no longer counts. Import and inspect refuse a copy whose `claudeEmail` is
such a seat as soon as the password opens the manifest, before any file is read or extracted.

That is all the field can do: anyone with the password can decrypt the manifest and write
another address, so it never lets a copy through or lifts anything. Every copy imported from a
file, with or without the field (copies from before 0.1.38 and of Linux signed in to nobody
have none), is recorded as watched in the same transaction and stays watched for as long as the
account exists. Whenever its Linux is read to be signed in to a restricted seat, or a new list
restricts the seat it was last seen with, it is blocked from starting and stopped; it is
unblocked only once a list no longer restricts that seat. A company delivery is never watched.
Accounts imported before 0.1.38 have no record and are not watched. A value that isn't a
plausible address reads as absent.

## Claude Desktop sign-in

桌面版 (Claude Desktop inside the account's Linux, `docs/claude-desktop.md`) keeps its sign-in
in Linux's login keyring, which travels inside the Linux disk like any other file. The keyring
is unlocked with a per-account random password (64 lowercase hex digits) that only the source
computer's Keychain or Credential Manager holds (`desktop:<account id>`), so a copy carries that
password too: as `desktopKeyring` inside the archived account record, like the picture, so the
manifest and the schema do not change. Apps within the version window that don't know the
field read the record leniently, import the copy, and Claude Desktop asks the person to sign in
again, as every copy did before 0.1.45. An account whose Claude Desktop was never opened has no
password and leaves the field out; so does a stored value that is not 64 lowercase hex digits
(logged without the value), and an import reads any such value as absent.

Export reads the password from the secret store with the rest of the account's configuration; a
store that refuses fails the export like unreadable proxy credentials. The password is only
inside the password-encrypted manifest, never in logs, errors or the import journal. Import
stores it under the account's final id (the fresh one from schema 3 on) after the journal is
durable and before the directory is published. An id that already has a password refuses the
import as a conflict and keeps that password. The journal records only a domain-tagged SHA-256
digest (`desktop_keyring`) and, once stored, `desktop_keyring_created`; both are left out when
the copy has no password, so older journals read as before. A failed import, and startup
recovery of an uncommitted one, delete the password only when `desktop_keyring_created` is set
and the stored value still matches the digest; a changed value is kept and recovery refuses,
leaving the journal; an unconfirmed one is kept rather than guessing ownership. A committed
import keeps it. Deleting the account later forgets it, as for any account.

The owner chose (2026-11-26) to carry it whoever is signed in, imports from a file and company
deliveries alike: the seat-copy checks above read only Claude Code's sign-in, and nothing
public tells who Claude Desktop is signed in as (`docs/monitoring.md`, 「帳號副本」).

## Codex

OpenAI gives a sign-in to one computer: used on two, one of them is signed out sooner or
later. So a copy never has it, and whoever imports one signs in to Codex again.

Of every user's `~/.codex` only what the person wrote goes along, by name (`CODEX_GOES` in
`cm-archive-copy.py`): `config.toml`, `<name>.config.toml` of a profile, `AGENTS.md`,
`AGENTS.override.md`, `hooks.json`, `environments.toml`, and the folders `prompts`, `rules`,
`skills`, `agents` and `themes`. Whatever else is there stays behind, and so does what a later
Codex may add: `auth.json`, `installation_id`, the conversations and their databases, logs,
pictures and worktrees. The rule is the other way round for Claude, whose stores are named one
by one and left out.

- A link in there is never copied, whatever it is called: it could bring `auth.json` along
  under another name. Of a linked setting only the link is lost; the file it leads to goes
  along where it is, unless it is one that stays behind.
- Another folder that Codex was told to use may be a project's, so there the sign-in, the
  number, the conversations and the databases are left out by name and the rest goes along. A
  file that reads as a ChatGPT sign-in stays behind wherever it was put.
- Keys the person wrote into those settings go along, as those in Claude's do.
- What Claude Manager itself puts there belongs to the computer and is written anew at the
  first start: its files in `/etc/codex`, the program in `/usr/local/lib/cm/codex`,
  `cm-codex.service` and its switch, and `/etc/cm/codex-servers.json`, which have this
  computer's addresses, ports and tokens. Nothing starts Codex before that. A file of the
  person's own in `/etc/codex` goes along.
- Linux's own log (`/var/log/journal`) has what the service of Codex wrote: its errors, with the
  addresses of servers it could not reach, and commands it gave to `sudo`. A file of that log
  with a line of `cm-codex.service` stays behind whole. All others go along, so an account that
  never had Codex loses nothing.
- Conversations kept on the computer (`codex-conversations/`) are not among the entries above.

The worker counts the folders of `~/.codex/worktrees` before it copies anything, when it reads
who is signed in. Where there are any the export ends with `codex_worktrees_left_out` and their
`count`, for changes in them may be nowhere else; with `withoutCodexWorktrees` it goes on
without them.

With `cli_auth_credentials_store = "keyring"` Codex keeps its sign-in in Linux's login keyring,
among others (Claude Desktop's is there too). It cannot be taken out of that file, so the
export ends with `codex_sign_in_in_keyring` until somebody signs out of Codex, which does
remove it. The worker looks for the name Codex saves it under, and unlocks nothing.

An account with Codex alone is schema 6, with any proxy or none: an App from before would show
it as one with Claude. One that has both keeps the schema it had; an older App imports it as
an account with Claude, whose Linux has Codex's settings and no sign-in.

An import records in the same transaction that the sign-in stayed behind
(`codex_accounts.sign_in`: `leftBehind`), so the account says 「需要重新登入 Codex」 before it was
ever started. Codex itself only says that nobody is signed in, which changes nothing; the first
sign-in ends it. Nothing else of the old computer's records comes along.

## Copies on macOS and Windows

Schema 3 records the source account UUID and an empty `browser` record
(`profile_present: false`). Each import creates a new account UUID and new forwarding-rule
IDs, so renaming or deleting one copy does not affect the other's membership record.
The new account consumes its own plan slot. Legacy schema 1 and 2 imports retain their
existing UUID behavior.
The copied Linux record keeps its original network identity independently of
the new CM UUID. Existing seed, NIC address and virtual machine identifier files
are retained; a subsequent copy inherits that same network identity.

Import journals of older Apps may name a browser key. Recovery retains an unconfirmed
key rather than guessing ownership, and never deletes a reference used by another
account. Rollback compares a key with the journal and deletes it as one store
operation, under the per-user, per-key lock on Windows, so a key created in between
survives.

Retaining disk bytes does not guarantee that third-party servers
will accept every existing login, or that hardware-bound keys remain usable.
Schema 2 validation includes isolated Mac hypervisor fixtures with a SOCKS
proxy that refuses all outbound connections. The full daemon API test exports an
account with sharing and host synchronization enabled, authenticates the encrypted
archive with inspect, imports it into another private data root, and boots it
through the daemon API. Before that boot, a full raw scan of the imported disk
finds no native or custom-Claude history markers. Guest checks preserve ordinary
App data, including unrelated UUID-named JSONL files and tasks, settings, test
sign-in data, numeric owners, modes, hardlinks and xattrs; SSH keys and both
sharing settings also survive. The source disk's whole-file SHA-256 is unchanged.
Separate disk-level fixtures cover history hardlink aliases, deleted-history
remnants and sparse files. These Mac checks do not establish
Windows runtime execution, native Claude resume UI behavior, cross-machine
transfer or third-party login continuation.

## Stream and limits

The container remains an age v1 scrypt stream (default work factor 18, maximum accepted
20). Decrypted content is `CMACCT1\0`, a big-endian u32 manifest length, bounded
JSON, then the stored extents of each file in manifest order. Final authenticated
EOF is required; trailing data is refused. No compression is used.

The limits are a 16 MiB manifest, 100,000 entries, 1,000,000 extents, 512 GiB total
logical data and 256 GiB stored data. An extent is one aligned nonzero 1 MiB
block, except the final block of a file. Missing blocks represent zeros. The
file checksum is explicitly a sparse structural checksum, not a conventional
whole-file SHA-256:

`SHA256("cm-account-sparse-v1\0" || size_be_u64 || (offset_be_u64 || length_be_u32 || bytes)...)`

Payloads use bounded buffers. Export scans first and verifies each source
identity, size, modification time and checksum again while streaming. The original Linux
disk is hashed once while the isolated worker copies its clone, checked for identity, size
and modification time before the scan, and hashed again after the file is written, before it
is published; the copy is only published when both hashes match.

Reading, hashing, encryption and writing run on separate threads joined by bounded channels
of 1 MiB blocks (a few MiB in flight), so a copy costs about one pass of the slowest of them;
age's encryption itself stays on one thread. On Apple Silicon the build turns on ChaCha20's
NEON code (`.cargo/config.toml`); `cipher_tests` checks it against OpenSSL, so copies are the
same bytes either way. On a synthetic 8 GiB disk holding 3 GiB of data (warm cache, M-series
Mac), the daemon's part of an export went from about 15.7 s to 6.8 s, and inspection from 8.8 s
to 5.6 s; the isolated worker's copy is not part of that measurement. `speed_tests` measures
it again on demand. Import
validates every entry before creating files; inspect authenticates and hashes
all payloads without extracting. Legacy internal archive names are portable ASCII;
an older schema 3 copy may also list validated Unicode paths under `browser/`, which
import checks but does not extract. Names are
relative, case-insensitively unique and cannot be DOS device names. Symlinks,
hardlinks, reparse points and special files are refused.

## Proxies on import

Only the monitoring list makes a proxy the company's (`docs/monitoring.md`, 「公司管理的代
理」). An import, by hand or from a company delivery, brings the copy's proxy as an ordinary
one of the user's: a fresh UUID, the archived name (renumbered when taken), its address,
protocol and detail, and its SOCKS5 credentials (`proxy:<uuid>`) or node
(`proxy-core:<uuid>`); `account.archive.import` publishes `proxy.changed` for it.

A proxy archived with `"hidden": true` (hidden where the copy was made, or the account was
company-managed there) stays hidden: the row gets a fresh UUID, the neutral name
`managed-<hex>` and the placeholder address `hidden.invalid:1`, and the real address and
credentials (or node) go to the secret store as `hidden-proxy:<uuid>` (`docs/data-model.md`).
The account can't change, remove or lend it, and it never appears in proxy lists, events,
backups, logs or errors. An import for a delivery also records the delivery id in
`managed_accounts` inside the same transaction. The journal marks a hidden proxy and a node,
so rollback and recovery delete those secrets too; older journals without the marks still
recover. Exporting a company-managed account (or one with a hidden proxy) writes the real
address into the new copy, marked hidden, encrypted with whatever password the exporter
chose.

## Proxies that run in Xray

A proxy that runs in the bundled Xray-core has no SOCKS5 credentials of its own; its node, the
compact Xray JSON with its passwords and keys, travels as `core`, a string inside the archived
proxy record next to `protocol` and `detail`, and is encrypted with the rest of the manifest.
There are two kinds, and each has a schema that always carries a node of its kind and nothing
else:

- schema 4: `protocol` is not `socks5`;
- schema 5: a SOCKS5 server behind a front node. `protocol` is `socks5`, the node holds the
  server's credentials and the front node, and `detail` says `chained`.

A SOCKS5 server that is dialed directly has neither `core` nor `detail`, and its copies stay
schema 2 or 3. Apps that do not know the schema read the proxy record leniently, reach the
schema check and refuse the copy as unsupported; they never dial the proxy as a plain SOCKS5
server, past its front node. Import checks the node again: its protocol must match the record,
and a SOCKS5 node must describe itself. An ordinary proxy keeps the node in
`proxy-core:<uuid>`, with the server, protocol and detail the node names. A hidden one keeps it
in the `hidden-proxy:<uuid>` secret (`{"version": 2, "host", "port", "core"}`, whose address
the node names itself), and the row stays `socks5` without a detail. Exporting it again
writes the same schema with the real protocol and node.

A copy holds one proxy. When the account's goes through other saved ones first (`frontId`,
`docs/proxies.md`), the export makes one node of the whole route, the very one its connections
use: schema 5 for a SOCKS5 exit, schema 4 for any other. `protocol`, `host`, `port` and `detail`
are what that node says of itself, so the import gets one proxy that is `chained`, and nothing in
it tells that its front nodes were proxies of their own. The copy holds their passwords too. A
node may take 1,536 bytes (`cm_proxy_link::MAX_SPEC`); a longer route refuses the export with
`proxy_front_invalid` (`export_size`), and one that can't be read whole refuses it like a
connection, both before anything is written. A copy never names a front: the archived `frontId`
is `null`, and import refuses any other.

An App from before schema 5 that opens a newer App's settings takes a SOCKS5 server behind a
front node for a plain one: its copies are schema 2 or 3, with the `detail` but no `core`.
Import keeps the `detail` and stores no node, so the proxy is refused with
`proxy_link_invalid` (`front_unclear`) until its link is entered again, and never dialed
directly. A hidden proxy has nowhere to keep the `detail`, so such a copy is refused.

## Progress, cancelling and failures

A client that names an operation gets `account.archive.progress` for it and can stop it with
`account.archive.cancel` (`docs/protocol.md`, 「帳號副本」). The worker prints
`cm-progress <copy|check> <done> <total>` on its stderr for the Linux file system, at most once
a second and a few hundred lines in all; the host reads only lines of that exact shape and
shows the numbers, nothing more. A cancelled export stops the worker
and removes its workspace and the unfinished file; an import can be cancelled until it starts
adding the account.

Until it is finished, a copy is `.cm-export-<uuid>.part` beside the file the person asked for. A
note in local App data says so from before that is made until it is renamed or removed. What a
daemon that was killed left there is removed at the next start, or before the next export: only
the file the note names, only a regular file, and only while the disk it was on is there again.
Until then the note stays; where a folder or a link has the name by now, only the note goes.

Failures name what was being worked on (destination, account files, Linux disk,
workspace, archive file) and map common system refusals to their own codes: no space
(with the needed and available bytes when the shortage is known before writing), access
denied, a file another program holds, a name or path the disk refuses, a file too large for
the disk's format, and account files that changed while they were copied. A proxy whose link or
password this computer does not keep has to be entered again, which is told apart from a secret
store that can't be read. An export never says that a file is damaged: what is invalid there is
something of the account, which can't be copied then. Paths stay out of messages. On Windows,
opening an account file that another program holds is retried for a few seconds, and putting the
finished file in place for up to two minutes while a virus scanner holds it.

## Commit and recovery

Archive operations are serialized. A lifecycle write barrier remains held by an
owned task even when its caller disconnects. Only the account being exported must
be stopped. Other accounts may keep running; import appends configuration in one
serialized database transaction. Source account updates are locked during export.

Import extracts into a private directory on the data volume. A durable journal
records the new account UUID, new proxy UUID, and directory identity, without
passwords. A no-replace rename publishes the directory and one SQLite transaction
commits configuration; credential failure rolls back. Existing UUIDs are always
rejected. Conflicting names receive a suffix, and shortcut slots are allocated
without reuse. Proxy credentials get a fresh UUID and cannot replace an existing
proxy's password. External folder permissions are never restored automatically.

Startup recovery retains committed account data, rolls back only an uncommitted
published directory whose filesystem identity matches the journal, and refuses
ambiguous state. Existing or unrelated directories are never cleared.
