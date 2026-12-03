use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Mutex};
use tokio::time::timeout;

use crate::config::ServerConfig;
use crate::mcp::McpSession;
use crate::vault::{vault_dir, write_private_atomic};

const DAEMON_STATE_FILE: &str = "daemon.json";
const MAX_RPC_LINE_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
const CLIENT_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const CLIENT_CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
const STARTUP_WAIT_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonState {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub started_at: u64,
    pub idle_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub server: String,
    pub transport: String,
    pub calls: u64,
    pub idle_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatusInfo {
    pub running: bool,
    pub pid: u32,
    pub port: u16,
    pub started_at: u64,
    pub uptime_secs: u64,
    pub idle_secs: u64,
    pub idle_remaining_secs: u64,
    pub total_calls: u64,
    pub sessions: Vec<SessionSummary>,
}

#[derive(Debug, Deserialize)]
struct DaemonRequest {
    token: String,
    #[serde(flatten)]
    action: DaemonAction,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum DaemonAction {
    Status,
    Stop,
    Call {
        server_name: String,
        server_config: ServerConfig,
        tool_name: String,
        arguments: Value,
        timeout_secs: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct DaemonResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<DaemonStatusInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PoolKey {
    server_name: String,
    config_fingerprint: String,
}

struct WarmSession {
    session: McpSession,
    calls: u64,
    last_used_ms: u64,
}

type SessionSlot = Arc<Mutex<Option<WarmSession>>>;

struct SharedDaemon {
    state: DaemonState,
    started_instant: Instant,
    last_activity_ms: AtomicU64,
    active_calls: AtomicUsize,
    total_calls: AtomicU64,
    pool: Mutex<HashMap<PoolKey, SessionSlot>>,
    shutdown_tx: watch::Sender<bool>,
}

impl SharedDaemon {
    fn trigger_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    fn elapsed_ms(&self) -> u64 {
        self.started_instant.elapsed().as_millis() as u64
    }

    fn touch_activity(&self) {
        self.last_activity_ms
            .store(self.elapsed_ms(), Ordering::Relaxed);
    }

    async fn build_status(&self) -> DaemonStatusInfo {
        let now_ms = self.elapsed_ms();
        let last_ms = self.last_activity_ms.load(Ordering::Relaxed);
        let idle_elapsed_secs = now_ms.saturating_sub(last_ms) / 1000;
        let idle_remaining_secs = self.state.idle_secs.saturating_sub(idle_elapsed_secs);

        let entries: Vec<(PoolKey, SessionSlot)> = {
            let guard = self.pool.lock().await;
            guard
                .iter()
                .map(|(k, v)| (k.clone(), Arc::clone(v)))
                .collect()
        };

        let mut sessions = Vec::new();
        for (key, slot) in entries {
            let guard = slot.lock().await;
            if let Some(warm) = guard.as_ref() {
                sessions.push(SessionSummary {
                    server: key.server_name,
                    transport: warm.session.transport_kind().to_string(),
                    calls: warm.calls,
                    idle_secs: now_ms.saturating_sub(warm.last_used_ms) / 1000,
                });
            }
        }
        sessions.sort_by(|a, b| a.server.cmp(&b.server));

        DaemonStatusInfo {
            running: true,
            pid: self.state.pid,
            port: self.state.port,
            started_at: self.state.started_at,
            uptime_secs: now_ms / 1000,
            idle_secs: self.state.idle_secs,
            idle_remaining_secs,
            total_calls: self.total_calls.load(Ordering::Relaxed),
            sessions,
        }
    }

    async fn close_all_sessions(&self) {
        let slots: Vec<SessionSlot> = {
            let mut guard = self.pool.lock().await;
            guard.drain().map(|(_, slot)| slot).collect()
        };
        for slot in slots {
            let maybe_warm = {
                let mut g = slot.lock().await;
                g.take()
            };
            if let Some(warm) = maybe_warm {
                let _ = timeout(Duration::from_secs(2), warm.session.close()).await;
            }
        }
    }
}

pub fn daemon_state_path() -> Result<PathBuf> {
    Ok(vault_dir()?.join(DAEMON_STATE_FILE))
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Generate a 256-bit cryptographically random hex token (64 lowercase hex characters).
pub fn generate_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|e| anyhow!("Failed to generate random daemon token: {}", e))?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    Ok(hex)
}

/// Constant-time string comparison to avoid timing side channels on daemon auth tokens.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let max_len = ab.len().max(bb.len());
    let mut diff: usize = ab.len() ^ bb.len();
    for i in 0..max_len {
        let x = ab.get(i).copied().unwrap_or(0);
        let y = bb.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as usize;
    }
    diff == 0
}

fn read_state_file() -> Option<DaemonState> {
    let path = daemon_state_path().ok()?;
    let raw = fs::read_to_string(&path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn remove_state_file_if_owned(expected_pid: u32, expected_token: &str) {
    let Ok(path) = daemon_state_path() else {
        return;
    };
    let Ok(raw) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(on_disk) = serde_json::from_str::<DaemonState>(&raw) else {
        return;
    };
    if on_disk.pid == expected_pid && constant_time_eq(&on_disk.token, expected_token) {
        let _ = fs::remove_file(&path);
    }
}

/// Run the local authenticated warm daemon in the foreground until stopped, signaled, or idle timeout expires.
pub async fn run_foreground(idle_secs: u64) -> Result<()> {
    if idle_secs == 0 || idle_secs > 86_400 {
        bail!("--idle-secs must be between 1 and 86400");
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed to bind mcpdiet daemon on 127.0.0.1:0")?;
    let port = listener
        .local_addr()
        .context("Failed to read bound daemon port")?
        .port();

    let state = DaemonState {
        port,
        token: generate_token()?,
        pid: std::process::id(),
        started_at: unix_now_secs(),
        idle_secs,
    };

    let state_path = daemon_state_path()?;
    let state_bytes = serde_json::to_vec_pretty(&state)?;
    write_private_atomic(&state_path, &state_bytes)?;

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let shared = Arc::new(SharedDaemon {
        state: state.clone(),
        started_instant: Instant::now(),
        last_activity_ms: AtomicU64::new(0),
        active_calls: AtomicUsize::new(0),
        total_calls: AtomicU64::new(0),
        pool: Mutex::new(HashMap::new()),
        shutdown_tx,
    });

    // Idle timeout watchdog
    let watchdog_shared = Arc::clone(&shared);
    let watchdog = tokio::spawn(async move {
        let idle_limit_ms = idle_secs.saturating_mul(1000);
        let tick = Duration::from_millis(200);
        loop {
            tokio::time::sleep(tick).await;
            if watchdog_shared.active_calls.load(Ordering::Acquire) > 0 {
                continue;
            }
            let now_ms = watchdog_shared.elapsed_ms();
            let last_ms = watchdog_shared.last_activity_ms.load(Ordering::Relaxed);
            if now_ms.saturating_sub(last_ms) >= idle_limit_ms {
                watchdog_shared.trigger_shutdown();
                break;
            }
        }
    });

    // Signal watcher (Ctrl+C, plus SIGTERM on Unix)
    let sig_shared = Arc::clone(&shared);
    let sig_watcher = tokio::spawn(async move {
        wait_for_termination_signal().await;
        sig_shared.trigger_shutdown();
    });

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _addr)) => {
                        let ctx = Arc::clone(&shared);
                        tokio::spawn(async move {
                            handle_connection(stream, ctx).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                }
            }
        }
    }

    drop(listener);
    watchdog.abort();
    sig_watcher.abort();
    shared.close_all_sessions().await;
    remove_state_file_if_owned(state.pid, &state.token);
    Ok(())
}

async fn wait_for_termination_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut sigterm) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = sigterm.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn handle_connection(stream: TcpStream, shared: Arc<SharedDaemon>) {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut raw_line = Vec::new();

    let read_res = timeout(
        Duration::from_secs(5),
        read_bounded_tcp_line(&mut reader, &mut raw_line, MAX_RPC_LINE_BYTES),
    )
    .await;

    let line_len = match read_res {
        Ok(Ok(n)) if n > 0 => n,
        _ => return,
    };

    let req: DaemonRequest = match serde_json::from_slice(&raw_line[..line_len]) {
        Ok(r) => r,
        Err(err) => {
            let _ = write_response(
                &mut write_half,
                &DaemonResponse {
                    ok: false,
                    result: None,
                    status: None,
                    error: Some(format!("Malformed daemon request: {}", err)),
                },
            )
            .await;
            return;
        }
    };

    if !constant_time_eq(&req.token, &shared.state.token) {
        let _ = write_response(
            &mut write_half,
            &DaemonResponse {
                ok: false,
                result: None,
                status: None,
                error: Some("Unauthorized: invalid daemon token".to_string()),
            },
        )
        .await;
        return;
    }

    match req.action {
        DaemonAction::Status => {
            let status = shared.build_status().await;
            let _ = write_response(
                &mut write_half,
                &DaemonResponse {
                    ok: true,
                    result: None,
                    status: Some(status),
                    error: None,
                },
            )
            .await;
        }
        DaemonAction::Stop => {
            let _ = write_response(
                &mut write_half,
                &DaemonResponse {
                    ok: true,
                    result: None,
                    status: None,
                    error: None,
                },
            )
            .await;
            shared.trigger_shutdown();
        }
        DaemonAction::Call {
            server_name,
            server_config,
            tool_name,
            arguments,
            timeout_secs,
        } => {
            shared.active_calls.fetch_add(1, Ordering::AcqRel);
            shared.touch_activity();

            let call_res = execute_pooled_call(
                &shared,
                server_name,
                server_config,
                &tool_name,
                arguments,
                timeout_secs,
            )
            .await;

            shared.touch_activity();
            shared.active_calls.fetch_sub(1, Ordering::AcqRel);

            let resp = match call_res {
                Ok(val) => {
                    shared.total_calls.fetch_add(1, Ordering::Relaxed);
                    DaemonResponse {
                        ok: true,
                        result: Some(val),
                        status: None,
                        error: None,
                    }
                }
                Err(err) => DaemonResponse {
                    ok: false,
                    result: None,
                    status: None,
                    error: Some(format!("{:#}", err)),
                },
            };
            let _ = write_response(&mut write_half, &resp).await;
        }
    }
}

async fn execute_pooled_call(
    shared: &Arc<SharedDaemon>,
    server_name: String,
    server_config: ServerConfig,
    tool_name: &str,
    arguments: Value,
    timeout_secs: u64,
) -> Result<Value> {
    let resolved = server_config.resolve_runtime();
    let fingerprint = serde_json::to_string(&resolved)
        .context("Failed to serialize server config fingerprint")?;
    let key = PoolKey {
        server_name,
        config_fingerprint: fingerprint,
    };

    let slot: SessionSlot = {
        let mut pool = shared.pool.lock().await;
        Arc::clone(
            pool.entry(key)
                .or_insert_with(|| Arc::new(Mutex::new(None))),
        )
    };

    let mut guard = slot.lock().await;

    // Evict dead stdio child before issuing the call
    if let Some(warm) = guard.as_mut() {
        if !warm.session.is_alive() {
            if let Some(old) = guard.take() {
                old.session.close().await;
            }
        }
    }

    if guard.is_none() {
        let sess = McpSession::connect(&resolved, timeout_secs).await?;
        *guard = Some(WarmSession {
            session: sess,
            calls: 0,
            last_used_ms: shared.elapsed_ms(),
        });
    }

    let warm = guard
        .as_mut()
        .ok_or_else(|| anyhow!("Internal daemon session pool error"))?;
    let res = warm
        .session
        .call_tool(tool_name, arguments, timeout_secs)
        .await;

    match res {
        Ok(val) => {
            warm.calls += 1;
            warm.last_used_ms = shared.elapsed_ms();
            Ok(val)
        }
        Err(err) => {
            let msg = format!("{:#}", err);
            // Keep warm session alive on normal MCP JSON-RPC tool errors; evict on transport failure
            let is_rpc_app_err = msg.contains("JSON-RPC error:") && !msg.contains("closed stdout");
            if !is_rpc_app_err {
                if let Some(broken) = guard.take() {
                    broken.session.close().await;
                }
            } else {
                warm.last_used_ms = shared.elapsed_ms();
            }
            Err(err)
        }
    }
}

async fn write_response(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    resp: &DaemonResponse,
) -> Result<()> {
    let mut line = serde_json::to_string(resp)?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

async fn read_bounded_tcp_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if total + take > max_bytes {
                bail!("Daemon RPC message exceeded {} byte limit", max_bytes);
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(total + take);
        }
        let len = available.len();
        if total + len > max_bytes {
            bail!("Daemon RPC message exceeded {} byte limit", max_bytes);
        }
        buf.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

// ============================================================================
// Client Helpers
// ============================================================================

enum SendOutcome {
    Replied(DaemonResponse),
    Unreachable(anyhow::Error),
}

async fn try_send_request(
    state: &DaemonState,
    action: &DaemonAction,
    read_timeout: Duration,
) -> Result<SendOutcome> {
    let addr = format!("127.0.0.1:{}", state.port);
    let stream = match timeout(CLIENT_CONNECT_TIMEOUT, TcpStream::connect(&addr)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            return Ok(SendOutcome::Unreachable(anyhow!(
                "Could not connect to mcpdiet daemon at {}: {}",
                addr,
                e
            )));
        }
        Err(_) => {
            return Ok(SendOutcome::Unreachable(anyhow!(
                "Timed out connecting to mcpdiet daemon at {}",
                addr
            )));
        }
    };

    let (read_half, mut write_half) = stream.into_split();
    let req = DaemonRequestRef {
        token: &state.token,
        action,
    };
    let mut line = serde_json::to_string(&req)?;
    line.push('\n');
    if let Err(e) = write_half.write_all(line.as_bytes()).await {
        return Ok(SendOutcome::Unreachable(anyhow!(
            "Failed writing to mcpdiet daemon: {}",
            e
        )));
    }
    if let Err(e) = write_half.flush().await {
        return Ok(SendOutcome::Unreachable(anyhow!(
            "Failed flushing request to mcpdiet daemon: {}",
            e
        )));
    }

    let mut reader = BufReader::new(read_half);
    let mut raw_resp = Vec::new();
    let n = timeout(
        read_timeout,
        read_bounded_tcp_line(&mut reader, &mut raw_resp, MAX_RPC_LINE_BYTES),
    )
    .await
    .map_err(|_| anyhow!("Timed out waiting for response from mcpdiet daemon"))??;
    if n == 0 {
        bail!("mcpdiet daemon closed connection without replying");
    }
    let resp: DaemonResponse =
        serde_json::from_slice(&raw_resp[..n]).context("Failed to decode daemon response")?;
    Ok(SendOutcome::Replied(resp))
}

#[derive(Serialize)]
struct DaemonRequestRef<'a> {
    token: &'a str,
    #[serde(flatten)]
    action: &'a DaemonAction,
}

async fn send_request(
    state: &DaemonState,
    action: &DaemonAction,
    read_timeout: Duration,
) -> Result<DaemonResponse> {
    match try_send_request(state, action, read_timeout).await? {
        SendOutcome::Replied(resp) => Ok(resp),
        SendOutcome::Unreachable(err) => Err(err),
    }
}

/// Query status of a running local daemon. Returns `Ok(None)` if not running or stale.
pub async fn query_status() -> Result<Option<DaemonStatusInfo>> {
    let Some(state) = read_state_file() else {
        return Ok(None);
    };
    match send_request(&state, &DaemonAction::Status, CLIENT_CONTROL_TIMEOUT).await {
        Ok(resp) if resp.ok => Ok(resp.status),
        _ => Ok(None),
    }
}

/// Start the daemon in a detached background process (idempotent if already healthy).
pub async fn start_background(idle_secs: u64) -> Result<(DaemonStatusInfo, bool)> {
    if idle_secs == 0 || idle_secs > 86_400 {
        bail!("--idle-secs must be between 1 and 86400");
    }
    if let Some(existing) = query_status().await? {
        return Ok((existing, false));
    }

    // Remove stale state file before launching a new daemon
    if let Ok(path) = daemon_state_path() {
        let _ = fs::remove_file(path);
    }

    let exe = std::env::current_exe().context("Failed to locate current mcpdiet executable")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args([
        "daemon",
        "start",
        "--foreground",
        "--idle-secs",
        &idle_secs.to_string(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        disable_std_handle_inheritance();
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }

    let mut child = cmd
        .spawn()
        .context("Failed to spawn background mcpdiet daemon")?;

    let deadline = Instant::now() + STARTUP_WAIT_TIMEOUT;
    while Instant::now() < deadline {
        if let Some(status) = query_status().await? {
            return Ok((status, true));
        }
        if let Ok(Some(exit)) = child.try_wait() {
            bail!(
                "Background mcpdiet daemon exited immediately with status {}",
                exit
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    bail!(
        "Timed out waiting for mcpdiet daemon to start ({}s)",
        STARTUP_WAIT_TIMEOUT.as_secs()
    )
}

/// Stop the running daemon (returns `Ok(true)` if stopped, `Ok(false)` if it was not running).
pub async fn stop_daemon() -> Result<bool> {
    let Some(state) = read_state_file() else {
        return Ok(false);
    };

    match send_request(&state, &DaemonAction::Stop, CLIENT_CONTROL_TIMEOUT).await {
        Ok(resp) if resp.ok => {
            let state_path = daemon_state_path().ok();
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let state_gone = state_path.as_ref().map(|p| !p.exists()).unwrap_or(true);
                if state_gone && query_status().await?.is_none() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Ok(true)
        }
        Ok(resp) => {
            bail!(
                "Daemon rejected stop request: {}",
                resp.error.unwrap_or_else(|| "unknown error".to_string())
            );
        }
        Err(_) => {
            // Stale daemon.json (process gone)
            if let Ok(path) = daemon_state_path() {
                let _ = fs::remove_file(path);
            }
            Ok(false)
        }
    }
}

/// Execute an MCP tool through the warm local daemon, auto-starting it transparently if needed.
pub async fn call_tool_via_daemon(
    server_name: &str,
    server_config: &ServerConfig,
    tool_name: &str,
    arguments: Value,
    timeout_secs: u64,
    idle_secs: u64,
) -> Result<Value> {
    let resolved = server_config.resolve_runtime();
    let rpc_timeout = Duration::from_secs(timeout_secs.saturating_add(5));
    let action = DaemonAction::Call {
        server_name: server_name.to_string(),
        server_config: resolved,
        tool_name: tool_name.to_string(),
        arguments,
        timeout_secs,
    };

    let resp = if let Some(existing) = read_state_file() {
        match try_send_request(&existing, &action, rpc_timeout).await? {
            SendOutcome::Replied(r) => r,
            SendOutcome::Unreachable(_) => {
                let _ = start_background(idle_secs).await?;
                let fresh = read_state_file().ok_or_else(|| {
                    anyhow!("Daemon started but daemon.json state file could not be read")
                })?;
                send_request(&fresh, &action, rpc_timeout).await?
            }
        }
    } else {
        let _ = start_background(idle_secs).await?;
        let fresh = read_state_file().ok_or_else(|| {
            anyhow!("Daemon started but daemon.json state file could not be read")
        })?;
        send_request(&fresh, &action, rpc_timeout).await?
    };

    if resp.ok {
        Ok(resp.result.unwrap_or(Value::Null))
    } else {
        bail!(
            "{}",
            resp.error
                .unwrap_or_else(|| "Daemon tool call failed".to_string())
        )
    }
}

#[cfg(windows)]
fn disable_std_handle_inheritance() {
    type Handle = *mut std::ffi::c_void;
    const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> Handle;
        fn SetHandleInformation(h_object: Handle, dw_mask: u32, dw_flags: u32) -> i32;
    }

    for std_id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: Clearing HANDLE_FLAG_INHERIT on our own process standard handles ensures
        // the detached background daemon never inherits parent stdout/stderr capture pipes.
        unsafe {
            let handle = GetStdHandle(std_id);
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// Format human-readable daemon status output.
pub fn format_status_text(info: Option<&DaemonStatusInfo>) -> String {
    match info {
        None => "mcpdiet daemon: stopped\n".to_string(),
        Some(s) => {
            let mut out = String::new();
            out.push_str(&format!(
                "mcpdiet daemon: running (pid {}, 127.0.0.1:{})\n",
                s.pid, s.port
            ));
            out.push_str(&format!(
                "  Uptime      : {}s\n  Idle timeout: {}s ({}s remaining)\n  Total calls : {}\n",
                s.uptime_secs, s.idle_secs, s.idle_remaining_secs, s.total_calls
            ));
            if s.sessions.is_empty() {
                out.push_str("  Warm pool   : 0 active sessions\n");
            } else {
                out.push_str(&format!(
                    "  Warm pool   : {} active session(s)\n",
                    s.sessions.len()
                ));
                for sess in &s.sessions {
                    out.push_str(&format!(
                        "    - {} [{}] ({} calls, idle {}s)\n",
                        sess.server, sess.transport, sess.calls, sess.idle_secs
                    ));
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_handles_equal_diff_and_lengths() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc12"));
        assert!(!constant_time_eq("", "a"));
        assert!(constant_time_eq("", ""));
    }

    #[test]
    fn generate_token_is_64_hex_chars_and_unique() {
        let t1 = generate_token().unwrap();
        let t2 = generate_token().unwrap();
        assert_eq!(t1.len(), 64);
        assert_eq!(t2.len(), 64);
        assert!(t1.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t1, t2);
    }

    #[test]
    fn format_status_text_renders_stopped_and_running_sessions() {
        let stopped = format_status_text(None);
        assert!(stopped.contains("stopped"));

        let running = format_status_text(Some(&DaemonStatusInfo {
            running: true,
            pid: 4242,
            port: 55123,
            started_at: 1_700_000_000,
            uptime_secs: 12,
            idle_secs: 300,
            idle_remaining_secs: 288,
            total_calls: 5,
            sessions: vec![SessionSummary {
                server: "github".to_string(),
                transport: "stdio".to_string(),
                calls: 5,
                idle_secs: 12,
            }],
        }));
        assert!(running.contains("running (pid 4242, 127.0.0.1:55123)"));
        assert!(running.contains("github [stdio] (5 calls"));
    }
}
