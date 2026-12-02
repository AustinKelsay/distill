//! `distill export`: on a linked machine, its capture export after a byte of its manifest, for
//! the primary machine's pull (ADR 0010). The primary machine runs it over SSH; it writes the
//! capture export to stdout and logs it.

use anyhow::{Result, bail};
use distill_core::machines;

use super::Ctx;

#[derive(clap::Args)]
pub struct Args {
    /// The byte of this linked machine's manifest the primary machine's copy ends at
    #[arg(long, conflicts_with = "ssh")]
    since: Option<u64>,
    /// Take `--since` from what the primary machine asked SSH to run (SSH_ORIGINAL_COMMAND), for
    /// a forced command in `authorized_keys`: `command="distill export --ssh"`
    #[arg(long)]
    ssh: bool,
}

pub fn run(ctx: &Ctx, a: Args) -> Result<()> {
    let since = match (a.since, a.ssh) {
        (Some(n), _) => n,
        (None, true) => {
            machines::forced_since(std::env::var("SSH_ORIGINAL_COMMAND").ok().as_deref())?
        }
        (None, false) => bail!("name where the primary machine's copy ends with --since <bytes>"),
    };
    let stdout = std::io::stdout();
    machines::export(&ctx.home, since, &mut stdout.lock())?;
    Ok(())
}
