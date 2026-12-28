//! `distill search`: sessions that have every word of a query, or are close to it in meaning, for
//! a model at a named provider, best first in one list, with each one's facts, card (or opening)
//! and matching passage. Without an `embedding_model` or a local runtime it finds by words alone
//! and says so. Prints session text, and only through the read path.

use anyhow::{Result, bail};
use distill_core::read::{self, PAGE_MAX, Page, SEARCH_DEFAULT, Searched};
use distill_core::runtime::LocalRuntime;
use distill_core::trust::Caller;

use super::{Ctx, FilterArgs, read::PlaceholdersArg};
use crate::output::out;

#[derive(clap::ValueEnum, Clone, Copy, Default, PartialEq, Eq)]
enum Format {
    #[default]
    Text,
    Structured,
}

#[derive(clap::Args)]
pub struct Args {
    /// What to find: a session that has every word (ignoring case), or one close in meaning
    #[arg(required = true)]
    words: Vec<String>,
    /// The provider the reading model runs at (default: $DISTILL_PROVIDER)
    #[arg(long)]
    provider: Option<String>,
    /// The reading model, when known (default: $DISTILL_MODEL)
    #[arg(long)]
    model: Option<String>,
    #[command(flatten)]
    filter: FilterArgs,
    /// Text (including the original --json text wrapper) or a versioned JSON page
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Mask detected secrets or all findings in structured matches
    #[arg(long, value_enum)]
    placeholders: Option<PlaceholdersArg>,
    /// Replace project and home prefixes in structured matches
    #[arg(long)]
    normalize_paths: bool,
    /// Withhold structured matches without a current personal-detail scan
    #[arg(long)]
    require_detail_scan: bool,
    /// How many matching sessions to skip
    #[arg(long, default_value_t = 0)]
    offset: usize,
    /// How many sessions at most, up to 50
    #[arg(long, default_value_t = SEARCH_DEFAULT)]
    limit: usize,
}

pub fn run(ctx: &Ctx, a: Args) -> Result<()> {
    let reader = Caller::from_flags_or_env(a.provider.as_deref(), a.model.as_deref());
    let filter = a.filter.into_filter()?;
    if a.limit == 0 || a.limit > PAGE_MAX {
        bail!("--limit is from 1 to {PAGE_MAX}");
    }
    let page = Page {
        offset: a.offset,
        limit: a.limit,
    };
    let query = a.words.join(" ");
    let runtime = LocalRuntime::for_home(&ctx.home);
    if a.format == Format::Structured {
        let options = read::StreamOptions {
            placeholders: a.placeholders.unwrap_or_default().into(),
            normalize_paths: a.normalize_paths,
            require_detail_scan: a.require_detail_scan,
            ..Default::default()
        };
        let results = read::search_structured(
            &ctx.home, &runtime, &reader, &query, &filter, page, &options,
        )?;
        println!("{}", serde_json::to_string(&results)?);
        return Ok(());
    }
    if a.placeholders.is_some() || a.normalize_paths || a.require_detail_scan {
        bail!(
            "--placeholders, --normalize-paths and --require-detail-scan require --format structured"
        );
    }
    match read::search(&ctx.home, &runtime, &reader, &query, &filter, page)? {
        Searched::Text(text) => out(ctx.json, &serde_json::json!({ "text": text }), || {
            print!("{text}")
        }),
        Searched::Refused(why) => bail!("refused: {why}"),
        // Only the owner and DISTILL itself get hits, and neither searches from here.
        Searched::Hits(_) => bail!("this reader is not served on the command line"),
    }
}
