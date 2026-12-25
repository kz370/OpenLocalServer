//! PHP FastCGI pools (§11, Stage 6): one supervised set of `php-cgi` workers per PHP
//! version. Each site's `fastcgi_pass` targets the pool of the version it resolves to, so
//! `a.test` can run 8.1 while `b.test` runs 8.4 on the same machine at the same time.

use std::collections::{BTreeMap, HashMap};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::paths::AppPaths;
use crate::process::{ProcessId, ProcessSpec, ProcessSupervisor, RestartPolicy};
use crate::runtime::RuntimeManager;
use crate::xdebug::{XdebugReport, XdebugSettings};

/// Extensions enabled when their DLL exists in the install's `ext/` folder — framework
/// requirements plus OPcache for faster PHP request handling (§154).
const EXTENSIONS: &[&str] = &[
    "curl",
    "fileinfo",
    "gd",
    "intl",
    "mbstring",
    "exif",
    "mysqli",
    "openssl",
    "opcache",
    "pdo_mysql",
    "pdo_sqlite",
    "sqlite3",
    "zip",
    "sodium",
    "bcmath",
    "soap",
    "gettext",
];

/// Extensions that hook the engine itself and must be loaded with `zend_extension=`.
const ZEND_EXTENSIONS: &[&str] = &["opcache", "xdebug"];

/// One extension DLL available to a PHP version, and whether its php.ini loads it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhpExtension {
    pub name: String,
    pub enabled: bool,
    /// Downloaded by us (PECL) rather than shipped in the install's own `ext/`.
    pub downloaded: bool,
    #[serde(skip)]
    dll: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhpExtensions {
    pub version: String,
    /// Thread-safe build: decides which PECL download matches.
    pub thread_safe: bool,
    pub extensions: Vec<PhpExtension>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolStatus {
    pub version: String,
    pub ports: Vec<u16>,
    pub running: bool,
}

struct Pool {
    version: String,
    ports: Vec<u16>,
    processes: Vec<ProcessId>,
}

pub struct PhpPools {
    paths: AppPaths,
    runtimes: Arc<RuntimeManager>,
    supervisor: Arc<ProcessSupervisor>,
    pools: Mutex<HashMap<String, Pool>>,
    /// PHP installs the user pointed at (version -> `php.exe`), alongside the managed ones.
    external: Mutex<HashMap<String, PathBuf>>,
    /// PECL's package list, fetched once per session.
    pecl_packages: Mutex<Option<Vec<String>>>,
    /// §175: add the dump viewer's `auto_prepend_file` to every php.ini (Settings switch).
    dump_prepend: AtomicBool,
    /// 2.17.0: add `auto_prepend_file` when any PHP site has Live Reload enabled.
    live_reload_prepend: AtomicBool,
}

impl PhpPools {
    pub fn new(
        paths: AppPaths,
        runtimes: Arc<RuntimeManager>,
        supervisor: Arc<ProcessSupervisor>,
    ) -> Self {
        Self {
            paths,
            runtimes,
            supervisor,
            pools: Mutex::new(HashMap::new()),
            external: Mutex::new(HashMap::new()),
            pecl_packages: Mutex::new(None),
            dump_prepend: AtomicBool::new(false),
            live_reload_prepend: AtomicBool::new(false),
        }
    }

    /// Turns the dump viewer's prepend file on or off for the next php.ini written.
    pub fn set_dump_prepend(&self, on: bool) {
        self.dump_prepend.store(on, Ordering::SeqCst);
    }

    pub fn dump_prepend_enabled(&self) -> bool {
        self.dump_prepend.load(Ordering::SeqCst)
    }

    pub fn set_live_reload_prepend(&self, on: bool) {
        self.live_reload_prepend.store(on, Ordering::SeqCst);
    }

    pub fn live_reload_prepend_enabled(&self) -> bool {
        self.live_reload_prepend.load(Ordering::SeqCst)
    }

    /// Restarts every running pool so it reads the current php.ini.
    pub fn restart_running(&self) {
        let versions: Vec<String> = self.pools.lock().unwrap().keys().cloned().collect();
        for v in versions {
            let _ = self.restart(&v);
        }
    }

    /// Replaces the set of user-registered PHP installs (version label -> `php.exe`).
    pub fn set_external(&self, entries: Vec<(String, PathBuf)>) {
        *self.external.lock().unwrap() = entries.into_iter().collect();
    }

    /// Managed plus user-registered versions.
    pub fn all_versions(&self) -> Vec<String> {
        let mut all = self.runtimes.installed_versions("php");
        for v in self.external.lock().unwrap().keys() {
            if !all.contains(v) {
                all.push(v.clone());
            }
        }
        all
    }

    /// The folder holding `php.exe`, `php-cgi.exe` and `ext/` for `version`.
    pub(crate) fn install_dir_of(&self, version: &str) -> PathBuf {
        match self
            .external
            .lock()
            .unwrap()
            .get(version)
            .and_then(|exe| exe.parent())
        {
            Some(dir) => dir.to_path_buf(),
            None => self.runtimes.install_dir("php", version),
        }
    }

    /// Which installed PHP satisfies `requested` ("8.1" or "8.1.34" or None = newest)?
    pub fn pick_version(&self, requested: Option<&str>) -> Option<String> {
        pick_version(&self.all_versions(), requested)
    }

    /// Name-safe pool id for a full version: "8.1.34" → "php_81".
    pub fn pool_id(version: &str) -> String {
        let mut parts = version.split('.');
        format!(
            "php_{}{}",
            parts.next().unwrap_or("0"),
            parts.next().unwrap_or("0")
        )
    }

    /// Deterministic ports so a restart reuses the same ones: 10000 + major*100 + minor*10 + worker.
    fn ports_for(version: &str, workers: u16) -> Vec<u16> {
        let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
        let (major, minor) = (parts.next().unwrap_or(8), parts.next().unwrap_or(0));
        let base = 10_000 + major * 100 + minor * 10;
        (0..workers.clamp(1, 10)).map(|w| base + w).collect()
    }

    /// The directory holding this version's generated `php.ini`. Passing it as `PHPRC` makes
    /// both `php-cgi` and CLI `php` (Composer!) load it.
    pub fn ini_dir(&self, version: &str) -> PathBuf {
        self.paths.services_dir().join("php").join(version)
    }

    /// Writes a php.ini enabling the extensions this install actually ships.
    pub fn write_ini(&self, version: &str) -> Result<PathBuf, String> {
        let install = self.install_dir_of(version);
        let ext_dir = install.join("ext");
        let mut ini = String::new();
        ini.push_str("; Generated by OLS - regenerated on every start.\n; Directives added to overrides.ini in this folder are appended automatically.\n[PHP]\n");
        ini.push_str(&format!(
            "extension_dir = \"{}\"\n",
            ext_dir.display().to_string().replace('\\', "/")
        ));
        ini.push_str("display_errors = On\nerror_reporting = E_ALL\nmemory_limit = 512M\n");
        ini.push_str(
            "upload_max_filesize = 128M\npost_max_size = 128M\nmax_execution_time = 120\n",
        );
        ini.push_str("date.timezone = UTC\ncgi.fix_pathinfo = 1\ncgi.force_redirect = 0\nfastcgi.impersonate = 1\n");
        // PHP's mail() on Windows speaks SMTP directly — point it at Mailpit (§63).
        ini.push_str(&format!(
            "SMTP = 127.0.0.1\nsmtp_port = {}\nsendmail_from = dev@localhost\n",
            crate::service::mailpit_smtp_port()
        ));
        // Full paths: a bare name makes PHP guess the file name, which fails for DLLs
        // named like `php_foo_8.3.dll` and can't reach the ones we downloaded.
        let enabled: Vec<PhpExtension> = self
            .extensions(version)
            .into_iter()
            .filter(|e| e.enabled)
            .collect();
        for ext in &enabled {
            // PHP 8.5+ has OPcache statically built-in; loading it as an external DLL
            // fails because no DLL exists.
            if ext.name == "opcache"
                && (is_php_85_or_newer(version) || ext.dll.as_os_str().is_empty())
            {
                continue;
            }
            let directive = if ZEND_EXTENSIONS.contains(&ext.name.as_str()) {
                "zend_extension"
            } else {
                "extension"
            };
            ini.push_str(&format!(
                "{directive}=\"{}\"\n",
                ext.dll.display().to_string().replace('\\', "/")
            ));
        }
        let opcache_enabled = enabled.iter().any(|e| e.name == "opcache");
        if opcache_enabled {
            // Keep the shared bytecode cache useful for Laravel's large dependency tree,
            // while checking files on every request so edits show up immediately.
            // On Windows FastCGI, configure opcache.file_cache and opcache.file_cache_fallback
            // to avoid ASLR collision crashes across multiple worker processes (§11).
            let cache_dir = self.ini_dir(version).join("opcache");
            let _ = std::fs::create_dir_all(&cache_dir);
            ini.push_str("opcache.enable = 1\n");
            ini.push_str("opcache.memory_consumption = 128\n");
            ini.push_str("opcache.max_accelerated_files = 20000\n");
            ini.push_str("opcache.validate_timestamps = 1\n");
            ini.push_str("opcache.revalidate_freq = 0\n");
            ini.push_str(&format!(
                "opcache.file_cache = \"{}\"\n",
                cache_dir.display().to_string().replace('\\', "/")
            ));
            ini.push_str("opcache.file_cache_fallback = 1\n");
        } else if is_php_85_or_newer(version) {
            // PHP 8.5+ has OPcache compiled directly into the binary. When disabled by the user,
            // it must be explicitly turned off so workers don't start with unconfigured OPcache
            // and crash under Windows ASLR.
            ini.push_str("opcache.enable = 0\n");
            ini.push_str("opcache.enable_cli = 0\n");
        }
        if enabled.iter().any(|e| e.name == "xdebug") {
            let output_dir = self.ini_dir(version).join("xdebug");
            let _ = std::fs::create_dir_all(&output_dir);
            ini.push_str(&self.xdebug_settings(version).ini_block(&output_dir));
        }
        let dir = self.ini_dir(version);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        // §175 / 2.17.0: the OLS prepend file goes before the user's overrides, and only
        // when nothing of theirs already sets `auto_prepend_file`.
        if (self.dump_prepend_enabled() || self.live_reload_prepend_enabled())
            && !crate::dumps::ini_sets_prepend(&dir)
        {
            if let Some(line) = crate::dumps::prepend_ini_line(&self.paths) {
                ini.push_str(&line);
            }
        }

        // User-defined ini directives: append overrides.ini and any conf.d/*.ini files
        // so custom configuration persists across restarts.
        let overrides_file = dir.join("overrides.ini");
        if overrides_file.is_file() {
            if let Ok(custom) = std::fs::read_to_string(&overrides_file) {
                let trimmed = custom.trim();
                if !trimmed.is_empty() {
                    ini.push_str("\n; --- User Overrides (overrides.ini) ---\n");
                    ini.push_str(trimmed);
                    ini.push('\n');
                }
            }
        } else {
            let template = format!(
                "; User-defined PHP directives for PHP {version}\n\
                 ; Directives placed here are appended to php.ini on every restart.\n\
                 ; Examples:\n\
                 ; upload_max_filesize = 256M\n\
                 ; post_max_size = 256M\n\
                 ; memory_limit = 1G\n"
            );
            let _ = std::fs::write(&overrides_file, template);
        }

        let conf_d = dir.join("conf.d");
        if conf_d.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&conf_d) {
                let mut files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.extension()
                                .and_then(|ext| ext.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
                    })
                    .collect();
                files.sort();
                for file in files {
                    if let Ok(custom) = std::fs::read_to_string(&file) {
                        let trimmed = custom.trim();
                        if !trimmed.is_empty() {
                            let filename = file
                                .file_name()
                                .map(|n| n.to_string_lossy())
                                .unwrap_or_default();
                            ini.push_str(&format!(
                                "\n; --- User Overrides (conf.d/{filename}) ---\n"
                            ));
                            ini.push_str(trimmed);
                            ini.push('\n');
                        }
                    }
                }
            }
        }

        std::fs::write(dir.join("php.ini"), &ini).map_err(|e| e.to_string())?;
        // Mirror into OLS-managed runtime installs so CLI `php` (with no global PHPRC),
        // alias shims, and `olsc php@<ver>` load the exact version's php.ini and extensions.
        // External user-provided PHP installs are never modified.
        if install == self.runtimes.install_dir("php", version) && install.join("php.exe").is_file()
        {
            let tmp = install.join(format!(".php.ini.tmp.{}", std::process::id()));
            let dest = install.join("php.ini");
            if std::fs::write(&tmp, &ini).is_ok() {
                if std::fs::rename(&tmp, &dest).is_err() {
                    let _ = std::fs::remove_file(&dest);
                    if std::fs::rename(&tmp, &dest).is_err() {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
            }
        }
        Ok(dir)
    }

    /// Ensures `workers` php-cgi processes are up for `version`; returns their ports.
    pub fn ensure(&self, version: &str, workers: u16) -> Result<Vec<u16>, String> {
        let ports = Self::ports_for(version, workers);
        let mut pools = self.pools.lock().unwrap();
        if let Some(existing) = pools.get(version) {
            let all_alive = existing
                .processes
                .iter()
                .all(|p| self.supervisor.is_alive(*p));
            if existing.ports == ports && all_alive {
                return Ok(ports);
            }
            // Wrong size or a dead worker: rebuild the whole pool so the ports line up.
            for id in &existing.processes {
                self.supervisor.stop(*id);
            }
            pools.remove(version);
        }

        let binary = self.install_dir_of(version).join("php-cgi.exe");
        if !binary.is_file() {
            return Err(format!("php-cgi.exe is missing from PHP {version}"));
        }
        let ini_dir = self.write_ini(version)?;

        let mut processes = Vec::new();
        for port in &ports {
            let id = self.supervisor.start(ProcessSpec {
                name: format!("PHP {version} FastCGI :{port}"),
                executable: binary.display().to_string(),
                args: vec!["-b".into(), format!("127.0.0.1:{port}")],
                cwd: None,
                env: vec![
                    ("PHPRC".into(), ini_dir.display().to_string()),
                    ("PHP_FCGI_MAX_REQUESTS".into(), "0".into()),
                    ("PATH".into(), self.path_with_extension_deps(version)),
                ],
                restart: Some(RestartPolicy {
                    max_retries: 5,
                    delay_ms: 1000,
                }),
            });
            processes.push(id);
        }
        pools.insert(
            version.to_string(),
            Pool {
                version: version.to_string(),
                ports: ports.clone(),
                processes: processes.clone(),
            },
        );
        drop(pools);
        self.verify_pool(version, &ports, &processes)
    }

    /// §11: a pool only counts as started once its ports actually accept connections.
    ///
    /// `supervisor.start` returns as soon as the spawn is *queued*, so without this the
    /// caller would hand nginx a `fastcgi_pass` pointing at a `php-cgi` that failed on its
    /// php.ini, could not bind, or died on a missing DLL — and every PHP site on that
    /// version answered `connect() failed (10061) ... while connecting to upstream`. The
    /// pool is torn down on failure so the next apply builds it cleanly instead of finding
    /// a half-dead pool through the map.
    fn verify_pool(
        &self,
        version: &str,
        ports: &[u16],
        processes: &[ProcessId],
    ) -> Result<Vec<u16>, String> {
        let timeout = Duration::from_secs(10);
        let mut problem = None;
        for (&port, &id) in ports.iter().zip(processes) {
            if let Err(why) = self.await_worker(id, port, timeout) {
                problem = Some((port, why));
                break;
            }
        }
        if let Some((port, why)) = problem {
            self.discard_pool(version);
            return Err(format!(
                "PHP {version} could not start its FastCGI pool: {why} (port {port}). \
                 Every {version} site will answer 502 until this is fixed. \
                 Check that php-cgi.exe runs with this install's php.ini: open a terminal, \
                 set PHPRC to {} and run \"php-cgi.exe -b 127.0.0.1:{port}\" to see the error.",
                self.ini_dir(version).display()
            ));
        }
        Ok(ports.to_vec())
    }

    /// Stops a pool and forgets it, so the next `ensure` starts from scratch.
    pub(crate) fn discard_pool(&self, version: &str) {
        if let Some(pool) = self.pools.lock().unwrap().remove(version) {
            for id in pool.processes {
                self.supervisor.stop(id);
            }
        }
    }

    /// Waits for `port` to answer, failing as soon as the worker is gone.
    fn await_worker(&self, id: ProcessId, port: u16, timeout: Duration) -> Result<(), String> {
        let started = Instant::now();
        loop {
            if !self.supervisor.is_alive(id) {
                let out = self.supervisor.recent_output(id);
                let text = out
                    .iter()
                    .rev()
                    .take(4)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                return Err(if text.is_empty() {
                    format!("the worker on port {port} exited immediately")
                } else {
                    text
                });
            }
            if TcpStream::connect_timeout(
                &([127, 0, 0, 1], port).into(),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return Ok(());
            }
            if started.elapsed() > timeout {
                return Err(format!(
                    "nothing answered on port {port} within {}s",
                    timeout.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Restarts a running pool so it picks up a changed php.ini; a pool that isn't
    /// running is left alone (it reads the new ini whenever it next starts).
    pub fn restart(&self, version: &str) -> Result<(), String> {
        let workers = {
            let mut pools = self.pools.lock().unwrap();
            let Some(pool) = pools.remove(version) else {
                return Ok(());
            };
            for id in &pool.processes {
                self.supervisor.stop(*id);
            }
            pool.ports.len() as u16
        };
        self.ensure(version, workers).map(|_| ())
    }

    // ------------------------------------------------------------ extensions

    /// Where extensions we download for `version` live: never inside the install
    /// itself, which may be the user's own (Laragon, XAMPP, ...) folder.
    fn downloaded_ext_dir(&self, version: &str) -> PathBuf {
        self.ini_dir(version).join("ext")
    }

    fn overrides_file(&self, version: &str) -> PathBuf {
        self.ini_dir(version).join("extensions.json")
    }

    /// The user's on/off choices; an extension without one follows [`EXTENSIONS`].
    fn overrides(&self, version: &str) -> BTreeMap<String, bool> {
        std::fs::read_to_string(self.overrides_file(version))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save_overrides(&self, version: &str, map: &BTreeMap<String, bool>) -> Result<(), String> {
        let file = self.overrides_file(version);
        std::fs::create_dir_all(self.ini_dir(version)).map_err(|e| e.to_string())?;
        let raw = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
        std::fs::write(&file, raw).map_err(|e| e.to_string())
    }

    /// Every `php_*.dll` this version can load: its own `ext/` plus our downloads.
    pub fn extensions(&self, version: &str) -> Vec<PhpExtension> {
        let overrides = self.overrides(version);
        let mut found: BTreeMap<String, PhpExtension> = BTreeMap::new();
        let dirs = [
            (self.install_dir_of(version).join("ext"), false),
            (self.downloaded_ext_dir(version), true),
        ];
        for (dir, downloaded) in dirs {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                let file = e.file_name().to_string_lossy().to_lowercase();
                let Some(name) = file
                    .strip_prefix("php_")
                    .and_then(|n| n.strip_suffix(".dll"))
                else {
                    continue;
                };
                let enabled = overrides
                    .get(name)
                    .copied()
                    .unwrap_or(EXTENSIONS.contains(&name));
                found.insert(
                    name.to_string(),
                    PhpExtension {
                        name: name.to_string(),
                        enabled,
                        downloaded,
                        dll: e.path(),
                    },
                );
            }
        }
        // PHP 8.5+ has OPcache compiled directly into the binary rather than as ext/php_opcache.dll.
        // If not already discovered as a DLL, register it as a built-in extension so it can be
        // viewed and toggled in the extensions UI.
        if is_php_85_or_newer(version) && !found.contains_key("opcache") {
            let enabled = overrides
                .get("opcache")
                .copied()
                .unwrap_or(EXTENSIONS.contains(&"opcache"));
            found.insert(
                "opcache".to_string(),
                PhpExtension {
                    name: "opcache".to_string(),
                    enabled,
                    downloaded: false,
                    dll: PathBuf::new(),
                },
            );
        }
        found.into_values().collect()
    }

    pub fn extensions_report(&self, version: &str) -> PhpExtensions {
        PhpExtensions {
            version: version.to_string(),
            thread_safe: self.is_thread_safe(version),
            extensions: self.extensions(version),
        }
    }

    /// Turns one extension on or off and restarts that version's pool if it's running.
    pub fn set_extension(&self, version: &str, name: &str, enabled: bool) -> Result<(), String> {
        if !self.extensions(version).iter().any(|e| e.name == name) {
            return Err(format!("PHP {version} has no {name} extension"));
        }
        let mut map = self.overrides(version);
        map.insert(name.to_string(), enabled);
        self.save_overrides(version, &map)?;
        let _ = self.write_ini(version);
        self.restart(version)
    }

    // ---------------------------------------------------------------- xdebug (§13)

    fn xdebug_file(&self, version: &str) -> PathBuf {
        self.ini_dir(version).join("xdebug.json")
    }

    /// The saved Xdebug settings for `version`, or the defaults.
    pub fn xdebug_settings(&self, version: &str) -> XdebugSettings {
        std::fs::read_to_string(self.xdebug_file(version))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn xdebug_report(&self, version: &str) -> XdebugReport {
        let xdebug = self
            .extensions(version)
            .into_iter()
            .find(|e| e.name == "xdebug");
        XdebugReport {
            version: version.to_string(),
            installed: xdebug.is_some(),
            enabled: xdebug.is_some_and(|e| e.enabled),
            settings: self.xdebug_settings(version),
        }
    }

    /// Saves the settings and restarts the version's pool so they take effect.
    pub fn set_xdebug_settings(
        &self,
        version: &str,
        settings: &XdebugSettings,
    ) -> Result<(), String> {
        settings.validate()?;
        std::fs::create_dir_all(self.ini_dir(version)).map_err(|e| e.to_string())?;
        let raw = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
        std::fs::write(self.xdebug_file(version), raw).map_err(|e| e.to_string())?;
        let _ = self.write_ini(version);
        self.restart(version)
    }

    /// TS builds ship `php8ts.dll`, NTS builds `php8.dll`.
    fn is_thread_safe(&self, version: &str) -> bool {
        let major = version.split('.').next().unwrap_or("8");
        self.install_dir_of(version)
            .join(format!("php{major}ts.dll"))
            .is_file()
    }

    /// The system PATH with our downloaded-extension folder first, so an extension's own
    /// dependency DLLs (imagick ships dozens) are found when PHP loads it.
    pub fn path_with_extension_deps(&self, version: &str) -> String {
        let system = std::env::var("PATH").unwrap_or_default();
        format!("{};{system}", self.downloaded_ext_dir(version).display())
    }

    /// Names of the extensions PECL publishes Windows builds for.
    pub fn pecl_packages(&self) -> Result<Vec<String>, String> {
        if let Some(list) = self.pecl_packages.lock().unwrap().clone() {
            return Ok(list);
        }
        let body = self.runtimes.fetch(pecl::RELEASES)?;
        let list = pecl::package_names(&String::from_utf8_lossy(&body));
        *self.pecl_packages.lock().unwrap() = Some(list.clone());
        Ok(list)
    }

    /// Downloads the newest PECL build of `name` matching this PHP (minor version,
    /// TS/NTS, x64), unpacks its DLLs into our extension folder and enables it.
    /// Returns the extension release installed.
    pub fn install_extension(&self, version: &str, name: &str) -> Result<String, String> {
        let name = name.trim().to_lowercase();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("\"{name}\" is not a valid extension name"));
        }
        let minor = version.split('.').take(2).collect::<Vec<_>>().join(".");
        let ts = self.is_thread_safe(version);
        let package_url = format!("{}{name}/", pecl::RELEASES);
        let listing = self
            .runtimes
            .fetch(&package_url)
            .map_err(|_| format!("PECL has no Windows builds of \"{name}\""))?;
        // Builds that match but have no pinned hash: never downloaded (see `pecl::pinned`).
        let mut unverified: Vec<String> = Vec::new();
        // Newest releases often lag behind for older PHP; walk back a few to find a match.
        for release in pecl::releases_newest_first(&String::from_utf8_lossy(&listing))
            .into_iter()
            .take(12)
        {
            let Ok(files) = self.runtimes.fetch(&format!("{package_url}{release}/")) else {
                continue;
            };
            let Some(zip_name) = pecl::matching_zip(
                &String::from_utf8_lossy(&files),
                &name,
                &release,
                &minor,
                ts,
            ) else {
                continue;
            };
            // downloads.php.net publishes no checksums, so only a build whose SHA-256 OLS
            // ships is downloaded, and it is checked before a single file is unpacked.
            let Some(expected) = pecl::pinned(&zip_name) else {
                unverified.push(zip_name);
                continue;
            };
            let zip = self
                .runtimes
                .fetch(&format!("{package_url}{release}/{zip_name}"))?;
            pecl::verify(&zip, &expected, &zip_name)?;
            pecl::extract_dlls(&zip, &self.downloaded_ext_dir(version), &name)?;
            let mut map = self.overrides(version);
            map.insert(name.clone(), true);
            self.save_overrides(version, &map)?;
            self.restart(version)?;
            return Ok(release);
        }
        if let Some(newest) = unverified.first() {
            return Err(format!(
                "{newest} was not downloaded: OLS installs a PECL build only when it ships that \
                 file's SHA-256, and this build is not in its verified list \
                 (downloads.php.net publishes no checksums of its own). Update OLS for a newer \
                 list, or copy a DLL you trust into PHP's ext folder and enable it here."
            ));
        }
        Err(format!(
            "No recent PECL build of {name} matches PHP {minor} {} x64",
            if ts { "thread-safe" } else { "non-thread-safe" }
        ))
    }

    /// Each running pool's worker processes, by PHP version.
    pub fn pool_processes(&self) -> HashMap<String, Vec<ProcessId>> {
        self.pools
            .lock()
            .unwrap()
            .iter()
            .map(|(v, p)| (v.clone(), p.processes.clone()))
            .collect()
    }

    pub fn stop_all(&self) {
        let mut pools = self.pools.lock().unwrap();
        for (_, pool) in pools.drain() {
            for id in pool.processes {
                self.supervisor.stop(id);
            }
        }
    }

    /// Stops pools for versions not in `keep` (a version no site uses any more).
    pub fn retain(&self, keep: &[String]) {
        let mut pools = self.pools.lock().unwrap();
        let stale: Vec<String> = pools
            .keys()
            .filter(|v| !keep.contains(v))
            .cloned()
            .collect();
        for version in stale {
            if let Some(pool) = pools.remove(&version) {
                for id in pool.processes {
                    self.supervisor.stop(id);
                }
            }
        }
    }

    pub fn status(&self) -> Vec<PoolStatus> {
        let pools = self.pools.lock().unwrap();
        let mut list: Vec<PoolStatus> = pools
            .values()
            .map(|p| PoolStatus {
                version: p.version.clone(),
                ports: p.ports.clone(),
                running: p.processes.iter().all(|id| self.supervisor.is_alive(*id)),
            })
            .collect();
        list.sort_by(|a, b| a.version.cmp(&b.version));
        list
    }
}

/// A PHP install found by [`scan_folder`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScannedPhp {
    pub version: String,
    pub php_exe: String,
}

/// Finds PHP installs under `dir`: the folder itself and every folder up to two levels
/// below it that holds both `php.exe` and `php-cgi.exe` (a Laragon-style `bin/php/php-8.4.22...`
/// layout works when pointed at either `bin` or `php`). Versions come from `php -v`, so
/// folder names don't matter.
pub fn scan_folder(dir: &std::path::Path) -> Vec<ScannedPhp> {
    fn candidates(dir: &std::path::Path, depth: u8, out: &mut Vec<PathBuf>) {
        if dir.join("php.exe").is_file() && dir.join("php-cgi.exe").is_file() {
            out.push(dir.to_path_buf());
            return;
        }
        if depth == 0 {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut kids: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            kids.sort();
            for kid in kids {
                candidates(&kid, depth - 1, out);
            }
        }
    }
    let mut dirs = Vec::new();
    candidates(dir, 2, &mut dirs);
    let mut found = Vec::new();
    for d in dirs {
        let exe = d.join("php.exe");
        let out = crate::exec::run_capture(
            &exe,
            &["-v".to_string()],
            None,
            &[],
            std::time::Duration::from_secs(10),
        );
        if let Some(version) = parse_php_version(&out.stdout) {
            found.push(ScannedPhp {
                version,
                php_exe: exe.display().to_string(),
            });
        }
    }
    found
}

/// "PHP 8.4.22 (cli) (built: ...)" gives "8.4.22".
fn parse_php_version(output: &str) -> Option<String> {
    let rest = output.lines().next()?.trim().strip_prefix("PHP ")?;
    let version = rest.split_whitespace().next()?;
    version
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
        .then(|| version.to_string())
}

/// Whether `version` is PHP 8.5 or newer (where OPcache is statically built into the
/// PHP core binary rather than shipped as an external `ext/php_opcache.dll`).
pub fn is_php_85_or_newer(version: &str) -> bool {
    let mut parts = version.split('.').filter_map(|p| {
        p.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .ok()
    });
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    major > 8 || (major == 8 && minor >= 5)
}

/// "8.1" matches "8.1.34"; None (or an exact version) picks accordingly; newest wins ties.
pub fn pick_version(installed: &[String], requested: Option<&str>) -> Option<String> {
    let mut candidates: Vec<&String> = match requested {
        Some(req) if !req.is_empty() => {
            let prefix = format!("{req}.");
            installed
                .iter()
                .filter(|v| v.as_str() == req || v.starts_with(&prefix))
                .collect()
        }
        _ => installed.iter().collect(),
    };
    candidates.sort_by_key(|v| version_key(v));
    candidates.last().map(|v| (*v).clone())
}

fn version_key(version: &str) -> Vec<u32> {
    version.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Parsing and unpacking for PECL's Windows build server.
mod pecl {
    use std::io::Read;
    use std::path::Path;

    pub const RELEASES: &str = "https://downloads.php.net/~windows/pecl/releases/";

    /// The SHA-256 of every PECL build OLS may download, pinned by
    /// `scripts/pin-pecl-hashes.py` and shipped inside the app (so a changed list needs a new
    /// signed release, never a download).
    const PINS: &str = include_str!("../catalog/pecl-pins.json");

    fn pins() -> &'static std::collections::BTreeMap<String, String> {
        static MAP: std::sync::OnceLock<std::collections::BTreeMap<String, String>> =
            std::sync::OnceLock::new();
        MAP.get_or_init(|| {
            let v: serde_json::Value = serde_json::from_str(PINS).unwrap_or_default();
            v["builds"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(file, hash)| {
                            let hash = hash.as_str()?.trim().to_ascii_lowercase();
                            (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
                                .then(|| (file.to_ascii_lowercase(), hash))
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
    }

    /// The pinned SHA-256 of one build file, e.g. `php_redis-6.2.0-8.3-nts-vs16-x64.zip`.
    pub fn pinned(zip_name: &str) -> Option<String> {
        pins().get(&zip_name.to_ascii_lowercase()).cloned()
    }

    /// The downloaded bytes are exactly the pinned build, or nothing is unpacked.
    pub fn verify(bytes: &[u8], expected: &str, zip_name: &str) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let actual: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if actual.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(format!(
                "{zip_name} was downloaded but is not the verified file (SHA-256 {actual}, expected {expected}), so nothing was installed. The download may be damaged or the file was changed on the server; try again later."
            ))
        }
    }

    /// Every `href="..."` target in an Apache directory listing.
    fn hrefs(html: &str) -> impl Iterator<Item = &str> {
        html.split("href=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
    }

    pub fn package_names(html: &str) -> Vec<String> {
        let mut names: Vec<String> = hrefs(html)
            .filter_map(|h| h.strip_suffix('/'))
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .map(|n| n.to_lowercase())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Release folders, stable ones newest first, then pre-releases newest first.
    pub fn releases_newest_first(html: &str) -> Vec<String> {
        let key = |v: &str| -> Vec<u32> {
            v.split(|c: char| !c.is_ascii_digit())
                .filter(|p| !p.is_empty())
                .map(|p| p.parse().unwrap_or(0))
                .collect()
        };
        let mut all: Vec<String> = hrefs(html)
            .filter_map(|h| h.strip_suffix('/'))
            .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
            .map(str::to_string)
            .collect();
        all.sort_by(|a, b| {
            let stable = |v: &str| v.chars().all(|c| c.is_ascii_digit() || c == '.');
            stable(b).cmp(&stable(a)).then_with(|| key(b).cmp(&key(a)))
        });
        all.dedup();
        all
    }

    /// `php_redis-6.2.0-8.3-nts-vs16-x64.zip` for PHP 8.3 NTS; the compiler part varies.
    pub fn matching_zip(
        html: &str,
        name: &str,
        release: &str,
        minor: &str,
        ts: bool,
    ) -> Option<String> {
        let prefix = format!(
            "php_{name}-{release}-{minor}-{}-",
            if ts { "ts" } else { "nts" }
        )
        .to_lowercase();
        hrefs(html)
            .map(|h| h.rsplit('/').next().unwrap_or(h))
            .find(|f| {
                f.to_lowercase().starts_with(&prefix) && f.to_lowercase().ends_with("-x64.zip")
            })
            .map(str::to_string)
    }

    /// Writes every DLL in the zip into `dest` (flattened): the extension itself plus any
    /// libraries it depends on. Fails when the extension's own DLL isn't in there.
    pub fn extract_dlls(zip: &[u8], dest: &Path, name: &str) -> Result<(), String> {
        let mut archive =
            zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| e.to_string())?;
        let wanted = format!("php_{name}.dll");
        let mut files = Vec::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let path = entry.name().map_err(|e| e.to_string())?.replace('\\', "/");
            let file = path.rsplit('/').next().unwrap_or_default().to_string();
            if !entry.is_file() || !file.to_lowercase().ends_with(".dll") {
                continue;
            }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            files.push((file, bytes));
        }
        if !files.iter().any(|(f, _)| f.eq_ignore_ascii_case(&wanted)) {
            return Err(format!("the download has no {wanted}"));
        }
        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        for (file, bytes) in files {
            // A running php-cgi holds its DLLs open; the caller restarts the pool after.
            std::fs::write(dest.join(&file), bytes).map_err(|e| {
                format!("could not write {file}: {e} (stop the web server and retry)")
            })?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const RELEASES_HTML: &str = r#"<a href="?C=N;O=D">Name</a><a href="/~windows/pecl/releases/">Parent</a>
            <a href="6.1.0/">6.1.0/</a><a href="6.10.0/">6.10.0/</a><a href="6.2.0RC1/">6.2.0RC1/</a><a href="logs/">logs/</a>"#;

        #[test]
        fn only_a_byte_exact_pinned_build_passes() {
            use sha2::{Digest, Sha256};
            let bytes = b"PK\x03\x04 a pretend build";
            let good: String = Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert!(verify(bytes, &good, "x.zip").is_ok());
            assert!(verify(bytes, &good.to_uppercase(), "x.zip").is_ok());
            let mut tampered = bytes.to_vec();
            tampered[5] ^= 1;
            let e = verify(&tampered, &good, "x.zip").unwrap_err();
            assert!(
                e.contains("not the verified file") && e.contains(&good),
                "{e}"
            );
            assert!(
                verify(bytes, "", "x.zip").is_err(),
                "an empty hash never passes"
            );
        }

        #[test]
        fn the_shipped_pin_list_is_well_formed() {
            let v: serde_json::Value = serde_json::from_str(PINS).expect("valid JSON");
            let raw = v["builds"].as_object().expect("a builds object");
            assert_eq!(
                pins().len(),
                raw.len(),
                "every entry is a 64-hex SHA-256 (a bad one would be silently unusable)"
            );
            for (file, hash) in raw {
                assert!(
                    file.starts_with("php_") && file.ends_with("-x64.zip"),
                    "{file}"
                );
                assert_eq!(
                    pinned(&file.to_uppercase()),
                    Some(hash.as_str().unwrap().to_ascii_lowercase())
                );
            }
            assert!(pinned("php_unknown-1.0.0-8.3-nts-vs16-x64.zip").is_none());
        }

        #[test]
        fn releases_sort_numerically_with_stable_first() {
            assert_eq!(
                releases_newest_first(RELEASES_HTML),
                vec!["6.10.0", "6.1.0", "6.2.0RC1"]
            );
        }

        #[test]
        fn picks_the_zip_for_this_php_minor_and_thread_safety() {
            let html = r#"<a href="php_redis-6.2.0-8.3-nts-vs16-x86.zip">
                <a href="php_redis-6.2.0-8.3-ts-vs16-x64.zip"><a href="php_redis-6.2.0-8.3-nts-vs16-x64.zip">
                <a href="php_redis-6.2.0-8.4-nts-vs17-x64.zip">"#;
            assert_eq!(
                matching_zip(html, "redis", "6.2.0", "8.3", false).as_deref(),
                Some("php_redis-6.2.0-8.3-nts-vs16-x64.zip")
            );
            assert_eq!(
                matching_zip(html, "redis", "6.2.0", "8.3", true).as_deref(),
                Some("php_redis-6.2.0-8.3-ts-vs16-x64.zip")
            );
            assert_eq!(matching_zip(html, "redis", "6.2.0", "8.5", false), None);
        }

        #[test]
        fn package_names_skip_sort_links_and_parents() {
            let html = r#"<a href="?C=N;O=D"><a href="/~windows/pecl/"><a href="apcu/"><a href="Xdebug/"><a href="redis/">"#;
            assert_eq!(package_names(html), vec!["apcu", "redis", "xdebug"]);
        }
    }
}

/// Remove stale generated files (`php.ini`, `opcache/`) from `services/php/<version>` after
/// that PHP runtime has been uninstalled. If the directory has no user configuration or data
/// remaining (only empty/template `overrides.ini`), the directory itself is removed.
/// Shared root files such as `ols-dumps.php` and `ols-prepend.php` are never touched.
pub fn cleanup_removed_ini_dir(paths: &AppPaths, version: &str) -> bool {
    let trimmed = version.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 40
        && !trimmed.contains("..")
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'));
    if !valid {
        return false;
    }
    let root = paths.services_dir().join("php");
    let dir = root.join(trimmed);
    if !dir.is_dir() || dir.parent() != Some(root.as_path()) {
        return false;
    }
    let mut removed_any = false;
    let ini_file = dir.join("php.ini");
    if ini_file.is_file() && std::fs::remove_file(&ini_file).is_ok() {
        removed_any = true;
    }
    let opcache_dir = dir.join("opcache");
    if opcache_dir.is_dir() && std::fs::remove_dir_all(&opcache_dir).is_ok() {
        removed_any = true;
    }

    let has_user_data = std::fs::read_dir(&dir).ok().is_some_and(|rd| {
        rd.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let path = entry.path();
            match name.as_str() {
                "overrides.ini" => std::fs::read_to_string(&path).ok().is_some_and(|raw| {
                    raw.lines().any(|line| {
                        let t = line.trim();
                        !t.is_empty() && !t.starts_with(';') && !t.starts_with('#')
                    })
                }),
                "conf.d" | "ext" | "xdebug" => {
                    path.is_dir()
                        && std::fs::read_dir(&path)
                            .ok()
                            .is_some_and(|mut inner| inner.next().is_some())
                }
                _ => true,
            }
        })
    });

    if !has_user_data && std::fs::remove_dir_all(&dir).is_ok() {
        removed_any = true;
    }
    removed_any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_the_version_out_of_php_dash_v() {
        assert_eq!(
            parse_php_version("PHP 8.4.22 (cli) (built: Jul  1 2026) (NTS)\nCopyright").as_deref(),
            Some("8.4.22")
        );
        assert_eq!(
            parse_php_version("PHP 8.5.0-dev (cli)").as_deref(),
            Some("8.5.0-dev")
        );
        assert_eq!(parse_php_version("not php"), None);
    }

    #[test]
    fn scan_ignores_folders_without_php_cgi_and_survives_unrunnable_binaries() {
        let root = tempfile::tempdir().unwrap();
        let fake = root.path().join("php").join("php-8.1");
        std::fs::create_dir_all(&fake).unwrap();
        std::fs::write(fake.join("php.exe"), "").unwrap();
        std::fs::write(fake.join("php-cgi.exe"), "").unwrap();
        let cli_only = root.path().join("php").join("cli-only");
        std::fs::create_dir_all(&cli_only).unwrap();
        std::fs::write(cli_only.join("php.exe"), "").unwrap();
        // Empty stand-ins can't report a version, so nothing is registered and nothing panics.
        assert!(scan_folder(root.path()).is_empty());
    }

    #[test]
    fn pick_version_matches_minor_prefix_and_defaults_to_newest() {
        let installed = v(&["8.1.34", "8.4.26", "8.4.9"]);
        assert_eq!(
            pick_version(&installed, Some("8.1")).as_deref(),
            Some("8.1.34")
        );
        assert_eq!(
            pick_version(&installed, Some("8.4")).as_deref(),
            Some("8.4.26"),
            "8.4.26 > 8.4.9 numerically"
        );
        assert_eq!(
            pick_version(&installed, Some("8.4.9")).as_deref(),
            Some("8.4.9")
        );
        assert_eq!(pick_version(&installed, None).as_deref(), Some("8.4.26"));
        assert_eq!(pick_version(&installed, Some("7.4")), None);
        assert_eq!(
            pick_version(&installed, Some("8.4.2")),
            None,
            "'8.4.2' must not prefix-match '8.4.26'"
        );
    }

    #[test]
    fn pool_ids_and_ports_are_stable_and_distinct_per_minor_version() {
        assert_eq!(PhpPools::pool_id("8.1.34"), "php_81");
        let a = PhpPools::ports_for("8.1.34", 3);
        let b = PhpPools::ports_for("8.4.26", 3);
        assert_eq!(a, vec![10810, 10811, 10812]);
        assert!(a.iter().all(|p| !b.contains(p)));
    }

    #[test]
    fn identifies_php_85_and_newer() {
        assert!(is_php_85_or_newer("8.5.12"));
        assert!(is_php_85_or_newer("8.5.0"));
        assert!(is_php_85_or_newer("8.5.0-dev"));
        assert!(is_php_85_or_newer("8.5"));
        assert!(is_php_85_or_newer("8.6.0"));
        assert!(is_php_85_or_newer("9.0.0"));

        assert!(!is_php_85_or_newer("8.4.24"));
        assert!(!is_php_85_or_newer("8.4.0"));
        assert!(!is_php_85_or_newer("8.1.34"));
        assert!(!is_php_85_or_newer("7.4.33"));
        assert!(!is_php_85_or_newer("not php"));
        assert!(!is_php_85_or_newer(""));
    }

    #[test]
    fn php_85_builtin_opcache_and_aslr_file_cache_handling() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::resolve_at(tmp.path());
        let runtimes = Arc::new(RuntimeManager::new(paths.clone()));
        let supervisor = Arc::new(ProcessSupervisor::new());
        let pools = PhpPools::new(paths.clone(), runtimes, supervisor);

        let fake_dir = tmp.path().join("php-8.5.12");
        let ext_dir = fake_dir.join("ext");
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(ext_dir.join("php_curl.dll"), "").unwrap();
        // Notice: no php_opcache.dll exists in ext/

        pools.set_external(vec![("8.5.12".to_string(), fake_dir.join("php.exe"))]);

        // 1. Extensions list must report opcache as built-in and enabled
        let exts = pools.extensions("8.5.12");
        let opcache_ext = exts.iter().find(|e| e.name == "opcache");
        assert!(
            opcache_ext.is_some(),
            "opcache must be discovered on PHP 8.5+ without a DLL"
        );
        assert!(opcache_ext.unwrap().enabled);
        assert!(!opcache_ext.unwrap().downloaded);

        // 2. Generated php.ini must configure opcache.file_cache and opcache.file_cache_fallback,
        // and must NOT emit zend_extension for opcache.
        let ini_dir = pools.write_ini("8.5.12").unwrap();
        let ini = std::fs::read_to_string(ini_dir.join("php.ini")).unwrap();
        assert!(!ini.contains("zend_extension=\"\""));
        assert!(!ini.contains("zend_extension="));
        assert!(ini.contains("opcache.enable = 1"));
        assert!(ini.contains("opcache.file_cache_fallback = 1"));
        assert!(ini.contains("opcache.file_cache = "));
        let expected_cache_dir = ini_dir.join("opcache");
        assert!(
            expected_cache_dir.is_dir(),
            "opcache cache directory must be created"
        );

        // 3. User overrides template must be created
        let overrides_file = ini_dir.join("overrides.ini");
        assert!(
            overrides_file.is_file(),
            "overrides.ini template must exist"
        );

        // 4. When opcache is toggled off, it must explicitly emit opcache.enable = 0
        let mut map = BTreeMap::new();
        map.insert("opcache".to_string(), false);
        pools.save_overrides("8.5.12", &map).unwrap();

        let ini_dir = pools.write_ini("8.5.12").unwrap();
        let ini_disabled = std::fs::read_to_string(ini_dir.join("php.ini")).unwrap();
        assert!(ini_disabled.contains("opcache.enable = 0"));
        assert!(ini_disabled.contains("opcache.enable_cli = 0"));
    }

    #[test]
    fn dump_prepend_is_only_added_when_switched_on_and_not_in_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::resolve_at(tmp.path());
        let runtimes = Arc::new(RuntimeManager::new(paths.clone()));
        let supervisor = Arc::new(ProcessSupervisor::new());
        let pools = PhpPools::new(paths.clone(), runtimes, supervisor);
        let fake_dir = tmp.path().join("php-8.4.24");
        std::fs::create_dir_all(fake_dir.join("ext")).unwrap();
        pools.set_external(vec![("8.4.24".to_string(), fake_dir.join("php.exe"))]);
        let ini_dir = pools.ini_dir("8.4.24");
        std::fs::create_dir_all(&ini_dir).unwrap();
        std::fs::write(
            ini_dir.join("overrides.ini"),
            "memory_limit = 1G
",
        )
        .unwrap();
        let read = |p: &PhpPools| {
            let dir = p.write_ini("8.4.24").unwrap();
            std::fs::read_to_string(dir.join("php.ini")).unwrap()
        };

        let off = read(&pools);
        assert!(!off.contains("auto_prepend_file"));

        pools.set_dump_prepend(true);
        let on = read(&pools);
        let hook = on.find("auto_prepend_file = ").expect("prepend line");
        let overrides = on.find("--- User Overrides").expect("overrides block");
        assert!(hook < overrides, "ours must come before the user's block");

        // Switching off again gives exactly the old ini back.
        pools.set_dump_prepend(false);
        assert_eq!(read(&pools), off);

        // A user's own auto_prepend_file wins; ours is not added.
        std::fs::write(
            ini_dir.join("overrides.ini"),
            "auto_prepend_file = \"C:/mine.php\"
",
        )
        .unwrap();
        pools.set_dump_prepend(true);
        let conflict = read(&pools);
        assert_eq!(conflict.matches("auto_prepend_file").count(), 1);
        assert!(conflict.contains("C:/mine.php"));
    }

    #[test]
    fn php_ini_appends_user_overrides_and_conf_d() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::resolve_at(tmp.path());
        let runtimes = Arc::new(RuntimeManager::new(paths.clone()));
        let supervisor = Arc::new(ProcessSupervisor::new());
        let pools = PhpPools::new(paths.clone(), runtimes, supervisor);

        let fake_dir = tmp.path().join("php-8.4.24");
        let ext_dir = fake_dir.join("ext");
        std::fs::create_dir_all(&ext_dir).unwrap();
        pools.set_external(vec![("8.4.24".to_string(), fake_dir.join("php.exe"))]);

        let ini_dir = pools.ini_dir("8.4.24");
        std::fs::create_dir_all(&ini_dir).unwrap();
        std::fs::write(
            ini_dir.join("overrides.ini"),
            "memory_limit = 1024M\nupload_max_filesize = 512M\n",
        )
        .unwrap();

        let conf_d = ini_dir.join("conf.d");
        std::fs::create_dir_all(&conf_d).unwrap();
        std::fs::write(conf_d.join("99-custom.ini"), "max_input_vars = 5000\n").unwrap();

        let res_dir = pools.write_ini("8.4.24").unwrap();
        let ini = std::fs::read_to_string(res_dir.join("php.ini")).unwrap();

        assert!(ini.contains("--- User Overrides (overrides.ini) ---"));
        assert!(ini.contains("memory_limit = 1024M"));
        assert!(ini.contains("upload_max_filesize = 512M"));
        assert!(ini.contains("--- User Overrides (conf.d/99-custom.ini) ---"));
        assert!(ini.contains("max_input_vars = 5000"));
    }

    #[test]
    fn write_ini_mirrors_managed_install_only() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::resolve_at(tmp.path());
        let runtimes = Arc::new(RuntimeManager::new(paths.clone()));
        let supervisor = Arc::new(ProcessSupervisor::new());
        let pools = PhpPools::new(paths.clone(), runtimes.clone(), supervisor);

        let managed = runtimes.install_dir("php", "8.4.29");
        std::fs::create_dir_all(managed.join("ext")).unwrap();
        std::fs::write(managed.join("php.exe"), b"fake").unwrap();
        std::fs::write(managed.join("ext").join("php_curl.dll"), b"dll").unwrap();

        let service_dir = pools.write_ini("8.4.29").unwrap();
        let svc_ini = std::fs::read_to_string(service_dir.join("php.ini")).unwrap();
        let rt_ini = std::fs::read_to_string(managed.join("php.ini")).unwrap();
        assert_eq!(svc_ini, rt_ini);
        assert!(rt_ini.contains("8.4.29/ext/php_curl.dll"));

        let ext_dir = tmp.path().join("external-php");
        std::fs::create_dir_all(ext_dir.join("ext")).unwrap();
        std::fs::write(ext_dir.join("php.exe"), b"fake").unwrap();
        pools.set_external(vec![("8.3.10".to_string(), ext_dir.join("php.exe"))]);
        let _ = pools.write_ini("8.3.10").unwrap();
        assert!(!ext_dir.join("php.ini").exists());
    }

    #[test]
    fn cleanup_removed_ini_dir_drops_stale_files_and_keeps_custom_data() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::resolve_at(tmp.path());
        let root = paths.services_dir().join("php");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ols-dumps.php"), "<?php return [];").unwrap();

        // Template-only dir is completely removed.
        let plain = root.join("8.4.27-1");
        std::fs::create_dir_all(plain.join("opcache")).unwrap();
        std::fs::write(plain.join("php.ini"), "extension_dir = \"old\"").unwrap();
        std::fs::write(plain.join("overrides.ini"), "; comment only\n").unwrap();
        assert!(cleanup_removed_ini_dir(&paths, "8.4.27-1"));
        assert!(!plain.exists());

        // Dir with custom overrides keeps user data while dropping php.ini and opcache/.
        let custom = root.join("8.4.28");
        std::fs::create_dir_all(custom.join("opcache")).unwrap();
        std::fs::create_dir_all(custom.join("conf.d")).unwrap();
        std::fs::write(custom.join("php.ini"), "extension_dir = \"old\"").unwrap();
        std::fs::write(custom.join("overrides.ini"), "memory_limit = 2G\n").unwrap();
        std::fs::write(custom.join("conf.d").join("x.ini"), "max_input_vars = 9\n").unwrap();
        assert!(cleanup_removed_ini_dir(&paths, "8.4.28"));
        assert!(custom.exists());
        assert!(!custom.join("php.ini").exists());
        assert!(!custom.join("opcache").exists());
        assert!(custom.join("overrides.ini").exists());
        assert!(custom.join("conf.d").join("x.ini").exists());

        // Traversal rejected and shared root files untouched.
        assert!(!cleanup_removed_ini_dir(&paths, "../evil"));
        assert!(root.join("ols-dumps.php").exists());
    }
}
