//! Internal laptop panel brightness via Windows WMI (`WmiMonitorBrightness`
//! and `WmiMonitorBrightnessMethods::WmiSetBrightness`).
//!
//! Uses direct COM vtable calls against `ROOT\WMI` so no subprocess (such as
//! `powershell.exe`) is spawned and the daemon stays well inside its memory
//! budget. All policy and matching logic goes through [`PanelBrightnessApi`] so
//! it is unit-tested with fakes on both Linux and Windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Duration;

/// Default lower brightness limit (%) for a Windows internal panel.
pub const DEFAULT_PANEL_MIN_PCT: u8 = 15;
/// Default upper brightness limit (%) for a Windows internal panel.
pub const DEFAULT_PANEL_MAX_PCT: u8 = 80;
/// Finite timeout for `IEnumWbemClassObject::Next` so a hung WMI provider
/// cannot block forever.
pub const WMI_NEXT_TIMEOUT_MS: i32 = 2_000;
/// Overall deadline for a WMI panel call (`list_panels` / `set_panel_brightness`),
/// covering `IWbemServices::ExecMethod` which has no native timeout parameter.
pub const WMI_CALL_TIMEOUT: Duration = Duration::from_secs(3);
/// `WBEM_S_TIMEDOUT` (positive `HRESULT`, so `< 0` alone does not catch it).
const WBEM_TIMEDOUT_HR: i32 = 0x0004_0004;

/// Classifies one `IEnumWbemClassObject::Next` return value.
/// Returns `Ok(true)` to read the object, `Ok(false)` at end of enumeration,
/// or `Err` on timeout or failure.
pub fn classify_next_result(
    hresult: i32,
    returned: u32,
    obj_is_null: bool,
) -> Result<bool, WmiPanelError> {
    if hresult == WBEM_TIMEDOUT_HR || hresult < 0 {
        return Err(WmiPanelError::ComError {
            step: "IEnumWbemClassObject::Next",
            hresult,
        });
    }
    Ok(returned > 0 && !obj_is_null)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelBrightnessState {
    pub instance_name: String,
    pub active: bool,
    pub current_level: u8,
    /// Discrete brightness levels reported by firmware; empty means continuous `0..=100`.
    pub supported_levels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmiPanelApplyResult {
    pub instance_name: String,
    pub previous_level: u8,
    pub desired_level: u8,
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WmiPanelError {
    #[error("WMI internal panel brightness is unavailable: {0}")]
    Unavailable(String),
    #[error("no active internal panel reported by WmiMonitorBrightness")]
    NoActivePanel,
    #[error("multiple active internal panels ({count}) reported without a unique selector")]
    AmbiguousPanels { count: usize },
    #[error("internal panel instance `{0}` not found in WmiMonitorBrightness")]
    InstanceNotFound(String),
    #[error("WMI COM call `{step}` failed (HRESULT 0x{hresult:08X})")]
    ComError { step: &'static str, hresult: i32 },
    #[error("WMI call `{step}` timed out after {} ms", after.as_millis())]
    TimedOut { step: &'static str, after: Duration },
    #[error("WMI returned unexpected panel data: {0}")]
    InvalidData(&'static str),
}

/// Runs WMI calls on a worker thread with a deadline and at most one call in
/// flight so a hung WMI service cannot stall the daemon loop or pile up threads.
#[derive(Debug, Default)]
pub struct WmiDeadlineRunner {
    in_flight: Arc<AtomicBool>,
}

impl WmiDeadlineRunner {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn run<T: Send + 'static>(
        &self,
        step: &'static str,
        timeout: Duration,
        call: impl FnOnce() -> Result<T, WmiPanelError> + Send + 'static,
    ) -> Result<T, WmiPanelError> {
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(WmiPanelError::TimedOut {
                step,
                after: timeout,
            });
        }

        let in_flight = Arc::clone(&self.in_flight);
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name(String::from("sunreactor-wmi"))
            .spawn(move || {
                struct ResetOnDrop(Arc<AtomicBool>);
                impl Drop for ResetOnDrop {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let reset = ResetOnDrop(in_flight);
                let result = call();
                // Before the answer: the caller may ask again at once.
                drop(reset);
                let _ = tx.send(result);
            });
        if let Err(err) = spawned {
            self.in_flight.store(false, Ordering::Release);
            return Err(WmiPanelError::Unavailable(format!(
                "failed to spawn WMI worker thread: {err}"
            )));
        }

        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(WmiPanelError::TimedOut {
                step,
                after: timeout,
            }),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(WmiPanelError::Unavailable(format!(
                "WMI worker thread exited during {step}"
            ))),
        }
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn default_wmi_deadline_runner() -> &'static WmiDeadlineRunner {
    static RUNNER: OnceLock<WmiDeadlineRunner> = OnceLock::new();
    RUNNER.get_or_init(WmiDeadlineRunner::new)
}

pub trait PanelBrightnessApi: Send + Sync {
    fn list_panels(&self) -> Result<Vec<PanelBrightnessState>, WmiPanelError>;
    fn set_panel_brightness(&self, instance_name: &str, level: u8) -> Result<(), WmiPanelError>;
}

/// Converts a requested percent (`0..=100`) to a safe WMI brightness level.
///
/// Mirrors the Linux backlight rule: `0%` never turns the panel off. Continuous
/// panels map `0` to `1`; discrete firmware level tables pick the closest
/// positive entry (falling back to `1` if every reported level is `0`).
#[must_use]
pub fn safe_panel_level(requested_percent: u8, supported_levels: &[u8]) -> u8 {
    let target = requested_percent.clamp(1, 100);
    if supported_levels.is_empty() {
        return target;
    }
    supported_levels
        .iter()
        .copied()
        .filter(|&level| level > 0)
        .min_by_key(|&level| (level.abs_diff(target), level))
        .unwrap_or(1)
}

/// Selects one active panel from a WMI snapshot.
///
/// A GDI device name (`\\.\DISPLAY1`) or `None` is transient and only matches
/// when exactly one active panel exists. Any other selector must match the
/// panel's `InstanceName` exactly (case-insensitively).
pub fn select_panel<'a>(
    panels: &'a [PanelBrightnessState],
    selector: Option<&str>,
) -> Result<&'a PanelBrightnessState, WmiPanelError> {
    let active: Vec<&PanelBrightnessState> = panels.iter().filter(|p| p.active).collect();
    if active.is_empty() {
        return Err(WmiPanelError::NoActivePanel);
    }

    let wanted = selector
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with(r"\\.\DISPLAY"));
    match wanted {
        Some(instance) => active
            .into_iter()
            .find(|p| p.instance_name.eq_ignore_ascii_case(instance))
            .ok_or_else(|| WmiPanelError::InstanceNotFound(instance.to_owned())),
        None if active.len() == 1 => Ok(active[0]),
        None => Err(WmiPanelError::AmbiguousPanels {
            count: active.len(),
        }),
    }
}

/// Formats the WMI object path for `WmiMonitorBrightnessMethods`.
#[must_use]
pub fn wmi_methods_object_path(instance_name: &str) -> String {
    let escaped = instance_name.replace('\\', "\\\\").replace('"', "\\\"");
    format!(r#"WmiMonitorBrightnessMethods.InstanceName="{escaped}""#)
}

pub fn read_panel_brightness_with_api<A: PanelBrightnessApi>(
    api: &A,
    selector: Option<&str>,
) -> Result<u8, WmiPanelError> {
    let panels = api.list_panels()?;
    let panel = select_panel(&panels, selector)?;
    Ok(panel.current_level.min(100))
}

pub fn apply_panel_brightness_with_api<A: PanelBrightnessApi>(
    api: &A,
    selector: Option<&str>,
    desired_percent: u8,
) -> Result<WmiPanelApplyResult, WmiPanelError> {
    let panels = api.list_panels()?;
    let panel = select_panel(&panels, selector)?;
    let desired_level = safe_panel_level(desired_percent, &panel.supported_levels);
    if panel.current_level == desired_level {
        return Ok(WmiPanelApplyResult {
            instance_name: panel.instance_name.clone(),
            previous_level: panel.current_level,
            desired_level,
            applied: false,
        });
    }
    api.set_panel_brightness(&panel.instance_name, desired_level)?;
    Ok(WmiPanelApplyResult {
        instance_name: panel.instance_name.clone(),
        previous_level: panel.current_level,
        desired_level,
        applied: true,
    })
}

#[cfg(target_os = "windows")]
pub use win32::Win32WmiPanelApi;

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use windows_sys::core::{BSTR, GUID, HRESULT, PCWSTR};
    use windows_sys::Win32::Foundation::{
        SysAllocString, SysFreeString, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
    };
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
        SAFEARRAY,
    };
    use windows_sys::Win32::System::Ole::{
        SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
    };
    use windows_sys::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
    use windows_sys::Win32::System::Variant::{
        VariantClear, VariantInit, VARIANT, VT_ARRAY, VT_BOOL, VT_BSTR, VT_I4, VT_UI1, VT_UI4,
    };
    use windows_sys::Win32::System::Wmi::{
        WBEM_FLAG_CONNECT_USE_MAX_WAIT, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    };

    use super::{
        classify_next_result, wmi_methods_object_path, PanelBrightnessApi, PanelBrightnessState,
        WmiPanelError, WMI_NEXT_TIMEOUT_MS,
    };

    // GUIDs verified against Windows SDK / windows-0.62.2 metadata.
    const CLSID_WBEM_LOCATOR: GUID = GUID::from_u128(0x4590_f811_1d3a_11d0_891f_00aa_004b_2e24);
    const IID_IWEM_LOCATOR: GUID = GUID::from_u128(0xdc12_a687_737f_11cf_884d_00aa_004b_2e24);

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    struct IWbemLocatorVtbl {
        base: IUnknownVtbl,
        connect_server: unsafe extern "system" fn(
            *mut c_void,
            BSTR,
            BSTR,
            BSTR,
            BSTR,
            i32,
            BSTR,
            *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
    }

    #[repr(C)]
    struct IWbemServicesVtbl {
        base: IUnknownVtbl,
        open_namespace: usize,
        cancel_async_call: usize,
        query_object_sink: usize,
        get_object: unsafe extern "system" fn(
            *mut c_void,
            BSTR,
            i32,
            *mut c_void,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
        get_object_async: usize,
        put_class: usize,
        put_class_async: usize,
        delete_class: usize,
        delete_class_async: usize,
        create_class_enum: usize,
        create_class_enum_async: usize,
        put_instance: usize,
        put_instance_async: usize,
        delete_instance: usize,
        delete_instance_async: usize,
        create_instance_enum: usize,
        create_instance_enum_async: usize,
        exec_query: unsafe extern "system" fn(
            *mut c_void,
            BSTR,
            BSTR,
            i32,
            *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
        exec_query_async: usize,
        exec_notification_query: usize,
        exec_notification_query_async: usize,
        exec_method: unsafe extern "system" fn(
            *mut c_void,
            BSTR,
            BSTR,
            i32,
            *mut c_void,
            *mut c_void,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
        exec_method_async: usize,
    }

    #[repr(C)]
    struct IEnumWbemClassObjectVtbl {
        base: IUnknownVtbl,
        reset: usize,
        next:
            unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void, *mut u32) -> HRESULT,
        next_async: usize,
        clone: usize,
        skip: usize,
    }

    #[repr(C)]
    struct IWbemClassObjectVtbl {
        base: IUnknownVtbl,
        get_qualifier_set: usize,
        get: unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            i32,
            *mut VARIANT,
            *mut i32,
            *mut i32,
        ) -> HRESULT,
        put: unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *const VARIANT, i32) -> HRESULT,
        delete: usize,
        get_names: usize,
        begin_enumeration: usize,
        next: usize,
        end_enumeration: usize,
        get_property_qualifier_set: usize,
        clone: usize,
        get_object_text: usize,
        spawn_derived_class: usize,
        spawn_instance: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> HRESULT,
        compare_to: usize,
        get_property_origin: usize,
        inherits_from: usize,
        get_method: unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            i32,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn init() -> Result<Self, WmiPanelError> {
            // SAFETY: initializes COM on the calling thread; handles already
            // initialized STA/MTA apartments gracefully.
            let hr = unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(WmiPanelError::ComError {
                    step: "CoInitializeEx",
                    hresult: hr,
                })
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: matches our successful CoInitializeEx call.
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct ComPtr(*mut c_void);

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is a valid COM interface pointer whose first
                // vtable entry inherits IUnknown.
                unsafe {
                    let vtbl = *(self.0 as *const *const IUnknownVtbl);
                    ((*vtbl).release)(self.0);
                }
            }
        }
    }

    struct Bstr(BSTR);

    impl Bstr {
        fn new(s: &str) -> Result<Self, WmiPanelError> {
            let wide = to_wide_null(s);
            // SAFETY: `wide` is NUL-terminated UTF-16.
            let ptr = unsafe { SysAllocString(wide.as_ptr()) };
            if ptr.is_null() {
                return Err(WmiPanelError::Unavailable(String::from(
                    "SysAllocString failed",
                )));
            }
            Ok(Self(ptr))
        }
    }

    impl Drop for Bstr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `SysAllocString`.
                unsafe {
                    SysFreeString(self.0);
                }
            }
        }
    }

    struct Variant(VARIANT);

    impl Variant {
        fn empty() -> Self {
            let mut v = VARIANT::default();
            // SAFETY: initializes VARIANT tag to VT_EMPTY.
            unsafe {
                VariantInit(&raw mut v);
            }
            Self(v)
        }
    }

    impl Drop for Variant {
        fn drop(&mut self) {
            // SAFETY: initialized by `VariantInit` or WMI `Get`.
            unsafe {
                let _ = VariantClear(&raw mut self.0);
            }
        }
    }

    fn connect_wmi() -> Result<(ComGuard, ComPtr), WmiPanelError> {
        let com = ComGuard::init()?;
        let mut locator_raw: *mut c_void = null_mut();
        // SAFETY: valid CLSID/IID pointers and stack out-pointer.
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_WBEM_LOCATOR,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IWEM_LOCATOR,
                &raw mut locator_raw,
            )
        };
        if hr < 0 || locator_raw.is_null() {
            return Err(WmiPanelError::ComError {
                step: "CoCreateInstance(WbemLocator)",
                hresult: hr,
            });
        }
        let locator = ComPtr(locator_raw);

        let namespace = Bstr::new(r"ROOT\WMI")?;
        let mut services_raw: *mut c_void = null_mut();
        // SAFETY: `locator.0` is a live `IWbemLocator`. `WBEM_FLAG_CONNECT_USE_MAX_WAIT`
        // prevents `ConnectServer` from hanging indefinitely when WMI is unresponsive.
        let hr = unsafe {
            let vtbl = *(locator.0 as *const *const IWbemLocatorVtbl);
            ((*vtbl).connect_server)(
                locator.0,
                namespace.0,
                null_mut(),
                null_mut(),
                null_mut(),
                WBEM_FLAG_CONNECT_USE_MAX_WAIT,
                null_mut(),
                null_mut(),
                &raw mut services_raw,
            )
        };
        if hr < 0 || services_raw.is_null() {
            return Err(WmiPanelError::ComError {
                step: "IWbemLocator::ConnectServer(ROOT\\WMI)",
                hresult: hr,
            });
        }
        let services = ComPtr(services_raw);

        // SAFETY: configures DCOM impersonation on the WMI proxy.
        let hr = unsafe {
            CoSetProxyBlanket(
                services.0,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                null(),
                EOAC_NONE as u32,
            )
        };
        if hr < 0 {
            return Err(WmiPanelError::ComError {
                step: "CoSetProxyBlanket",
                hresult: hr,
            });
        }
        Ok((com, services))
    }

    fn get_property(obj: *mut c_void, name: &str) -> Result<Variant, WmiPanelError> {
        let wide = to_wide_null(name);
        let mut val = Variant::empty();
        // SAFETY: `obj` is a live `IWbemClassObject`; `wide` is NUL-terminated.
        let hr = unsafe {
            let vtbl = *(obj as *const *const IWbemClassObjectVtbl);
            ((*vtbl).get)(
                obj,
                wide.as_ptr(),
                0,
                &raw mut val.0,
                null_mut(),
                null_mut(),
            )
        };
        if hr < 0 {
            return Err(WmiPanelError::ComError {
                step: "IWbemClassObject::Get",
                hresult: hr,
            });
        }
        Ok(val)
    }

    fn read_u8_safearray(psa: *const SAFEARRAY) -> Vec<u8> {
        if psa.is_null() {
            return Vec::new();
        }
        let mut lbound: i32 = 0;
        let mut ubound: i32 = -1;
        // SAFETY: `psa` is a non-null SAFEARRAY pointer owned by the live VARIANT.
        unsafe {
            if SafeArrayGetLBound(psa, 1, &raw mut lbound) < 0
                || SafeArrayGetUBound(psa, 1, &raw mut ubound) < 0
                || ubound < lbound
            {
                return Vec::new();
            }
            let count = (ubound - lbound).saturating_add(1).min(256) as usize;
            let mut out = Vec::with_capacity(count);
            for offset in 0..count {
                let idx = lbound + offset as i32;
                let mut elem: u8 = 0;
                if SafeArrayGetElement(psa, &raw const idx, (&raw mut elem).cast()) >= 0 {
                    out.push(elem);
                }
            }
            out
        }
    }

    fn parse_panel(obj: *mut c_void) -> Result<PanelBrightnessState, WmiPanelError> {
        let active_var = get_property(obj, "Active")?;
        let current_var = get_property(obj, "CurrentBrightness")?;
        let instance_var = get_property(obj, "InstanceName")?;
        let level_var = get_property(obj, "Level").ok();

        // SAFETY: union reads are guarded by exact `vt` checks.
        let (active, current_level, instance_name, supported_levels) = unsafe {
            let a = &active_var.0.Anonymous.Anonymous;
            let active = a.vt == VT_BOOL && a.Anonymous.boolVal != 0;

            let c = &current_var.0.Anonymous.Anonymous;
            let current_level = match c.vt {
                VT_UI1 => c.Anonymous.bVal,
                VT_I4 => c.Anonymous.lVal.clamp(0, 100) as u8,
                VT_UI4 => c.Anonymous.ulVal.min(100) as u8,
                _ => return Err(WmiPanelError::InvalidData("CurrentBrightness type")),
            };

            let i = &instance_var.0.Anonymous.Anonymous;
            let instance_name = if i.vt == VT_BSTR && !i.Anonymous.bstrVal.is_null() {
                let mut len = 0usize;
                while *i.Anonymous.bstrVal.add(len) != 0 {
                    len += 1;
                }
                String::from_utf16_lossy(std::slice::from_raw_parts(i.Anonymous.bstrVal, len))
            } else {
                return Err(WmiPanelError::InvalidData("InstanceName missing"));
            };

            let supported_levels = level_var
                .as_ref()
                .map(|v| {
                    let lv = &v.0.Anonymous.Anonymous;
                    if lv.vt == (VT_ARRAY | VT_UI1) {
                        read_u8_safearray(lv.Anonymous.parray)
                    } else {
                        Vec::new()
                    }
                })
                .unwrap_or_default();

            (active, current_level, instance_name, supported_levels)
        };

        Ok(PanelBrightnessState {
            instance_name,
            active,
            current_level,
            supported_levels,
        })
    }

    #[derive(Debug, Clone, Copy, Default)]
    pub struct Win32WmiPanelApi;

    impl PanelBrightnessApi for Win32WmiPanelApi {
        fn list_panels(&self) -> Result<Vec<PanelBrightnessState>, WmiPanelError> {
            super::default_wmi_deadline_runner().run(
                "list_panels",
                super::WMI_CALL_TIMEOUT,
                list_panels_sync,
            )
        }

        fn set_panel_brightness(
            &self,
            instance_name: &str,
            level: u8,
        ) -> Result<(), WmiPanelError> {
            let owned_instance = instance_name.to_owned();
            super::default_wmi_deadline_runner().run(
                "WmiSetBrightness",
                super::WMI_CALL_TIMEOUT,
                move || set_panel_brightness_sync(&owned_instance, level),
            )
        }
    }

    fn list_panels_sync() -> Result<Vec<PanelBrightnessState>, WmiPanelError> {
        let (_com, services) = connect_wmi()?;
        let wql = Bstr::new("WQL")?;
        let query = Bstr::new(
            "SELECT Active, CurrentBrightness, InstanceName, Level FROM WmiMonitorBrightness",
        )?;
        let mut enumerator_raw: *mut c_void = null_mut();
        // SAFETY: `services.0` is a live `IWbemServices`.
        let hr = unsafe {
            let vtbl = *(services.0 as *const *const IWbemServicesVtbl);
            ((*vtbl).exec_query)(
                services.0,
                wql.0,
                query.0,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                null_mut(),
                &raw mut enumerator_raw,
            )
        };
        if hr < 0 || enumerator_raw.is_null() {
            return Err(WmiPanelError::ComError {
                step: "IWbemServices::ExecQuery(WmiMonitorBrightness)",
                hresult: hr,
            });
        }
        let enumerator = ComPtr(enumerator_raw);
        let mut panels = Vec::new();
        loop {
            let mut obj_raw: *mut c_void = null_mut();
            let mut returned: u32 = 0;
            // SAFETY: `enumerator.0` is a live `IEnumWbemClassObject`.
            let hr = unsafe {
                let vtbl = *(enumerator.0 as *const *const IEnumWbemClassObjectVtbl);
                ((*vtbl).next)(
                    enumerator.0,
                    WMI_NEXT_TIMEOUT_MS,
                    1,
                    &raw mut obj_raw,
                    &raw mut returned,
                )
            };
            if !classify_next_result(hr, returned, obj_raw.is_null())? {
                break;
            }
            let obj = ComPtr(obj_raw);
            if let Ok(state) = parse_panel(obj.0) {
                panels.push(state);
            }
        }
        Ok(panels)
    }

    fn set_panel_brightness_sync(instance_name: &str, level: u8) -> Result<(), WmiPanelError> {
        let (_com, services) = connect_wmi()?;
        let in_params = build_set_brightness_params(services.0, level)?;
        let obj_path = Bstr::new(&wmi_methods_object_path(instance_name))?;
        let method_name = Bstr::new("WmiSetBrightness")?;
        // SAFETY: `services.0` and `in_params.0` are live COM objects.
        let hr = unsafe {
            let vtbl = *(services.0 as *const *const IWbemServicesVtbl);
            ((*vtbl).exec_method)(
                services.0,
                obj_path.0,
                method_name.0,
                0,
                null_mut(),
                in_params.0,
                null_mut(),
                null_mut(),
            )
        };
        if hr < 0 {
            return Err(WmiPanelError::ComError {
                step: "IWbemServices::ExecMethod(WmiSetBrightness)",
                hresult: hr,
            });
        }
        Ok(())
    }

    fn build_set_brightness_params(
        services: *mut c_void,
        level: u8,
    ) -> Result<ComPtr, WmiPanelError> {
        let class_name = Bstr::new("WmiMonitorBrightnessMethods")?;
        let mut class_raw: *mut c_void = null_mut();
        // SAFETY: `services` is a live `IWbemServices`.
        let hr = unsafe {
            let vtbl = *(services as *const *const IWbemServicesVtbl);
            ((*vtbl).get_object)(
                services,
                class_name.0,
                0,
                null_mut(),
                &raw mut class_raw,
                null_mut(),
            )
        };
        if hr < 0 || class_raw.is_null() {
            return Err(WmiPanelError::ComError {
                step: "IWbemServices::GetObject(WmiMonitorBrightnessMethods)",
                hresult: hr,
            });
        }
        let class_obj = ComPtr(class_raw);

        let method_wide = to_wide_null("WmiSetBrightness");
        let mut in_def_raw: *mut c_void = null_mut();
        // SAFETY: `class_obj.0` is a live `IWbemClassObject`.
        let hr = unsafe {
            let vtbl = *(class_obj.0 as *const *const IWbemClassObjectVtbl);
            ((*vtbl).get_method)(
                class_obj.0,
                method_wide.as_ptr(),
                0,
                &raw mut in_def_raw,
                null_mut(),
            )
        };
        if hr < 0 || in_def_raw.is_null() {
            return Err(WmiPanelError::ComError {
                step: "IWbemClassObject::GetMethod(WmiSetBrightness)",
                hresult: hr,
            });
        }
        let in_def = ComPtr(in_def_raw);

        let mut in_params_raw: *mut c_void = null_mut();
        // SAFETY: `in_def.0` is a live `IWbemClassObject`.
        let hr = unsafe {
            let vtbl = *(in_def.0 as *const *const IWbemClassObjectVtbl);
            ((*vtbl).spawn_instance)(in_def.0, 0, &raw mut in_params_raw)
        };
        if hr < 0 || in_params_raw.is_null() {
            return Err(WmiPanelError::ComError {
                step: "IWbemClassObject::SpawnInstance",
                hresult: hr,
            });
        }
        let in_params = ComPtr(in_params_raw);

        let mut timeout_var = Variant::empty();
        let mut brightness_var = Variant::empty();
        // SAFETY: sets primitive integer VARIANT fields.
        unsafe {
            let tv = &mut timeout_var.0.Anonymous.Anonymous;
            tv.vt = VT_UI4;
            tv.Anonymous.ulVal = 1;
            let bv = &mut brightness_var.0.Anonymous.Anonymous;
            bv.vt = VT_UI1;
            bv.Anonymous.bVal = level.clamp(1, 100);
        }

        let timeout_name = to_wide_null("Timeout");
        let brightness_name = to_wide_null("Brightness");
        // SAFETY: `in_params.0` is a live `IWbemClassObject`.
        let hr = unsafe {
            let vtbl = *(in_params.0 as *const *const IWbemClassObjectVtbl);
            let hr1 = ((*vtbl).put)(
                in_params.0,
                timeout_name.as_ptr(),
                0,
                &raw const timeout_var.0,
                0,
            );
            if hr1 < 0 {
                hr1
            } else {
                ((*vtbl).put)(
                    in_params.0,
                    brightness_name.as_ptr(),
                    0,
                    &raw const brightness_var.0,
                    0,
                )
            }
        };
        if hr < 0 {
            return Err(WmiPanelError::ComError {
                step: "IWbemClassObject::Put(WmiSetBrightness args)",
                hresult: hr,
            });
        }
        Ok(in_params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeWmiApi {
        panels: Mutex<Vec<PanelBrightnessState>>,
        writes: Mutex<Vec<(String, u8)>>,
    }

    impl FakeWmiApi {
        fn new(panels: Vec<PanelBrightnessState>) -> Self {
            Self {
                panels: Mutex::new(panels),
                writes: Mutex::new(Vec::new()),
            }
        }
    }

    impl PanelBrightnessApi for FakeWmiApi {
        fn list_panels(&self) -> Result<Vec<PanelBrightnessState>, WmiPanelError> {
            Ok(self.panels.lock().unwrap().clone())
        }

        fn set_panel_brightness(
            &self,
            instance_name: &str,
            level: u8,
        ) -> Result<(), WmiPanelError> {
            self.writes
                .lock()
                .unwrap()
                .push((instance_name.to_owned(), level));
            if let Some(p) = self
                .panels
                .lock()
                .unwrap()
                .iter_mut()
                .find(|p| p.instance_name == instance_name)
            {
                p.current_level = level;
            }
            Ok(())
        }
    }

    #[test]
    fn zero_percent_never_turns_panel_off() {
        assert_eq!(safe_panel_level(0, &[]), 1);
        assert_eq!(safe_panel_level(15, &[]), 15);
        assert_eq!(safe_panel_level(80, &[]), 80);
        assert_eq!(safe_panel_level(100, &[]), 100);
        assert_eq!(safe_panel_level(0, &[0, 10, 25, 50, 75, 100]), 10);
        assert_eq!(safe_panel_level(22, &[0, 10, 25, 50, 75, 100]), 25);
        assert_eq!(safe_panel_level(0, &[0]), 1);
    }

    #[test]
    fn select_panel_handles_single_ambiguous_and_explicit_instances() {
        let p1 = PanelBrightnessState {
            instance_name: String::from(r"DISPLAY\LGD05E5\4&1234&0&UID265988_0"),
            active: true,
            current_level: 50,
            supported_levels: Vec::new(),
        };
        let p2 = PanelBrightnessState {
            instance_name: String::from(r"DISPLAY\AUO1234\4&5678&0&UID265989_0"),
            active: true,
            current_level: 40,
            supported_levels: Vec::new(),
        };
        let inactive = PanelBrightnessState {
            instance_name: String::from(r"DISPLAY\OLD\0"),
            active: false,
            current_level: 30,
            supported_levels: Vec::new(),
        };

        assert!(matches!(
            select_panel(std::slice::from_ref(&inactive), None),
            Err(WmiPanelError::NoActivePanel)
        ));
        assert_eq!(
            select_panel(&[p1.clone(), inactive], Some(r"\\.\DISPLAY1")).unwrap(),
            &p1
        );
        assert!(matches!(
            select_panel(&[p1.clone(), p2.clone()], None),
            Err(WmiPanelError::AmbiguousPanels { count: 2 })
        ));
        assert_eq!(
            select_panel(&[p1, p2.clone()], Some(&p2.instance_name)).unwrap(),
            &p2
        );
    }

    #[test]
    fn apply_suppresses_redundant_write_and_updates_when_different() {
        let api = FakeWmiApi::new(vec![PanelBrightnessState {
            instance_name: String::from(r"DISPLAY\PANEL\0"),
            active: true,
            current_level: 40,
            supported_levels: Vec::new(),
        }]);
        let same = apply_panel_brightness_with_api(&api, None, 40).expect("same");
        assert!(!same.applied);
        assert!(api.writes.lock().unwrap().is_empty());

        let changed = apply_panel_brightness_with_api(&api, None, 65).expect("changed");
        assert!(changed.applied);
        assert_eq!(changed.previous_level, 40);
        assert_eq!(changed.desired_level, 65);
        assert_eq!(
            *api.writes.lock().unwrap(),
            vec![(String::from(r"DISPLAY\PANEL\0"), 65)]
        );
        assert_eq!(read_panel_brightness_with_api(&api, None).unwrap(), 65);
    }

    #[test]
    fn wmi_object_path_escapes_backslashes_and_quotes() {
        assert_eq!(
            wmi_methods_object_path(r#"DISPLAY\FOO"BAR\0"#),
            r#"WmiMonitorBrightnessMethods.InstanceName="DISPLAY\\FOO\"BAR\\0""#
        );
    }

    #[test]
    fn wmi_next_timeout_and_errors_fail_instead_of_stopping_silently() {
        assert_eq!(classify_next_result(0, 1, false), Ok(true));
        assert_eq!(classify_next_result(1, 0, true), Ok(false));
        assert_eq!(classify_next_result(0, 0, true), Ok(false));
        assert_eq!(
            classify_next_result(WBEM_TIMEDOUT_HR, 0, true),
            Err(WmiPanelError::ComError {
                step: "IEnumWbemClassObject::Next",
                hresult: WBEM_TIMEDOUT_HR,
            })
        );
        assert!(matches!(
            classify_next_result(-2_147_217_406, 0, true),
            Err(WmiPanelError::ComError { .. })
        ));
    }

    #[test]
    fn calls_in_a_row_are_never_taken_for_a_hung_one() {
        let runner = WmiDeadlineRunner::new();
        for call in 0..500 {
            let answer = runner.run("list_panels", Duration::from_secs(5), move || Ok(call));
            assert_eq!(answer, Ok(call));
        }
    }

    #[test]
    fn deadline_runner_bounds_hung_calls_and_recovers() {
        let runner = WmiDeadlineRunner::new();
        assert_eq!(
            runner
                .run("fast", Duration::from_secs(1), || Ok(42))
                .expect("fast call"),
            42
        );

        let (release_tx, release_rx) = mpsc::sync_channel::<()>(1);
        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
        let err = runner
            .run("WmiSetBrightness", Duration::from_millis(40), move || {
                let _ = release_rx.recv();
                let _ = done_tx.send(());
                Ok::<(), WmiPanelError>(())
            })
            .expect_err("hung call must time out");
        assert!(matches!(
            err,
            WmiPanelError::TimedOut {
                step: "WmiSetBrightness",
                ..
            }
        ));

        // While the previous call is stuck, a follow-up fails fast instead of
        // spawning another blocked thread.
        let started = std::time::Instant::now();
        let err2 = runner
            .run("list_panels", Duration::from_secs(2), || Ok(()))
            .expect_err("busy runner must fail fast");
        assert!(matches!(
            err2,
            WmiPanelError::TimedOut {
                step: "list_panels",
                ..
            }
        ));
        assert!(started.elapsed() < Duration::from_millis(200));

        // Once the hung worker finally returns, the runner accepts calls again.
        release_tx.send(()).unwrap();
        done_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        while runner.in_flight.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            runner
                .run("recovered", Duration::from_secs(1), || Ok(7))
                .expect("recovered call"),
            7
        );
    }
}
