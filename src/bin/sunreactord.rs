#![allow(clippy::unnecessary_wraps)]

use std::env;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Context;
use sunreactor::runtime::{daemon_subscriber, DaemonRuntime, LogLevelHandle};
use sunreactor::{daemon_help, version};

fn main() -> anyhow::Result<()> {
    if let Err(error) = try_main() {
        #[cfg(target_os = "windows")]
        log_startup_error(&error);
        eprintln!("sunreactord error:");
        for cause in error.chain() {
            eprintln!("  caused by: {cause}");
        }
        process::exit(1);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn daemon_log_writer() -> Option<sunreactor::runtime::logging::RotatingLogWriter> {
    let dir = sunreactor::paths::config_dir().ok()?;
    sunreactor::runtime::logging::RotatingLogWriter::open(
        dir.join(sunreactor::runtime::logging::DAEMON_LOG_FILE_NAME),
        sunreactor::runtime::logging::DAEMON_LOG_MAX_BYTES,
    )
    .ok()
}

#[cfg(target_os = "windows")]
fn log_startup_error(error: &anyhow::Error) {
    if let Some(writer) = daemon_log_writer() {
        let mut msg = format!("sunreactord error: {error}");
        for cause in error.chain().skip(1) {
            msg.push_str(&format!("; caused by: {cause}"));
        }
        writer.write_line(&msg);
    }
}

fn try_main() -> anyhow::Result<()> {
    let command = parse_args(&env::args().skip(1).collect::<Vec<_>>())?;

    match command {
        DaemonCommand::Help => {
            sunreactor::exit_quietly_on_closed_pipe();
            print!("{}", daemon_help());
            Ok(())
        }
        DaemonCommand::Version => {
            sunreactor::exit_quietly_on_closed_pipe();
            println!("sunreactord {}", version());
            Ok(())
        }
        DaemonCommand::Run { once } => {
            let log_level = initialize_tracing()?;
            let shutdown_flag = Arc::new(AtomicBool::new(false));
            install_shutdown_handlers(Arc::clone(&shutdown_flag))?;
            sunreactor::cancel_commands_on(Arc::clone(&shutdown_flag));
            #[cfg(target_os = "linux")]
            sunreactor::backends::desktop::start();
            let mut runtime = if once {
                DaemonRuntime::bootstrap_once()?
            } else {
                DaemonRuntime::bootstrap()?
            };
            runtime.follow_log_level(log_level);

            if once {
                println!(
                    "level=info event=startup mode=once startup=\"{}\"",
                    runtime
                        .startup_message()
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                );
                runtime.refresh_capabilities();
                let report = runtime.run_once()?;
                #[cfg(target_os = "linux")]
                runtime.follow_desktop();
                println!(
                    "level=info event=tick mode=once tick_duration_ms={} monitors_evaluated={} writes_attempted={} writes_skipped={} failures={}",
                    report.tick_duration.as_millis(),
                    report.monitors_evaluated,
                    report.apply_summary.attempted,
                    report.apply_summary.skipped,
                    report.apply_summary.failed,
                );
                println!("level=info event=shutdown mode=once reason=completed");
                Ok(())
            } else {
                runtime.run_loop(|| shutdown_flag.load(Ordering::Relaxed))?;
                Ok(())
            }
        }
    }
}

fn initialize_tracing() -> anyhow::Result<LogLevelHandle> {
    #[cfg(target_os = "windows")]
    if let Some(writer) = daemon_log_writer() {
        let (subscriber, log_level) = daemon_subscriber(writer);
        tracing::subscriber::set_global_default(subscriber)
            .context("failed to initialize daemon tracing")?;
        return Ok(log_level);
    }
    let (subscriber, log_level) = daemon_subscriber(std::io::stderr);
    tracing::subscriber::set_global_default(subscriber)
        .context("failed to initialize daemon tracing")?;
    Ok(log_level)
}

enum DaemonCommand {
    Help,
    Version,
    Run { once: bool },
}

fn parse_args(args: &[String]) -> anyhow::Result<DaemonCommand> {
    let mut once = false;

    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(DaemonCommand::Help),
            "-V" | "--version" => return Ok(DaemonCommand::Version),
            "--once" => once = true,
            _ => anyhow::bail!("unknown option: {arg}"),
        }
    }

    Ok(DaemonCommand::Run { once })
}

fn install_shutdown_handlers(shutdown_flag: Arc<AtomicBool>) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use signal_hook::consts::{SIGINT, SIGTERM};
        for signal in [SIGINT, SIGTERM] {
            signal_hook::flag::register(signal, Arc::clone(&shutdown_flag))?;
            // After the flag, so the loop it wakes sees it set.
            sunreactor::runtime::waker::wake_loop_on_signal(signal)?;
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        sunreactor::platform::windows::register_console_shutdown_handler(shutdown_flag)
            .map_err(anyhow::Error::msg)?;
        Ok(())
    }
}
