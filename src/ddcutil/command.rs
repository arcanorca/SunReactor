use super::DdcutilCapabilities;
use crate::backends::{CommandOutput, ProcessRunner};
use std::time::Duration;

/// Which options this ddcutil takes, from its `--help`. When `--help` itself
/// does not answer (a loaded machine), a current ddcutil is assumed: without
/// `--terse`, `detect` prints another format and every monitor loses its name.
pub(crate) fn probe_capabilities<R: ProcessRunner>(runner: &R) -> DdcutilCapabilities {
    let help = runner
        .run("ddcutil", &[String::from("--help")], Duration::from_secs(5))
        .ok()
        .filter(CommandOutput::success)
        .map(|output| format!("{}\n{}", output.stdout, output.stderr));
    let takes = |option: &str| help.as_ref().is_none_or(|help| help.contains(option));

    DdcutilCapabilities {
        supports_noconfig: takes("--noconfig"),
        supports_noverify: takes("--noverify"),
        supports_terse: takes("--terse"),
        supports_brief: takes("--brief"),
    }
}

pub(crate) fn build_base_args(caps: &DdcutilCapabilities) -> Vec<String> {
    let mut args = Vec::new();
    if caps.supports_noconfig {
        args.push("--noconfig".to_string());
    }
    args
}

pub(crate) fn build_detect_args(caps: &DdcutilCapabilities) -> Vec<String> {
    let mut args = build_base_args(caps);
    if caps.supports_terse {
        args.push("--terse".to_string());
    } else if caps.supports_brief {
        args.push("--brief".to_string());
    }
    args.push("detect".to_string());
    args
}

pub(crate) fn build_capabilities_args_for_selection(
    caps: &DdcutilCapabilities,
    selection_args: &[String],
) -> Vec<String> {
    let mut args = build_base_args(caps);
    args.extend_from_slice(selection_args);
    args.push("capabilities".to_string());
    args
}

pub(crate) fn build_getvcp_args_for_selection(
    caps: &DdcutilCapabilities,
    selection_args: &[String],
    vcp: &str,
) -> Vec<String> {
    let mut args = build_base_args(caps);
    if caps.supports_terse {
        args.push(String::from("--terse"));
    } else if caps.supports_brief {
        args.push(String::from("--brief"));
    }
    args.extend_from_slice(selection_args);
    args.push(String::from("getvcp"));
    args.push(vcp.to_owned());
    args
}

pub(crate) fn adapt_args_for_capabilities(
    args: &[String],
    caps: &DdcutilCapabilities,
) -> Vec<String> {
    let mut adapted = Vec::with_capacity(args.len());
    for arg in args {
        match arg.as_str() {
            "--noconfig" if !caps.supports_noconfig => {}
            "--noverify" if !caps.supports_noverify => {}
            "--terse" if !caps.supports_terse => {
                if caps.supports_brief {
                    adapted.push(String::from("--brief"));
                }
            }
            "--brief" if !caps.supports_brief => {
                if caps.supports_terse {
                    adapted.push(String::from("--terse"));
                }
            }
            _ => adapted.push(arg.clone()),
        }
    }
    adapted
}

pub(crate) fn reports_unsupported_option(output: &CommandOutput) -> bool {
    const OPTIONS: [&str; 4] = ["--noconfig", "--noverify", "--terse", "--brief"];
    let diagnostic = format!("{}\n{}", output.stderr, output.stdout).to_ascii_lowercase();

    OPTIONS.iter().any(|option| {
        [
            format!("unknown option {option}"),
            format!("unknown option '{option}'"),
            format!("unknown option \"{option}\""),
            format!("unrecognized option {option}"),
            format!("unrecognized option '{option}'"),
            format!("unrecognized option \"{option}\""),
        ]
        .iter()
        .any(|message| diagnostic.contains(message))
    })
}
