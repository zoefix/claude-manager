//! The Codex release this app goes with: OpenAI's complete package for Linux, one for each kind
//! of machine and compression. Plain constants, which `scripts/codex/bump.py` replaces for a new
//! release; nowhere else in the app are its number and checksums written down.

use super::install::Package;

/// As `codex --version` says it.
pub(crate) const VERSION: &str = "0.180.0";
/// The releases that earlier versions of the app came with and this one works with just as well:
/// an account that has one of them goes on with it until [`VERSION`] is in place and nobody needs
/// the other. All that the app uses of Codex is in each of them (`scripts/codex/test_app.py`).
pub(super) const EARLIER: &[&str] = &[];
/// Where the packages of [`VERSION`] are.
pub(super) const DOWNLOADS: &str =
    "https://github.com/openai/codex/releases/download/rust-v0.180.0";
/// What a package takes on the disk once unpacked, rounded up.
pub(super) const UNPACKED_BYTES: u64 = 600_000_000;

/// Sizes and SHA-256 as the release's own page gives them.
pub(super) const PACKAGES: [Package<'static>; 4] = [
    Package {
        machine: "aarch64",
        kind: "tar.zst",
        bytes: 147_341_531,
        sha256: "58393b77b5b96e8cfdb713c095e022d1d8ae830eb24a4fec857e5de3a1d9fc1a",
    },
    Package {
        machine: "aarch64",
        kind: "tar.gz",
        bytes: 201_463_014,
        sha256: "bb96fb69894e0047233cb116a231cb14048c48245dd3a78cc4133925e5c580d8",
    },
    Package {
        machine: "x86_64",
        kind: "tar.zst",
        bytes: 148_200_517,
        sha256: "dcc97abc0a36f577c9705f9906e3fdfb041561389dacf1e1ed18e3f09f0128a1",
    },
    Package {
        machine: "x86_64",
        kind: "tar.gz",
        bytes: 199_672_769,
        sha256: "2cb8bcc392ab7d5a18e767bbd7350fbd88d499ada25d6ba7baaf33dc10b70cb2",
    },
];
