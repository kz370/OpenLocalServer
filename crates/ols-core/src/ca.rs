//! Local Certificate Authority (§49–52 — Stage 6). Generates a root CA once, then issues
//! a leaf certificate per domain signed by it. CA trust goes into the **CurrentUser**
//! Root store (`certutil -user -addstore Root ...`), which — unlike the machine-wide
//! store — does not require elevation, so this whole module needs no privileged helper.

use std::path::{Path, PathBuf};

use rcgen::{
    date_time_ymd, BasicConstraints, CertificateParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, SanType,
};

use crate::paths::AppPaths;

/// Trust state across Windows certificate stores.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaTrustState {
    pub current_user: bool,
    pub all_users: bool,
}

impl CaTrustState {
    pub fn any(self) -> bool {
        self.current_user || self.all_users
    }
}

/// Last answer of the trust-store probe (Windows) so status polling doesn't spawn certutil each time.
#[cfg(windows)]
static TRUST_CACHE: std::sync::Mutex<Option<(std::time::Instant, CaTrustState)>> =
    std::sync::Mutex::new(None);

pub struct LocalCa {
    dir: PathBuf,
}

pub struct IssuedCert {
    pub cert_pem: String,
    pub key_pem: String,
}

/// Common name of the root CA — also how the Windows store is searched for it.
pub const CA_COMMON_NAME: &str = "OpenLocalServer Local CA";

/// Leaf certificates last 397 days — the longest Chrome/Safari accept without complaint.
pub const LEAF_VALIDITY_DAYS: u64 = 397;

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Unix seconds → (year, month, day) in UTC (Howard Hinnant's civil-from-days).
fn ymd_from_unix(secs: u64) -> (i32, u8, u8) {
    let days = (secs / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let y = (yoe + era * 400 + i64::from(m <= 2)) as i32;
    (y, m, d)
}

impl LocalCa {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            dir: paths.certs_dir(),
        }
    }

    fn ca_cert_path(&self) -> PathBuf {
        self.dir.join("ca.pem")
    }
    fn ca_key_path(&self) -> PathBuf {
        self.dir.join("ca-key.pem")
    }

    pub fn ca_cert_pem_path(&self) -> PathBuf {
        self.ca_cert_path()
    }

    /// SHA-1 thumbprint (lowercase hex, 40 chars) of this CA's `ca.pem` certificate.
    pub fn ca_thumbprint(&self) -> Option<String> {
        let pem = std::fs::read(self.ca_cert_path()).ok()?;
        cert_pem_sha1(&pem)
    }

    pub fn exists(&self) -> bool {
        self.ca_cert_path().is_file() && self.ca_key_path().is_file()
    }

    /// The CA's own certificate parameters — deterministic, so re-deriving them (rather
    /// than round-tripping through the stored PEM) is enough to reconstruct an `Issuer`
    /// for signing leaf certs after a restart.
    fn ca_params() -> CertificateParams {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, CA_COMMON_NAME);
        dn.push(DnType::OrganizationName, "OpenLocalServer");
        params.distinguished_name = dn;
        // Fixed dates keep `ca_params()` deterministic, which is what lets an `Issuer` be
        // rebuilt after a restart without round-tripping the stored PEM.
        params.not_before = date_time_ymd(2024, 1, 1);
        params.not_after = date_time_ymd(2044, 1, 1);
        params
    }

    /// Generates the root CA if it doesn't already exist. Idempotent — safe to call on
    /// every startup. Files inherit the `certificates` folder ACL so both per-user data
    /// directories and shared portable installs work across Windows accounts.
    pub fn ensure_created(&self) -> Result<(), String> {
        if self.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;

        let key_pair = KeyPair::generate().map_err(|e| e.to_string())?;
        let cert = Self::ca_params()
            .self_signed(&key_pair)
            .map_err(|e| e.to_string())?;

        write_with_inherited_acl(&self.ca_cert_path(), cert.pem().as_bytes())?;
        write_with_inherited_acl(&self.ca_key_path(), key_pair.serialize_pem().as_bytes())?;
        Ok(())
    }

    /// Issues a leaf certificate for `domain`, signed by the local CA (§51). Returns PEM
    /// for both the certificate and its private key — caller decides where to store them.
    pub fn issue(&self, domain: &str) -> Result<IssuedCert, String> {
        self.issue_for(&[domain.to_string()])
    }

    /// Issues one leaf covering every name in `names` (e.g. `shop.test` + `*.shop.test`,
    /// §50). The first name becomes the common name.
    pub fn issue_for(&self, names: &[String]) -> Result<IssuedCert, String> {
        let first = names.first().ok_or("no names to issue a certificate for")?;
        self.ensure_created()?;

        let ca_key_pem = std::fs::read_to_string(self.ca_key_path()).map_err(|e| e.to_string())?;
        let ca_key_pair = KeyPair::from_pem(&ca_key_pem).map_err(|e| e.to_string())?;
        let ca_params = Self::ca_params();
        let issuer = Issuer::from_params(&ca_params, ca_key_pair);

        let mut leaf_params =
            CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, first.as_str());
        leaf_params.distinguished_name = dn;
        // An IP address (a phone opening a shared site by IP, §178) is an IP entry; a DNS
        // name entry holding an IP is not accepted by browsers.
        leaf_params.subject_alt_names = names
            .iter()
            .map(|n| match n.parse::<std::net::IpAddr>() {
                Ok(ip) => Ok(SanType::IpAddress(ip)),
                Err(_) => n
                    .as_str()
                    .try_into()
                    .map(SanType::DnsName)
                    .map_err(|e| format!("{e:?}")),
            })
            .collect::<Result<_, _>>()?;
        leaf_params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];

        let now = unix_now();
        let (y, m, d) = ymd_from_unix(now.saturating_sub(86_400));
        leaf_params.not_before = date_time_ymd(y, m, d);
        let (y, m, d) = ymd_from_unix(now + LEAF_VALIDITY_DAYS * 86_400);
        leaf_params.not_after = date_time_ymd(y, m, d);

        let leaf_key = KeyPair::generate().map_err(|e| e.to_string())?;
        let leaf_cert = leaf_params
            .signed_by(&leaf_key, &issuer)
            .map_err(|e| e.to_string())?;

        Ok(IssuedCert {
            cert_pem: leaf_cert.pem(),
            key_pem: leaf_key.serialize_pem(),
        })
    }

    /// Trusts the CA in the CurrentUser Root store. No elevation needed — CurrentUser
    /// scope only affects this Windows account, unlike LocalMachine\Root.
    #[cfg(windows)]
    pub fn trust_current_user(&self) -> Result<(), String> {
        // Unit tests must never touch the real Windows certificate store (it shows a
        // security confirmation pop-up).
        if cfg!(test) {
            return Err("trusting the CA is disabled while running tests".into());
        }
        *TRUST_CACHE.lock().unwrap() = None;
        self.ensure_created()?;
        let mut cmd = std::process::Command::new(certutil_path());
        cmd.args([
            "-user",
            "-addstore",
            "Root",
            &self.ca_cert_path().display().to_string(),
        ]);
        crate::exec::hide_window(&mut cmd);
        let output = cmd.output().map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).to_string())
        }
    }

    /// Trusts the CA in the LocalMachine Root store so every Windows account trusts it.
    /// Restricted to administrator accounts; standard users can use `trust_current_user`.
    #[cfg(windows)]
    pub fn trust_local_machine(&self) -> Result<(), String> {
        if cfg!(test) {
            return Err("trusting the CA is disabled while running tests".into());
        }
        if !is_admin_account() {
            return Err(
                "Administrator rights are required to trust the CA for all users. Use Trust CA for your own account instead."
                    .into(),
            );
        }
        *TRUST_CACHE.lock().unwrap() = None;
        self.ensure_created()?;
        let certutil = certutil_path();
        let cert = self.ca_cert_path().display().to_string();
        let args = vec!["-addstore".to_string(), "Root".to_string(), cert];
        if crate::pathmgr::is_elevated() {
            let mut cmd = std::process::Command::new(&certutil);
            cmd.args(&args);
            crate::exec::hide_window(&mut cmd);
            let output = cmd.output().map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).to_string());
            }
        } else {
            crate::elevate::run_elevated_command(&certutil, &args)?;
        }
        *TRUST_CACHE.lock().unwrap() = None;
        let thumbprint = self.ca_thumbprint().ok_or_else(|| {
            "Could not compute SHA-1 thumbprint of OpenLocalServer Local CA certificate."
                .to_string()
        })?;
        if !probe_machine_store(&thumbprint) {
            return Err(
                "The exact CA certificate could not be verified in the Local Machine root store after elevation."
                    .into(),
            );
        }
        Ok(())
    }

    /// Removes the CA from the LocalMachine Root store. Restricted to administrators.
    #[cfg(windows)]
    pub fn untrust_local_machine(&self) -> Result<(), String> {
        if cfg!(test) {
            return Err("untrusting the CA is disabled while running tests".into());
        }
        if !is_admin_account() {
            return Err(
                "Administrator rights are required to remove the CA for all users. Use Untrust for your own account instead."
                    .into(),
            );
        }
        *TRUST_CACHE.lock().unwrap() = None;
        let certutil = certutil_path();
        let args = vec![
            "-delstore".to_string(),
            "Root".to_string(),
            CA_COMMON_NAME.to_string(),
        ];
        if crate::pathmgr::is_elevated() {
            let mut cmd = std::process::Command::new(&certutil);
            cmd.args(&args);
            crate::exec::hide_window(&mut cmd);
            let output = cmd.output().map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stdout).to_string());
            }
        } else {
            crate::elevate::run_elevated_command(&certutil, &args)?;
        }
        *TRUST_CACHE.lock().unwrap() = None;
        Ok(())
    }
}

impl LocalCa {
    /// Returns whether the CA is trusted in CurrentUser\Root and/or LocalMachine\Root.
    #[cfg(windows)]
    pub fn trust_state(&self) -> CaTrustState {
        // certutil takes ~100ms and the UI polls this; trust only changes through us, which resets the cache.
        if let Some((at, state)) = *TRUST_CACHE.lock().unwrap() {
            if at.elapsed() < std::time::Duration::from_secs(30) {
                return state;
            }
        }
        let state = match self.ca_thumbprint() {
            Some(thumbprint) => CaTrustState {
                current_user: probe_user_store(&thumbprint),
                all_users: probe_machine_store(&thumbprint),
            },
            None => CaTrustState::default(),
        };
        *TRUST_CACHE.lock().unwrap() = Some((std::time::Instant::now(), state));
        state
    }

    /// Is the CA currently trusted (either CurrentUser\Root or LocalMachine\Root)?
    #[cfg(windows)]
    pub fn is_trusted(&self) -> bool {
        self.trust_state().any()
    }

    #[cfg(windows)]
    pub fn untrust_current_user(&self) -> Result<(), String> {
        if cfg!(test) {
            return Err("untrusting the CA is disabled while running tests".into());
        }
        *TRUST_CACHE.lock().unwrap() = None;
        let mut cmd = std::process::Command::new(certutil_path());
        cmd.args(["-user", "-delstore", "Root", CA_COMMON_NAME]);
        crate::exec::hide_window(&mut cmd);
        let output = cmd.output().map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stdout).to_string())
        }
    }

    #[cfg(not(windows))]
    pub fn trust_state(&self) -> CaTrustState {
        CaTrustState::default()
    }
    #[cfg(not(windows))]
    pub fn is_trusted(&self) -> bool {
        false
    }
    #[cfg(not(windows))]
    pub fn trust_current_user(&self) -> Result<(), String> {
        Err("trusting the CA is only implemented on Windows so far".into())
    }
    #[cfg(not(windows))]
    pub fn untrust_current_user(&self) -> Result<(), String> {
        Err("trusting the CA is only implemented on Windows so far".into())
    }
    #[cfg(not(windows))]
    pub fn trust_local_machine(&self) -> Result<(), String> {
        Err("machine-wide CA trust is only implemented on Windows so far".into())
    }
    #[cfg(not(windows))]
    pub fn untrust_local_machine(&self) -> Result<(), String> {
        Err("machine-wide CA trust is only implemented on Windows so far".into())
    }
}

#[cfg(windows)]
fn certutil_path() -> PathBuf {
    crate::exec::windows_system_dir().join("certutil.exe")
}

#[cfg(windows)]
fn probe_user_store(thumbprint: &str) -> bool {
    let mut cmd = std::process::Command::new(certutil_path());
    cmd.args(["-user", "-store", "Root", thumbprint]);
    crate::exec::hide_window(&mut cmd);
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

#[cfg(windows)]
fn probe_machine_store(thumbprint: &str) -> bool {
    let mut cmd = std::process::Command::new(certutil_path());
    cmd.args(["-store", "Root", thumbprint]);
    crate::exec::hide_window(&mut cmd);
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

/// Computes the lowercase hex SHA-1 thumbprint of the first certificate in `pem`.
pub(crate) fn cert_pem_sha1(pem: &[u8]) -> Option<String> {
    use sha1::{Digest, Sha1};
    let mut reader = std::io::BufReader::new(pem);
    let cert_der = rustls_pemfile::certs(&mut reader).next()?.ok()?;
    let digest = Sha1::digest(cert_der.as_ref());
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// True when the current Windows session is elevated OR belongs to an Administrators account
/// (a UAC split token with `TokenElevationTypeLimited`). Standard non-admin accounts return false.
#[cfg(windows)]
pub fn is_admin_account() -> bool {
    if crate::pathmgr::is_elevated() {
        return true;
    }
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevationType, TokenElevationTypeFull, TokenElevationTypeLimited,
        TOKEN_ELEVATION_TYPE, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev_type: TOKEN_ELEVATION_TYPE = 0;
        let mut len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevationType,
            (&mut elev_type as *mut TOKEN_ELEVATION_TYPE).cast(),
            std::mem::size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && (elev_type == TokenElevationTypeLimited || elev_type == TokenElevationTypeFull)
    }
}

#[cfg(not(windows))]
pub fn is_admin_account() -> bool {
    false
}

/// Writes a certificate or private key so it inherits the parent folder's ACL.
///
/// In a per-user data directory that folder is already scoped to the current user.
/// In a shared portable install, other Windows accounts sharing the install need read
/// access so Apache/Nginx/Caddy can start and issue certificates without OS error 5.
/// On Windows, `icacls /reset` also clears protected owner-only ACLs left behind by
/// older versions when the owner (or an administrator) rewrites the file.
pub fn write_key_inherited(path: &Path, data: &[u8]) -> Result<(), String> {
    write_with_inherited_acl(path, data)
}

#[cfg(windows)]
fn write_with_inherited_acl(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| e.to_string())?;
    // Best-effort: overwriting an existing file on NTFS keeps a previously protected ACL.
    // Resetting restores inheritance from the parent `certificates` directory. If the caller
    // lacks WRITE_DAC (e.g. Modify-only access on a shared folder), don't abort cert generation.
    let mut icacls = std::process::Command::new("icacls");
    icacls.arg(path.as_os_str()).arg("/reset");
    crate::exec::hide_window(&mut icacls);
    let _ = icacls.output();
    Ok(())
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LegacyAclReport {
    /// Files that had protected owner-only ACLs from an older OLS version and were reset
    /// to inherit the parent `certificates` directory ACL.
    pub unlocked: Vec<PathBuf>,
    /// Files that could not be inspected or reset by the current user (for example,
    /// locked to another Windows account on a shared install).
    pub blocked: Vec<PathBuf>,
}

/// Best-effort startup pass that resets protected owner-only ACLs left behind by older
/// OLS versions on `ca.pem`, `ca-key.pem`, and `certificates/sites/*/key.pem`.
///
/// Only files owned by the current user (or accessible to an administrator) can be reset;
/// files locked to another Windows account are returned in `LegacyAclReport::blocked` so
/// the caller can log actionable guidance.
#[cfg(windows)]
pub fn unlock_legacy_cert_acls(paths: &AppPaths) -> LegacyAclReport {
    let mut report = LegacyAclReport::default();
    let mut candidates = Vec::new();

    let certs_dir = paths.certs_dir();
    for name in ["ca.pem", "ca-key.pem"] {
        let p = certs_dir.join(name);
        if p.is_file() {
            candidates.push(p);
        }
    }

    let sites_dir = certs_dir.join("sites");
    if let Ok(entries) = std::fs::read_dir(&sites_dir) {
        for entry in entries.flatten() {
            let key = entry.path().join("key.pem");
            if key.is_file() {
                candidates.push(key);
            }
        }
    }

    for path in candidates {
        match reset_acl_if_protected(&path) {
            AclCheck::Inherited => {}
            AclCheck::Reset => report.unlocked.push(path),
            AclCheck::Blocked => report.blocked.push(path),
        }
    }
    report
}

#[cfg(not(windows))]
pub fn unlock_legacy_cert_acls(_paths: &AppPaths) -> LegacyAclReport {
    LegacyAclReport::default()
}

#[cfg(windows)]
enum AclCheck {
    Inherited,
    Reset,
    Blocked,
}

#[cfg(windows)]
fn reset_acl_if_protected(path: &Path) -> AclCheck {
    let mut inspect = std::process::Command::new("icacls");
    inspect.arg(path.as_os_str());
    crate::exec::hide_window(&mut inspect);
    let Ok(output) = inspect.output() else {
        return AclCheck::Blocked;
    };
    if !output.status.success() {
        return AclCheck::Blocked;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    // `(I)` is icacls's non-localized marker for an inherited access control entry.
    if stdout.contains("(I)") {
        return AclCheck::Inherited;
    }
    let mut reset = std::process::Command::new("icacls");
    reset.arg(path.as_os_str()).arg("/reset");
    crate::exec::hide_window(&mut reset);
    match reset.output() {
        Ok(res) if res.status.success() => AclCheck::Reset,
        _ => AclCheck::Blocked,
    }
}

#[cfg(not(windows))]
fn write_with_inherited_acl(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn test_ca() -> (LocalCa, crate::test_support::IsolatedHome) {
        let home = crate::test_support::isolated_home();
        let ca = LocalCa::new(&home.paths);
        (ca, home)
    }

    #[test]
    fn ensure_created_is_idempotent() {
        let (ca, _home) = test_ca();
        ca.ensure_created().unwrap();
        let cert_before = std::fs::read(ca.ca_cert_path()).unwrap();
        ca.ensure_created().unwrap();
        let cert_after = std::fs::read(ca.ca_cert_path()).unwrap();
        assert_eq!(
            cert_before, cert_after,
            "calling ensure_created twice must not regenerate the CA"
        );
    }

    #[test]
    fn ymd_conversion_matches_known_dates() {
        assert_eq!(ymd_from_unix(0), (1970, 1, 1));
        assert_eq!(ymd_from_unix(951_782_400), (2000, 2, 29));
        assert_eq!(ymd_from_unix(1_798_761_600), (2027, 1, 1));
    }

    #[test]
    fn issue_for_supports_wildcard_names() {
        let (ca, _home) = test_ca();
        let issued = ca
            .issue_for(&["shop.test".to_string(), "*.shop.test".to_string()])
            .unwrap();
        assert!(issued.cert_pem.contains("BEGIN CERTIFICATE"));
    }

    #[test]
    fn issue_produces_a_cert_and_key_for_the_requested_domain() {
        let (ca, _home) = test_ca();
        let issued = ca.issue("shop.test").unwrap();
        assert!(issued.cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(issued.key_pem.contains("PRIVATE KEY"));
    }

    /// The real proof: start a TLS server with the issued leaf cert, connect a client
    /// that trusts only our CA (nothing else — not the system store), and confirm the
    /// handshake succeeds. This is what "trusted local HTTPS" (§49) actually means.
    #[test]
    fn issued_certificate_is_trusted_by_a_client_that_trusts_only_this_ca() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let (ca, _home) = test_ca();
        let issued = ca.issue("localhost").unwrap();

        let cert_der = rustls_pemfile::certs(&mut issued.cert_pem.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let key_der = rustls_pemfile::private_key(&mut issued.key_pem.as_bytes())
            .unwrap()
            .expect("leaf key parses");

        let server_config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(cert_der, key_der)
            .unwrap();
        let server_config = Arc::new(server_config);

        let ca_pem = std::fs::read_to_string(ca.ca_cert_pem_path()).unwrap();
        let ca_der = rustls_pemfile::certs(&mut ca_pem.as_bytes())
            .next()
            .unwrap()
            .unwrap();
        let mut root_store = rustls::RootCertStore::empty();
        root_store.add(ca_der).unwrap();
        let client_config = rustls::ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth();

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();

        let server_thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut conn = rustls::ServerConnection::new(server_config).unwrap();
            let mut tls_stream = rustls::Stream::new(&mut conn, &mut stream);
            let mut buf = [0u8; 64];
            let n = tls_stream.read(&mut buf).unwrap();
            tls_stream.write_all(&buf[..n]).unwrap();
        });

        let server_name: rustls::pki_types::ServerName<'_> = "localhost".try_into().unwrap();
        let mut conn = rustls::ClientConnection::new(Arc::new(client_config), server_name).unwrap();
        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut tls_stream = rustls::Stream::new(&mut conn, &mut socket);
        tls_stream.write_all(b"hello").unwrap();
        let mut buf = [0u8; 64];
        let n = tls_stream.read(&mut buf).unwrap();
        assert_eq!(
            &buf[..n],
            b"hello",
            "TLS handshake + round trip through our issued cert must succeed"
        );

        server_thread.join().unwrap();
    }

    #[cfg(windows)]
    fn icacls_output(path: &Path) -> String {
        let output = std::process::Command::new("icacls")
            .arg(path.as_os_str())
            .output()
            .expect("icacls should run");
        assert!(
            output.status.success(),
            "icacls failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[cfg(windows)]
    #[test]
    fn ca_files_inherit_parent_folder_acl() {
        let (ca, _home) = test_ca();
        ca.ensure_created().unwrap();

        for path in [ca.ca_cert_path(), ca.ca_key_path()] {
            let acl = icacls_output(&path);
            assert!(
                acl.contains("(I)"),
                "expected inherited ACL entry for {}, got:\n{acl}",
                path.display()
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn write_key_inherited_resets_previously_locked_acl() {
        let home = crate::test_support::isolated_home();
        let key_path = home
            .paths
            .certs_dir()
            .join("sites")
            .join("a.test")
            .join("key.pem");
        std::fs::create_dir_all(key_path.parent().unwrap()).unwrap();
        std::fs::write(&key_path, b"old").unwrap();

        let user = std::env::var("USERNAME").expect("USERNAME set on Windows");
        let lock_status = std::process::Command::new("icacls")
            .arg(key_path.as_os_str())
            .args(["/inheritance:r", "/grant:r", &format!("{user}:F")])
            .status()
            .expect("icacls lock should run");
        assert!(lock_status.success(), "failed to lock test key");
        let locked_acl = icacls_output(&key_path);
        assert!(
            !locked_acl.contains("(I)"),
            "test setup failed: key still has inherited ACL:\n{locked_acl}"
        );

        write_key_inherited(&key_path, b"new-key-bytes").unwrap();

        assert_eq!(std::fs::read(&key_path).unwrap(), b"new-key-bytes");
        let reset_acl = icacls_output(&key_path);
        assert!(
            reset_acl.contains("(I)"),
            "expected inherited ACL after rewrite, got:\n{reset_acl}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn unlock_legacy_cert_acls_unlocks_locked_ca_and_site_keys() {
        let home = crate::test_support::isolated_home();
        let certs_dir = home.paths.certs_dir();
        let ca_cert = certs_dir.join("ca.pem");
        let ca_key = certs_dir.join("ca-key.pem");
        let site_a_key = certs_dir.join("sites").join("a.test").join("key.pem");
        let site_b_key = certs_dir.join("sites").join("b.test").join("key.pem");

        for path in [&ca_cert, &ca_key, &site_a_key, &site_b_key] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"pem-data").unwrap();
        }

        let user = std::env::var("USERNAME").expect("USERNAME set on Windows");
        for path in [&ca_cert, &ca_key, &site_a_key] {
            let status = std::process::Command::new("icacls")
                .arg(path.as_os_str())
                .args(["/inheritance:r", "/grant:r", &format!("{user}:F")])
                .status()
                .expect("icacls lock should run");
            assert!(status.success(), "failed to lock {}", path.display());
            assert!(!icacls_output(path).contains("(I)"));
        }

        // Explicitly ensure `site_b_key` has inherited ACEs before the startup pass
        // (elevated CI runners can create temp files without `(I)` until reset once).
        let reset_b = std::process::Command::new("icacls")
            .arg(site_b_key.as_os_str())
            .arg("/reset")
            .status()
            .expect("icacls reset should run");
        assert!(reset_b.success(), "failed to reset site_b_key");
        let b_before = icacls_output(&site_b_key);
        assert!(
            b_before.contains("(I)"),
            "expected inherited ACL on site_b_key before pass, got:\n{b_before}"
        );

        let report = unlock_legacy_cert_acls(&home.paths);
        assert!(
            report.blocked.is_empty(),
            "unexpected blocked: {:?}",
            report.blocked
        );
        for path in [&ca_cert, &ca_key, &site_a_key] {
            assert!(
                report.unlocked.contains(path),
                "expected {} in unlocked: {:?}",
                path.display(),
                report.unlocked
            );
            assert!(
                icacls_output(path).contains("(I)"),
                "expected inherited ACL on {}",
                path.display()
            );
        }
        assert!(
            !report.unlocked.contains(&site_b_key),
            "already-inherited key must not be rewritten (before:\n{b_before}\nafter:\n{})",
            icacls_output(&site_b_key)
        );

        let second = unlock_legacy_cert_acls(&home.paths);
        assert!(second.unlocked.is_empty());
        assert!(second.blocked.is_empty());
    }

    #[test]
    fn ca_thumbprint_is_40_hex_chars_and_unique_per_generated_ca() {
        let tp1 = {
            let (ca1, _home1) = test_ca();
            ca1.ensure_created().unwrap();
            ca1.ca_thumbprint().expect("thumbprint for ca1")
        };
        assert_eq!(tp1.len(), 40);
        assert!(tp1.chars().all(|c| c.is_ascii_hexdigit()));

        let tp2 = {
            let (ca2, _home2) = test_ca();
            ca2.ensure_created().unwrap();
            ca2.ca_thumbprint().expect("thumbprint for ca2")
        };
        assert_eq!(tp2.len(), 40);
        assert_ne!(
            tp1, tp2,
            "two distinct CAs with the same CN must have distinct thumbprints"
        );
    }
}
