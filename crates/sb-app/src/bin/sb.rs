//! `sb`: Service Builder without a window, for agents, scripts and CI. See [`sb_app::cli`]; `sb help` lists the
//! commands.

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    sb_app::cli::run(&args)
}
