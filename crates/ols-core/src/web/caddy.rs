//! Caddy (§22, Stage 10): Caddyfile generation behind [`WebServer`]. Caddy's own automatic
//! HTTPS is switched off — certificates come from the OLS CA like every other
//! server, so a site looks identical whichever server is active.

use std::path::PathBuf;

use super::{
    cfg_path, https_redirect_port_suffix, Backend, Invocation, PoolSpec, Ports, ServerLayout,
    SiteSpec, WebServer, MANAGED_HEADER,
};

pub struct Caddy;

/// Give each OLS install its own stable admin port: a fixed port conflicts with any other
/// Caddy instance on the machine, while reload and stop need to find this server again.
fn admin_addr(layout: &ServerLayout) -> String {
    let path = layout.prefix.to_string_lossy().to_lowercase();
    let hash = path.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let port = 30_000 + (hash % 20_000) as u16;
    format!("127.0.0.1:{port}")
}

impl Caddy {
    fn invocation(layout: &ServerLayout, sub: &[&str]) -> Invocation {
        let mut args: Vec<String> = sub.iter().map(|s| s.to_string()).collect();
        args.extend([
            "--config".to_string(),
            cfg_path(&layout.prefix.join("Caddyfile")),
            "--adapter".to_string(),
            "caddyfile".to_string(),
        ]);
        Invocation {
            args,
            cwd: layout.prefix.clone(),
        }
    }
}

impl WebServer for Caddy {
    fn id(&self) -> &'static str {
        "caddy"
    }
    fn name(&self) -> &'static str {
        "Caddy"
    }
    fn config_ext(&self) -> &'static str {
        "caddy"
    }
    fn main_config(&self, layout: &ServerLayout) -> PathBuf {
        layout.prefix.join("Caddyfile")
    }

    fn render_main(&self, layout: &ServerLayout, ports: Ports, _pools: &[PoolSpec]) -> String {
        let mut out = String::new();
        out.push_str(MANAGED_HEADER);
        out.push_str("{\n");
        out.push_str(&format!("    http_port {}\n", ports.http));
        out.push_str(&format!("    https_port {}\n", ports.https));
        out.push_str("    default_bind 0.0.0.0\n");
        out.push_str("    auto_https off\n");
        out.push_str(&format!("    admin {}\n", admin_addr(layout)));
        out.push_str(&format!(
            "    log {{\n        output file \"{}\"\n        level WARN\n    }}\n",
            cfg_path(&layout.logs_dir.join("error.log"))
        ));
        out.push_str("}\n\n");
        out.push_str(&format!(
            "import \"{}/*.caddy\"\n",
            cfg_path(&layout.sites_dir)
        ));
        out
    }

    fn render_site(&self, site: &SiteSpec, ports: Ports) -> String {
        let mut out = String::new();
        out.push_str(MANAGED_HEADER);
        out.push_str(&format!("# site: {}\n\n", site.hostname));

        let names = site.server_names();
        let addrs = |scheme: &str, port: u16| {
            names
                .iter()
                .map(|n| format!("{scheme}://{n}:{port}"))
                .collect::<Vec<_>>()
                .join(", ")
        };

        out.push_str(&format!("{} {{\n", addrs("http", ports.http)));
        if site.tls.is_some() && site.redirect_https {
            out.push_str(&format!(
                "    redir https://{{host}}{}{{uri}} permanent\n",
                https_redirect_port_suffix(ports)
            ));
        } else {
            out.push_str(&body(site));
        }
        out.push_str("}\n");

        if let Some(tls) = &site.tls {
            out.push_str(&format!("\n{} {{\n", addrs("https", ports.https)));
            out.push_str(&format!(
                "    tls \"{}\" \"{}\"\n",
                cfg_path(&tls.cert),
                cfg_path(&tls.key)
            ));
            out.push_str(&body(site));
            out.push_str("}\n");
        }
        if let Some(host) = site.public_domain.as_deref() {
            let mut public = site.clone();
            public.hostname = host.to_string();
            public.wildcard = false;
            public.tls = None;
            public.redirect_https = false;
            public.forwarded_tls = true;
            out.push_str(&format!("\nhttp://{host}:{} {{\n", ports.http));
            out.push_str(&body(&public));
            out.push_str("}\n");
        }
        // §178: this site alone on its own port, for a phone that asks by IP address. With no
        // name in the request, Caddy picks the certificate by the IP it was reached on.
        if let Some(lan) = site.lan {
            out.push_str(&format!("\n# Open on my phone: port {}\n", lan.port));
            match (&site.tls, lan.https) {
                (Some(tls), true) => {
                    out.push_str(&format!("https://:{} {{\n", lan.port));
                    out.push_str(&format!(
                        "    tls \"{}\" \"{}\"\n",
                        cfg_path(&tls.cert),
                        cfg_path(&tls.key)
                    ));
                    out.push_str(&body(site));
                }
                _ => {
                    out.push_str(&format!("http://:{} {{\n", lan.port));
                    out.push_str(&body(&site.lan_plain()));
                }
            }
            out.push_str("}\n");
        }
        out
    }

    /// One site block for every `localhost/<prefix>` route on this server (§55). Each
    /// route rewrites to the site's own vhost on the same server, prefix stripped, so the
    /// prefixed URL is answered by exactly the config that site already has.
    fn render_path_routes(&self, sites: &[SiteSpec], ports: Ports) -> String {
        let mut out = String::new();
        out.push_str(MANAGED_HEADER);
        out.push_str("# localhost/<prefix> routes. Each is served by that site's own vhost.\n\n");
        out.push_str(&format!("http://localhost:{} {{\n", ports.http));

        for site in sites
            .iter()
            .filter_map(|s| s.path_prefix.as_deref().map(|p| (s, p)))
        {
            let (site, prefix) = site;
            // A site with TLS answers its plain-HTTP vhost with a redirect to HTTPS, so
            // such a site is reached over the HTTPS vhost instead: proxying to the HTTP
            // port sent every prefixed request to `https://<site domain>` and the
            // localhost route was unreachable for exactly those sites.
            let tls = site.tls.is_some();
            out.push_str(&format!("    # {}\n", site.hostname));
            out.push_str(&format!("    redir /{prefix} /{prefix}/ 308\n"));
            out.push_str(&format!("    @p{prefix} path /{prefix}/*\n"));
            out.push_str(&format!("    handle @p{prefix} {{\n"));
            out.push_str(&format!("        uri strip_prefix /{prefix}\n"));
            out.push_str(&format!(
                "        reverse_proxy 127.0.0.1:{} {{\n",
                if tls { ports.https } else { ports.http }
            ));
            out.push_str(&format!("            header_up Host {}\n", site.hostname));
            if tls {
                out.push_str(&format!("            transport http {{\n                tls_server_name {}\n                tls_insecure_skip_verify\n            }}\n", site.hostname));
            }
            out.push_str(&format!(
                "            header_up X-Forwarded-Prefix /{prefix}\n"
            ));
            out.push_str("        }\n");
            out.push_str("    }\n");
        }
        out.push_str("    respond 404\n");
        out.push_str("}\n");
        out
    }

    fn prepare(&self, layout: &ServerLayout) -> std::io::Result<()> {
        std::fs::create_dir_all(&layout.prefix)?;
        std::fs::create_dir_all(&layout.logs_dir)?;
        std::fs::create_dir_all(&layout.sites_dir)?;
        std::fs::create_dir_all(&layout.custom_dir)?;
        Ok(())
    }

    fn validate(&self, layout: &ServerLayout) -> Invocation {
        Self::invocation(layout, &["validate"])
    }
    fn start(&self, layout: &ServerLayout) -> Invocation {
        Self::invocation(layout, &["run"])
    }
    fn reload(&self, layout: &ServerLayout) -> Option<Invocation> {
        let mut inv = Self::invocation(layout, &["reload"]);
        inv.args
            .extend(["--address".to_string(), admin_addr(layout)]);
        Some(inv)
    }
    fn stop(&self, layout: &ServerLayout) -> Option<Invocation> {
        Some(Invocation {
            args: vec![
                "stop".to_string(),
                "--address".to_string(),
                admin_addr(layout),
            ],
            cwd: PathBuf::from("."),
        })
    }
    fn error_log(&self, layout: &ServerLayout) -> PathBuf {
        layout.logs_dir.join("error.log")
    }
}

fn body(site: &SiteSpec) -> String {
    let mut out = String::new();
    if site.missing_folder {
        let html = crate::web::missing_folder_html(&site.hostname, &site.root);
        let escaped_html = html.replace('\\', "\\\\").replace('"', "\\\"");
        out.push_str(&format!(
            "    respond \"{escaped_html}\" 503 {{\n        close\n    }}\n"
        ));
        return out;
    }

    // A proxy may have no folder; an empty `root` would be an invalid directive.
    if !site.root.trim().is_empty() {
        out.push_str(&format!(
            "    root * \"{}\"\n",
            site.root.replace('\\', "/")
        ));
    }
    // Dev sites always revalidate (see nginx), unless the app chose its own caching.
    out.push_str("    header ?Cache-Control \"no-cache\"\n");
    for header in &site.blocks.headers {
        out.push_str(&format!(
            "    header {} \"{}\"\n",
            header.name, header.value
        ));
    }
    for include in &site.blocks.includes {
        out.push_str(&format!("    import \"{}\"\n", include.replace('\\', "/")));
    }
    if let Some(snippet) = &site.custom_snippet {
        out.push_str(&format!("    import \"{}\"\n", cfg_path(snippet)));
    }
    for redirect in &site.blocks.redirects {
        out.push_str(&format!(
            "    redir {} {} {}\n",
            redirect.from, redirect.to, redirect.code
        ));
    }
    for mapping in &site.blocks.mappings {
        let matcher = format!("{}*", mapping.path.trim_end_matches('*'));
        out.push_str(&format!(
            "    reverse_proxy {matcher} {}\n",
            mapping.upstream
        ));
    }
    if site.live_reload {
        if let Some(lr_port) = site.live_reload_port {
            out.push_str(&format!(
                "    reverse_proxy /.ols-livereload/* http://127.0.0.1:{lr_port} {{\n        flush_interval -1\n    }}\n"
            ));
        }
    }
    match &site.backend {
        Backend::Php { ports, .. } => {
            let upstreams = ports
                .iter()
                .map(|p| format!("127.0.0.1:{p}"))
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!("    php_fastcgi {upstreams}\n"));
            out.push_str("    file_server\n");
        }
        Backend::Proxy { upstream } => {
            out.push_str(&format!("    reverse_proxy {upstream}"));
            // Local HTTPS targets (Docker images) usually have self-signed certificates.
            if upstream.starts_with("https://") || site.forwarded_tls {
                out.push_str(" {\n");
                if upstream.starts_with("https://") {
                    out.push_str("        transport http {\n            tls_insecure_skip_verify\n        }\n");
                }
                if site.forwarded_tls {
                    out.push_str("        header_up X-Forwarded-Proto {http.request.header.X-Forwarded-Proto}\n");
                }
                out.push_str("    }");
            }
            out.push('\n');
        }
        Backend::Static => {
            if site.live_reload {
                if let Some(lr_port) = site.live_reload_port {
                    out.push_str(&format!(
                        "    reverse_proxy http://127.0.0.1:{lr_port} {{\n        header_up X-OLS-LR-Site \"{}\"\n    }}\n",
                        site.hostname
                    ));
                } else {
                    out.push_str("    file_server\n");
                }
            } else {
                out.push_str("    file_server\n");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::certs::CertPaths;
    use crate::domain::SiteBlocks;

    fn site(backend: Backend, tls: bool, redirect: bool) -> SiteSpec {
        SiteSpec {
            hostname: "shop.test".into(),
            wildcard: false,
            root: "C:\\sites\\shop".into(),
            backend,
            tls: tls.then(|| CertPaths {
                cert: "C:/c/cert.pem".into(),
                key: "C:/c/key.pem".into(),
            }),
            redirect_https: redirect,
            blocks: SiteBlocks::default(),
            custom_snippet: None,
            public_domain: None,
            forwarded_tls: false,
            path_prefix: None,
            aliases: Vec::new(),
            missing_folder: false,
            lan: None,
            live_reload: false,
            live_reload_port: None,
        }
    }

    #[test]
    fn missing_folder_renders_503_respond_without_root() {
        let mut s = site(Backend::Static, false, false);
        s.missing_folder = true;
        let out = Caddy.render_site(
            &s,
            Ports {
                http: 80,
                https: 443,
            },
        );
        assert!(out.contains("respond \""));
        assert!(out.contains("503"));
        assert!(out.contains("Project Folder Not Found"));
        assert!(!out.contains("root *"));
    }

    #[test]
    fn php_https_site_uses_php_fastcgi_and_explicit_tls() {
        let cfg = Caddy.render_site(
            &site(
                Backend::Php {
                    pool: "php_82".into(),
                    ports: vec![10820, 10821],
                },
                true,
                true,
            ),
            Ports {
                http: 80,
                https: 443,
            },
        );
        assert!(cfg.contains("http://shop.test:80 {"));
        assert!(cfg.contains("redir https://{host}{uri} permanent"));
        assert!(cfg.contains("https://shop.test:443 {"));
        assert!(cfg.contains("tls \"C:/c/cert.pem\" \"C:/c/key.pem\""));
        assert!(cfg.contains("php_fastcgi 127.0.0.1:10820 127.0.0.1:10821"));
        assert!(cfg.contains("root * \"C:/sites/shop\""));
    }

    #[test]
    fn a_tls_site_is_proxied_to_over_https_so_its_own_redirect_does_not_bite() {
        // The site answers its `http://` vhost with `redir https://...` and nothing
        // else, so proxying the localhost route to the HTTP port sent every prefixed
        // request to the site domain and the route never rendered a page.
        let mut a = site(
            Backend::Php {
                pool: "php_82".into(),
                ports: vec![10820],
            },
            true,
            true,
        );
        a.path_prefix = Some("shop".into());
        let cfg = Caddy.render_path_routes(
            &[a],
            Ports {
                http: 80,
                https: 443,
            },
        );
        assert!(cfg.contains("reverse_proxy 127.0.0.1:443 {"));
        assert!(cfg.contains("tls_server_name shop.test"));
        assert!(cfg.contains("header_up Host shop.test"));
        assert!(cfg.contains("header_up X-Forwarded-Prefix /shop"));
    }

    #[test]
    fn a_site_without_tls_still_takes_the_plain_http_vhost() {
        let mut a = site(Backend::Static, false, false);
        a.path_prefix = Some("shop".into());
        let cfg = Caddy.render_path_routes(
            &[a],
            Ports {
                http: 80,
                https: 443,
            },
        );
        assert!(cfg.contains("reverse_proxy 127.0.0.1:80 {"));
        assert!(!cfg.contains("tls_server_name"));
    }

    #[test]
    fn main_config_turns_off_auto_https_and_binds_loopback() {
        let layout = ServerLayout {
            install_dir: "C:/caddy".into(),
            prefix: "C:/ols/web/caddy".into(),
            sites_dir: "C:/ols/web/caddy/sites".into(),
            custom_dir: "C:/ols/web/caddy/custom".into(),
            logs_dir: "C:/ols/web/caddy/logs".into(),
            binary: "C:/caddy/caddy.exe".into(),
        };
        let cfg = Caddy.render_main(
            &layout,
            Ports {
                http: 8080,
                https: 8443,
            },
            &[],
        );
        assert!(cfg.contains("auto_https off"));
        assert!(cfg.contains("default_bind 0.0.0.0"));
        assert!(cfg.contains("http_port 8080"));
        assert!(cfg.contains(&format!("admin {}\n", admin_addr(&layout))));
        assert_ne!(admin_addr(&layout), "127.0.0.1:20019");
        assert!(cfg.contains("import \"C:/ols/web/caddy/sites/*.caddy\""));
    }

    #[test]
    fn caddy_invocations_use_the_caddyfile_adapter() {
        let layout = ServerLayout {
            install_dir: "C:/caddy".into(),
            prefix: "C:/ols/web/caddy".into(),
            sites_dir: "C:/ols/web/caddy/sites".into(),
            custom_dir: "C:/ols/web/caddy/custom".into(),
            logs_dir: "C:/ols/web/caddy/logs".into(),
            binary: "C:/caddy/caddy.exe".into(),
        };
        let v = Caddy.validate(&layout);
        assert_eq!(v.args[0], "validate");
        assert!(v.args.contains(&"caddyfile".to_string()));
    }

    #[test]
    fn caddy_admin_address_is_stable_per_install_and_used_by_lifecycle_commands() {
        let layout = ServerLayout {
            install_dir: "C:/caddy".into(),
            prefix: "C:/ols/web/caddy".into(),
            sites_dir: "C:/ols/web/caddy/sites".into(),
            custom_dir: "C:/ols/web/caddy/custom".into(),
            logs_dir: "C:/ols/web/caddy/logs".into(),
            binary: "C:/caddy/caddy.exe".into(),
        };
        let expected = admin_addr(&layout);
        assert_eq!(admin_addr(&layout), expected);
        assert!(Caddy
            .reload(&layout)
            .unwrap()
            .args
            .ends_with(&["--address".to_string(), expected.clone(),]));
        assert!(Caddy
            .stop(&layout)
            .unwrap()
            .args
            .ends_with(&["--address".to_string(), expected.clone(),]));

        let other_install = ServerLayout {
            install_dir: "C:/caddy".into(),
            prefix: "D:/another-ols/web/caddy".into(),
            sites_dir: "D:/another-ols/web/caddy/sites".into(),
            custom_dir: "D:/another-ols/web/caddy/custom".into(),
            logs_dir: "D:/another-ols/web/caddy/logs".into(),
            binary: "C:/caddy/caddy.exe".into(),
        };
        assert_ne!(admin_addr(&layout), admin_addr(&other_install));
    }

    #[test]
    fn a_shared_site_gets_its_own_lan_port() {
        let ports = Ports {
            http: 80,
            https: 443,
        };
        let plain = Caddy.render_site(&site(Backend::Static, true, true), ports);
        let mut s = site(Backend::Static, true, true);
        s.lan = Some(crate::web::LanListen {
            port: 8700,
            https: true,
        });
        let out = Caddy.render_site(&s, ports);
        assert!(
            out.starts_with(&plain),
            "the normal site blocks stay as they were"
        );
        let lan = &out[plain.len()..];
        assert!(lan.contains("https://:8700 {"), "{lan}");
        assert!(lan.contains("tls \"C:/c/cert.pem\""), "{lan}");
        assert!(!lan.contains("redir"), "never redirected to the .test name");

        s.lan = Some(crate::web::LanListen {
            port: 8701,
            https: false,
        });
        let out = Caddy.render_site(&s, ports);
        let lan = &out[plain.len()..];
        assert!(lan.contains("http://:8701 {"), "{lan}");
        assert!(!lan.contains("tls ") && !lan.contains("redir"), "{lan}");
    }
}
