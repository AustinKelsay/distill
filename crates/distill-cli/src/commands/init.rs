use anyhow::Result;
use distill_core::config::LinkedMachine;
use distill_core::{home, setup};

use super::Ctx;
use crate::output::out;

#[derive(clap::Args)]
pub struct Args {
    /// Overwrite an existing config
    #[arg(long)]
    force: bool,
    /// Set this machine up as a linked machine named MACHINE: it only captures, for a primary
    /// machine to pull from
    #[arg(long, alias = "spoke", value_name = "MACHINE")]
    linked: Option<String>,
}

pub fn run(ctx: &Ctx, a: Args) -> Result<()> {
    let mut c = setup::detected_config();
    if let Some(machine) = a.linked {
        home::machine_name(&machine)?;
        c.linked = Some(LinkedMachine { machine });
    }
    setup::initialize(&ctx.home, &c, a.force)?;
    out(ctx.json, &c, || {
        println!("Wrote {}", ctx.home.config_path().display());
        if let Some(s) = &c.linked {
            println!(
                "  a linked machine named \"{}\": its tick only captures, and nothing reads here",
                s.machine
            );
        }
        for h in &c.harnesses {
            println!(
                "  {:<12} {}",
                h.kind.id(),
                if h.enabled { "enabled" } else { "not found" }
            );
        }
        println!("Next: `distill tick`, then `distill schedule install`.");
    })
}
