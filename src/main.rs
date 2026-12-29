//! Oxide browser entry point.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod adblock_engine;
mod app;
mod brand;
mod config;
mod context_menu;
mod downloads;
mod ext_popup;
mod extensions;
mod ipc;
mod layout;
#[cfg_attr(not(test), allow(dead_code))]
mod palette;
mod popup;
mod reader;
mod storage;
mod themes;
mod tabs;
mod updater;
mod url;
mod vault;
mod webview;

fn main() {
    init_tracing();
    // Non-elevated MSI lock waiter (Windows): hold the update file locked until
    // msiexec finishes, then exit.
    if let Some(code) = updater::install::maybe_run_msi_lock_waiter() {
        std::process::exit(code);
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(output) = cli_output(&args) {
        use std::io::Write;
        attach_parent_console();
        let _ = writeln!(std::io::stdout().lock(), "{output}");
        return;
    }
    let started = std::time::Instant::now();
    let private = std::env::args().skip(1).any(|a| a == "--private");
    tracing::info!(brand = brand::BRAND_NAME, version = env!("CARGO_PKG_VERSION"), "starting");
    let result = app::run(private);
    tracing::debug!(elapsed_ms = started.elapsed().as_millis() as u64, "event loop finished");
    if let Err(e) = result {
        tracing::error!(error = %e, "fatal error");
        std::process::exit(1);
    }
}

/// Local logging only (stderr). No telemetry of any kind.
fn init_tracing() {
    use tracing_subscriber::{fmt, EnvFilter};
    let filter = EnvFilter::try_from_env("OXIDE_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = fmt().with_env_filter(filter).with_target(false).try_init();
}

/// Informational command-line output. Internal updater invocations take precedence.
fn cli_output(args: &[std::ffi::OsString]) -> Option<String> {
    if args
        .first()
        .is_some_and(|a| a == updater::install::MSI_LOCK_WAITER_ARG)
    {
        return None;
    }
    for arg in args {
        match arg.to_str() {
            Some("--") => break,
            Some("--version" | "-V") => {
                return Some(format!("oxide-browser {}", env!("CARGO_PKG_VERSION")));
            }
            Some("--help" | "-h") => {
                return Some(
                    "Oxide Browser\n\nUsage: oxide-browser [OPTIONS]\n\nOptions:\n      --private    Open the browser in a private window\n  -h, --help       Print this help and exit\n  -V, --version    Print the version and exit".to_string(),
                );
            }
            _ => {}
        }
    }
    None
}

/// Release builds on Windows are GUI programs and have no console by default.
/// Attach to the calling terminal unless stdout is already redirected.
fn attach_parent_console() {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetStdHandle(std_handle: u32) -> *mut c_void;
            fn AttachConsole(process_id: u32) -> i32;
            fn SetStdHandle(std_handle: u32, handle: *mut c_void) -> i32;
        }
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        // SAFETY: these Win32 calls take no pointers owned by Rust; the returned
        // handle is owned by the process and is only restored, not closed.
        unsafe {
            let original = GetStdHandle(STD_OUTPUT_HANDLE);
            let redirected = !original.is_null() && original as isize != -1;
            AttachConsole(ATTACH_PARENT_PROCESS);
            if redirected {
                SetStdHandle(STD_OUTPUT_HANDLE, original);
            }
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    fn run(args: &[&str]) -> Option<String> {
        cli_output(
            &args
                .iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn prints_version_and_help() {
        let version = format!("oxide-browser {}", env!("CARGO_PKG_VERSION"));
        assert_eq!(run(&["--version"]), Some(version.clone()));
        assert_eq!(run(&["-V"]), Some(version));
        for flag in ["--help", "-h"] {
            let help = run(&[flag]).unwrap();
            assert!(help.contains("Usage: oxide-browser"));
            assert!(help.contains("--private"));
            assert!(help.contains("--version"));
        }
    }

    #[test]
    fn leaves_normal_and_internal_launches_unchanged() {
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["--private"]), None);
        assert_eq!(run(&["https://example.com"]), None);
        assert_eq!(run(&["--", "--help"]), None);
        let lock = updater::install::MSI_LOCK_WAITER_ARG;
        assert_eq!(run(&[lock, "update.msi", "123"]), None);
        assert_eq!(run(&[lock, "--help", "123"]), None);
    }
}
