use anyhow::Result;
use distill_core::{Config, Harness, harness, parse::opencode};
use std::collections::BTreeSet;

use super::Ctx;
use crate::output::{human_bytes, out};

#[derive(clap::Args)]
pub struct Args {
    /// Print the archive and harness storage paths without walking them. Requires a valid config.
    #[arg(long)]
    roots_only: bool,
}

pub fn run(ctx: &Ctx, args: Args) -> Result<()> {
    if args.roots_only {
        // A missing or broken override must not produce a reassuring but incomplete list.
        let config = Config::load(&ctx.home.config_path())?;
        let mut roots = BTreeSet::new();
        for kind in Harness::ALL {
            for root in config.roots_for(kind) {
                if kind == Harness::OpenCode {
                    roots.insert(opencode::spill_dir(&opencode::database(&root)));
                }
                roots.insert(root);
            }
        }
        let report = serde_json::json!({"home": ctx.home.root, "roots": roots});
        return out(ctx.json, &report, || {
            println!("{}", ctx.home.root.display());
            for root in &roots {
                println!("{}", root.display());
            }
        });
    }
    let c = ctx.home.load_config().unwrap_or_default();
    let found: Vec<_> = Harness::ALL
        .iter()
        .map(|&k| harness::detect(k, &c.roots_for(k)))
        .collect();
    out(ctx.json, &found, || {
        for d in &found {
            println!(
                "{:<12} {:<9} {:>10} {:>7} files{}",
                d.kind.id(),
                if !d.found {
                    "missing"
                } else if c.enabled(d.kind) {
                    "enabled"
                } else {
                    "disabled"
                },
                human_bytes(d.bytes),
                d.files,
                if d.has_parser {
                    ""
                } else {
                    "  (archived only, no parser)"
                }
            );
        }
    })
}
