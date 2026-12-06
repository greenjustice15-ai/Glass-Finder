//! Entry point of `GlassFinderService.exe`. The service itself lives in the
//! `gf_service` library.

fn main() -> std::process::ExitCode {
    gf_service::run()
}
