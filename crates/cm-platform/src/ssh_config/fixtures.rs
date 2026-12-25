use std::path::PathBuf;

use zeroize::Zeroizing;

use super::SshHost;

pub(super) const INSTANCE: &str = "01920000-0000-7000-8000-000000000001";
pub(super) const PROGRAM: &str = "/Applications/Claude Manager.app/Contents/MacOS/cm";
pub(super) const HOST_KEY_DATA: &str =
    "AAAAC3NzaC1lZDI1NTE5AAAAIEhvc3RIb3N0SG9zdEhvc3RIb3N0SG9zdEhvc3RIb3N0";
pub(super) const PUBLIC_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFVzZXJVc2VyVXNlclVzZXJVc2VyVXNlclVzZXJVc2Vy claude1";
pub(super) const PRIVATE_KEY: &str = "\
-----BEGIN OPENSSH PRIVATE KEY-----
bm90IGEgcmVhbCBrZXksIG9ubHkgYSBmaXh0dXJl
-----END OPENSSH PRIVATE KEY-----
";

/// An account named `alias` whose connection `program` carries.
pub(super) fn host(alias: &str, program: &str) -> SshHost {
    SshHost {
        alias: alias.to_owned(),
        names: vec![alias.to_owned()],
        user: "george".to_owned(),
        instance: INSTANCE.parse().expect("the fixture id is a UUID"),
        program: PathBuf::from(program),
        private_key: Zeroizing::new(PRIVATE_KEY.to_owned()),
        public_key: PUBLIC_KEY.to_owned(),
        host_key: format!("ssh-ed25519 {HOST_KEY_DATA} cm-host\n"),
    }
}
