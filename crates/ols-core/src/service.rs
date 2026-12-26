//! Service Manager (§22, §31–39, §61–68 — Stages 5 and 10): long-running background
//! services (Mailpit, MariaDB, PostgreSQL, MongoDB, Redis). Reuses the Runtime Manager's install
//! pipeline (same download → verify → extract, §20–21) and the Process Supervisor's
//! lifecycle (§107) — a service is just a process someone starts and expects to keep
//! running, not a new concept.
//!
//! Simplified vs. the full plan: dependency-ordered startup (§68) isn't implemented yet —
//! each service is started independently. Redis has no official Windows build, so the
//! community `redis-windows` build is used.

use std::collections::HashMap;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::custom_service::{self, CustomService, CustomServiceStore};
use crate::exec::{run_capture, Captured};
use crate::paths::AppPaths;
use crate::port::port_is_free;
use crate::process::{ProcessId, ProcessSpec, ProcessSupervisor};
use crate::runtime::RuntimeManager;

/// Default maximum time to wait for a service to bind its port and become ready.
pub const DEFAULT_SERVICE_READY_TIMEOUT: Duration = Duration::from_secs(30);

/// Poll interval while waiting for a service to become ready (alive + port listening).
pub const SERVICE_READY_POLL_INTERVAL: Duration = Duration::from_millis(300);

/// Per-service readiness timeout (configurable per service ID, default 30s).
pub fn service_ready_timeout(id: &str) -> Duration {
    match id {
        "mariadb" | "mysql" | "postgres" => Duration::from_secs(45),
        _ => DEFAULT_SERVICE_READY_TIMEOUT,
    }
}

type InFlightServiceStart = Arc<(Mutex<Option<Result<ProcessId, String>>>, Condvar)>;

/// In the order the pages list them.
const KNOWN_SERVICES: &[&str] = &[
    "mailpit",
    "mariadb",
    "mysql",
    "postgres",
    "mongodb",
    "redis",
    "memcached",
];

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortStatusLite {
    Free,
    InUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ServiceState {
    Starting,
    Stopping,
    Restarting,
    Running,
    #[default]
    Stopped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DesiredState {
    Running,
    #[default]
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStateChange {
    pub id: String,
    pub state: ServiceState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStateEvent {
    pub services: Vec<ServiceStateChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceAggregate {
    pub running: usize,
    pub enabled_total: usize,
    pub start_service_ids: Vec<String>,
    pub services: Vec<ServiceStatus>,
}

impl ServiceAggregate {
    pub fn from_services(
        services: Vec<ServiceStatus>,
        autostart_service_ids: &[String],
        default_web: &str,
    ) -> Self {
        let running = services.iter().filter(|service| service.running).count();
        let mut enabled_ids = Vec::new();
        let mut seen = std::collections::HashSet::new();

        // An empty startup list means "start nothing", so Start all has no targets.
        for id in autostart_service_ids {
            let id = if id == "web" { default_web } else { id };
            if seen.insert(id.to_string())
                && services
                    .iter()
                    .any(|service| service.id == id && service.installed)
            {
                enabled_ids.push(id.to_string());
            }
        }

        let enabled_total = enabled_ids.len();
        let start_service_ids = enabled_ids
            .into_iter()
            .filter(|id| {
                services.iter().any(|service| {
                    service.id == *id
                        && !service.running
                        && !matches!(
                            service.state,
                            ServiceState::Starting
                                | ServiceState::Stopping
                                | ServiceState::Restarting
                        )
                })
            })
            .collect();
        Self {
            running,
            enabled_total,
            start_service_ids,
            services,
        }
    }
}

pub async fn next_service_state_event(
    receiver: &mut broadcast::Receiver<ServiceStateEvent>,
) -> Option<ServiceStateEvent> {
    loop {
        match receiver.recv().await {
            Ok(event) => return Some(event),
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub running: bool,
    #[serde(default)]
    pub state: ServiceState,
    #[serde(default)]
    pub desired_state: DesiredState,
    pub port: Option<u16>,
    /// Original configured/default port when `port` is a temporary fallback override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_port: Option<u16>,
    pub port_status: Option<PortStatusLite>,
    /// "mail" | "sql" | "document" — what kind of thing this is.
    #[serde(default)]
    pub kind: String,
    /// Service category: "web" | "database" | "cache" | "mail" | etc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Where a client connects (§62, §63): a DSN/URL, or the SMTP address for Mailpit.
    #[serde(default)]
    pub connection: Option<String>,
    /// A live TCP probe of the service's port — `None` while it isn't running (§37 health).
    #[serde(default)]
    pub healthy: Option<bool>,
    #[serde(default)]
    pub version: Option<String>,
    /// Web servers only: enabled sites it renders. Zero means it opens no listener,
    /// so a port probe there would say "not answering" about a healthy server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sites: Option<usize>,
    /// The log source that holds this service's own output, so the UI can open
    /// Logs already pointed at it instead of the app log. `None` for a web
    /// server that is not the configured default — its logs live under
    /// `web:<id>:error` and the caller has to name one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_source: Option<String>,
    /// §179: stopped by "Sleep when unused" and waiting for a connection or a manual start.
    #[serde(default)]
    pub sleeping: bool,
}

/// Everything an external DB tool needs to open a connection (§102).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionInfo {
    pub engine: String,
    pub host: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub database: Option<String>,
    /// SQLite file path.
    pub path: Option<String>,
    /// A ready-made URI for tools that take one (MongoDB Compass).
    pub uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbUser {
    pub user: String,
    pub host: String,
}

pub struct ServiceManager {
    paths: AppPaths,
    runtimes: Arc<RuntimeManager>,
    supervisor: Arc<ProcessSupervisor>,
    running: Mutex<HashMap<String, ProcessId>>,
    /// Most recent supervised process id for each service while running or after an
    /// unexpected exit, cleared on explicit stop so crashed services keep their output log.
    last_process: Mutex<HashMap<String, ProcessId>>,
    /// The last reason a Start failed for each service, kept after the failed process
    /// record is gone. A process that never spawned has no output ring to read and no
    /// row left in `running`, so without this its only trace was a log line nobody
    /// opens — the Logs page for that service showed nothing at all.
    start_failures: Mutex<HashMap<String, String>>,
    transitions: Mutex<HashMap<String, (ServiceState, usize)>>,
    status_events: broadcast::Sender<ServiceStateEvent>,
    custom: Mutex<CustomServiceStore>,
    /// Memory limits from Settings → Resources (§129), applied at start.
    limits: Mutex<crate::resources::ResourceLimits>,
    /// The web servers, listed and probed here but owned by `WebManager` — the Services
    /// page shows all three rows, and there is only ever one set of processes (§3.3).
    web: Mutex<Option<WebServers>>,
    /// Per-service operation locks so start/stop/restart serialize per service ID.
    op_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// In-flight start operations per service ID so overlapping start requests join the first one.
    in_flight_starts: Mutex<HashMap<String, InFlightServiceStart>>,
    /// Desired running/stopped state per service ID, changing only through explicit start/stop commands.
    desired_states: Mutex<HashMap<String, DesiredState>>,
    /// Per-service temporary port overrides chosen from the port-conflict dialog.
    /// Cleared on stop so the next start uses the configured port again.
    temp_ports: Mutex<HashMap<String, u16>>,
    /// User-configured custom ports persisted under `services.<id>.port` in settings.
    custom_ports: Mutex<HashMap<String, u16>>,
    /// Services that are autostarting and settling during app launch, suppressing stopped-service findings.
    startup_settling: Mutex<HashMap<String, Instant>>,
}

/// Settings are read fresh on every call, so the web rows always show current ports.
pub type WebConfigFn = Arc<dyn Fn() -> crate::web::WebConfig + Send + Sync>;
/// Sites live in `Core`, not here, so the site count is read through a handle too.
pub type DomainsFn = Arc<dyn Fn() -> Vec<crate::domain::Domain> + Send + Sync>;

/// The handle `ServiceManager` needs to answer for a web server without owning it.
#[derive(Clone)]
pub struct WebServers {
    pub web: Arc<crate::web::manager::WebManager>,
    /// Ports and the default server are settings, so they're read fresh each time.
    pub config: WebConfigFn,
    /// Which server each site belongs to, to tell "up" from "up but serving nothing".
    pub domains: DomainsFn,
}

/// Names that go into SQL as identifiers can't be bound as parameters, so they are quoted
/// rather than passed safely — which means the name must not contain the quote character of
/// the engine it is going to, and nothing a reader would be misled by.
///
/// `-` and `.` are allowed because OLS creates databases this way itself: the WordPress
/// catalog names a database after the project slug, so a project called `blog` gets
/// `blog-dev`, not `blog_dev`. Refusing those made the app unable to create, move or drop a
/// database it had made — which is exactly what an import of a WordPress site hits, since it
/// loads the name out of the site's own `wp-config.php` rather than inventing one.
pub fn is_safe_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// What a database name is allowed to hold, for the error a user actually reads.
const IDENTIFIER_HINT: &str =
    "database name must be letters, digits, '_', '-' or '.' only (max 64)";

/// Single-quoted literal for PostgreSQL, where backslashes are ordinary characters.
pub(crate) fn pg_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Escapes a value for a single-quoted SQL string literal.
pub(crate) fn sql_string(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "''"))
}

impl ServiceManager {
    pub fn new(
        paths: AppPaths,
        runtimes: Arc<RuntimeManager>,
        supervisor: Arc<ProcessSupervisor>,
    ) -> Self {
        let custom = Mutex::new(CustomServiceStore::load(&paths));
        let (status_events, _) = broadcast::channel(128);
        Self {
            paths,
            runtimes,
            supervisor,
            running: Mutex::new(HashMap::new()),
            last_process: Mutex::new(HashMap::new()),
            start_failures: Mutex::new(HashMap::new()),
            transitions: Mutex::new(HashMap::new()),
            status_events,
            custom,
            limits: Mutex::new(Default::default()),
            web: Mutex::new(None),
            op_locks: Mutex::new(HashMap::new()),
            in_flight_starts: Mutex::new(HashMap::new()),
            desired_states: Mutex::new(HashMap::new()),
            temp_ports: Mutex::new(HashMap::new()),
            custom_ports: Mutex::new(HashMap::new()),
            startup_settling: Mutex::new(HashMap::new()),
        }
    }

    pub fn subscribe_status_events(&self) -> broadcast::Receiver<ServiceStateEvent> {
        self.status_events.subscribe()
    }

    pub fn is_transitioning(&self, id: &str) -> bool {
        self.transitions.lock().unwrap().contains_key(id)
    }

    pub fn desired_state(&self, id: &str) -> DesiredState {
        self.desired_states
            .lock()
            .unwrap()
            .get(id)
            .copied()
            .unwrap_or(DesiredState::Stopped)
    }

    pub fn set_desired_state(&self, id: &str, state: DesiredState) {
        self.startup_settling.lock().unwrap().remove(id);
        self.desired_states
            .lock()
            .unwrap()
            .insert(id.to_string(), state);
    }

    pub fn set_all_desired_states(&self, state: DesiredState) {
        self.startup_settling.lock().unwrap().clear();
        let mut states = self.desired_states.lock().unwrap();
        for s in KNOWN_SERVICES {
            states.insert(s.to_string(), state);
        }
        for w in crate::web::SERVER_IDS {
            states.insert(w.to_string(), state);
        }
        for c in self.custom.lock().unwrap().list() {
            states.insert(c.id, state);
        }
    }

    pub fn init_desired_states(&self, autostart_services: &[String], default_web: &str) {
        let mut states = self.desired_states.lock().unwrap();
        let mut settling = self.startup_settling.lock().unwrap();
        states.clear();
        settling.clear();

        let settle_deadline = Instant::now() + Duration::from_secs(30);

        for id in autostart_services {
            let canonical_id = if id == "web" {
                default_web
            } else {
                id.as_str()
            };
            states.insert(canonical_id.to_string(), DesiredState::Running);
            settling.insert(canonical_id.to_string(), settle_deadline);
        }
    }

    pub fn is_startup_settling(&self, id: &str) -> bool {
        let mut settling = self.startup_settling.lock().unwrap();
        if let Some(deadline) = settling.get(id) {
            if Instant::now() < *deadline {
                return true;
            } else {
                settling.remove(id);
            }
        }
        false
    }

    pub fn finish_startup_settling(&self) {
        self.startup_settling.lock().unwrap().clear();
    }

    fn lifecycle_state(&self, id: &str, running: bool) -> ServiceState {
        if let Some((state, _)) = self.transitions.lock().unwrap().get(id) {
            return *state;
        }
        if running {
            ServiceState::Running
        } else if self.start_failures.lock().unwrap().contains_key(id) {
            ServiceState::Error
        } else {
            ServiceState::Stopped
        }
    }

    fn emit_states(&self, changes: Vec<ServiceStateChange>) {
        if !changes.is_empty() {
            let _ = self
                .status_events
                .send(ServiceStateEvent { services: changes });
        }
    }

    pub fn begin_transitions(&self, ids: &[String], state: ServiceState) {
        let mut changes = Vec::new();
        let mut transitions = self.transitions.lock().unwrap();
        for id in ids {
            if let Some((_, depth)) = transitions.get_mut(id) {
                *depth += 1;
            } else {
                transitions.insert(id.clone(), (state, 1));
                changes.push(ServiceStateChange {
                    id: id.clone(),
                    state,
                });
            }
        }
        drop(transitions);
        self.emit_states(changes);
    }

    pub fn finish_transitions(&self, ids: &[String]) {
        let mut finished = Vec::new();
        let mut transitions = self.transitions.lock().unwrap();
        for id in ids {
            let Some((_, depth)) = transitions.get_mut(id) else {
                continue;
            };
            *depth -= 1;
            if *depth == 0 {
                transitions.remove(id);
                finished.push(id.clone());
            }
        }
        drop(transitions);
        let changes = finished
            .into_iter()
            .map(|id| {
                let running = self.is_running(&id);
                let state = self.lifecycle_state(&id, running);
                ServiceStateChange { id, state }
            })
            .collect();
        self.emit_states(changes);
    }

    pub fn publish_current_state(&self, id: &str) {
        let running = self.is_running(id);
        let state = self.lifecycle_state(id, running);
        self.emit_states(vec![ServiceStateChange {
            id: id.to_string(),
            state,
        }]);
    }

    pub fn service_id_for_process(&self, process_id: ProcessId) -> Option<String> {
        self.running
            .lock()
            .unwrap()
            .iter()
            .find_map(|(id, id_process)| (*id_process == process_id).then(|| id.clone()))
            .or_else(|| {
                self.last_process
                    .lock()
                    .unwrap()
                    .iter()
                    .find_map(|(id, id_process)| (*id_process == process_id).then(|| id.clone()))
            })
    }

    fn service_lock(&self, id: &str) -> Arc<Mutex<()>> {
        self.op_locks
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    /// Adds the three web servers to this list. They keep running through
    /// `WebManager`; nothing is duplicated here.
    pub fn attach_web(
        &self,
        web: Arc<crate::web::manager::WebManager>,
        config: WebConfigFn,
        domains: DomainsFn,
    ) {
        *self.web.lock().unwrap() = Some(WebServers {
            web,
            config,
            domains,
        });
    }

    fn web_handle(&self) -> Option<WebServers> {
        self.web.lock().unwrap().clone()
    }

    /// Every web server as a service row: its effective HTTP port, a live TCP probe,
    /// and whether it is the one owning 80/443.
    ///
    /// The whole web status is computed once and shared by all three rows. Building a
    /// single row used to call `WebManager::status` per server id, and that repeats its
    /// runtime-folder scans, PHP-pool reads and port checks once per id — so listing
    /// services did that work three times over on a page the UI polls every 3s.
    pub fn web_rows(&self) -> Vec<ServiceStatus> {
        let Some(handle) = self.web_handle() else {
            return Vec::new();
        };
        let cfg = (handle.config)();
        handle
            .web
            .status(&cfg, (handle.domains)().as_slice())
            .servers
            .into_iter()
            .map(|s| {
                let id = s.id;
                // A running server with no sites of its own opens no listener, so probing
                // its port would report a perfectly healthy server as not answering.
                let healthy = s.running.then(|| {
                    s.sites == 0
                        || TcpStream::connect_timeout(
                            &([127, 0, 0, 1], s.http_port).into(),
                            Duration::from_millis(300),
                        )
                        .is_ok()
                });
                let port_status = if crate::port::port_is_free(s.http_port) {
                    PortStatusLite::Free
                } else {
                    PortStatusLite::InUse
                };
                let log_source = format!("web:{id}:error");
                ServiceStatus {
                    id: id.clone(),
                    name: s.name,
                    installed: s.installed,
                    running: s.running,
                    state: self.lifecycle_state(&id, s.running),
                    desired_state: self.desired_state(&id),
                    port: Some(s.http_port),
                    original_port: s.original_http_port,
                    port_status: Some(port_status),
                    kind: "web".into(),
                    category: Some("web".into()),
                    connection: Some(format!("http://127.0.0.1:{}", s.http_port)),
                    healthy,
                    version: None,
                    sites: Some(s.sites),
                    log_source: Some(log_source),
                    sleeping: false,
                }
            })
            .collect()
    }

    /// One web server's row, from the same single status computation as [`Self::web_rows`].
    pub fn web_status(&self, id: &str) -> Option<ServiceStatus> {
        self.web_rows().into_iter().find(|s| s.id == id)
    }

    pub fn set_limits(&self, limits: crate::resources::ResourceLimits) {
        *self.limits.lock().unwrap() = limits;
    }

    fn limit_args(&self, id: &str) -> Vec<String> {
        self.limits.lock().unwrap().service_args(id)
    }

    /// Starts a service under the CPU cap from Settings → Resources (§129).
    ///
    /// The cap is the external `cpulimit` utility in front of the real program, so the
    /// supervisor's record still names this service (`name` is kept) and `cpulimit` sits
    /// in the process tree for as long as the service runs, which is what makes stop,
    /// restart and crash recovery behave exactly as they did uncapped. A wanted cap whose
    /// utility is missing is an `Err` naming the fix — never a start that quietly runs
    /// uncapped while the UI says it is limited.
    fn start_capped(&self, spec: ProcessSpec) -> Result<ProcessId, String> {
        let limits = self.limits.lock().unwrap().clone();
        match limits.cap_process(&spec.executable, &spec.args)? {
            Some((executable, args)) => Ok(self.supervisor.start(ProcessSpec {
                executable,
                args,
                ..spec
            })),
            None => Ok(self.supervisor.start(spec)),
        }
    }

    /// The built-in services, then the user's own (§67), then the web servers.
    pub fn list(&self) -> Vec<ServiceStatus> {
        let custom: Vec<String> = self
            .custom
            .lock()
            .unwrap()
            .list()
            .into_iter()
            .map(|s| s.id)
            .collect();
        let mut out: Vec<ServiceStatus> = KNOWN_SERVICES
            .iter()
            .map(|s| s.to_string())
            .chain(custom)
            .map(|id| self.builtin_status(&id))
            .collect();
        // The web rows come from one shared status computation, and are filtered by id
        // so a custom service may not shadow a real web server.
        let taken: Vec<String> = out.iter().map(|s| s.id.clone()).collect();
        out.extend(
            self.web_rows()
                .into_iter()
                .filter(|s| !taken.contains(&s.id)),
        );
        out
    }

    // ------------------------------------------------------------ custom services (§67)

    pub fn list_custom(&self) -> Vec<CustomService> {
        self.custom.lock().unwrap().list()
    }

    pub fn save_custom(&self, service: CustomService) -> Result<CustomService, String> {
        self.custom.lock().unwrap().save(service)
    }

    /// Stops the service if it is running, then forgets its definition.
    pub fn remove_custom(&self, id: &str) -> Result<(), String> {
        // A stop that did not take is not worth blocking the delete over — the
        // definition is going away either way, and the port conflict resurfaces.
        if let Err(e) = self.stop(id) {
            tracing::warn!(service = id, %e, "service was still running when it was removed");
        }
        self.custom.lock().unwrap().remove(id)
    }

    fn custom_status(&self, def: CustomService) -> ServiceStatus {
        let running = self.is_running(&def.id);
        ServiceStatus {
            installed: std::path::Path::new(&def.executable).is_file(),
            running,
            state: self.lifecycle_state(&def.id, running),
            desired_state: self.desired_state(&def.id),
            port: def.port,
            original_port: None,
            port_status: def.port.map(|p| {
                if port_is_free(p) {
                    PortStatusLite::Free
                } else {
                    PortStatusLite::InUse
                }
            }),
            kind: "custom".into(),
            category: def.category.clone(),
            connection: def.port.map(|p| format!("127.0.0.1:{p}")),
            healthy: if running {
                def.port.and_then(|p| custom_service::probe(p, &def.health))
            } else {
                None
            },
            version: None,
            sites: None,
            id: def.id.clone(),
            name: def.name,
            log_source: Some(format!("service:{}", def.id)),
            sleeping: false,
        }
    }

    fn start_custom(&self, def: &CustomService) -> Result<ProcessId, String> {
        if !std::path::Path::new(&def.executable).is_file() {
            return Err(format!("{} no longer exists", def.executable));
        }
        if let Some(port) = def.port.filter(|p| !port_is_free(*p)) {
            return Err(format!(
                "port {port} is already in use, so {} can't start",
                def.name
            ));
        }
        self.start_capped(ProcessSpec {
            name: def.name.clone(),
            executable: def.executable.clone(),
            args: def.args.clone(),
            cwd: def.cwd.clone().filter(|c| !c.is_empty()),
            env: def.env.clone(),
            restart: def
                .restart_on_crash
                .then_some(crate::process::RestartPolicy {
                    max_retries: 3,
                    delay_ms: 2000,
                }),
        })
    }

    /// Drops bookkeeping for services whose process is gone. A service that exits
    /// or crashes on its own used to stay "running" forever, because only
    /// `stop`/`mark_stopped` cleared the map — the tray/taskbar mark and the
    /// Services page then reported a server that was long gone (§122).
    fn prune_finished(&self) {
        let stale: Vec<ProcessId> = self
            .running
            .lock()
            .unwrap()
            .values()
            .copied()
            .filter(|process_id| !self.supervisor.is_alive(*process_id))
            .collect();
        if stale.is_empty() {
            return;
        }
        tracing::debug!(
            count = stale.len(),
            "cleared finished services from the running map"
        );
        self.running
            .lock()
            .unwrap()
            .retain(|_, process_id| !stale.contains(process_id));
    }

    pub fn is_running(&self, id: &str) -> bool {
        if let Some(handle) = self.web_handle() {
            if crate::web::SERVER_IDS.contains(&id) {
                return handle.web.is_running_id(id);
            }
        }
        self.prune_finished();
        let map = self.running.lock().unwrap();
        map.contains_key(id)
    }

    /// True when the service process is alive AND (if it has a port) listening on its port.
    pub fn is_running_and_ready(&self, id: &str) -> bool {
        if let Some(handle) = self.web_handle() {
            if crate::web::SERVER_IDS.contains(&id) {
                let cfg = (handle.config)();
                let domains = (handle.domains)();
                return handle.web.is_ready(id, &cfg, &domains);
            }
        }
        if !self.is_running(id) {
            return false;
        }
        self.is_service_port_ready(id)
    }

    fn is_service_port_ready(&self, id: &str) -> bool {
        if custom_service::is_custom_id(id) {
            let def = self.custom.lock().unwrap().get(id);
            return match def.and_then(|d| d.port.map(|p| (p, d.health))) {
                Some((port, health)) => custom_service::probe(port, &health).unwrap_or_else(|| {
                    TcpStream::connect_timeout(
                        &([127, 0, 0, 1], port).into(),
                        Duration::from_millis(300),
                    )
                    .is_ok()
                }),
                None => true,
            };
        }
        match self.effective_port(id) {
            Some(port) => TcpStream::connect_timeout(
                &([127, 0, 0, 1], port).into(),
                Duration::from_millis(300),
            )
            .is_ok(),
            None => true,
        }
    }

    /// The process backing a running service, so the Logs page can read its
    /// output. `None` while it is stopped — the process is gone with its output.
    pub fn process_id(&self, id: &str) -> Option<ProcessId> {
        self.prune_finished();
        self.running.lock().unwrap().get(id).copied()
    }

    /// Returns the running process id, or the last process id if the service exited
    /// unexpectedly without an explicit stop.
    pub fn recent_process_id(&self, id: &str) -> Option<ProcessId> {
        self.process_id(id)
            .or_else(|| self.last_process.lock().unwrap().get(id).copied())
    }

    /// Is anything running at all? A couple of locks with no port probes, so
    /// callers like the tray/taskbar status icon can poll it cheaply (§122).
    pub fn any_running(&self) -> bool {
        self.prune_finished();
        let busy = !self.running.lock().unwrap().is_empty();
        if busy {
            return true;
        }
        self.web_handle().is_some_and(|h| {
            crate::web::SERVER_IDS
                .iter()
                .any(|id| h.web.is_running_id(id))
        })
    }

    pub fn status(&self, id: &str) -> ServiceStatus {
        if crate::web::SERVER_IDS.contains(&id) {
            if let Some(st) = self.web_status(id) {
                return st;
            }
        }
        self.builtin_status(id)
    }

    /// A non-web service's row. Split out of [`Self::status`] so listing the built-in
    /// services never asks the web manager about a server that isn't one.
    fn builtin_status(&self, id: &str) -> ServiceStatus {
        if custom_service::is_custom_id(id) {
            let def = self.custom.lock().unwrap().get(id);
            return match def {
                Some(def) => self.custom_status(def),
                None => ServiceStatus {
                    id: id.to_string(),
                    name: id.to_string(),
                    installed: false,
                    running: false,
                    state: self.lifecycle_state(id, false),
                    desired_state: self.desired_state(id),
                    port: None,
                    original_port: None,
                    port_status: None,
                    kind: "custom".into(),
                    category: None,
                    connection: None,
                    healthy: None,
                    version: None,
                    sites: None,
                    log_source: Some(format!("service:{id}")),
                    sleeping: false,
                },
            };
        }
        let versions = self.runtimes.installed_versions(id);
        let installed = !versions.is_empty();
        let running = self.is_running(id);
        let port = self.effective_port(id);
        let original_port = self.original_port_if_temp(id);
        ServiceStatus {
            id: id.to_string(),
            name: self
                .runtimes
                .display_name(id)
                .unwrap_or_else(|| id.to_string()),
            installed,
            running,
            state: self.lifecycle_state(id, running),
            desired_state: self.desired_state(id),
            port,
            original_port,
            // Only free/in-use matters here, so skip the netstat/tasklist owner lookup.
            port_status: port.map(|p| {
                if port_is_free(p) {
                    PortStatusLite::Free
                } else {
                    PortStatusLite::InUse
                }
            }),
            kind: kind_of(id).to_string(),
            category: category_of(id).map(str::to_string),
            connection: installed
                .then(|| connection_string_for(id, port, self.effective_mailpit_smtp_port()))
                .flatten(),
            healthy: running.then(|| {
                port.is_some_and(|p| {
                    TcpStream::connect_timeout(
                        &([127, 0, 0, 1], p).into(),
                        Duration::from_millis(300),
                    )
                    .is_ok()
                })
            }),
            version: versions.into_iter().next(),
            sites: None,
            log_source: Some(format!("service:{id}")),
            sleeping: false,
        }
    }

    /// §61–68 / §101 one-click "Start". Each service needs a different command line, so
    /// this dispatches to a per-service starter — the shared part (recording the
    /// resulting `ProcessId`, coalescing concurrent starts, and waiting for readiness)
    /// lives here once.
    ///
    /// Waits for the spawn to be decided and the service port to become ready, so a
    /// process that never starts or exits early is an `Err` with the OS/log reason
    /// rather than a success the UI then shows as a status that silently reverted.
    pub fn start(&self, id: &str) -> Result<ProcessId, String> {
        if let Some(handle) = self.web_handle() {
            if crate::web::SERVER_IDS.contains(&id) {
                let cfg = (handle.config)();
                let domains = (handle.domains)();
                if handle.web.is_ready(id, &cfg, &domains) {
                    self.clear_start_failure(id);
                    return Ok(handle.web.running_pid(id).unwrap_or(ProcessId(0)));
                }
            }
        }
        if self.is_running_and_ready(id) {
            self.clear_start_failure(id);
            return Ok(self.process_id(id).unwrap_or(ProcessId(0)));
        }
        let ids = [id.to_string()];
        self.begin_transitions(&ids, ServiceState::Starting);
        let result = self.start_inner_operation(id);
        self.finish_transitions(&ids);
        result
    }

    fn start_inner_operation(&self, id: &str) -> Result<ProcessId, String> {
        let inflight = {
            let mut map = self.in_flight_starts.lock().unwrap();
            if let Some(existing) = map.get(id).cloned() {
                drop(map);
                let (lock, cvar) = &*existing;
                let mut guard = lock.lock().unwrap();
                while guard.is_none() {
                    guard = cvar.wait(guard).unwrap();
                }
                return match guard.clone().unwrap() {
                    Ok(pid) => Ok(pid),
                    Err(e) => {
                        if self.is_running_and_ready(id) {
                            self.clear_start_failure(id);
                            Ok(self.process_id(id).unwrap_or(ProcessId(0)))
                        } else {
                            Err(e)
                        }
                    }
                };
            }
            let entry: InFlightServiceStart = Arc::new((Mutex::new(None), Condvar::new()));
            map.insert(id.to_string(), entry.clone());
            entry
        };

        let result = {
            let op_lock = self.service_lock(id);
            let _op_guard = op_lock.lock().unwrap();
            self.start_inner(id)
        };

        let final_result = match result {
            Ok(pid) => {
                self.clear_start_failure(id);
                Ok(pid)
            }
            Err(reason) => {
                if self.is_running_and_ready(id) {
                    self.clear_start_failure(id);
                    Ok(self.process_id(id).unwrap_or(ProcessId(0)))
                } else {
                    self.record_start_failure(id, reason.clone());
                    Err(reason)
                }
            }
        };

        {
            let (lock, cvar) = &*inflight;
            *lock.lock().unwrap() = Some(final_result.clone());
            cvar.notify_all();
        }
        self.in_flight_starts.lock().unwrap().remove(id);

        final_result
    }

    fn start_inner(&self, id: &str) -> Result<ProcessId, String> {
        if let Some(handle) = self.web_handle() {
            if crate::web::SERVER_IDS.contains(&id) {
                let cfg = (handle.config)();
                let domains = (handle.domains)();
                if handle.web.is_ready(id, &cfg, &domains) {
                    self.clear_start_failure(id);
                    return Ok(handle.web.running_pid(id).unwrap_or(ProcessId(0)));
                }
                let res = handle.web.start_server(id, &cfg).map_err(|e| e.to_string());
                if res.is_err() && handle.web.is_ready(id, &cfg, &domains) {
                    self.clear_start_failure(id);
                    return Ok(handle.web.running_pid(id).unwrap_or(ProcessId(0)));
                }
                res?;
                return Ok(handle.web.running_pid(id).unwrap_or(ProcessId(0)));
            }
        }
        if self.is_running_and_ready(id) {
            self.clear_start_failure(id);
            return Ok(self.process_id(id).unwrap_or(ProcessId(0)));
        }
        if self.is_running(id) {
            let deadline = Instant::now() + service_ready_timeout(id);
            while Instant::now() < deadline {
                if self.is_running_and_ready(id) {
                    self.clear_start_failure(id);
                    return Ok(self.process_id(id).unwrap_or(ProcessId(0)));
                }
                if !self.is_running(id) {
                    break;
                }
                std::thread::sleep(SERVICE_READY_POLL_INTERVAL);
            }
            if self.is_running_and_ready(id) {
                self.clear_start_failure(id);
                return Ok(self.process_id(id).unwrap_or(ProcessId(0)));
            }
        }
        if custom_service::is_custom_id(id) {
            let def = self
                .custom
                .lock()
                .unwrap()
                .get(id)
                .ok_or_else(|| format!("unknown service: {id}"))?;
            let started = self.start_custom(&def)?;
            let process_id = self.track_start(id, started)?;
            return Ok(process_id);
        }
        let version = self
            .runtimes
            .installed_versions(id)
            .into_iter()
            .next()
            .ok_or_else(|| {
                format!("{id} is not installed — install it from the Runtimes page first")
            })?;

        let display_name = self
            .runtimes
            .display_name(id)
            .unwrap_or_else(|| id.to_string());
        if let Some(port) = self.effective_port(id).filter(|p| !port_is_free(*p)) {
            if self.is_running_and_ready(id) {
                self.clear_start_failure(id);
                return Ok(self.process_id(id).unwrap_or(ProcessId(0)));
            }
            if !matches!(
                crate::port::try_reap_own_ols_orphan(port, &self.paths),
                Ok(true)
            ) {
                let reason = self.describe_port_conflict(port, &display_name);
                return Err(reason);
            }
        }
        if id == "mailpit" {
            let smtp_port = self.effective_mailpit_smtp_port();
            if !port_is_free(smtp_port)
                && !matches!(
                    crate::port::try_reap_own_ols_orphan(smtp_port, &self.paths),
                    Ok(true)
                )
            {
                let reason = self.describe_port_conflict(smtp_port, &display_name);
                return Err(reason);
            }
        }

        let started = match id {
            "mailpit" => self.start_mailpit(&version),
            "mariadb" => self.start_mariadb(&version),
            "mysql" => self.start_mysql(&version),
            "postgres" => self.start_postgres(&version),
            "mongodb" => self.start_mongodb(&version),
            "redis" => self.start_redis(&version),
            "memcached" => self.start_memcached(&version),
            other => return Err(format!("unknown service: {other}")),
        };
        match started {
            Ok(process_id) => self.track_start(id, process_id),
            Err(reason) => Err(reason),
        }
    }

    /// Temporarily overrides the listening port for `id` until it is stopped.
    pub fn set_temp_port(&self, id: &str, port: Option<u16>) {
        let configured = self.configured_port(id);
        let mut map = self.temp_ports.lock().unwrap();
        match port {
            Some(p) if configured != Some(p) => {
                map.insert(id.to_string(), p);
                if id == "mailpit" {
                    if let Some(smtp) =
                        crate::port::next_available_port_excluding(mailpit_smtp_port(), &[p])
                    {
                        map.insert("mailpit_smtp".to_string(), smtp);
                    }
                }
            }
            _ => {
                map.remove(id);
                if id == "mailpit" {
                    map.remove("mailpit_smtp");
                }
            }
        }
    }

    pub fn sync_custom_ports(&self, ports: HashMap<String, u16>) {
        let mut map = self.custom_ports.lock().unwrap();
        *map = ports
            .into_iter()
            .filter(|(id, p)| *p >= 1 && primary_port(id).is_some() && primary_port(id) != Some(*p))
            .collect();
    }

    pub fn validate_custom_port(&self, id: &str, port: Option<u16>) -> Result<u16, String> {
        let default = primary_port(id)
            .ok_or_else(|| format!("Custom ports are not supported for service '{id}'."))?;
        if let Some(0) = port {
            return Err("Port must be between 1 and 65535.".into());
        }
        let effective = port.unwrap_or(default);
        for &other in KNOWN_SERVICES {
            if other != id && self.configured_port(other) == Some(effective) {
                return Err(format!(
                    "Port {effective} is already assigned to {other}. Choose another port."
                ));
            }
        }
        Ok(default)
    }

    pub fn set_custom_port(&self, id: &str, port: Option<u16>) -> Result<(), String> {
        let default = self.validate_custom_port(id, port)?;
        match port {
            Some(p) if p != default => {
                self.custom_ports.lock().unwrap().insert(id.to_string(), p);
            }
            _ => {
                self.custom_ports.lock().unwrap().remove(id);
            }
        }
        self.temp_ports.lock().unwrap().remove(id);
        Ok(())
    }

    pub fn configured_port(&self, id: &str) -> Option<u16> {
        self.custom_ports
            .lock()
            .unwrap()
            .get(id)
            .copied()
            .or_else(|| primary_port(id))
    }

    pub fn effective_mailpit_smtp_port(&self) -> u16 {
        self.temp_ports
            .lock()
            .unwrap()
            .get("mailpit_smtp")
            .copied()
            .unwrap_or_else(mailpit_smtp_port)
    }

    pub fn effective_port(&self, id: &str) -> Option<u16> {
        self.temp_ports
            .lock()
            .unwrap()
            .get(id)
            .copied()
            .or_else(|| self.configured_port(id))
    }

    fn original_port_if_temp(&self, id: &str) -> Option<u16> {
        let temp = self.temp_ports.lock().unwrap().get(id).copied()?;
        let original = self.configured_port(id)?;
        (temp != original).then_some(original)
    }

    fn describe_port_conflict(&self, port: u16, display_name: &str) -> String {
        let info = crate::port::inspect_port_conflict(port, &self.paths);
        if info.held_by_other_ols_user || info.held_by_other_user {
            return info.message;
        }
        match info.status {
            crate::port::PortStatus::InUse {
                pid: Some(pid),
                process_name: Some(name),
            } => format!(
                "Port {port} is already in use by {name} (PID {pid}), so {display_name} can't start"
            ),
            crate::port::PortStatus::InUse {
                pid: None,
                process_name: Some(name),
            } => format!("Port {port} is already in use by {name}, so {display_name} can't start"),
            _ => format!(
                "Port {port} is already in use by another program, so {display_name} can't start"
            ),
        }
    }

    /// Records a freshly started process, waits for spawn, and polls for readiness
    /// (process alive AND listening on its port) every 300ms up to the per-service
    /// readiness timeout (~30s default, 45s for SQL servers).
    fn track_start(&self, id: &str, process_id: ProcessId) -> Result<ProcessId, String> {
        match self
            .supervisor
            .wait_for_spawn(process_id, Duration::from_millis(5000))
        {
            Ok(()) => {
                self.running
                    .lock()
                    .unwrap()
                    .insert(id.to_string(), process_id);
                self.last_process
                    .lock()
                    .unwrap()
                    .insert(id.to_string(), process_id);

                let timeout = service_ready_timeout(id);
                let deadline = Instant::now() + timeout;
                loop {
                    if !self.supervisor.is_alive(process_id) {
                        self.running.lock().unwrap().remove(id);
                        if self.is_running_and_ready(id) {
                            self.start_failures.lock().unwrap().remove(id);
                            return Ok(self.process_id(id).unwrap_or(process_id));
                        }
                        let detail = self.extract_exit_reason(process_id);
                        tracing::error!(service = id, %detail, "service exited before becoming ready");
                        return Err(format!("{id} failed to start: {detail}"));
                    }
                    if self.is_service_port_ready(id) {
                        self.start_failures.lock().unwrap().remove(id);
                        if let Some(port) = self.effective_port(id) {
                            if let Some(os_pid) = self
                                .supervisor
                                .snapshot()
                                .into_iter()
                                .find(|p| p.id == process_id)
                                .and_then(|p| p.pid)
                            {
                                crate::port::record_active_port(&self.paths, port, os_pid, id);
                                if id == "mailpit" {
                                    crate::port::record_active_port(
                                        &self.paths,
                                        self.effective_mailpit_smtp_port(),
                                        os_pid,
                                        "mailpit_smtp",
                                    );
                                }
                            }
                        }
                        return Ok(process_id);
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(SERVICE_READY_POLL_INTERVAL);
                }

                if self.is_running_and_ready(id) {
                    self.start_failures.lock().unwrap().remove(id);
                    return Ok(process_id);
                }

                self.supervisor.stop(process_id);
                let _ = self
                    .supervisor
                    .wait_for_exit(process_id, Duration::from_secs(3));
                self.running.lock().unwrap().remove(id);
                let detail = self.extract_exit_reason(process_id);
                let reason = if detail.is_empty() {
                    format!("{id} did not become ready within {}s", timeout.as_secs())
                } else {
                    format!(
                        "{id} did not become ready within {}s: {detail}",
                        timeout.as_secs()
                    )
                };
                tracing::error!(service = id, %reason, "service readiness timed out");
                Err(reason)
            }
            Err(reason) => {
                // The record is already terminal `Failed` and owns no PID, so there is
                // nothing to kill — and `stop` would overwrite that state with `Stopping`.
                self.running.lock().unwrap().remove(id);
                self.last_process.lock().unwrap().remove(id);
                tracing::error!(service = id, %reason, "service failed to start");
                Err(format!("{id} could not be started: {reason}"))
            }
        }
    }

    fn extract_exit_reason(&self, process_id: ProcessId) -> String {
        let exit_code = self
            .supervisor
            .snapshot()
            .into_iter()
            .find(|p| p.id == process_id)
            .and_then(|p| p.exit_code);
        let lines = self.supervisor.recent_output(process_id);
        match (exit_code, explaining_line(&lines)) {
            (Some(code), Some(line)) => format!("Exit code {code}: {line}"),
            (Some(code), None) => format!("Exit code {code}"),
            (None, Some(line)) => line,
            (None, None) => "process exited unexpectedly".to_string(),
        }
    }

    /// Why the last Start of this service failed, if it did. Survives the failed process
    /// record, so the Logs page can still say why.
    pub fn last_start_failure(&self, id: &str) -> Option<String> {
        self.start_failures.lock().unwrap().get(id).cloned()
    }

    pub fn record_start_failure(&self, id: &str, reason: impl Into<String>) {
        self.start_failures
            .lock()
            .unwrap()
            .insert(id.to_string(), reason.into());
    }

    pub fn clear_start_failure(&self, id: &str) {
        self.start_failures.lock().unwrap().remove(id);
    }

    /// Stops a service and waits for the process to actually be gone and its port released.
    /// Serialized per service ID so a subsequent `start` waits for the stop to finish.
    pub fn stop(&self, id: &str) -> Result<(), String> {
        let ids = [id.to_string()];
        self.begin_transitions(&ids, ServiceState::Stopping);
        let result = self.stop_inner(id);
        self.finish_transitions(&ids);
        result
    }

    fn stop_inner(&self, id: &str) -> Result<(), String> {
        let op_lock = self.service_lock(id);
        let _op_guard = op_lock.lock().unwrap();
        if let Some(handle) = self.web_handle() {
            if crate::web::SERVER_IDS.contains(&id) {
                handle.web.stop_server(id);
                self.clear_start_failure(id);
                return Ok(());
            }
        }
        self.last_process.lock().unwrap().remove(id);
        let Some(process_id) = self.running.lock().unwrap().remove(id) else {
            let mut temp = self.temp_ports.lock().unwrap();
            temp.remove(id);
            if id == "mailpit" {
                temp.remove("mailpit_smtp");
            }
            return Ok(());
        };
        let active_port = self.effective_port(id);
        self.supervisor.stop(process_id);
        self.start_failures.lock().unwrap().remove(id);
        if self
            .supervisor
            .wait_for_exit(process_id, Duration::from_secs(10))
        {
            let mut temp = self.temp_ports.lock().unwrap();
            temp.remove(id);
            let old_smtp = if id == "mailpit" {
                temp.remove("mailpit_smtp")
            } else {
                None
            };
            drop(temp);
            if id == "mailpit" {
                crate::port::clear_active_port(
                    &self.paths,
                    old_smtp.unwrap_or_else(mailpit_smtp_port),
                );
            }
            if let Some(port) = active_port.or_else(|| {
                custom_service::is_custom_id(id)
                    .then(|| self.custom.lock().unwrap().get(id).and_then(|d| d.port))
                    .flatten()
            }) {
                crate::port::clear_active_port(&self.paths, port);
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline && !port_is_free(port) {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            return Ok(());
        }
        Err(format!(
            "{id} did not stop within 10s — it is still running"
        ))
    }

    /// Called when the caller already knows the process exited (e.g. after seeing a
    /// `ProcessEvent::StateChanged` to a terminal state) — keeps `running` accurate
    /// without this manager needing its own event subscription.
    pub fn mark_stopped(&self, id: &str) {
        let port = self.effective_port(id);
        self.running.lock().unwrap().remove(id);
        self.last_process.lock().unwrap().remove(id);
        self.temp_ports.lock().unwrap().remove(id);
        let old_smtp = if id == "mailpit" {
            self.temp_ports.lock().unwrap().remove("mailpit_smtp")
        } else {
            None
        };
        if let Some(p) = port {
            crate::port::clear_active_port(&self.paths, p);
        }
        if id == "mailpit" {
            crate::port::clear_active_port(&self.paths, old_smtp.unwrap_or_else(mailpit_smtp_port));
        }
    }

    fn start_mailpit(&self, version: &str) -> Result<ProcessId, String> {
        let binary = self
            .runtimes
            .binary_path("mailpit", version)
            .ok_or("mailpit.exe missing on disk")?;
        let db_file = self.paths.services_dir().join("mailpit").join("mailpit.db");
        std::fs::create_dir_all(db_file.parent().unwrap()).map_err(|e| e.to_string())?;

        let mut args = mailpit_args(&db_file);
        let temp_ports = {
            let map = self.temp_ports.lock().unwrap();
            map.get("mailpit").copied().map(|port| {
                let smtp = map
                    .get("mailpit_smtp")
                    .copied()
                    .unwrap_or_else(mailpit_smtp_port);
                (port, smtp)
            })
        };
        if let Some((port, smtp_port)) = temp_ports {
            args.push("-l".into());
            args.push(format!("127.0.0.1:{port}"));
            args.push("-s".into());
            args.push(format!("127.0.0.1:{smtp_port}"));
        }
        self.start_capped(ProcessSpec {
            name: "Mailpit".into(),
            executable: binary.display().to_string(),
            args,
            cwd: None,
            env: vec![],
            restart: None,
        })
    }

    /// MariaDB (§31, Stage 10): the MySQL-compatible server, on the standard 3306.
    fn start_mariadb(&self, version: &str) -> Result<ProcessId, String> {
        let install_dir = self.runtimes.install_dir("mariadb", version);
        let mariadbd = install_dir.join("bin").join("mariadbd.exe");
        if !mariadbd.is_file() {
            return Err("mariadbd.exe missing on disk".into());
        }
        let mariadb_dir = self.paths.services_dir().join("mariadb");
        let legacy_data = mariadb_dir.join("data");
        let series = version.split('.').take(2).collect::<Vec<_>>().join(".");
        let data_dir = if version.starts_with("11.4.") && legacy_data.exists() {
            legacy_data
        } else {
            mariadb_dir.join(series).join("data")
        };

        if !data_dir.exists() {
            // The installer makes the data folder itself but not the folders above it.
            std::fs::create_dir_all(data_dir.parent().unwrap()).map_err(|e| e.to_string())?;
            let installer = install_dir.join("bin").join("mariadb-install-db.exe");
            let init = run_capture(
                &installer,
                &[format!("--datadir={}", data_dir.display())],
                Some(&install_dir),
                &[],
                Duration::from_secs(120),
            );
            if !init.success() {
                let _ = std::fs::remove_dir_all(&data_dir);
                return Err(format!("mariadb-install-db failed: {}", init.combined()));
            }
        }

        let port = self.effective_port("mariadb").unwrap();
        let mut base_args = vec![
            format!("--datadir={}", data_dir.display()),
            format!("--port={}", port),
            "--bind-address=127.0.0.1".to_string(),
            "--console".to_string(),
        ];
        base_args.extend(self.limit_args("mariadb"));

        let start_server = |skip_grant: bool| -> Result<ProcessId, String> {
            let mut args = base_args.clone();
            if skip_grant {
                args.push("--skip-grant-tables".to_string());
            }
            self.start_capped(ProcessSpec {
                name: "MariaDB".into(),
                executable: mariadbd.display().to_string(),
                args,
                cwd: Some(install_dir.display().to_string()),
                env: vec![],
                restart: None,
            })
        };

        let wait_for_ready = |id: ProcessId| -> bool {
            let _ = self.supervisor.wait_for_spawn(id, Duration::from_secs(5));
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(30) {
                if !self.supervisor.is_alive(id) {
                    return false;
                }
                if !port_is_free(port) && self.run_sql("mariadb", "SELECT 1").is_ok() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            false
        };

        let normal_id = start_server(false)?;
        if wait_for_ready(normal_id) {
            // root@127.0.0.1 with no password already works.
            return Ok(normal_id);
        }

        if !self.supervisor.is_alive(normal_id) {
            let detail = self.extract_exit_reason(normal_id);
            let lower = detail.to_ascii_lowercase();
            let locked_or_denied = lower.contains("can't lock")
                || lower.contains("unable to lock")
                || lower.contains("errno: 11")
                || lower.contains("another mysqld")
                || lower.contains("already running")
                || lower.contains("access is denied")
                || lower.contains("in use");
            if locked_or_denied {
                return Err(format!(
                    "MariaDB cannot start a second instance on the shared data folder while another account's MariaDB is running: {detail}"
                ));
            }
            if !detail.is_empty() {
                return Err(format!("MariaDB exited before becoming ready: {detail}"));
            }
        }

        // root can't connect passwordless over TCP (e.g. auth_socket or a prior
        // provisioning without TCP grants). Bootstrap with --skip-grant-tables to
        // fix root's auth, then restart normally.
        self.supervisor.stop(normal_id);
        let _ = self
            .supervisor
            .wait_for_exit(normal_id, Duration::from_secs(10));

        let bootstrap_id = start_server(true)?;
        if !wait_for_ready(bootstrap_id) {
            self.supervisor.stop(bootstrap_id);
            let _ = self
                .supervisor
                .wait_for_exit(bootstrap_id, Duration::from_secs(10));
            return Err("mariadb did not become ready during bootstrap".into());
        }

        for sql in [
            "ALTER USER IF EXISTS 'root'@'localhost' IDENTIFIED BY '';",
            "CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY '';",
            "GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;",
            "FLUSH PRIVILEGES;",
        ] {
            if let Err(err) = self.run_sql("mariadb", sql) {
                tracing::warn!(error = %err, sql = %sql, "mariadb bootstrap auth statement failed");
            }
        }

        self.supervisor.stop(bootstrap_id);
        let _ = self
            .supervisor
            .wait_for_exit(bootstrap_id, Duration::from_secs(10));

        let fixed_id = start_server(false)?;
        if wait_for_ready(fixed_id) {
            Ok(fixed_id)
        } else {
            self.supervisor.stop(fixed_id);
            let _ = self
                .supervisor
                .wait_for_exit(fixed_id, Duration::from_secs(10));
            Err("mariadb did not become ready after root auth fix".into())
        }
    }

    /// Oracle MySQL (§31): runs on port 3307 by default so it can coexist with MariaDB.
    fn start_mysql(&self, version: &str) -> Result<ProcessId, String> {
        let install_dir = self.runtimes.install_dir("mysql", version);
        let mysqld = install_dir.join("bin").join("mysqld.exe");
        if !mysqld.is_file() {
            return Err("mysqld.exe missing on disk".into());
        }
        let mysql_dir = self.paths.services_dir().join("mysql");
        let series = version.split('.').take(2).collect::<Vec<_>>().join(".");
        let data_dir = mysql_dir.join(series).join("data");

        if !data_dir.exists() {
            std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
            let init = run_capture(
                &mysqld,
                &[
                    "--initialize-insecure".to_string(),
                    format!("--basedir={}", install_dir.display()),
                    format!("--datadir={}", data_dir.display()),
                ],
                Some(&install_dir),
                &[],
                Duration::from_secs(120),
            );
            if !init.success() {
                let _ = std::fs::remove_dir_all(&data_dir);
                return Err(format!(
                    "mysqld --initialize-insecure failed: {}",
                    init.combined()
                ));
            }
        }

        let port = self.effective_port("mysql").unwrap();
        let mut base_args = vec![
            format!("--basedir={}", install_dir.display()),
            format!("--datadir={}", data_dir.display()),
            format!("--port={port}"),
            "--bind-address=127.0.0.1".to_string(),
            "--console".to_string(),
        ];
        base_args.extend(self.limit_args("mysql"));

        let start_server = |init_file: Option<&std::path::Path>| -> Result<ProcessId, String> {
            let mut args = base_args.clone();
            if let Some(f) = init_file {
                args.push(format!("--init-file={}", f.display()));
            }
            self.start_capped(ProcessSpec {
                name: "MySQL".into(),
                executable: mysqld.display().to_string(),
                args,
                cwd: Some(install_dir.display().to_string()),
                env: vec![],
                restart: None,
            })
        };

        let wait_for_ready = |id: ProcessId| -> bool {
            let _ = self.supervisor.wait_for_spawn(id, Duration::from_secs(5));
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(30) {
                if !self.supervisor.is_alive(id) {
                    return false;
                }
                if !port_is_free(port) && self.run_sql("mysql", "SELECT 1").is_ok() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            false
        };

        let normal_id = start_server(None)?;
        if wait_for_ready(normal_id) {
            return Ok(normal_id);
        }

        if !self.supervisor.is_alive(normal_id) {
            let detail = self.extract_exit_reason(normal_id);
            let lower = detail.to_ascii_lowercase();
            let locked_or_denied = lower.contains("can't lock")
                || lower.contains("unable to lock")
                || lower.contains("errno: 11")
                || lower.contains("another mysqld")
                || lower.contains("already running")
                || lower.contains("access is denied")
                || lower.contains("in use");
            if locked_or_denied {
                return Err(format!(
                    "MySQL cannot start a second instance on the shared data folder while another account's MySQL is running: {detail}"
                ));
            }
            if !detail.is_empty() {
                return Err(format!("MySQL exited before becoming ready: {detail}"));
            }
        }

        // `--initialize-insecure` creates `'root'@'localhost'`; add `'root'@'127.0.0.1'`
        // via `--init-file` so loopback TCP connections work without a password.
        self.supervisor.stop(normal_id);
        let _ = self
            .supervisor
            .wait_for_exit(normal_id, Duration::from_secs(10));

        let init_sql_path = mysql_dir.join("bootstrap-root.sql");
        let init_sql = "CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY '';\n\
                        GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;\n\
                        FLUSH PRIVILEGES;\n";
        std::fs::write(&init_sql_path, init_sql).map_err(|e| e.to_string())?;
        let boot_id = start_server(Some(&init_sql_path));
        let ready = boot_id.as_ref().is_ok_and(|id| wait_for_ready(*id));
        let _ = std::fs::remove_file(&init_sql_path);
        match boot_id {
            Ok(id) if ready => Ok(id),
            Ok(id) => {
                self.supervisor.stop(id);
                let _ = self.supervisor.wait_for_exit(id, Duration::from_secs(10));
                Err("mysql did not become ready after root auth bootstrap".into())
            }
            Err(e) => Err(e),
        }
    }

    /// MongoDB (§31, Stage 10): connection info, logs (process output), health (port probe).
    fn start_mongodb(&self, version: &str) -> Result<ProcessId, String> {
        let mongod = self
            .runtimes
            .binary_path("mongodb", version)
            .ok_or("mongod.exe missing on disk")?;
        let data_dir = self.paths.services_dir().join("mongodb").join("data");
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;

        self.start_capped(ProcessSpec {
            name: "MongoDB".into(),
            executable: mongod.display().to_string(),
            args: vec![
                "--dbpath".into(),
                data_dir.display().to_string(),
                "--bind_ip".into(),
                "127.0.0.1".into(),
                "--port".into(),
                self.effective_port("mongodb").unwrap().to_string(),
            ]
            .into_iter()
            .chain(self.limit_args("mongodb"))
            .collect(),
            cwd: None,
            env: vec![],
            restart: None,
        })
    }

    /// PostgreSQL (§31, Stage 5). Trust authentication on loopback only: fine for a local dev
    /// tool, and the server never listens on another interface (§138).
    fn start_postgres(&self, version: &str) -> Result<ProcessId, String> {
        let install_dir = self.runtimes.install_dir("postgres", version);
        let bin = install_dir.join("bin");
        let postgres = bin.join("postgres.exe");
        if !postgres.is_file() {
            return Err("postgres.exe missing on disk".into());
        }
        let data_dir = self.paths.services_dir().join("postgres").join("data");

        // First run only: `initdb` creates the cluster and a `postgres` superuser.
        if !data_dir.join("PG_VERSION").is_file() {
            std::fs::create_dir_all(data_dir.parent().unwrap()).map_err(|e| e.to_string())?;
            let init = run_capture(
                &bin.join("initdb.exe"),
                &[
                    "-D".to_string(),
                    data_dir.display().to_string(),
                    "-U".to_string(),
                    "postgres".to_string(),
                    "-A".to_string(),
                    "trust".to_string(),
                    "-E".to_string(),
                    "UTF8".to_string(),
                ],
                Some(&install_dir),
                &[],
                Duration::from_secs(180),
            );
            if !init.success() {
                let _ = std::fs::remove_dir_all(&data_dir);
                return Err(format!("initdb failed: {}", init.combined()));
            }
        }

        self.start_capped(ProcessSpec {
            name: "PostgreSQL".into(),
            executable: postgres.display().to_string(),
            args: vec![
                "-D".into(),
                data_dir.display().to_string(),
                "-p".into(),
                self.effective_port("postgres").unwrap().to_string(),
                "-c".into(),
                "listen_addresses=127.0.0.1".into(),
            ]
            .into_iter()
            .chain(self.limit_args("postgres"))
            .collect(),
            cwd: Some(install_dir.display().to_string()),
            env: vec![],
            restart: None,
        })
    }

    /// Redis (§31, Stage 5), from the community Windows build. Loopback only, snapshots go to
    /// the service's own data directory (the process's working directory).
    fn start_redis(&self, version: &str) -> Result<ProcessId, String> {
        let server = self
            .runtimes
            .binary_path("redis", version)
            .ok_or("redis-server.exe missing on disk")?;
        let data_dir = self.paths.services_dir().join("redis").join("data");
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;

        self.start_capped(ProcessSpec {
            name: "Redis".into(),
            executable: server.display().to_string(),
            args: vec![
                "--port".into(),
                self.effective_port("redis").unwrap().to_string(),
                "--bind".into(),
                "127.0.0.1".into(),
            ]
            .into_iter()
            .chain(self.limit_args("redis"))
            .collect(),
            cwd: Some(data_dir.display().to_string()),
            env: vec![],
            restart: None,
        })
    }

    /// Memcached, from the community Windows port. Loopback only and capped in memory, the
    /// way a dev cache should be: it keeps everything in RAM and evicts rather than growing.
    fn start_memcached(&self, version: &str) -> Result<ProcessId, String> {
        let server = self
            .runtimes
            .binary_path("memcached", version)
            .ok_or("memcached.exe missing on disk")?;
        let data_dir = self.paths.services_dir().join("memcached");
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;

        self.start_capped(ProcessSpec {
            name: "Memcached".into(),
            executable: server.display().to_string(),
            args: vec![
                "-l".into(),
                "127.0.0.1".into(),
                "-p".into(),
                self.effective_port("memcached").unwrap().to_string(),
            ]
            .into_iter()
            .chain(self.limit_args("memcached"))
            .collect(),
            cwd: Some(data_dir.display().to_string()),
            env: vec![],
            restart: None,
        })
    }

    // ------------------------------------------------------------- SQL clients (§32–33)

    /// Path + port of the command-line client for a SQL engine ("mariadb" | "mysql" | "postgres").
    /// The engine's own command-line client and the port it listens on.
    pub fn sql_client(&self, engine: &str) -> Result<(PathBuf, u16), String> {
        let (exe, port) = match engine {
            "mariadb" => ("mariadb.exe", self.effective_port("mariadb")),
            "mysql" => ("mysql.exe", self.effective_port("mysql")),
            "postgres" => ("psql.exe", self.effective_port("postgres")),
            other => return Err(format!("{other} is not a SQL engine OLS manages")),
        };
        let version = self.runtimes.installed_versions(engine).into_iter().next();
        let client = if let Some(version) = version {
            let base = self.runtimes.install_dir(engine, &version).join("bin");
            let p1 = base.join(exe);
            if p1.is_file() {
                p1
            } else if engine == "mariadb" && base.join("mysql.exe").is_file() {
                base.join("mysql.exe")
            } else {
                p1
            }
        } else if let Some(p) = crate::web::manager::find_executable(None, exe) {
            p
        } else if engine == "mariadb" {
            crate::web::manager::find_executable(None, "mysql")
                .ok_or_else(|| format!("{engine} is not installed"))?
        } else {
            return Err(format!("{engine} is not installed"));
        };
        if !client.is_file() {
            return Err(format!("{exe} missing on disk at {}", client.display()));
        }
        Ok((client, port.unwrap()))
    }

    pub fn sqlite_client(&self) -> Result<PathBuf, String> {
        if let Some(v) = self
            .runtimes
            .installed_versions("sqlite")
            .into_iter()
            .next()
        {
            if let Some(p) = self.runtimes.binary_path("sqlite", &v) {
                if p.is_file() {
                    return Ok(p);
                }
            }
        }
        let managed = self.paths.data_dir().join("runtimes").join("sqlite");
        if let Ok(entries) = std::fs::read_dir(&managed) {
            for d in entries.flatten() {
                let exe = d.path().join("sqlite3.exe");
                if exe.is_file() {
                    return Ok(exe);
                }
            }
        }
        crate::web::manager::find_executable(None, "sqlite3")
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|p| p.join("sqlite3.exe")))
            })
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                "sqlite3 is not installed or not found on PATH. Install it from the Runtimes page."
                    .to_string()
            })
    }

    pub fn resolve_sqlite_path(&self, database: &str) -> PathBuf {
        let p = std::path::Path::new(database.trim());
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            let in_sites = self.paths.sites_dir().join(p);
            if in_sites.exists() {
                in_sites
            } else if p.exists() {
                p.to_path_buf()
            } else {
                in_sites
            }
        }
    }

    pub fn list_tables(&self, engine: &str, database: &str) -> Result<Vec<String>, String> {
        let engine_lower = engine.to_ascii_lowercase();
        let engine_norm = match engine_lower.as_str() {
            "mysql" => "mysql",
            "mariadb" => "mariadb",
            "postgres" | "postgresql" | "pgsql" => "postgres",
            "sqlite" | "sqlite3" => "sqlite",
            _ => engine,
        };

        if engine_norm == "sqlite" {
            let client = self.sqlite_client()?;
            let db_path = self.resolve_sqlite_path(database);
            if !db_path.exists() {
                return Err(format!(
                    "SQLite database file not found: {}",
                    db_path.display()
                ));
            }
            let out = run_capture(
                &client,
                &[
                    db_path.to_string_lossy().to_string(),
                    "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name;".into(),
                ],
                None,
                &[],
                Duration::from_secs(20),
            );
            if !out.success() {
                return Err(format!("sqlite3 error: {}", out.combined()));
            }
            return Ok(out
                .stdout
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect());
        }

        if !is_safe_identifier(database) {
            return Err(IDENTIFIER_HINT.into());
        }

        if engine_norm == "postgres" {
            let (client, port) = self.sql_client("postgres")?;
            let port_s = port.to_string();
            let args: Vec<String> = [
                "-U",
                "postgres",
                "-h",
                "127.0.0.1",
                "-p",
                port_s.as_str(),
                "-d",
                database,
                "-X",
                "-A",
                "-t",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                "SELECT tablename FROM pg_tables WHERE schemaname NOT IN ('pg_catalog', 'information_schema') ORDER BY tablename;",
            ]
            .iter()
            .map(|a| a.to_string())
            .collect();

            let out = run_capture(&client, &args, None, &[], Duration::from_secs(20));
            if !out.success() {
                return Err(format!("postgres error: {}", out.combined()));
            }
            return Ok(out
                .stdout
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect());
        }

        if matches!(engine_norm, "mariadb" | "mysql") {
            let (client, port) = self.sql_client(engine_norm)?;
            let port_s = port.to_string();
            let query = format!("SHOW TABLES FROM `{database}`;");
            let args: Vec<String> = [
                "-u",
                "root",
                "-h",
                "127.0.0.1",
                "-P",
                port_s.as_str(),
                "--batch",
                "--skip-column-names",
                "-e",
                &query,
            ]
            .iter()
            .map(|a| a.to_string())
            .collect();

            let out = run_capture(&client, &args, None, &[], Duration::from_secs(20));
            if !out.success() {
                return Err(format!("{engine_norm} error: {}", out.combined()));
            }
            return Ok(out
                .stdout
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect());
        }

        Err(format!("unsupported database engine: {engine}"))
    }

    pub fn run_sql_query(
        &self,
        engine: &str,
        database: Option<&str>,
        sql: &str,
    ) -> Result<String, String> {
        let engine_lower = engine.to_ascii_lowercase();
        let engine_norm = match engine_lower.as_str() {
            "mysql" => "mysql",
            "mariadb" => "mariadb",
            "postgres" | "postgresql" | "pgsql" => "postgres",
            "sqlite" | "sqlite3" => "sqlite",
            _ => engine,
        };

        if engine_norm == "sqlite" {
            let db_str =
                database.ok_or_else(|| "database file path is required for sqlite".to_string())?;
            let client = self.sqlite_client()?;
            let db_path = self.resolve_sqlite_path(db_str);
            let args: Vec<String> = vec![
                "-header".into(),
                "-column".into(),
                db_path.to_string_lossy().to_string(),
                sql.to_string(),
            ];
            let out = run_capture(&client, &args, None, &[], Duration::from_secs(30));
            if out.success() {
                let res = out.stdout.trim().to_string();
                if res.is_empty() {
                    Ok("Query executed successfully (no rows returned).".into())
                } else {
                    Ok(res)
                }
            } else {
                Err(format!("sqlite3 error: {}", out.combined()))
            }
        } else if engine_norm == "postgres" {
            let (client, port) = self.sql_client("postgres")?;
            let port_s = port.to_string();
            let db_target = database
                .filter(|d| !d.trim().is_empty())
                .unwrap_or("postgres");
            if !is_safe_identifier(db_target) {
                return Err(IDENTIFIER_HINT.into());
            }
            let args: Vec<String> = [
                "-U",
                "postgres",
                "-h",
                "127.0.0.1",
                "-p",
                port_s.as_str(),
                "-d",
                db_target,
                "-X",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                sql,
            ]
            .iter()
            .map(|a| a.to_string())
            .collect();
            let out = run_capture(&client, &args, None, &[], Duration::from_secs(30));
            if out.success() {
                let res = out.stdout.trim().to_string();
                if res.is_empty() {
                    Ok("Query executed successfully.".into())
                } else {
                    Ok(res)
                }
            } else {
                Err(format!("postgres error: {}", out.combined()))
            }
        } else if matches!(engine_norm, "mariadb" | "mysql") {
            let (client, port) = self.sql_client(engine_norm)?;
            let port_s = port.to_string();
            let mut args: Vec<String> = vec![
                "-u".into(),
                "root".into(),
                "-h".into(),
                "127.0.0.1".into(),
                "-P".into(),
                port_s,
                "--table".into(),
            ];
            if let Some(db) = database {
                let db_trim = db.trim();
                if !db_trim.is_empty() {
                    if !is_safe_identifier(db_trim) {
                        return Err(IDENTIFIER_HINT.into());
                    }
                    args.push("-D".into());
                    args.push(db_trim.into());
                }
            }
            args.push("-e".into());
            args.push(sql.to_string());
            let out = run_capture(&client, &args, None, &[], Duration::from_secs(30));
            if out.success() {
                let res = out.stdout.trim().to_string();
                if res.is_empty() {
                    Ok("Query executed successfully (no rows returned).".into())
                } else {
                    Ok(res)
                }
            } else {
                Err(format!("{engine_norm} error: {}", out.combined()))
            }
        } else {
            Err(format!("unsupported database engine: {engine}"))
        }
    }

    /// Runs SQL as root inside `database` and returns the tab-separated output (§177). Unlike
    /// `run_sql_query` it has a caller-chosen timeout, for large anonymizing scripts.
    pub fn run_sql_in(
        &self,
        engine: &str,
        database: &str,
        sql: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        if !is_safe_identifier(database) {
            return Err(IDENTIFIER_HINT.into());
        }
        let (client, port) = self.sql_client(engine)?;
        let port_s = port.to_string();
        let args: Vec<String> = if engine == "postgres" {
            [
                "-U",
                "postgres",
                "-h",
                "127.0.0.1",
                "-p",
                port_s.as_str(),
                "-d",
                database,
                "-X",
                "-A",
                "-t",
                "-F",
                "	",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                sql,
            ]
            .iter()
            .map(|a| a.to_string())
            .collect()
        } else {
            [
                "-u",
                "root",
                "-h",
                "127.0.0.1",
                "-P",
                port_s.as_str(),
                "-D",
                database,
                "--batch",
                "--skip-column-names",
                "-e",
                sql,
            ]
            .iter()
            .map(|a| a.to_string())
            .collect()
        };
        let out: Captured = run_capture(&client, &args, None, &[], timeout);
        if out.success() {
            Ok(out.stdout)
        } else {
            Err(crate::redact::redact_text(out.combined().trim()))
        }
    }

    /// Runs SQL as root against the local engine and returns its tab-separated output.
    /// SQL is piped via stdin so sensitive values (such as passwords in `create_user`) never
    /// appear in process command lines.
    pub fn run_sql(&self, engine: &str, sql: &str) -> Result<String, String> {
        let (client, port) = self.sql_client(engine)?;
        let port_s = port.to_string();
        let (args, env): (Vec<String>, Vec<(String, String)>) = if engine == "postgres" {
            // Unaligned, tuples-only, tab-separated: the same shape the MySQL client gives.
            let a = [
                "-U",
                "postgres",
                "-h",
                "127.0.0.1",
                "-p",
                port_s.as_str(),
                "-X",
                "-A",
                "-t",
                "-F",
                "\t",
                "-v",
                "ON_ERROR_STOP=1",
            ]
            .iter()
            .map(|a| a.to_string())
            .collect();
            (a, vec![("PGCLIENTENCODING".into(), "UTF8".into())])
        } else {
            let a = [
                "-u",
                "root",
                "-h",
                "127.0.0.1",
                "-P",
                port_s.as_str(),
                "--default-character-set=utf8mb4",
                "--batch",
                "--skip-column-names",
            ]
            .iter()
            .map(|a| a.to_string())
            .collect();
            (a, Vec::new())
        };
        let mut stdin_sql = sql.to_string();
        if !stdin_sql.ends_with('\n') {
            stdin_sql.push('\n');
        }
        let out: Captured = crate::exec::run_capture_stdin(
            &client,
            &args,
            None,
            &env,
            stdin_sql.as_bytes(),
            Duration::from_secs(20),
        );
        if out.success() {
            Ok(out.stdout)
        } else if out.exit_code.is_none() && !out.timed_out {
            Err(crate::redact::redact_text(&out.stderr))
        } else {
            let combined = crate::redact::redact_text(&out.combined());
            let lower = combined.to_ascii_lowercase();
            if lower.contains("(10061)")
                || lower.contains("can't connect to server")
                || lower.contains("could not connect to server")
            {
                let display = match engine {
                    "mariadb" => "MariaDB",
                    "mysql" => "MySQL",
                    "postgres" | "postgresql" | "pgsql" => "PostgreSQL",
                    _ => engine,
                };
                return Err(format!(
                    "Cannot connect to {display} on 127.0.0.1:{port} (connection refused / error 10061). Make sure {display} is running and configured for port {port}, then try again."
                ));
            }
            Err(format!("{engine} client failed: {combined}"))
        }
    }

    /// Moves a database's contents under a new name, leaving nothing behind at the old one.
    ///
    /// MariaDB has **no** `RENAME DATABASE` and no `RENAME SCHEMA` — those are MySQL-only, and
    /// asking for one gets `ERROR 1064` back, which is exactly what the first version of the
    /// `_bkp` rule did. So a MariaDB move is a copy: dump, load into the new name, drop the old.
    /// PostgreSQL does have `ALTER DATABASE ... RENAME TO`, which is a catalog update and costs
    /// nothing, so that path stays the statement it always was.
    ///
    /// The copy is what a "rename" has to be here, and it is the same shape as the bundle import's
    /// own restore, which is why `dump_to`/`load_into` are the primitives both use.
    pub fn rename_database(&self, engine: &str, from: &str, to: &str) -> Result<(), String> {
        if !is_safe_identifier(from) || !is_safe_identifier(to) {
            return Err(IDENTIFIER_HINT.into());
        }
        if from == to {
            return Ok(());
        }
        let existing = self.list_databases(engine)?;
        if !existing.iter().any(|d| d == from) {
            return Err(format!("there is no {engine} database called {from}"));
        }
        if existing.iter().any(|d| d == to) {
            return Err(format!("{engine} already has a database called {to}"));
        }

        if engine == "postgres" {
            return self
                .run_sql(
                    engine,
                    &format!("ALTER DATABASE \"{from}\" RENAME TO \"{to}\""),
                )
                .map(|_| ());
        }

        let tmp = self.paths.cache_dir().join(format!(
            "move-{engine}-{from}-{}-{}.sql",
            std::process::id(),
            crate::ca::unix_now()
        ));
        std::fs::create_dir_all(self.paths.cache_dir()).map_err(|e| e.to_string())?;
        crate::dbbackup::dump_to(self, engine, from, &tmp)
            .map_err(|e| format!("could not read {from} to move it: {e}"))?;
        // The new name is created first and dropped again if the copy fails, so a half-moved
        // database never sits under a name the caller was told is free.
        self.create_database(engine, to)?;
        let loaded = crate::dbbackup::load_into(self, engine, to, &tmp);
        let _ = std::fs::remove_file(&tmp);
        loaded.map_err(|e| {
            let _ = self.drop_database(engine, to);
            format!("could not copy {from} to {to}: {e}")
        })?;
        self.drop_database(engine, from)
    }

    /// Copies `from` into a new database `to` (§176). PostgreSQL tries a template copy first
    /// (fast, but it needs nobody connected to `from`) and falls back to dump and load.
    pub fn clone_database(&self, engine: &str, from: &str, to: &str) -> Result<(), String> {
        if !is_safe_identifier(from) || !is_safe_identifier(to) {
            return Err(IDENTIFIER_HINT.into());
        }
        let existing = self.list_databases(engine)?;
        if !existing.iter().any(|d| d == from) {
            return Err(format!("there is no {engine} database called {from}"));
        }
        if existing.iter().any(|d| d == to) {
            return Err(format!("{engine} already has a database called {to}"));
        }
        if engine == "postgres"
            && self
                .run_sql(
                    engine,
                    &format!("CREATE DATABASE \"{to}\" TEMPLATE \"{from}\""),
                )
                .is_ok()
        {
            return Ok(());
        }
        let tmp = self.paths.cache_dir().join(format!(
            "clone-{engine}-{from}-{}-{}.sql",
            std::process::id(),
            crate::ca::unix_now()
        ));
        std::fs::create_dir_all(self.paths.cache_dir()).map_err(|e| e.to_string())?;
        crate::dbbackup::dump_to(self, engine, from, &tmp)
            .map_err(|e| format!("could not read {from} to copy it: {e}"))?;
        if let Err(e) = self.create_database(engine, to) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        let loaded = crate::dbbackup::load_into(self, engine, to, &tmp);
        let _ = std::fs::remove_file(&tmp);
        loaded.map_err(|e| {
            let _ = self.drop_database(engine, to);
            format!("could not copy {from} to {to}: {e}")
        })
    }

    /// Removes a database and everything in it.
    pub fn drop_database(&self, engine: &str, name: &str) -> Result<(), String> {
        if !is_safe_identifier(name) {
            return Err(IDENTIFIER_HINT.into());
        }
        if engine == "postgres" {
            return self
                .run_sql(engine, &format!("DROP DATABASE \"{name}\" WITH (FORCE)"))
                .map(|_| ());
        }
        self.run_sql(engine, &format!("DROP DATABASE `{name}`"))
            .map(|_| ())
    }

    /// A name nothing holds yet: `base`, then `base-2`, `base-3` and so on.
    pub fn free_database_name(&self, engine: &str, base: &str) -> String {
        free_name_among(base, &self.list_databases(engine).unwrap_or_default())
    }

    pub fn create_database(&self, engine: &str, name: &str) -> Result<(), String> {
        let engine_lower = engine.to_ascii_lowercase();
        let engine_norm = match engine_lower.as_str() {
            "mysql" => "mysql",
            "mariadb" => "mariadb",
            "postgres" | "postgresql" | "pgsql" => "postgres",
            _ => engine,
        };
        if !is_safe_identifier(name) {
            return Err(IDENTIFIER_HINT.into());
        }
        if engine_norm == "postgres" {
            // PostgreSQL has no `IF NOT EXISTS` for databases.
            if self.list_databases(engine_norm)?.iter().any(|d| d == name) {
                return Ok(());
            }
            return self
                .run_sql(engine_norm, &format!("CREATE DATABASE \"{name}\""))
                .map(|_| ());
        }
        self.run_sql(
            engine_norm,
            &format!("CREATE DATABASE IF NOT EXISTS `{name}`"),
        )
        .map(|_| ())
    }

    /// Creating a database with a login of its own, or with none.
    ///
    /// The bundled engines are provisioned with a passwordless superuser on loopback, so
    /// `user: None` is the normal case and connects as that superuser. A user who wants a
    /// credential of their own passes `user` and `password`; the database is created and
    /// the user is made its owner, so the app connects as that user alone and never needs
    /// superuser rights. A half-supplied pair is refused rather than silently creating a
    /// database nobody can log into.
    pub fn create_database_with_user(
        &self,
        engine: &str,
        name: &str,
        user: Option<&str>,
        password: Option<&str>,
    ) -> Result<(), String> {
        match (user, password) {
            (None, None) => self.create_database(engine, name),
            (Some(u), Some(p)) => {
                self.create_user(engine, u, p, name)?;
                // `create_user` creates the database for MySQL in the same batch; PostgreSQL
                // creates it separately and takes ownership away, so both need the database
                // to exist before the grant means anything.
                self.create_database(engine, name)?;
                self.grant_database(engine, u, name)
            }
            (Some(u), None) => Err(format!(
                "\"{u}\" was given without a password, so the account would be unusable. \
                 Enter a password, or create the database with the {engine} root account."
            )),
            (None, Some(_)) => Err(format!(
                "a password was given without a user name, so there is nothing to attach it to. \
                 Enter the user name too, or create the database with the {engine} root account."
            )),
        }
    }

    /// Full rights on one database for one user, on a database that already exists.
    fn grant_database(&self, engine: &str, user: &str, database: &str) -> Result<(), String> {
        if engine == "postgres" {
            self.run_sql(
                engine,
                &format!("GRANT ALL PRIVILEGES ON DATABASE \"{database}\" TO \"{user}\""),
            )?;
            // PostgreSQL 15+ no longer lets an ordinary user create tables in `public`;
            // owning the database restores that without granting anything server-wide.
            return self
                .run_sql(
                    engine,
                    &format!("ALTER DATABASE \"{database}\" OWNER TO \"{user}\""),
                )
                .map(|_| ());
        }
        let u = sql_string(user);
        self.run_sql(
            engine,
            &format!("GRANT ALL PRIVILEGES ON `{database}`.* TO {u}@'localhost'; FLUSH PRIVILEGES"),
        )?;
        Ok(())
    }

    pub fn list_databases(&self, engine: &str) -> Result<Vec<String>, String> {
        let engine_lower = engine.to_ascii_lowercase();
        let engine_norm = match engine_lower.as_str() {
            "mysql" => "mysql",
            "mariadb" => "mariadb",
            "postgres" | "postgresql" | "pgsql" => "postgres",
            _ => engine,
        };
        let text = if engine_norm == "postgres" {
            self.run_sql(
                engine_norm,
                "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY datname",
            )?
        } else {
            self.run_sql(engine_norm, "SHOW DATABASES")?
        };
        const SYSTEM: &[&str] = &[
            "information_schema",
            "mysql",
            "performance_schema",
            "sys",
            "postgres",
        ];
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !SYSTEM.contains(l))
            .map(str::to_string)
            .collect())
    }

    /// §31 "MariaDB (users)": creates `user@localhost` with a password and full rights on
    /// one database. The password is kept in the OS credential store, never on disk (§141).
    pub fn create_user(
        &self,
        engine: &str,
        user: &str,
        password: &str,
        database: &str,
    ) -> Result<(), String> {
        if !is_safe_identifier(user) {
            return Err("user name must be letters, digits or '_' only".into());
        }
        if !is_safe_identifier(database) {
            return Err(IDENTIFIER_HINT.into());
        }
        if password.is_empty() {
            return Err("a password is required".into());
        }
        let u = sql_string(user);
        if engine == "postgres" {
            let exists = !self
                .run_sql(
                    engine,
                    &format!("SELECT 1 FROM pg_roles WHERE rolname = {}", pg_string(user)),
                )?
                .trim()
                .is_empty();
            let verb = if exists { "ALTER" } else { "CREATE" };
            self.run_sql(
                engine,
                &format!(
                    "{verb} ROLE \"{user}\" LOGIN PASSWORD {}",
                    pg_string(password)
                ),
            )?;
            self.create_database(engine, database)?;
            self.run_sql(
                engine,
                &format!("GRANT ALL PRIVILEGES ON DATABASE \"{database}\" TO \"{user}\""),
            )?;
            // PostgreSQL 15+ no longer lets ordinary users create tables in `public`; owning the
            // database fixes that.
            self.run_sql(
                engine,
                &format!("ALTER DATABASE \"{database}\" OWNER TO \"{user}\""),
            )?;
            let _ = crate::secrets::set_secret(&format!("db.{engine}.{user}"), password);
            return Ok(());
        }
        let sql = format!(
            "CREATE DATABASE IF NOT EXISTS `{database}`; \
             CREATE USER IF NOT EXISTS {u}@'localhost' IDENTIFIED BY {p}; \
             ALTER USER {u}@'localhost' IDENTIFIED BY {p}; \
             GRANT ALL PRIVILEGES ON `{database}`.* TO {u}@'localhost'; \
             FLUSH PRIVILEGES",
            p = sql_string(password)
        );
        self.run_sql(engine, &sql)?;
        // Best effort: not being able to remember it doesn't undo the user that now exists.
        let _ = crate::secrets::set_secret(&format!("db.{engine}.{user}"), password);
        Ok(())
    }

    pub fn list_users(&self, engine: &str) -> Result<Vec<DbUser>, String> {
        let text = if engine == "postgres" {
            self.run_sql(engine, "SELECT rolname, 'localhost' FROM pg_roles WHERE rolname NOT LIKE 'pg\\_%' ORDER BY rolname")?
        } else {
            self.run_sql(engine, "SELECT user, host FROM mysql.user ORDER BY user")?
        };
        Ok(text
            .lines()
            .filter_map(|l| {
                let (user, host) = l.split_once('\t')?;
                Some(DbUser {
                    user: user.trim().to_string(),
                    host: host.trim().to_string(),
                })
            })
            .collect())
    }

    /// What an external tool needs to connect to `engine` (§102). `database` is optional.
    pub fn connection_info(
        &self,
        engine: &str,
        database: Option<&str>,
        sqlite_path: Option<&str>,
    ) -> Result<ConnectionInfo, String> {
        match engine {
            "mariadb" | "mysql" => {
                let port = self.effective_port(engine).unwrap();
                Ok(ConnectionInfo {
                    engine: engine.into(),
                    host: "127.0.0.1".into(),
                    port: Some(port),
                    user: Some("root".into()),
                    database: database.map(str::to_string),
                    path: None,
                    uri: format!("mysql://root@127.0.0.1:{port}/{}", database.unwrap_or("")),
                })
            }
            "postgres" => {
                let port = self.effective_port("postgres").unwrap();
                Ok(ConnectionInfo {
                    engine: "postgres".into(),
                    host: "127.0.0.1".into(),
                    port: Some(port),
                    user: Some("postgres".into()),
                    database: database.map(str::to_string),
                    path: None,
                    uri: format!(
                        "postgresql://postgres@127.0.0.1:{port}/{}",
                        database.unwrap_or("postgres")
                    ),
                })
            }
            engine @ ("redis" | "memcached") => {
                let port = self.effective_port(engine).unwrap();
                Ok(ConnectionInfo {
                    engine: engine.into(),
                    host: "127.0.0.1".into(),
                    port: Some(port),
                    user: None,
                    database: None,
                    path: None,
                    uri: format!("{engine}://127.0.0.1:{port}"),
                })
            }
            "mongodb" => {
                let port = self.effective_port("mongodb").unwrap();
                Ok(ConnectionInfo {
                    engine: "mongodb".into(),
                    host: "127.0.0.1".into(),
                    port: Some(port),
                    user: None,
                    database: database.map(str::to_string),
                    path: None,
                    uri: format!("mongodb://127.0.0.1:{port}"),
                })
            }
            "sqlite" => {
                let path = sqlite_path.ok_or("a database file path is required")?;
                Ok(ConnectionInfo {
                    engine: "sqlite".into(),
                    host: "".into(),
                    port: None,
                    user: None,
                    database: None,
                    path: Some(path.to_string()),
                    uri: format!("sqlite:///{}", path.replace('\\', "/")),
                })
            }
            other => Err(format!("unknown database engine: {other}")),
        }
    }
}

/// The first of `base`, `base-2`, `base-3`... that `taken` does not hold. Split out from
/// [`ServiceManager::free_database_name`] so the stepping can be tested without a running
/// engine, and reused wherever a database name has to be chosen around the ones already there.
pub fn free_name_among(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|d| d == base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base}-{i}"))
        .find(|n| !taken.iter().any(|d| d == n))
        .unwrap_or_else(|| base.to_string())
}

fn kind_of(id: &str) -> &'static str {
    match id {
        "mailpit" => "mail",
        "mongodb" => "document",
        "redis" => "cache",
        "memcached" => "cache",
        _ => "sql",
    }
}

fn category_of(id: &str) -> Option<&'static str> {
    match id {
        "nginx" | "apache" | "caddy" => Some("web"),
        "mariadb" | "mysql" | "postgres" | "mongodb" => Some("database"),
        "redis" | "memcached" => Some("cache"),
        "mailpit" => Some("mail"),
        _ => None,
    }
}

fn primary_port(id: &str) -> Option<u16> {
    match id {
        "mailpit" => Some(8025),
        "mariadb" => Some(3306),
        "mysql" => Some(3307),
        "mongodb" => Some(27017),
        "postgres" => Some(5432),
        "redis" => Some(6379),
        "memcached" => Some(11211),
        _ => None,
    }
}

/// [`primary_port`] for callers outside this module (the dashboard's poll test needs the
/// same port table to hold a listener on it).
pub fn known_port(id: &str) -> Option<u16> {
    primary_port(id)
}

fn connection_string_for(id: &str, port: Option<u16>, smtp_port: u16) -> Option<String> {
    let port = port.or_else(|| primary_port(id))?;
    match id {
        "mailpit" => Some(format!(
            "SMTP 127.0.0.1:{smtp_port} · UI http://127.0.0.1:{port}"
        )),
        "mariadb" | "mysql" => Some(format!("mysql://root@127.0.0.1:{port}")),
        "mongodb" => Some(format!("mongodb://127.0.0.1:{port}")),
        "postgres" => Some(format!("postgresql://postgres@127.0.0.1:{port}")),
        "redis" => Some(format!("redis://127.0.0.1:{port}")),
        "memcached" => Some(format!("memcached://127.0.0.1:{port}")),
        _ => None,
    }
}

/// The line of a dead program's output that says why. A rejected flag is reported first and
/// followed by the whole usage text, so the last line alone would only say to read the help.
fn explaining_line(lines: &[String]) -> Option<String> {
    let lines = || lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
    lines()
        .find(|l| {
            let l = l.to_ascii_lowercase();
            l.starts_with("error:")
                || [
                    "unknown flag",
                    "unknown option",
                    "unknown argument",
                    "unrecognized option",
                ]
                .iter()
                .any(|m| l.contains(m))
        })
        .or_else(|| lines().last())
        .map(str::to_string)
}

/// `-d` is the one spelling every Mailpit version accepts: before 1.16 the long form was
/// `--db-file`, which 1.34 dropped in favour of `--database`.
fn mailpit_args(db_file: &std::path::Path) -> Vec<String> {
    vec!["-d".into(), db_file.display().to_string()]
}

#[cfg(test)]
mod mailpit_tests {
    #[test]
    fn a_rejected_flag_is_reported_instead_of_the_usage_footer() {
        let out = |lines: &[&str]| {
            super::explaining_line(&lines.iter().map(|l| l.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            out(&[
                "Error: unknown flag: --db-file",
                "Usage:",
                "Use \"mailpit --help\""
            ])
            .as_deref(),
            Some("Error: unknown flag: --db-file")
        );
        assert_eq!(
            out(&["starting", "port is busy", ""]).as_deref(),
            Some("port is busy")
        );
        assert_eq!(out(&[]), None);
    }

    #[test]
    fn mailpit_is_given_its_database_with_the_flag_every_version_accepts() {
        let args = super::mailpit_args(std::path::Path::new("mailpit.db"));
        assert_eq!(args, ["-d", "mailpit.db"]);
    }

    #[test]
    fn setting_mailpit_temp_port_also_overrides_and_clears_smtp_port() {
        let home = crate::test_support::isolated_home();
        let runtimes = std::sync::Arc::new(crate::runtime::RuntimeManager::new(home.paths.clone()));
        let sup = std::sync::Arc::new(crate::process::ProcessSupervisor::new());
        let mgr = super::ServiceManager::new(home.paths.clone(), runtimes, sup);

        let default_smtp = super::mailpit_smtp_port();
        assert_eq!(mgr.effective_mailpit_smtp_port(), default_smtp);

        mgr.set_temp_port("mailpit", Some(8026));
        assert_eq!(mgr.effective_port("mailpit"), Some(8026));
        let temp_smtp = mgr.effective_mailpit_smtp_port();
        assert_ne!(temp_smtp, default_smtp);
        assert_ne!(temp_smtp, 8026);
        assert!(temp_smtp > default_smtp);

        mgr.set_temp_port("mailpit", None);
        assert_eq!(mgr.effective_port("mailpit"), Some(8025));
        assert_eq!(mgr.effective_mailpit_smtp_port(), default_smtp);
    }
}

/// Mailpit's SMTP port — separate from its web UI port (`primary_port`), which is what a
/// project's `.env` gets pointed at (§63).
pub fn mailpit_smtp_port() -> u16 {
    1025
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aggregate_service(id: &str, installed: bool, running: bool, kind: &str) -> ServiceStatus {
        ServiceStatus {
            id: id.into(),
            name: id.into(),
            installed,
            running,
            state: if running {
                ServiceState::Running
            } else {
                ServiceState::Stopped
            },
            desired_state: if running {
                DesiredState::Running
            } else {
                DesiredState::Stopped
            },
            port: None,
            original_port: None,
            port_status: None,
            kind: kind.into(),
            category: None,
            connection: None,
            healthy: None,
            version: None,
            sites: None,
            log_source: None,
            sleeping: false,
        }
    }

    #[test]
    fn service_aggregate_counts_none_some_all_and_ignores_disabled_for_start() {
        let services = vec![
            aggregate_service("nginx", true, false, "web"),
            aggregate_service("mariadb", true, false, "sql"),
            aggregate_service("redis", true, false, "cache"),
            aggregate_service("disabled", false, false, "custom"),
        ];
        let autostart = vec![
            "web".to_string(),
            "mariadb".to_string(),
            "redis".to_string(),
            "disabled".to_string(),
        ];

        let none_running = ServiceAggregate::from_services(services.clone(), &autostart, "nginx");
        assert_eq!(none_running.running, 0);
        assert_eq!(none_running.enabled_total, 3);
        assert_eq!(
            none_running.start_service_ids,
            ["nginx", "mariadb", "redis"]
        );

        let mut some_running = services.clone();
        some_running[1].running = true;
        some_running[1].state = ServiceState::Running;
        let some_running = ServiceAggregate::from_services(some_running, &autostart, "nginx");
        assert_eq!(some_running.running, 1);
        assert_eq!(some_running.enabled_total, 3);
        assert_eq!(some_running.start_service_ids, ["nginx", "redis"]);

        let mut all_running = services;
        for service in &mut all_running[..3] {
            service.running = true;
            service.state = ServiceState::Running;
        }
        let all_running = ServiceAggregate::from_services(all_running, &autostart, "nginx");
        assert_eq!(all_running.running, 3);
        assert_eq!(all_running.enabled_total, 3);
        assert!(all_running.start_service_ids.is_empty());
    }

    #[test]
    fn service_aggregate_with_no_autostart_services_has_no_start_targets() {
        let services = vec![
            aggregate_service("nginx", true, false, "web"),
            aggregate_service("mariadb", true, false, "sql"),
        ];
        let aggregate = ServiceAggregate::from_services(services, &[], "nginx");
        assert_eq!(aggregate.enabled_total, 0);
        assert!(aggregate.start_service_ids.is_empty());
    }

    #[test]
    fn service_transition_is_available_in_snapshot_and_broadcast() {
        let home = crate::test_support::isolated_home();
        let settings = crate::settings::SettingsService::load(&home.paths).unwrap();
        let core = crate::Core::new(settings, home.paths.clone());
        let services = core.services();
        let mut events = services.subscribe_status_events();
        let ids = vec!["mariadb".to_string()];

        services.begin_transitions(&ids, ServiceState::Starting);
        assert_eq!(services.status("mariadb").state, ServiceState::Starting);
        assert_eq!(
            events.try_recv().unwrap().services[0].state,
            ServiceState::Starting
        );

        services.finish_transitions(&ids);
        assert_eq!(services.status("mariadb").state, ServiceState::Stopped);
        assert_eq!(
            events.try_recv().unwrap().services[0].state,
            ServiceState::Stopped
        );
    }

    #[test]
    fn failed_service_start_finishes_in_error_state() {
        use crate::command::CoreCommand;

        let home = crate::test_support::isolated_home();
        let settings = crate::settings::SettingsService::load(&home.paths).unwrap();
        let core = crate::Core::new(settings, home.paths.clone());
        let mut events = core.services().subscribe_status_events();

        assert!(core
            .dispatch(CoreCommand::StartService {
                id: "mariadb".into(),
            })
            .is_err());
        assert_eq!(core.services().status("mariadb").state, ServiceState::Error);
        assert_eq!(
            events.try_recv().unwrap().services[0].state,
            ServiceState::Starting
        );
        assert_eq!(
            events.try_recv().unwrap().services[0].state,
            ServiceState::Error
        );
    }

    #[cfg(windows)]
    #[test]
    fn tray_and_dashboard_service_stop_command_emit_identical_non_error_events() {
        fn dispatch_user_stop() -> Vec<String> {
            use crate::command::{CoreCommand, CoreResponse};
            use crate::process::{ProcessEvent, ProcessSpec, ProcessState};
            use std::time::{Duration, Instant};

            let home = crate::test_support::isolated_home();
            let settings = crate::settings::SettingsService::load(&home.paths).unwrap();
            let core = crate::Core::new(settings, home.paths.clone());
            let process_id = core.supervisor().start(ProcessSpec {
                name: "MariaDB".into(),
                executable: "ping".into(),
                args: vec!["127.0.0.1".into(), "-n".into(), "6".into()],
                cwd: None,
                env: vec![],
                restart: None,
            });
            let deadline = Instant::now() + Duration::from_secs(3);
            while !core
                .supervisor()
                .snapshot()
                .iter()
                .any(|process| process.id == process_id && process.state == ProcessState::Running)
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(core
                .supervisor()
                .snapshot()
                .iter()
                .any(|process| process.id == process_id && process.state == ProcessState::Running));

            core.services()
                .running
                .lock()
                .unwrap()
                .insert("mariadb".into(), process_id);
            core.services()
                .last_process
                .lock()
                .unwrap()
                .insert("mariadb".into(), process_id);
            let mut events = core.supervisor().subscribe();
            assert!(matches!(
                core.dispatch(CoreCommand::StopService {
                    id: "mariadb".into()
                })
                .unwrap(),
                CoreResponse::Ok
            ));

            let mut observed = Vec::new();
            while let Ok(event) = events.try_recv() {
                match event {
                    ProcessEvent::StopRequested { name, .. } => {
                        observed.push(format!("stop_requested:{name}"));
                    }
                    ProcessEvent::StateChanged { state, .. } => {
                        assert!(
                            !matches!(state, ProcessState::Crashed | ProcessState::Failed),
                            "an expected stop must not produce an error-notifying exit event"
                        );
                        observed.push(format!("state:{state:?}"));
                    }
                    ProcessEvent::Output { .. } => {}
                }
            }
            observed
        }

        let dashboard_events = dispatch_user_stop();
        let tray_events = dispatch_user_stop();
        assert_eq!(tray_events, dashboard_events);
        assert!(
            dashboard_events.contains(&"stop_requested:MariaDB".to_string()),
            "expected-stop intent must be observable before process exit"
        );
    }

    #[test]
    fn identifiers_reject_anything_that_could_break_out_of_sql() {
        assert!(is_safe_identifier("shop_db1"));
        assert!(!is_safe_identifier(""));
        assert!(!is_safe_identifier("a`b"));
        assert!(!is_safe_identifier("a b"));
        assert!(!is_safe_identifier("x; DROP DATABASE y"));
        assert!(!is_safe_identifier(&"a".repeat(65)));
    }

    #[test]
    fn an_identifier_allows_the_names_ols_gives_its_own_databases() {
        // The WordPress catalog names a database after the project slug, so a project called
        // `blog-dev` has a database called `blog-dev`, and an import reads that name out of
        // the site's own wp-config.php. Refusing `-` left the app unable to create, move or
        // drop a database it had created itself.
        for name in ["worpress-test", "blog-dev", "shop.v2", "wordpress_test"] {
            assert!(is_safe_identifier(name), "{name} should be allowed");
        }
        // The quote characters of both engines stay refused: that is the part that matters,
        // since these names are quoted into the statement rather than bound.
        for name in ["a`b", "a\"b", "a'b", "a b", "a\\b", "a;b", "a/b"] {
            assert!(!is_safe_identifier(name), "{name} should be refused");
        }
    }

    #[test]
    fn sql_string_escapes_quotes_and_backslashes() {
        assert_eq!(sql_string("pa'ss"), "'pa''ss'");
        assert_eq!(sql_string("a\\b"), "'a\\\\b'");
        assert_eq!(sql_string("'; DROP TABLE x; --"), "'''; DROP TABLE x; --'");
    }

    #[test]
    fn connection_info_covers_each_engine() {
        let home = crate::test_support::isolated_home();
        let runtimes = Arc::new(RuntimeManager::new(home.paths.clone()));
        let sup = Arc::new(ProcessSupervisor::new());
        let mgr = ServiceManager::new(home.paths.clone(), runtimes, sup);

        let m = mgr.connection_info("mariadb", Some("shop"), None).unwrap();
        assert_eq!(m.port, Some(3306));
        assert_eq!(m.uri, "mysql://root@127.0.0.1:3306/shop");
        let my = mgr.connection_info("mysql", Some("shop"), None).unwrap();
        assert_eq!(my.port, Some(3307));
        assert_eq!(my.uri, "mysql://root@127.0.0.1:3307/shop");
        assert_eq!(
            mgr.connection_info("mongodb", None, None).unwrap().uri,
            "mongodb://127.0.0.1:27017"
        );
        assert!(mgr.connection_info("sqlite", None, None).is_err());
        assert_eq!(
            mgr.connection_info("sqlite", None, Some("C:\\db\\a.sqlite"))
                .unwrap()
                .uri,
            "sqlite:///C:/db/a.sqlite"
        );
        assert_eq!(
            mgr.connection_info("postgres", Some("shop"), None)
                .unwrap()
                .uri,
            "postgresql://postgres@127.0.0.1:5432/shop"
        );
        assert_eq!(
            mgr.connection_info("redis", None, None).unwrap().uri,
            "redis://127.0.0.1:6379"
        );
        assert!(mgr.connection_info("oracle", None, None).is_err());

        mgr.set_custom_port("mariadb", Some(3308)).unwrap();
        assert_eq!(mgr.effective_port("mariadb"), Some(3308));
        assert_eq!(
            mgr.connection_info("mariadb", Some("shop"), None)
                .unwrap()
                .uri,
            "mysql://root@127.0.0.1:3308/shop"
        );
        assert!(mgr.set_custom_port("mysql", Some(3308)).is_err());
        mgr.set_custom_port("mariadb", None).unwrap();
        assert_eq!(mgr.effective_port("mariadb"), Some(3306));
    }

    /// The dashboard polls `GetDashboard` every 3s. When a web status was computed per
    /// service id, listing services re-ran its runtime-folder scans, PHP-pool reads and
    /// port checks once per web server *plus* once per built-in service, so the poll never
    /// finished and the Services and Web server cards sat on "Loading…". One shared
    /// computation is what keeps the poll inside its interval.
    #[test]
    fn listing_services_computes_the_web_status_once_not_once_per_id() {
        let home = crate::test_support::isolated_home();
        let runtimes = Arc::new(RuntimeManager::new(home.paths.clone()));
        let sup = Arc::new(ProcessSupervisor::new());
        let mgr = ServiceManager::new(home.paths.clone(), runtimes.clone(), sup.clone());
        let web = Arc::new(crate::web::manager::WebManager::new(
            home.paths.clone(),
            Arc::new(RuntimeManager::new(home.paths.clone())),
            Arc::new(ProcessSupervisor::new()),
            Arc::new(crate::certs::CertificateManager::new(&home.paths)),
            Arc::new(crate::php::PhpPools::new(
                home.paths.clone(),
                Arc::new(RuntimeManager::new(home.paths.clone())),
                Arc::new(ProcessSupervisor::new()),
            )),
        ));
        let settings = crate::settings::SettingsService::load(&home.paths).unwrap();

        // The domains closure stands in for the web status: it is the one collaborator
        // `WebManager::status` reaches for on every call, so counting it counts the work.
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let config_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let config_counter = Arc::clone(&config_calls);
        mgr.attach_web(
            web,
            Arc::new(move || {
                config_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                crate::web::WebConfig::from_settings(&settings)
            }),
            Arc::new(move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Vec::new()
            }),
        );

        let rows = mgr.list();
        let ids: Vec<&str> = rows.iter().map(|s| s.id.as_str()).collect();
        for expected in KNOWN_SERVICES {
            assert!(
                ids.contains(expected),
                "{expected} missing from the listing"
            );
        }
        for expected in crate::web::SERVER_IDS {
            assert!(
                ids.contains(expected),
                "{expected} missing from the listing"
            );
        }

        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "one listing must compute the web status once, not once per service"
        );
        assert_eq!(
            config_calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "one listing must read the web config once"
        );
    }
}
