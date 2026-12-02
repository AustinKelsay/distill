//! What `distill init` and the app's setup do: create the home, write a config and, when setup
//! finishes, install the schedule.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::config::Config;
use crate::harness::Harness;
use crate::home::Home;
use crate::schedule;

/// The default config with each harness enabled when its files are on this machine.
pub fn detected_config() -> Config {
    let mut c = Config::default();
    for kind in Harness::ALL {
        let found = c.roots_for(kind).iter().any(|r| r.exists());
        c.harness_mut(kind).enabled = found;
    }
    c
}

/// Create the home and write `config`. An existing config is kept unless `force` is set.
pub fn initialize(home: &Home, config: &Config, force: bool) -> Result<()> {
    if home.config_path().exists() && !force {
        bail!(
            "{} already exists (use --force to overwrite)",
            home.config_path().display()
        );
    }
    // A linked machine keeps its name and stays a linked machine: its primary machine knows its
    // sessions by that name (ADR 0010).
    let was = home.linked()?;
    if let Some(was) = &was
        && config.linked.as_ref() != Some(was)
    {
        bail!(
            "this home is the linked machine \"{0}\", and a machine keeps its name: run it again \
             with --linked {0}",
            was.machine
        );
    }
    if let Some(linked) = &config.linked
        && was.is_none()
    {
        crate::home::not_reserved_machine(&linked.machine)?;
    }
    home.ensure()?;
    config.save(&home.config_path())
}

/// Finish setup: create the home, write `config` over any config there, then install the schedule
/// with `install`. Returns where the schedule was installed. The app passes [`install_schedule`];
/// tests pass a stand-in, because installing replaces the live `dev.distill.tick` job whatever
/// `HOME` is.
pub fn finish(
    home: &Home,
    config: &Config,
    install: impl FnOnce(&Home, &Config) -> Result<PathBuf>,
) -> Result<PathBuf> {
    initialize(home, config, true)?;
    install(home, config)
}

/// The `distill` binary the schedule runs: `named` when given (`DISTILL_CLI`, which DISTILL.app's
/// Info.plist and `distill app` set, since the app bundle has no `distill` beside it), else the
/// one beside `exe`, where `distill-app` ships next to it.
pub fn schedule_cli(exe: &Path, named: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(cli) = named {
        return cli.is_file().then_some(cli.clone()).with_context(|| {
            format!(
                "the distill command named by DISTILL_CLI was not found: {}",
                cli.display()
            )
        });
    }
    let cli = exe.with_file_name(if cfg!(windows) {
        "distill.exe"
    } else {
        "distill"
    });
    cli.exists()
        .then_some(cli)
        .with_context(|| format!("the distill command was not found beside {}", exe.display()))
}

/// Install the schedule to run the `distill` binary [`schedule_cli`] finds.
pub fn install_schedule(home: &Home, config: &Config) -> Result<PathBuf> {
    let named = std::env::var_os("DISTILL_CLI").map(PathBuf::from);
    let cli = schedule_cli(&std::env::current_exe()?, named)?;
    schedule::install(&cli, home, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_runs_the_named_distill_else_the_one_beside_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("DISTILL.app/Contents/MacOS");
        std::fs::create_dir_all(&app).unwrap();
        let bundle = app.join("DISTILL");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let cli = bin.join("distill");
        std::fs::write(&cli, "").unwrap();

        // Inside the app bundle nothing is beside the binary, so DISTILL_CLI names the command.
        assert!(schedule_cli(&bundle, None).is_err());
        assert_eq!(schedule_cli(&bundle, Some(cli.clone())).unwrap(), cli);
        let missing = schedule_cli(&bundle, Some(bin.join("gone"))).unwrap_err();
        assert!(missing.to_string().contains("DISTILL_CLI"), "{missing}");

        // An app binary installed beside the command finds it there.
        assert_eq!(schedule_cli(&bin.join("distill-app"), None).unwrap(), cli);
    }

    #[test]
    fn a_new_linked_machine_cant_use_a_reserved_name_but_an_existing_one_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let linked = |machine: &str| Config {
            linked: Some(crate::config::LinkedMachine {
                machine: machine.into(),
            }),
            ..Config::default()
        };
        let home = Home::new(dir.path().join("new"));
        for reserved in ["primary", "hub"] {
            let e = initialize(&home, &linked(reserved), false).unwrap_err();
            assert!(
                format!("{e:#}").contains("can't name a linked machine"),
                "{e:#}"
            );
        }
        assert!(!home.config_path().exists());
        initialize(&home, &linked("nas"), false).unwrap();

        // A linked machine an older build named hub is set up again under its name.
        let old = Home::new(dir.path().join("old"));
        old.ensure().unwrap();
        linked("hub").save(&old.config_path()).unwrap();
        initialize(&old, &linked("hub"), true).unwrap();
    }
}
