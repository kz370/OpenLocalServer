use ols_mcp::run_stdio;
use std::env;
use tracing_subscriber::{fmt, EnvFilter};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Log to stderr so RUST_LOG never corrupts JSON-RPC frames on stdout.
    fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    // --token <value> or OLS_MCP_TOKEN env var: bearer token that every MCP
    // client must send. Set either in the MCP host config (args / env) so the
    // token lives next to the command, not inside every tools/call.
    let args: Vec<String> = env::args().skip(1).collect();
    let mut cli_token = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--token" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--token requires a value"))?;
            cli_token = Some(val.clone());
            i += 2;
            continue;
        }
        i += 1;
    }
    let token = cli_token.or_else(|| env::var("OLS_MCP_TOKEN").ok());

    run_stdio(token).await?;
    Ok(())
}
