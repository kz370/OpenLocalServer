//! Opt-in per-site Live Reload (2.17.0).
//!
//! Runs a lightweight loopback HTTP + SSE server (`hyper`) and a debounced recursive
//! file watcher (`notify_debouncer_mini`) for sites with `live_reload: true`.
//! - Both PHP and Static sites proxy `/.ols-livereload/*` from the site's own vhost to
//!   this server (same-origin, so HTTPS sites never trigger mixed-content errors).
//! - PHP sites inject `<script src="/.ols-livereload/client.js" defer></script>` via
//!   `ols-prepend.php` on `text/html` responses.
//! - Static sites route `/` through this server's traversal-safe static injector so
//!   Nginx, Apache, and Caddy behave identically without third-party modules.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use notify::RecursiveMode;
use notify_debouncer_mini::new_debouncer;
use tokio::net::TcpListener;
use tokio::sync::broadcast;

use crate::app::Inner;
use crate::domain::SiteKind;
use crate::error::CoreError;

const CLIENT_JS: &str = r#"(function () {
  if (window.__olsLiveReload) return;
  window.__olsLiveReload = true;
  var retry = 1000;
  function refreshCss() {
    var links = document.querySelectorAll('link[rel="stylesheet"]');
    var stamp = Date.now();
    links.forEach(function (link) {
      var href = link.getAttribute('href');
      if (!href) return;
      try {
        var url = new URL(href, window.location.href);
        if (url.origin !== window.location.origin) return;
        url.searchParams.set('_ols_lr', String(stamp));
        link.setAttribute('href', url.pathname + url.search + url.hash);
      } catch (e) {}
    });
  }
  function connect() {
    var es = new EventSource('/.ols-livereload/events');
    es.onopen = function () { retry = 1000; };
    es.onmessage = function (ev) {
      try {
        var data = JSON.parse(ev.data);
        if (data && data.css) {
          refreshCss();
          return;
        }
      } catch (e) {}
      window.location.reload();
    };
    es.onerror = function () {
      es.close();
      setTimeout(connect, retry);
      retry = Math.min(retry * 2, 10000);
    };
  }
  connect();
})();
"#;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "vendor",
    "storage",
    ".openlocalserver",
    ".idea",
    ".vscode",
    "bootstrap",
];

#[derive(Debug, Clone)]
pub struct ReloadEvent {
    pub hostname: String,
    pub css_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveReloadTarget {
    pub hostname: String,
    pub watch_root: PathBuf,
    pub doc_root: PathBuf,
    pub is_static: bool,
}

pub struct LiveReloadManager {
    runtime: Arc<tokio::runtime::Runtime>,
    port: OnceLock<u16>,
    start_lock: Mutex<()>,
    tx: broadcast::Sender<ReloadEvent>,
    targets: Arc<Mutex<HashMap<String, LiveReloadTarget>>>,
    watcher_running: Mutex<bool>,
}

impl Default for LiveReloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveReloadManager {
    pub fn new() -> Self {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("livereload tokio runtime"),
        );
        let (tx, _) = broadcast::channel(128);
        Self {
            runtime,
            port: OnceLock::new(),
            start_lock: Mutex::new(()),
            tx,
            targets: Arc::new(Mutex::new(HashMap::new())),
            watcher_running: Mutex::new(false),
        }
    }

    pub fn port(&self) -> Option<u16> {
        self.port.get().copied()
    }

    pub fn sync_sites(&self, list: Vec<LiveReloadTarget>) -> Option<u16> {
        {
            let mut guard = self.targets.lock().unwrap();
            guard.clear();
            for item in list {
                guard.insert(item.hostname.to_ascii_lowercase(), item);
            }
        }
        let has_any = !self.targets.lock().unwrap().is_empty();
        if !has_any {
            return self.port();
        }
        let port = self.ensure_server();
        self.ensure_watcher();
        port
    }

    fn ensure_server(&self) -> Option<u16> {
        if let Some(p) = self.port.get().copied() {
            return Some(p);
        }
        let _guard = self.start_lock.lock().unwrap();
        if let Some(p) = self.port.get().copied() {
            return Some(p);
        }

        let tx = self.tx.clone();
        let targets = Arc::clone(&self.targets);
        let bound_port = self.runtime.block_on(async move {
            let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
                .await
                .ok()?;
            let addr = listener.local_addr().ok()?;
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        continue;
                    };
                    let io = TokioIo::new(stream);
                    let tx = tx.clone();
                    let targets = Arc::clone(&targets);
                    tokio::spawn(async move {
                        let svc = service_fn(move |req| {
                            handle_request(req, tx.clone(), Arc::clone(&targets))
                        });
                        let _ = http1::Builder::new().serve_connection(io, svc).await;
                    });
                }
            });
            Some(addr.port())
        })?;
        let _ = self.port.set(bound_port);
        Some(bound_port)
    }

    fn ensure_watcher(&self) {
        let mut running = self.watcher_running.lock().unwrap();
        if *running {
            return;
        }
        *running = true;
        drop(running);

        let targets = Arc::clone(&self.targets);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (ev_tx, ev_rx) = std::sync::mpsc::channel();
            let Ok(mut debouncer) = new_debouncer(Duration::from_millis(200), ev_tx) else {
                return;
            };
            let mut watched: HashMap<String, PathBuf> = HashMap::new();
            loop {
                let desired: HashMap<String, PathBuf> = {
                    targets
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(h, t)| (h.clone(), t.watch_root.clone()))
                        .collect()
                };

                // Unwatch removed/disabled sites
                let stale: Vec<String> = watched
                    .keys()
                    .filter(|k| desired.get(*k) != watched.get(*k))
                    .cloned()
                    .collect();
                for key in stale {
                    if let Some(old_path) = watched.remove(&key) {
                        if !watched.values().any(|p| p == &old_path) {
                            let _ = debouncer.watcher().unwatch(&old_path);
                        }
                    }
                }

                // Watch new/changed sites
                for (host, path) in desired {
                    if !watched.contains_key(&host) && path.is_dir() {
                        let already = watched.values().any(|p| p == &path);
                        if already
                            || debouncer
                                .watcher()
                                .watch(&path, RecursiveMode::Recursive)
                                .is_ok()
                        {
                            watched.insert(host, path);
                        }
                    }
                }

                match ev_rx.recv_timeout(Duration::from_millis(600)) {
                    Ok(Ok(events)) => {
                        let mut by_host: HashMap<String, Vec<PathBuf>> = HashMap::new();
                        for ev in events {
                            if should_ignore(&ev.path) {
                                continue;
                            }
                            for (host, root) in &watched {
                                if ev.path.starts_with(root) {
                                    by_host
                                        .entry(host.clone())
                                        .or_default()
                                        .push(ev.path.clone());
                                }
                            }
                        }
                        for (hostname, paths) in by_host {
                            let css_only = classify_css_only(&paths);
                            let _ = tx.send(ReloadEvent { hostname, css_only });
                        }
                    }
                    Ok(Err(_)) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
    }
}

type BoxBody = http_body_util::combinators::BoxBody<Bytes, Infallible>;

fn full_body(bytes: impl Into<Bytes>) -> BoxBody {
    http_body_util::Full::new(bytes.into()).boxed()
}

fn host_from_request(req: &Request<Incoming>) -> String {
    if let Some(h) = req
        .headers()
        .get("x-ols-lr-site")
        .and_then(|v| v.to_str().ok())
    {
        return h.trim().to_ascii_lowercase();
    }
    if let Some(h) = req.headers().get("host").and_then(|v| v.to_str().ok()) {
        let stripped = h.split(':').next().unwrap_or(h).trim();
        return stripped.to_ascii_lowercase();
    }
    String::new()
}

async fn handle_request(
    req: Request<Incoming>,
    tx: broadcast::Sender<ReloadEvent>,
    targets: Arc<Mutex<HashMap<String, LiveReloadTarget>>>,
) -> Result<Response<BoxBody>, Infallible> {
    let path = req.uri().path();
    if path == "/.ols-livereload/client.js" {
        return Ok(Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/javascript; charset=utf-8")
            .header("cache-control", "no-store")
            .body(full_body(CLIENT_JS))
            .unwrap());
    }

    if path == "/.ols-livereload/events" {
        let (body_tx, body_rx) =
            tokio::sync::mpsc::channel::<Result<hyper::body::Frame<Bytes>, Infallible>>(16);
        let host_clone = host_from_request(&req);
        let mut sub = tx.subscribe();
        tokio::spawn(async move {
            let _ = body_tx
                .send(Ok(hyper::body::Frame::data(Bytes::from_static(
                    b": connected\n\n",
                ))))
                .await;
            let mut ticker = tokio::time::interval(Duration::from_secs(25));
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if body_tx.send(Ok(hyper::body::Frame::data(Bytes::from_static(b": keepalive\n\n")))).await.is_err() {
                            break;
                        }
                    }
                    msg = sub.recv() => {
                        match msg {
                            Ok(ev) if host_clone.is_empty() || ev.hostname == host_clone => {
                                let payload = format!("data: {{\"css\":{}}}\n\n", ev.css_only);
                                if body_tx.send(Ok(hyper::body::Frame::data(Bytes::from(payload)))).await.is_err() {
                                    break;
                                }
                            }
                            Ok(_) => {}
                            Err(broadcast::error::RecvError::Lagged(_)) => {}
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                }
            }
        });
        let body = http_body_util::StreamBody::new(ReceiverStream(body_rx)).boxed();
        return Ok(Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "text/event-stream; charset=utf-8")
            .header("cache-control", "no-cache")
            .header("x-accel-buffering", "no")
            .body(body)
            .unwrap());
    }

    // Static site HTML injector
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return Ok(Response::builder()
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .body(full_body("Method Not Allowed"))
            .unwrap());
    }

    let host = host_from_request(&req);
    let doc_root = {
        targets
            .lock()
            .unwrap()
            .get(&host)
            .filter(|t| t.is_static)
            .map(|t| t.doc_root.clone())
    };
    let Some(doc_root) = doc_root else {
        return Ok(Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(full_body("Not Found"))
            .unwrap());
    };

    let Some(file_path) = safe_static_path(&doc_root, path) else {
        return Ok(Response::builder()
            .status(StatusCode::FORBIDDEN)
            .body(full_body("Forbidden"))
            .unwrap());
    };

    let resolved = if file_path.is_dir() {
        file_path.join("index.html")
    } else {
        file_path
    };

    let Ok(bytes) = tokio::fs::read(&resolved).await else {
        return Ok(Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(full_body("Not Found"))
            .unwrap());
    };

    let ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = mime_for_ext(&ext);

    if matches!(ext.as_str(), "html" | "htm") {
        let html = String::from_utf8_lossy(&bytes);
        let injected = inject_script_html(&html);
        return Ok(Response::builder()
            .status(StatusCode::OK)
            .header("content-type", mime)
            .header("cache-control", "no-store")
            .body(full_body(injected))
            .unwrap());
    }

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header("content-type", mime)
        .body(full_body(bytes))
        .unwrap())
}

struct ReceiverStream(tokio::sync::mpsc::Receiver<Result<hyper::body::Frame<Bytes>, Infallible>>);

impl futures_util::Stream for ReceiverStream {
    type Item = Result<hyper::body::Frame<Bytes>, Infallible>;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}

/// Resolves `uri_path` safely under `doc_root`, blocking traversal outside `doc_root`.
pub fn safe_static_path(doc_root: &Path, uri_path: &str) -> Option<PathBuf> {
    let Ok(canon_root) = std::fs::canonicalize(doc_root) else {
        return None;
    };
    let rel = uri_path.trim_start_matches('/');
    let mut joined = canon_root.clone();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => joined.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let check = if joined.exists() {
        std::fs::canonicalize(&joined).ok()?
    } else {
        joined
    };
    check.starts_with(&canon_root).then_some(check)
}

pub fn inject_script_html(html: &str) -> String {
    const TAG: &str = r#"<script src="/.ols-livereload/client.js" defer></script>"#;
    if html.contains("/.ols-livereload/client.js") {
        return html.to_string();
    }
    let lower = html.to_ascii_lowercase();
    if let Some(pos) = lower.rfind("</body>") {
        let mut out = String::with_capacity(html.len() + TAG.len());
        out.push_str(&html[..pos]);
        out.push_str(TAG);
        out.push_str(&html[pos..]);
        out
    } else {
        format!("{html}{TAG}")
    }
}

pub fn should_ignore(path: &Path) -> bool {
    for comp in path.components() {
        if let Component::Normal(s) = comp {
            let name = s.to_string_lossy();
            if IGNORED_DIRS.iter().any(|d| name.eq_ignore_ascii_case(d)) {
                return true;
            }
        }
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name.ends_with(".log")
        || name.ends_with(".tmp")
        || name.ends_with(".swp")
        || name.contains(".sqlite")
        || name.ends_with("-wal")
        || name.ends_with("-shm")
}

pub fn classify_css_only(paths: &[PathBuf]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"))
        })
}

/// Writes `ols-livereload.php` mapping enabled PHP hostnames to `true`.
pub fn write_php_map(paths: &crate::paths::AppPaths, hostnames: &[String]) -> std::io::Result<()> {
    let dir = paths.services_dir().join("php");
    std::fs::create_dir_all(&dir)?;
    let mut map: BTreeMap<String, bool> = BTreeMap::new();
    for host in hostnames {
        let h = host.to_ascii_lowercase();
        if crate::domain::validate_hostname(&h).is_ok() {
            map.insert(h, true);
        }
    }
    let entries: Vec<String> = map.keys().map(|h| format!("'{h}' => true")).collect();
    let content = format!("<?php return [{}];\n", entries.join(", "));
    let target = dir.join("ols-livereload.php");
    let tmp = dir.join(format!("ols-livereload.php.tmp.{}", std::process::id()));
    std::fs::write(&tmp, content)?;
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

impl Inner {
    /// Synchronizes the Live Reload watcher, PHP prepend flag, and web server port.
    pub fn sync_livereload(&self) {
        let domains = self.domains.lock().unwrap().list();
        let projects = self.projects.lock().unwrap().list();

        let mut targets = Vec::new();
        let mut php_hosts = Vec::new();

        for d in domains.into_iter().filter(|d| d.enabled && d.live_reload) {
            let watch_root = d
                .project_id
                .as_deref()
                .and_then(|pid| projects.iter().find(|p| p.id == pid))
                .map(|p| PathBuf::from(&p.path))
                .unwrap_or_else(|| PathBuf::from(&d.root));
            if matches!(d.kind, SiteKind::Php { .. }) {
                php_hosts.push(d.hostname.clone());
            }
            targets.push(LiveReloadTarget {
                hostname: d.hostname,
                watch_root,
                doc_root: PathBuf::from(&d.root),
                is_static: matches!(d.kind, SiteKind::Static),
            });
        }

        let has_php_lr = !php_hosts.is_empty();
        self.php.set_live_reload_prepend(has_php_lr);
        if has_php_lr || self.php.dump_prepend_enabled() {
            let _ = crate::dumps::prepend_ini_line(&self.paths);
        }
        let _ = write_php_map(&self.paths, &php_hosts);

        let port = self.livereload.sync_sites(targets);
        self.web.set_live_reload_port(port);
    }

    pub fn set_site_live_reload(&self, hostname: &str, enabled: bool) -> Result<(), CoreError> {
        let mut domain = self
            .domains
            .lock()
            .unwrap()
            .get(hostname)
            .ok_or_else(|| CoreError::DomainError(format!("domain '{hostname}' not found")))?;
        domain.live_reload = enabled;
        self.update_domain(domain)?;
        self.sync_livereload();
        self.reconcile()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_noisy_directories_and_temp_files() {
        assert!(should_ignore(Path::new(r"C:\site\node_modules\a.js")));
        assert!(should_ignore(Path::new(r"C:\site\vendor\pkg\x.php")));
        assert!(should_ignore(Path::new(r"C:\site\.git\index")));
        assert!(should_ignore(Path::new(r"C:\site\storage\logs\app.log")));
        assert!(should_ignore(Path::new(r"C:\site\db.sqlite-wal")));
        assert!(!should_ignore(Path::new(r"C:\site\public\app.css")));
        assert!(!should_ignore(Path::new(
            r"C:\site\resources\views\home.blade.php"
        )));
    }

    #[test]
    fn classifies_css_only_batches() {
        assert!(classify_css_only(&[
            PathBuf::from("a.css"),
            PathBuf::from("b/c.CSS")
        ]));
        assert!(!classify_css_only(&[
            PathBuf::from("a.css"),
            PathBuf::from("index.html")
        ]));
        assert!(!classify_css_only(&[]));
    }

    #[test]
    fn injects_script_before_closing_body_once() {
        let html = "<html><body><h1>Hi</h1></body></html>";
        let out = inject_script_html(html);
        assert!(out.contains(r#"<script src="/.ols-livereload/client.js" defer></script></body>"#));
        assert_eq!(inject_script_html(&out), out);
    }

    #[test]
    fn safe_static_path_blocks_traversal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "hi").unwrap();
        assert!(safe_static_path(dir.path(), "/index.html").is_some());
        assert!(safe_static_path(dir.path(), "/../secret.txt").is_none());
    }
}
