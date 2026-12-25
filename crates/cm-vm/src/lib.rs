//! Hypervisor abstraction, base images, disks, cloud-init seeds, and the QEMU backend.

pub mod disk;
mod error;
mod hypervisor;
pub mod image;
pub mod qemu;
pub mod seed;
mod sparse;
mod spec;
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod sys;
pub mod uefi_variables;
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod usage;

pub use error::VmError;
pub use hypervisor::{
    FileShareProvider, GuestChannel, GuestShareLayout, GuestStream, Hypervisor, LaunchedVm,
    NicTransport, VmControl, VmEvent,
};
pub use spec::{
    ConversationView, GuestOwner, HypervisorCaps, InvalidShareKey, MacAddress, MemoryReturn,
    NicSpec, SeedFormat, ShareKey, ShareSet, SharedDir, VmSpec,
};
pub use usage::{DiskCounters, VmUsage};
