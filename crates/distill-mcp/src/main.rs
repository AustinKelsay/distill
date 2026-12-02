use distill_core::Home;
use distill_core::runtime::LocalRuntime;

fn main() -> anyhow::Result<()> {
    let caller = match distill_mcp::caller_from_args(std::env::args().skip(1)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("distill-mcp: {e:#}");
            std::process::exit(2);
        }
    };
    let home = Home::resolve(None)?;
    let runtime = LocalRuntime::live(home.clone());
    let server = distill_mcp::Server {
        home,
        runtime,
        caller,
    };
    let stdin = std::io::stdin();
    server.serve(stdin.lock(), std::io::stdout())
}
