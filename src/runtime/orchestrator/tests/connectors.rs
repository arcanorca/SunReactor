//! Identical monitors and an entry without a connector: which one it follows.

use super::*;
use crate::discovery::DdcMonitorDiscovery;

const DP1: &str = "card1-DP-1";
const DP2: &str = "card1-DP-2";

/// The kernel's connectors, the daemon and its config file.
struct Desk {
    temp: TempDir,
    drm: TempDir,
    runtime: DaemonRuntime,
}

fn edid() -> Vec<u8> {
    let mut bytes = vec![0_u8; 128];
    bytes[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
    bytes[57] = 0xfc;
    bytes[59..72].copy_from_slice(b"Twin\n        ");
    bytes
}

fn seen(connector: &str, viable: bool) -> DdcMonitorDiscovery {
    DdcMonitorDiscovery {
        occurrence_id: connector.into(),
        stable_id: format!("ddc:{connector}"),
        identity_status: crate::discovery::PhysicalIdentityStatus::default(),
        manufacturer: None,
        model: Some("Twin".into()),
        serial: None,
        display_number: 1,
        bus_number: Some(u32::from(connector == DP2) + 7),
        connector: Some(connector.into()),
        brightness_vcp_supported: Some(viable),
        backend_viable: viable,
        problem: None,
        note: None,
    }
}

impl Desk {
    fn new() -> Self {
        let temp = TempDir::new();
        std::thread::sleep(Duration::from_millis(1));
        let drm = TempDir::new();
        crate::backends::ddc::use_drm_root_for_test(Some(drm.path()));
        let mut report = test_config_report();
        report.path = temp.path().join("config.toml");
        report.config.weather.enabled = true;
        report.config.monitors = vec![MonitorConfig {
            logical_id: "desk".into(),
            backend: BackendKind::Ddc,
            selector: MonitorSelector {
                model: Some("Twin".into()),
                ..MonitorSelector::default()
            },
            ..report.config.monitors[0].clone()
        }];
        config::save_to_path(&report.config, &report.path).expect("config");
        let runtime = DaemonRuntime::bootstrap_with_paths(
            report,
            temp.path().join("state.json"),
            temp.path().join("control.sock"),
        )
        .expect("runtime");
        Self { temp, drm, runtime }
    }

    /// What the kernel has plugged in, and what of it answers ddcutil.
    fn observe(&mut self, plugged: &[&str], answering: &[&str]) {
        for connector in [DP1, DP2] {
            let directory = self.drm.path().join(connector);
            fs::create_dir_all(&directory).expect("connector");
            let here = plugged.contains(&connector);
            let status = if here { "connected" } else { "disconnected" };
            fs::write(directory.join("status"), status).expect("status");
            fs::write(
                directory.join("edid"),
                if here { edid() } else { Vec::new() },
            )
            .expect("edid");
        }
        self.runtime.apply_published_snapshot(CapabilitySnapshot {
            ddc_present: answering.iter().map(|name| seen(name, true)).collect(),
            ..CapabilitySnapshot::default()
        });
    }

    fn follows(&self) -> Option<String> {
        live_monitors!(self.runtime)[0].selector.connector.clone()
    }

    fn topology(&self) -> String {
        self.runtime.status_response(1_800_000_000).monitors[0]
            .topology
            .clone()
            .expect("observed")
    }

    fn ask(&mut self, request: Request) {
        let at = Utc.timestamp_opt(1_800_000_000, 0).single().expect("time");
        let (response, _) =
            self.runtime
                .handle_ipc_request_with_runner(request, &FakeRunner::new(), at);
        assert!(matches!(response.response, Response::Ack { .. }));
    }

    fn file(&self) -> String {
        fs::read_to_string(self.temp.path().join("config.toml")).expect("config")
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        crate::backends::ddc::use_drm_root_for_test(None);
    }
}

#[test]
fn a_second_identical_monitor_leaves_the_entry_on_the_first_ones_connector() {
    for (first, second) in [(DP1, DP2), (DP2, DP1)] {
        let mut desk = Desk::new();
        desk.observe(&[first], &[first]);
        desk.observe(&[first, second], &[first, second]);
        assert_eq!(desk.follows().as_deref(), Some(first));
        assert_eq!(desk.topology(), "present");
    }
}

#[test]
fn two_identical_monitors_at_the_first_start_are_left_alone() {
    let mut desk = Desk::new();
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    assert_eq!(desk.follows(), None);
    assert_eq!(desk.topology(), "ambiguous_or_unsafe");
    assert_eq!(desk.runtime.unprobed_monitors(), ["desk"]);
    // One of them switched off at its button does not make the other the one.
    desk.observe(&[DP1, DP2], &[DP2]);
    assert_eq!(desk.topology(), "ambiguous_or_unsafe");
    // Nor does pulling its cable afterwards teach which one was meant.
    desk.observe(&[DP2], &[DP2]);
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    assert_eq!(desk.follows(), None);
}

#[test]
fn a_silent_look_alike_does_not_move_the_remembered_connector() {
    let mut desk = Desk::new();
    desk.observe(&[DP1], &[DP1]);
    // The second arrives and the first is switched off in the same look.
    desk.observe(&[DP1, DP2], &[DP2]);
    assert_eq!(desk.follows().as_deref(), Some(DP1));
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    assert_eq!(desk.follows().as_deref(), Some(DP1));
}

#[test]
fn an_unplugged_remembered_monitor_is_remembered_when_it_returns() {
    let mut desk = Desk::new();
    desk.observe(&[DP1], &[DP1]);
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    // Alone, the other one is the only match and is driven.
    desk.observe(&[DP2], &[DP2]);
    assert_eq!(desk.follows(), None);
    assert_eq!(desk.topology(), "present");
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    assert_eq!(desk.follows().as_deref(), Some(DP1));
}

#[test]
fn a_single_monitor_may_move_to_another_port() {
    let mut desk = Desk::new();
    desk.observe(&[DP1], &[DP1]);
    desk.observe(&[DP2], &[DP2]);
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    assert_eq!(desk.follows().as_deref(), Some(DP2));
}

#[test]
fn a_remembered_connector_never_reaches_the_config_file() {
    let mut desk = Desk::new();
    desk.observe(&[DP1], &[DP1]);
    desk.observe(&[DP1, DP2], &[DP1, DP2]);
    assert!(desk.follows().is_some());
    desk.ask(Request::SetMonitorLimits {
        monitor_id: "desk".into(),
        min_pct: 30,
        max_pct: 80,
    });
    desk.ask(Request::SetCloudDimming { percent: 20 });
    assert_eq!(desk.runtime.config.monitors[0].selector.connector, None);
    assert!(!desk.file().contains("connector"), "{}", desk.file());

    // A reload takes what the file says and chooses again from there.
    let report = config::load_from_path(&desk.temp.path().join("config.toml")).expect("load");
    let mut edited = report.clone();
    edited.config.monitors[0].selector.connector = Some(DP2.into());
    desk.runtime
        .reload_config_with(|| Ok(edited))
        .expect("reload");
    assert_eq!(desk.follows().as_deref(), Some(DP2));
    assert!(desk.runtime.adopted_monitors.is_none());
    desk.runtime
        .reload_config_with(|| Ok(report))
        .expect("reload");
    assert_eq!(desk.follows().as_deref(), Some(DP1));
}
