use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_BROKEN_PIPE,
    ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_NOT_FOUND, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
    GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe, WaitNamedPipeW,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use super::security::{
    create_pipe_security_attributes, get_current_user_sid, hash_sid, AutoHandle,
};
use crate::ipc::protocol::{IpcError, RequestEnvelope, ResponseEnvelope};
use crate::ipc::transport::{
    configure_client_stream, configure_server_stream, read_response, write_json_message,
};
use crate::paths::{IpcEndpoint, PathError};

const PIPE_PREFIX: &str = r"\\.\pipe\SunReactor\";
const MAX_IPC_MESSAGE_BYTES: usize = 64 * 1024;
/// Number of concurrent pipe instances so tray, CLI, and front-desk requests
/// do not serialize behind a single instance. Single-instance daemon locking is
/// enforced via `FILE_FLAG_FIRST_PIPE_INSTANCE` on slot 0.
const MAX_PIPE_INSTANCES: usize = 8;
const CLIENT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound for keeping a completed server pipe alive when the pool has
/// spare listening slots, so a client that the scheduler pauses briefly can
/// still drain its response before `DisconnectNamedPipe` discards unread bytes.
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// Minimum grace when reclaiming a draining slot under full-pool pressure.
const MIN_DRAIN_GRACE: Duration = Duration::from_millis(10);
const NO_TIMEOUT_NANOS: u64 = u64::MAX;

fn to_wide_null(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

fn encode_timeout(timeout: Option<Duration>) -> u64 {
    timeout.map_or(NO_TIMEOUT_NANOS, |d| {
        d.as_nanos().min(u128::from(NO_TIMEOUT_NANOS - 1)) as u64
    })
}

fn decode_timeout(raw: u64) -> Option<Duration> {
    if raw == NO_TIMEOUT_NANOS {
        None
    } else {
        Some(Duration::from_nanos(raw))
    }
}

fn timeout_to_ms(timeout: Option<Duration>) -> u32 {
    match timeout {
        None => INFINITE,
        Some(d) if d.is_zero() => 0,
        Some(d) => d.as_millis().max(1).min(u128::from(u32::MAX - 1)) as u32,
    }
}

fn is_pipe_eof_error(err: u32) -> bool {
    matches!(
        err,
        ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED
    )
}

fn create_manual_event() -> Result<AutoHandle, u32> {
    // SAFETY: valid null pointers create an unnamed manual-reset event.
    let event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
    if event.is_null() || event == INVALID_HANDLE_VALUE {
        // SAFETY: immediately captures the error from CreateEventW.
        return Err(unsafe { GetLastError() });
    }
    Ok(AutoHandle(event))
}

/// Derives the canonical per-user Named Pipe path.
///
/// Format: `\\.\pipe\SunReactor\control-{sid_hash}`
pub fn default_windows_pipe_name() -> Result<String, PathError> {
    if let Some(custom) = std::env::var_os("SUNREACTOR_TEST_PIPE_NAME") {
        if !custom.is_empty() {
            let name = custom.to_string_lossy().to_string();
            if name.starts_with(r"\\.\pipe\") {
                return Ok(name);
            }
            return Ok(format!("{PIPE_PREFIX}{name}"));
        }
    }

    let sid = get_current_user_sid().map_err(PathError::WindowsSecurity)?;
    let hash = hash_sid(&sid);
    Ok(format!("{PIPE_PREFIX}control-{hash}"))
}

#[derive(Debug, Clone)]
pub struct ControlSocket {
    pub endpoint: IpcEndpoint,
}

impl ControlSocket {
    pub fn from_runtime() -> Result<Self, PathError> {
        let name = default_windows_pipe_name()?;
        Ok(Self {
            endpoint: IpcEndpoint::NamedPipe(name),
        })
    }

    #[must_use]
    pub fn endpoint(&self) -> IpcEndpoint {
        self.endpoint.clone()
    }

    #[must_use]
    pub fn display_target(&self) -> String {
        self.endpoint.display_target()
    }

    pub fn bind_listener(&self) -> Result<BoundControlSocket, IpcError> {
        let pipe_name = self.display_target();
        let wide_name = to_wide_null(&pipe_name);

        let sid = get_current_user_sid().map_err(|e| IpcError::Protocol {
            message: format!("failed to determine user SID for pipe DACL: {e}"),
        })?;

        let (mut sa, _sd_guard) =
            create_pipe_security_attributes(&sid).map_err(|e| IpcError::Protocol {
                message: format!("failed to construct secure DACL: {e}"),
            })?;

        let pipe_mode =
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let mut slots = Vec::with_capacity(MAX_PIPE_INSTANCES);

        for index in 0..MAX_PIPE_INSTANCES {
            let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
            if index == 0 {
                open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
            }

            // SAFETY: `wide_name` is NUL-terminated and `sa` points to a live
            // security attributes struct backed by `_sd_guard`.
            let handle = unsafe {
                CreateNamedPipeW(
                    wide_name.as_ptr(),
                    open_mode,
                    pipe_mode,
                    MAX_PIPE_INSTANCES as u32,
                    MAX_IPC_MESSAGE_BYTES as u32,
                    MAX_IPC_MESSAGE_BYTES as u32,
                    0,
                    (&raw mut sa).cast_const(),
                )
            };

            if handle == INVALID_HANDLE_VALUE {
                // SAFETY: immediately captures the error from CreateNamedPipeW.
                let err = unsafe { GetLastError() };
                if index == 0
                    && matches!(
                        err,
                        ERROR_ACCESS_DENIED | ERROR_ALREADY_EXISTS | ERROR_PIPE_BUSY
                    )
                {
                    return Err(IpcError::SocketInUse { target: pipe_name });
                }
                return Err(IpcError::Io {
                    target: pipe_name,
                    source: io::Error::from_raw_os_error(err as i32),
                });
            }

            let pipe_handle = AutoHandle(handle);
            let connect_event = create_manual_event().map_err(|err| IpcError::Io {
                target: pipe_name.clone(),
                source: io::Error::from_raw_os_error(err as i32),
            })?;

            let slot = Arc::new(PipeSlot {
                pipe_handle,
                connect_event,
                inner: Mutex::new(SlotInner {
                    state: SlotState::Idle,
                    // SAFETY: OVERLAPPED is an all-zero-valid Win32 struct.
                    overlapped: Box::new(unsafe { std::mem::zeroed() }),
                }),
            });
            // Best-effort initial arming so incoming clients connect without
            // waiting for the first accept()/wait_for_ipc_or_sleep() call.
            if let Ok(mut inner) = slot.inner.lock() {
                let _ = arm_connect(&slot, &mut inner, &pipe_name);
            }
            slots.push(slot);
        }

        Ok(BoundControlSocket {
            slots,
            endpoint: self.endpoint.clone(),
        })
    }

    pub fn send_request(&self, request: &RequestEnvelope) -> Result<ResponseEnvelope, IpcError> {
        let pipe_name = self.display_target();
        let wide_name = to_wide_null(&pipe_name);
        let deadline = Instant::now() + CLIENT_CONNECT_TIMEOUT;

        let mut handle = INVALID_HANDLE_VALUE;
        while Instant::now() < deadline {
            // SAFETY: `wide_name` is NUL-terminated; opening with
            // FILE_FLAG_OVERLAPPED enables real deadline-enforced I/O.
            handle = unsafe {
                CreateFileW(
                    wide_name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };

            if handle != INVALID_HANDLE_VALUE {
                break;
            }

            // SAFETY: immediately captures the error from CreateFileW.
            let err = unsafe { GetLastError() };
            if err == ERROR_FILE_NOT_FOUND {
                return Err(IpcError::Unavailable {
                    target: pipe_name,
                    message: String::from("SunReactor daemon is not running"),
                });
            }

            if err == ERROR_PIPE_BUSY {
                let remaining_ms = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(250) as u32;
                // SAFETY: `wide_name` is NUL-terminated.
                unsafe { WaitNamedPipeW(wide_name.as_ptr(), remaining_ms) };
                continue;
            }

            return Err(IpcError::Io {
                target: pipe_name,
                source: io::Error::from_raw_os_error(err as i32),
            });
        }

        if handle == INVALID_HANDLE_VALUE {
            return Err(IpcError::Unavailable {
                target: pipe_name,
                message: String::from("connection timed out waiting for server pipe instance"),
            });
        }

        let mut stream =
            NamedPipeStream::new_client(handle, pipe_name.clone()).map_err(|err| IpcError::Io {
                target: pipe_name.clone(),
                source: err,
            })?;
        configure_client_stream(&stream, &pipe_name)?;
        write_json_message(&mut stream, request, &pipe_name)?;
        read_response(&mut stream, &pipe_name)?.validate()
    }
}

#[derive(Debug, Clone, Copy)]
enum SlotState {
    Idle,
    ConnectPending,
    Connected,
    InUse,
    Draining { since: Instant },
}

struct SlotInner {
    state: SlotState,
    /// Heap-allocated so `ConnectNamedPipe` keeps a stable address even if the
    /// owning `BoundControlSocket` is moved.
    overlapped: Box<OVERLAPPED>,
}

struct PipeSlot {
    pipe_handle: AutoHandle,
    connect_event: AutoHandle,
    inner: Mutex<SlotInner>,
}

impl PipeSlot {
    fn lock(&self) -> std::sync::MutexGuard<'_, SlotInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for PipeSlot {
    fn drop(&mut self) {
        let mut inner = self.lock();
        match inner.state {
            SlotState::ConnectPending => {
                // SAFETY: wait with bWait=TRUE after CancelIoEx so the kernel
                // finishes writing into `inner.overlapped` before it is freed.
                unsafe {
                    let _ = CancelIoEx(self.pipe_handle.0, (&raw const *inner.overlapped).cast());
                    let mut transferred: u32 = 0;
                    let _ = GetOverlappedResult(
                        self.pipe_handle.0,
                        (&raw const *inner.overlapped).cast_mut(),
                        &raw mut transferred,
                        1,
                    );
                }
            }
            SlotState::Connected | SlotState::InUse | SlotState::Draining { .. } => {
                // SAFETY: valid owned server pipe handle.
                unsafe {
                    let _ = DisconnectNamedPipe(self.pipe_handle.0);
                }
            }
            SlotState::Idle => {}
        }
        inner.state = SlotState::Idle;
    }
}

// SAFETY: `HANDLE` values are kernel objects safe to share/send across threads;
// all state and OVERLAPPED mutations are serialized by `inner: Mutex`.
unsafe impl Send for PipeSlot {}
unsafe impl Sync for PipeSlot {}

fn arm_connect(slot: &PipeSlot, inner: &mut SlotInner, pipe_name: &str) -> Result<(), IpcError> {
    // SAFETY: valid manual-reset event and heap-pinned OVERLAPPED struct.
    unsafe {
        let _ = ResetEvent(slot.connect_event.0);
        *inner.overlapped = std::mem::zeroed();
        inner.overlapped.hEvent = slot.connect_event.0;
        let ok = ConnectNamedPipe(slot.pipe_handle.0, &raw mut *inner.overlapped);
        if ok != 0 {
            inner.state = SlotState::Connected;
            return Ok(());
        }
        let err = GetLastError();
        if err == ERROR_PIPE_CONNECTED {
            inner.state = SlotState::Connected;
            return Ok(());
        }
        if err == ERROR_IO_PENDING {
            inner.state = SlotState::ConnectPending;
            return Ok(());
        }
        inner.state = SlotState::Idle;
        Err(IpcError::Io {
            target: pipe_name.to_owned(),
            source: io::Error::from_raw_os_error(err as i32),
        })
    }
}

fn disconnect_and_rearm(
    slot: &PipeSlot,
    inner: &mut SlotInner,
    pipe_name: &str,
) -> Result<(), IpcError> {
    // SAFETY: caller ensures no overlapped op is pending on `slot.pipe_handle`.
    unsafe {
        let _ = DisconnectNamedPipe(slot.pipe_handle.0);
        let _ = ResetEvent(slot.connect_event.0);
    }
    inner.state = SlotState::Idle;
    arm_connect(slot, inner, pipe_name)
}

fn poll_connect_pending(
    slot: &PipeSlot,
    inner: &mut SlotInner,
    pipe_name: &str,
) -> Result<bool, IpcError> {
    // SAFETY: valid manual-reset event; timeout 0 polls non-blockingly.
    let wait_res = unsafe { WaitForSingleObject(slot.connect_event.0, 0) };
    if wait_res != WAIT_OBJECT_0 {
        return Ok(false);
    }
    let mut transferred: u32 = 0;
    // SAFETY: event is signaled, so the overlapped operation has completed.
    let ok = unsafe {
        GetOverlappedResult(
            slot.pipe_handle.0,
            (&raw const *inner.overlapped).cast_mut(),
            &raw mut transferred,
            0,
        )
    };
    if ok != 0 {
        inner.state = SlotState::Connected;
        return Ok(true);
    }
    // SAFETY: immediately captures the error from GetOverlappedResult.
    let err = unsafe { GetLastError() };
    if err == ERROR_PIPE_CONNECTED {
        inner.state = SlotState::Connected;
        return Ok(true);
    }
    inner.state = SlotState::Idle;
    Err(IpcError::Io {
        target: pipe_name.to_owned(),
        source: io::Error::from_raw_os_error(err as i32),
    })
}

fn draining_ready_to_reclaim(slot: &PipeSlot, since: Instant, force: bool) -> bool {
    let elapsed = since.elapsed();
    if elapsed >= DRAIN_GRACE || (force && elapsed >= MIN_DRAIN_GRACE) {
        return true;
    }
    let mut avail: u32 = 0;
    // SAFETY: PeekNamedPipe with null buffer checks whether the peer disconnected
    // without consuming any bytes or blocking.
    let ok = unsafe {
        PeekNamedPipe(
            slot.pipe_handle.0,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &raw mut avail,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // SAFETY: immediately captures the error from PeekNamedPipe.
        let err = unsafe { GetLastError() };
        return is_pipe_eof_error(err);
    }
    false
}

pub struct BoundControlSocket {
    slots: Vec<Arc<PipeSlot>>,
    endpoint: IpcEndpoint,
}

impl std::fmt::Debug for BoundControlSocket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoundControlSocket")
            .field("endpoint", &self.endpoint)
            .field("instances", &self.slots.len())
            .finish_non_exhaustive()
    }
}

unsafe impl Send for BoundControlSocket {}
unsafe impl Sync for BoundControlSocket {}

impl BoundControlSocket {
    #[must_use]
    pub fn endpoint(&self) -> IpcEndpoint {
        self.endpoint.clone()
    }

    #[must_use]
    pub fn display_target(&self) -> String {
        self.endpoint.display_target()
    }

    /// Reaps finished draining slots and re-arms idle slots so the listener
    /// keeps accepting concurrent clients.
    fn maintain_slots(&self, pipe_name: &str, force_reclaim: bool) -> Result<(), IpcError> {
        let mut first_err: Option<IpcError> = None;
        for slot in &self.slots {
            let mut inner = slot.lock();
            match inner.state {
                SlotState::Draining { since } => {
                    if draining_ready_to_reclaim(slot, since, force_reclaim) {
                        if let Err(err) = disconnect_and_rearm(slot, &mut inner, pipe_name) {
                            first_err.get_or_insert(err);
                        }
                    }
                }
                SlotState::Idle => {
                    if let Err(err) = arm_connect(slot, &mut inner, pipe_name) {
                        first_err.get_or_insert(err);
                    }
                }
                SlotState::ConnectPending | SlotState::Connected | SlotState::InUse => {}
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Checks for a pending client connection without blocking.
    pub fn accept(&self) -> Result<Option<NamedPipeStream>, IpcError> {
        let pipe_name = self.display_target();
        let mut has_listening = false;
        let mut first_err: Option<IpcError> = None;

        for slot in &self.slots {
            let mut inner = slot.lock();
            match inner.state {
                SlotState::Draining { since } => {
                    if draining_ready_to_reclaim(slot, since, false) {
                        if let Err(err) = disconnect_and_rearm(slot, &mut inner, &pipe_name) {
                            first_err.get_or_insert(err);
                            continue;
                        }
                    } else {
                        continue;
                    }
                }
                SlotState::Idle => {
                    if let Err(err) = arm_connect(slot, &mut inner, &pipe_name) {
                        first_err.get_or_insert(err);
                        continue;
                    }
                }
                SlotState::InUse => continue,
                SlotState::ConnectPending | SlotState::Connected => {}
            }

            if matches!(inner.state, SlotState::ConnectPending) {
                match poll_connect_pending(slot, &mut inner, &pipe_name) {
                    Ok(_) => {}
                    Err(err) => {
                        let _ = disconnect_and_rearm(slot, &mut inner, &pipe_name);
                        first_err.get_or_insert(err);
                        continue;
                    }
                }
            }

            match inner.state {
                SlotState::Connected => {
                    inner.state = SlotState::InUse;
                    drop(inner);
                    let stream = NamedPipeStream::new_server(Arc::clone(slot), pipe_name.clone())
                        .map_err(|err| IpcError::Io {
                        target: pipe_name.clone(),
                        source: err,
                    })?;
                    let _ = configure_server_stream(&stream, &pipe_name);
                    return Ok(Some(stream));
                }
                SlotState::ConnectPending => has_listening = true,
                SlotState::Idle | SlotState::InUse | SlotState::Draining { .. } => {}
            }
        }

        if !has_listening {
            // All slots are draining or in use; aggressively reclaim any
            // draining slot past the minimum grace period.
            let _ = self.maintain_slots(&pipe_name, true);
        }

        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(None)
    }

    /// Bounded wait for an incoming IPC connection across all armed slots, or
    /// for the daemon loop's wake event.
    pub fn wait_for_ipc_or_sleep(&self, duration: Duration) {
        let pipe_name = self.display_target();
        let mut handles = [std::ptr::null_mut(); MAX_PIPE_INSTANCES + 1];
        let mut count = 0_usize;

        for slot in &self.slots {
            let mut inner = slot.lock();
            match inner.state {
                SlotState::Draining { since } => {
                    if draining_ready_to_reclaim(slot, since, false) {
                        let _ = disconnect_and_rearm(slot, &mut inner, &pipe_name);
                    }
                }
                SlotState::Idle => {
                    let _ = arm_connect(slot, &mut inner, &pipe_name);
                }
                SlotState::ConnectPending | SlotState::Connected | SlotState::InUse => {}
            }
            match inner.state {
                SlotState::Connected => return,
                SlotState::ConnectPending => {
                    if count < MAX_PIPE_INSTANCES {
                        handles[count] = slot.connect_event.0;
                        count += 1;
                    }
                }
                SlotState::Idle | SlotState::InUse | SlotState::Draining { .. } => {}
            }
        }

        let wait_duration = if count == 0 {
            duration.min(MIN_DRAIN_GRACE)
        } else {
            duration
        };

        if let Some(wake) = crate::runtime::waker::wake_event_handle() {
            handles[count] = wake;
            count += 1;
        }

        if count == 0 {
            if !wait_duration.is_zero() {
                std::thread::sleep(wait_duration);
            }
            return;
        }

        let timeout_ms = timeout_to_ms(Some(wait_duration));
        // SAFETY: `handles[..count]` holds live event handles owned by
        // `Arc<PipeSlot>` values in `self.slots` and the global wake event.
        unsafe {
            WaitForMultipleObjects(count as u32, handles.as_ptr(), 0, timeout_ms);
        }
    }
}

pub struct NamedPipeStream {
    handle: HANDLE,
    slot: Option<Arc<PipeSlot>>,
    owned: bool,
    io_event: AutoHandle,
    read_timeout_ns: AtomicU64,
    write_timeout_ns: AtomicU64,
    failed: bool,
    #[allow(dead_code)]
    target: String,
}

unsafe impl Send for NamedPipeStream {}
unsafe impl Sync for NamedPipeStream {}

impl NamedPipeStream {
    fn new_client(handle: HANDLE, target: String) -> io::Result<Self> {
        let io_event = match create_manual_event() {
            Ok(event) => event,
            Err(err) => {
                // SAFETY: `handle` is owned by the caller; close it on error.
                unsafe {
                    CloseHandle(handle);
                }
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        };
        Ok(Self {
            handle,
            slot: None,
            owned: true,
            io_event,
            read_timeout_ns: AtomicU64::new(NO_TIMEOUT_NANOS),
            write_timeout_ns: AtomicU64::new(NO_TIMEOUT_NANOS),
            failed: false,
            target,
        })
    }

    fn new_server(slot: Arc<PipeSlot>, target: String) -> io::Result<Self> {
        let io_event = match create_manual_event() {
            Ok(event) => event,
            Err(err) => {
                // Reset slot immediately if we could not create the per-stream event.
                let mut inner = slot.lock();
                let _ = disconnect_and_rearm(&slot, &mut inner, &target);
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        };
        let handle = slot.pipe_handle.0;
        Ok(Self {
            handle,
            slot: Some(slot),
            owned: false,
            io_event,
            read_timeout_ns: AtomicU64::new(NO_TIMEOUT_NANOS),
            write_timeout_ns: AtomicU64::new(NO_TIMEOUT_NANOS),
            failed: false,
            target,
        })
    }

    fn finish_overlapped(
        &mut self,
        ov: &mut OVERLAPPED,
        timeout: Option<Duration>,
        is_read: bool,
    ) -> io::Result<usize> {
        let timeout_ms = timeout_to_ms(timeout);
        // SAFETY: `self.io_event` is a valid manual-reset event attached to `ov`.
        let wait_res = unsafe { WaitForSingleObject(self.io_event.0, timeout_ms) };
        if wait_res == WAIT_OBJECT_0 {
            let mut transferred: u32 = 0;
            // SAFETY: event is signaled; retrieve final status non-blockingly.
            let ok =
                unsafe { GetOverlappedResult(self.handle, &raw mut *ov, &raw mut transferred, 0) };
            if ok != 0 {
                return Ok(transferred as usize);
            }
            // SAFETY: immediately captures the error from GetOverlappedResult.
            let err = unsafe { GetLastError() };
            if is_read && (is_pipe_eof_error(err) || err == ERROR_MORE_DATA) {
                if err == ERROR_MORE_DATA {
                    return Ok(transferred as usize);
                }
                self.failed = true;
                return Ok(0);
            }
            self.failed = true;
            return Err(io::Error::from_raw_os_error(err as i32));
        }

        let wait_err = if wait_res == WAIT_TIMEOUT {
            None
        } else {
            // SAFETY: immediately captures the error from WaitForSingleObject.
            Some(unsafe { GetLastError() })
        };

        // Cancel the pending overlapped op and wait (bWait=TRUE) so the kernel
        // releases both `ov` and the caller's slice before we return.
        // SAFETY: `self.handle` and `ov` are live for this call.
        unsafe {
            let cancel_ok = CancelIoEx(self.handle, (&raw const *ov).cast());
            if cancel_ok == 0 {
                let _ = GetLastError(); // e.g., ERROR_NOT_FOUND if it just completed.
            }
            let mut transferred: u32 = 0;
            let done_ok = GetOverlappedResult(self.handle, &raw mut *ov, &raw mut transferred, 1);
            if done_ok != 0 {
                return Ok(transferred as usize);
            }
            let err = GetLastError();
            if err == ERROR_OPERATION_ABORTED {
                self.failed = true;
                if let Some(code) = wait_err {
                    return Err(io::Error::from_raw_os_error(code as i32));
                }
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "named pipe I/O timed out",
                ));
            }
            if is_read && is_pipe_eof_error(err) {
                self.failed = true;
                return Ok(0);
            }
            self.failed = true;
            if err == ERROR_NOT_FOUND {
                if let Some(code) = wait_err {
                    return Err(io::Error::from_raw_os_error(code as i32));
                }
            }
            Err(io::Error::from_raw_os_error(err as i32))
        }
    }
}

impl Drop for NamedPipeStream {
    fn drop(&mut self) {
        if let Some(slot) = self.slot.take() {
            let mut inner = slot.lock();
            if self.failed {
                let _ = disconnect_and_rearm(&slot, &mut inner, &self.target);
            } else {
                inner.state = SlotState::Draining {
                    since: Instant::now(),
                };
            }
        } else if self.owned && !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
            // SAFETY: client stream owns `self.handle`.
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

impl crate::ipc::transport::IpcStream for NamedPipeStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout_ns
            .store(encode_timeout(timeout), Ordering::Relaxed);
        Ok(())
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout_ns
            .store(encode_timeout(timeout), Ordering::Relaxed);
        Ok(())
    }
}

impl Read for NamedPipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let timeout = decode_timeout(self.read_timeout_ns.load(Ordering::Relaxed));
        let len = buf.len().min(u32::MAX as usize) as u32;
        // SAFETY: `self.io_event` is valid and `ov` lives until the overlapped
        // op completes or is cancelled and awaited via GetOverlappedResult.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.io_event.0;
        let ok = unsafe {
            let _ = ResetEvent(self.io_event.0);
            ReadFile(
                self.handle,
                buf.as_mut_ptr().cast(),
                len,
                std::ptr::null_mut(),
                &raw mut ov,
            )
        };

        if ok != 0 {
            let mut transferred: u32 = 0;
            // SAFETY: synchronous completion populated `ov` status.
            let res =
                unsafe { GetOverlappedResult(self.handle, &raw mut ov, &raw mut transferred, 0) };
            if res != 0 {
                return Ok(transferred as usize);
            }
            let err = unsafe { GetLastError() };
            if is_pipe_eof_error(err) {
                self.failed = true;
                return Ok(0);
            }
            self.failed = true;
            return Err(io::Error::from_raw_os_error(err as i32));
        }

        // SAFETY: immediately captures the error from ReadFile.
        let err = unsafe { GetLastError() };
        if err == ERROR_IO_PENDING {
            return self.finish_overlapped(&mut ov, timeout, true);
        }
        if is_pipe_eof_error(err) {
            self.failed = true;
            return Ok(0);
        }
        self.failed = true;
        Err(io::Error::from_raw_os_error(err as i32))
    }
}

impl Write for NamedPipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let timeout = decode_timeout(self.write_timeout_ns.load(Ordering::Relaxed));
        let len = buf.len().min(u32::MAX as usize) as u32;
        // SAFETY: `self.io_event` is valid and `ov` lives until the overlapped
        // op completes or is cancelled and awaited via GetOverlappedResult.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.io_event.0;
        let ok = unsafe {
            let _ = ResetEvent(self.io_event.0);
            WriteFile(
                self.handle,
                buf.as_ptr().cast(),
                len,
                std::ptr::null_mut(),
                &raw mut ov,
            )
        };

        if ok != 0 {
            let mut transferred: u32 = 0;
            // SAFETY: synchronous completion populated `ov` status.
            let res =
                unsafe { GetOverlappedResult(self.handle, &raw mut ov, &raw mut transferred, 0) };
            if res != 0 {
                return Ok(transferred as usize);
            }
            let err = unsafe { GetLastError() };
            self.failed = true;
            return Err(io::Error::from_raw_os_error(err as i32));
        }

        // SAFETY: immediately captures the error from WriteFile.
        let err = unsafe { GetLastError() };
        if err == ERROR_IO_PENDING {
            return self.finish_overlapped(&mut ov, timeout, false);
        }
        self.failed = true;
        Err(io::Error::from_raw_os_error(err as i32))
    }

    fn flush(&mut self) -> io::Result<()> {
        // Do not call FlushFileBuffers here: it ignores OVERLAPPED and blocks
        // indefinitely if the peer stops reading. Named pipe writes are already
        // in the kernel pipe buffer once WriteFile completes, and server slots
        // linger in `Draining` until the peer disconnects or DRAIN_GRACE elapses.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::{Request, RequestEnvelope, ResponseEnvelope};
    use crate::ipc::transport::{read_request, write_response};
    use std::sync::atomic::AtomicU64;

    fn unique_pipe(label: &str) -> String {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        format!(
            r"\\.\pipe\SunReactor\test-{label}-{}-{n}",
            std::process::id()
        )
    }

    fn open_raw_client(pipe_name: &str) -> NamedPipeStream {
        let wide = to_wide_null(pipe_name);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                return NamedPipeStream::new_client(handle, pipe_name.to_owned())
                    .expect("client stream");
            }
            let err = unsafe { GetLastError() };
            if err == ERROR_PIPE_BUSY {
                unsafe { WaitNamedPipeW(wide.as_ptr(), 100) };
                continue;
            }
            panic!("CreateFileW failed for {pipe_name}: {err}");
        }
        panic!("timed out opening client pipe {pipe_name}");
    }

    fn accept_within(listener: &BoundControlSocket, limit: Duration) -> NamedPipeStream {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(stream) = listener.accept().expect("accept should succeed") {
                return stream;
            }
            assert!(
                Instant::now() < deadline,
                "server timed out waiting for client"
            );
            listener.wait_for_ipc_or_sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn single_instance_rejection_on_duplicate_bind() {
        let pipe_name = unique_pipe("single-inst");
        let socket1 = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener1 = socket1.bind_listener().expect("bind listener 1");

        let socket2 = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let err2 = socket2.bind_listener().expect_err("second bind must fail");

        match err2 {
            IpcError::SocketInUse { target } => {
                assert!(target.contains("test-single-inst"));
            }
            other => panic!("expected SocketInUse, got {other:?}"),
        }

        drop(listener1);
    }

    #[test]
    fn pipe_roundtrip_request_and_response() {
        let pipe_name = unique_pipe("roundtrip");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let target = listener.display_target();

        let server_thread = std::thread::spawn(move || {
            let mut stream = accept_within(&listener, Duration::from_secs(5));
            let req = read_request(&mut stream, &target).expect("read request");
            assert_eq!(req.request, Request::Ping);
            write_response(&mut stream, &ResponseEnvelope::pong(), &target)
                .expect("write response");
            drop(stream);
            // Keep listener alive briefly so the client can read before drop.
            std::thread::sleep(Duration::from_millis(100));
        });

        let client_socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name),
        };
        let resp = client_socket
            .send_request(&RequestEnvelope::new(Request::Ping))
            .expect("client ping");

        assert_eq!(resp, ResponseEnvelope::pong());
        server_thread.join().expect("server thread finish");
    }

    #[test]
    fn stalled_client_times_out_and_next_client_succeeds() {
        let pipe_name = unique_pipe("stalled");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let target = listener.display_target();

        // Client opens and sends a partial frame without LF, then stays silent.
        let mut stalled = open_raw_client(&pipe_name);
        stalled
            .write_all(br#"{"version":1"#)
            .expect("write partial");

        let mut server_stream = accept_within(&listener, Duration::from_secs(2));
        let started = Instant::now();
        let err = read_request(&mut server_stream, &target)
            .expect_err("stalled client must hit server receive deadline");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "timeout took too long: {:?}",
            started.elapsed()
        );
        assert!(err.to_string().contains("deadline"), "got: {err}");
        drop(server_stream);

        // Next valid client must still be served immediately.
        let server_thread = std::thread::spawn(move || {
            let mut stream = accept_within(&listener, Duration::from_secs(2));
            let req = read_request(&mut stream, &target).expect("read ping");
            assert_eq!(req.request, Request::Ping);
            write_response(&mut stream, &ResponseEnvelope::pong(), &target).expect("write pong");
            drop(stream);
            std::thread::sleep(Duration::from_millis(100));
        });
        let client = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name),
        };
        let resp = client
            .send_request(&RequestEnvelope::new(Request::Ping))
            .expect("valid client should succeed after stalled client");
        assert_eq!(resp, ResponseEnvelope::pong());
        server_thread.join().expect("server thread");
        drop(stalled);
    }

    #[test]
    fn two_clients_connect_simultaneously_without_blocking() {
        let pipe_name = unique_pipe("two-clients");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let target = listener.display_target();

        // Open two clients before the server accepts either one.
        let mut c1 = open_raw_client(&pipe_name);
        let mut c2 = open_raw_client(&pipe_name);

        let mut s1 = accept_within(&listener, Duration::from_secs(2));
        let mut s2 = accept_within(&listener, Duration::from_secs(2));

        write_json_message(&mut c1, &RequestEnvelope::new(Request::Ping), &pipe_name)
            .expect("c1 write");
        write_json_message(&mut c2, &RequestEnvelope::new(Request::Ping), &pipe_name)
            .expect("c2 write");

        for s in [&mut s1, &mut s2] {
            let req = read_request(s, &target).expect("read req");
            assert_eq!(req.request, Request::Ping);
            write_response(s, &ResponseEnvelope::pong(), &target).expect("write resp");
        }
        assert_eq!(
            read_response(&mut c1, &pipe_name).expect("c1 resp"),
            ResponseEnvelope::pong()
        );
        assert_eq!(
            read_response(&mut c2, &pipe_name).expect("c2 resp"),
            ResponseEnvelope::pong()
        );
    }

    #[test]
    fn client_disappearing_mid_request_is_rejected_cleanly() {
        let pipe_name = unique_pipe("mid-drop");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let target = listener.display_target();

        let mut quitter = open_raw_client(&pipe_name);
        quitter
            .write_all(br#"{"version":1"#)
            .expect("write partial");
        drop(quitter);

        let mut s1 = accept_within(&listener, Duration::from_secs(2));
        let err = read_request(&mut s1, &target).expect_err("eof before LF must fail");
        assert!(err.to_string().contains("unterminated"), "got: {err}");
        drop(s1);

        // Next client must succeed.
        let server_thread = std::thread::spawn(move || {
            let mut s2 = accept_within(&listener, Duration::from_secs(2));
            let req = read_request(&mut s2, &target).expect("read ping");
            assert_eq!(req.request, Request::Ping);
            write_response(&mut s2, &ResponseEnvelope::pong(), &target).expect("write pong");
            drop(s2);
            std::thread::sleep(Duration::from_millis(100));
        });
        let client = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name),
        };
        assert_eq!(
            client
                .send_request(&RequestEnvelope::new(Request::Ping))
                .expect("follow-up ping"),
            ResponseEnvelope::pong()
        );
        server_thread.join().expect("server thread");
    }

    #[test]
    fn oversized_request_is_rejected_and_next_client_succeeds() {
        let pipe_name = unique_pipe("oversized");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let target = listener.display_target();

        let mut big = open_raw_client(&pipe_name);
        let payload = vec![b'x'; MAX_IPC_MESSAGE_BYTES + 1];
        let writer = std::thread::spawn(move || {
            let _ = big.write_all(&payload);
            let _ = big.write_all(b"\n");
        });

        let mut s1 = accept_within(&listener, Duration::from_secs(2));
        let err = read_request(&mut s1, &target).expect_err("oversized frame must fail");
        assert!(err.to_string().contains("exceeds"), "got: {err}");
        drop(s1);
        writer.join().expect("writer thread");

        // Next client must succeed.
        let server_thread = std::thread::spawn(move || {
            let mut s2 = accept_within(&listener, Duration::from_secs(2));
            let req = read_request(&mut s2, &target).expect("read ping");
            assert_eq!(req.request, Request::Ping);
            write_response(&mut s2, &ResponseEnvelope::pong(), &target).expect("write pong");
            drop(s2);
            std::thread::sleep(Duration::from_millis(100));
        });
        let client = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name),
        };
        assert_eq!(
            client
                .send_request(&RequestEnvelope::new(Request::Ping))
                .expect("follow-up ping"),
            ResponseEnvelope::pong()
        );
        server_thread.join().expect("server thread");
    }

    #[test]
    fn draining_slot_stays_alive_past_200ms_without_pool_pressure() {
        let pipe_name = unique_pipe("drain-grace");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name.clone()),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let target = listener.display_target();

        let mut client = open_raw_client(&pipe_name);
        write_json_message(
            &mut client,
            &RequestEnvelope::new(Request::Ping),
            &pipe_name,
        )
        .expect("client write");

        let mut server = accept_within(&listener, Duration::from_secs(2));
        let req = read_request(&mut server, &target).expect("read req");
        assert_eq!(req.request, Request::Ping);
        write_response(&mut server, &ResponseEnvelope::pong(), &target).expect("write resp");
        // Enter `Draining` while the client is paused longer than the old 200 ms grace.
        drop(server);

        std::thread::sleep(Duration::from_millis(350));
        // Poll the listener so maintenance runs without pool pressure.
        assert!(listener.accept().expect("accept idle").is_none());

        assert_eq!(
            read_response(&mut client, &pipe_name).expect("delayed client must keep its answer"),
            ResponseEnvelope::pong()
        );
    }

    #[test]
    fn wake_event_ends_wait_for_ipc_or_sleep_early() {
        let pipe_name = unique_pipe("wake-wait");
        let socket = ControlSocket {
            endpoint: IpcEndpoint::NamedPipe(pipe_name),
        };
        let listener = socket.bind_listener().expect("bind listener");
        let started = Instant::now();
        let waker = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            crate::runtime::waker::wake_loop();
        });
        listener.wait_for_ipc_or_sleep(Duration::from_secs(10));
        waker.join().expect("waker thread");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "wait_for_ipc_or_sleep did not wake: {:?}",
            started.elapsed()
        );
    }
}
