use anyhow::Result;
use clap::Subcommand;
use distill_core::Config;
use distill_core::config::ProviderKind;
use distill_core::runtime::{LocalRuntime, RuntimeState, Stored};
use distill_core::trust::{self, ListedProvider, OLLAMA, OLLAMA_CLOUD, Trust};

use super::Ctx;
use crate::output::out;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// List each provider, its kind and whether it is trusted (the default)
    List,
    /// Add a provider (remote and untrusted by default, or --local for a local provider)
    Add {
        name: String,
        /// Mark a remote provider trusted on creation
        #[arg(long, conflicts_with = "local")]
        trusted: bool,
        /// Add a local provider on this machine (always trusted)
        #[arg(long)]
        local: bool,
    },
    /// Mark a remote provider trusted: its models may read session text
    Trust { name: String },
    /// Unmark a remote provider: its models are refused from now on
    Untrust { name: String },
}

pub fn run(ctx: &Ctx, a: Args) -> Result<()> {
    match a.cmd {
        None | Some(Cmd::List) => list(ctx),
        Some(Cmd::Add {
            name,
            trusted,
            local,
        }) => edit(ctx, &name, |c| {
            if local {
                trust::add_local(c, &name)
            } else {
                trust::add(c, &name, trusted)
            }
        }),
        Some(Cmd::Trust { name }) => edit(ctx, &name, |c| trust::set_trusted(c, &name, true)),
        Some(Cmd::Untrust { name }) => edit(ctx, &name, |c| trust::set_trusted(c, &name, false)),
    }
}

/// Change the config's `[[providers]]`, save it and show where `name` now stands.
fn edit(ctx: &Ctx, name: &str, change: impl FnOnce(&mut Config) -> Result<()>) -> Result<()> {
    let mut c = ctx.home.load_config()?;
    change(&mut c)?;
    c.save(&ctx.home.config_path())?;
    let p = Trust::new(&c).provider(name).cloned();
    out(ctx.json, &p, || {
        if let Some(p) = &p {
            let state = if p.trusted { "trusted" } else { "not trusted" };
            println!("{} is {state}", p.name);
        }
    })
}

fn list(ctx: &Ctx) -> Result<()> {
    let c = ctx.home.load_config().unwrap_or_default();
    let local_rt = LocalRuntime::local_for_or_error(&c);
    let l = Trust::new(&c).listing_with_ollama(&local_rt, &LocalRuntime::ollama());
    for w in &l.warnings {
        eprintln!("warning: {w}");
    }
    out(ctx.json, &l, || {
        for p in &l.providers {
            let ListedProvider {
                provider,
                runtime,
                runtime_error,
            } = p;
            println!(
                "{:<16} {:<7} {}",
                provider.name,
                match provider.kind {
                    ProviderKind::Local => "local",
                    ProviderKind::Remote => "remote",
                },
                if provider.trusted {
                    "trusted"
                } else {
                    "not trusted"
                }
            );
            let is_ollama = provider.name == OLLAMA;
            match runtime {
                None => {}
                Some(RuntimeState::NotInstalled) => {
                    if is_ollama {
                        println!("  Ollama is not installed on this machine")
                    } else {
                        println!("  {} is not installed on this machine", provider.name)
                    }
                }
                Some(RuntimeState::NotRunning) => {
                    if let Some(err) = runtime_error {
                        println!("  error: {err}")
                    } else if is_ollama {
                        println!(
                            "  Ollama is installed but not running (start the Ollama app or `ollama serve`)"
                        )
                    } else {
                        println!("  configured local server is not running")
                    }
                }
                Some(RuntimeState::Running(models)) if models.is_empty() => {
                    if is_ollama {
                        println!("  running, with no models installed")
                    } else {
                        println!("  running, with no models available")
                    }
                }
                Some(RuntimeState::Running(models)) => {
                    for m in models {
                        println!(
                            "  {:<30} {}",
                            m.name,
                            match m.stored {
                                Stored::Here => {
                                    if is_ollama {
                                        "stored on this machine".to_string()
                                    } else {
                                        "available on this machine".to_string()
                                    }
                                }
                                Stored::Cloud =>
                                    format!("served from a cloud (reads as {OLLAMA_CLOUD})"),
                            }
                        );
                    }
                }
            }
        }
    })
}
