use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum PortCommand {
    /// List saved TCP forwarding rules and their current state.
    List {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// List this computer's private IPv4 addresses available for LAN access.
    Interfaces,
    /// Forward a host TCP port to a running account; this never starts the sandbox.
    Add {
        /// Account name, number, claudeN or codexN command, or id.
        #[arg(long)]
        account: String,
        /// Local port to listen on.
        #[arg(long)]
        host_port: u16,
        /// Service port inside the sandbox.
        #[arg(long)]
        guest_port: u16,
        /// Exact local IPv4 address; defaults to access from this computer only.
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
    },
    /// Enable a saved rule without starting the sandbox.
    Enable { id: String },
    /// Disable a saved rule and close its active connections.
    Disable { id: String },
    /// Remove a saved rule and close its active connections.
    Remove { id: String },
}
