//! The MCP server as a program of its own. The app offers the same one as
//! `kazorbit mcp`.

fn main() {
    if let Err(error) = kazorbit_core::mcp::run(std::env::args().skip(1)) {
        eprintln!("kazorbit-mcp: {error}");
        std::process::exit(2);
    }
}
