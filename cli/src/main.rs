//! Entry point of `gf.exe`. The client itself lives in the `gf_cli` library.

fn main() -> std::process::ExitCode {
    gf_cli::run()
}
