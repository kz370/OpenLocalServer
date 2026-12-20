//! Composer channel selection, SHA-256 verified download, and shim management.
//!
//! Rule: if selected PHP < 7.2.5, use Composer 2.2 LTS; otherwise use latest stable.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::state::ComposerState;
use crate::error::Diagnostic;
use crate::runtime::{compare_versions, RuntimeManager};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerChannel {
    Latest,
    Lts22,
}

impl ComposerChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            ComposerChannel::Latest => "latest",
            ComposerChannel::Lts22 => "lts",
        }
    }

    pub fn phar_filename(&self) -> &'static str {
        match self {
            ComposerChannel::Latest => "composer-latest.phar",
            ComposerChannel::Lts22 => "composer-lts.phar",
        }
    }

    pub fn urls(&self) -> (&'static str, &'static str) {
        match self {
            ComposerChannel::Latest => (
                "https://getcomposer.org/download/latest-stable/composer.phar",
                "https://getcomposer.org/download/latest-stable/composer.phar.sha256sum",
            ),
            ComposerChannel::Lts22 => (
                "https://getcomposer.org/download/latest-2.2.x/composer.phar",
                "https://getcomposer.org/download/latest-2.2.x/composer.phar.sha256sum",
            ),
        }
    }
}

/// Choose Composer channel based on the default PHP version.
pub fn choose_channel(php_version: &str) -> ComposerChannel {
    if compare_versions(php_version, "7.2.5") == Ordering::Less {
        ComposerChannel::Lts22
    } else {
        ComposerChannel::Latest
    }
}

/// Compute lowercase hex SHA-256 of bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Parse a `.sha256sum` response (first whitespace-separated 64-hex token).
pub fn parse_sha256sum(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

/// Parse a Composer version number from `composer --version --no-ansi` output,
/// e.g. `"Composer version 2.8.4 2024-12-11 11:57:47"` -> `Some("2.8.4")`.
pub fn parse_version_output(output: &str) -> Option<String> {
    let rest = output
        .split_once("Composer version ")
        .map(|(_, r)| r)
        .unwrap_or(output);
    let token = rest.split_whitespace().next()?;
    let trimmed = token.trim_start_matches('v');
    if !trimmed.is_empty()
        && trimmed.chars().next().is_some_and(|c| c.is_ascii_digit())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Detect the real Composer version by running `php_exe <phar_path> --version --no-ansi`.
pub fn detect_version(php_exe: &Path, phar_path: &Path) -> Option<String> {
    if !php_exe.is_file() || !phar_path.is_file() {
        return None;
    }
    let mut cmd = std::process::Command::new(php_exe);
    cmd.env_remove("PHPRC")
        .arg(phar_path)
        .arg("--version")
        .arg("--no-ansi");
    crate::exec::hide_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_version_output(&stdout)
}

/// Check that the selected PHP install has the openssl extension DLL or built-in support.
/// (Composer refuses HTTPS downloads without OpenSSL.)
pub fn check_php_openssl(php_bin_dir: &Path, php_version: &str) -> Result<(), Diagnostic> {
    let ext_dll = php_bin_dir.join("ext").join("php_openssl.dll");
    let libcrypto = php_bin_dir.read_dir().ok().is_some_and(|rd| {
        rd.flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            n.starts_with("libcrypto") || n.starts_with("libeay32")
        })
    });
    if ext_dll.exists() || libcrypto {
        return Ok(());
    }
    Err(Diagnostic {
        problem: format!("PHP {php_version} does not appear to include the OpenSSL extension."),
        cause: format!("Could not find {} or OpenSSL DLLs.", ext_dll.display()),
        fix: Some("Use a standard OLS-managed PHP build with OpenSSL enabled so Composer can download packages over HTTPS.".into()),
    })
}

/// Verify an existing phar file matches `expected_sha`.
fn file_matches_sha(path: &Path, expected_sha: &str) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    sha256_hex(&bytes) == expected_sha.to_ascii_lowercase()
}

/// Ensure the phar for `channel` is present under `composer_dir` and verified against SHA-256.
pub fn ensure_phar(
    composer_dir: &Path,
    rt: &RuntimeManager,
    channel: ComposerChannel,
    existing: Option<&ComposerState>,
) -> Result<ComposerState, Diagnostic> {
    std::fs::create_dir_all(composer_dir).map_err(|e| Diagnostic {
        problem: "Could not create the Composer directory.".into(),
        cause: format!("{}: {e}", composer_dir.display()),
        fix: Some("Check write permissions in the OLS data directory.".into()),
    })?;

    let phar_path = composer_dir.join(channel.phar_filename());
    let (phar_url, sum_url) = channel.urls();

    // If we already downloaded this channel and its recorded hash still matches on disk, reuse it.
    if let Some(prev) = existing {
        if prev.channel == channel.as_str()
            && !prev.sha256.is_empty()
            && phar_path.exists()
            && file_matches_sha(&phar_path, &prev.sha256)
        {
            return Ok(prev.clone());
        }
    }

    let sum_bytes = rt.fetch_with_timeout(sum_url, 30).map_err(|e| Diagnostic {
        problem: "Could not fetch Composer checksum.".into(),
        cause: format!("{sum_url}: {e}"),
        fix: Some("Check your internet connection and try again.".into()),
    })?;
    let sum_text = String::from_utf8_lossy(&sum_bytes);
    let expected_sha = parse_sha256sum(&sum_text).ok_or_else(|| Diagnostic {
        problem: "Composer checksum response was invalid.".into(),
        cause: format!("No 64-character SHA-256 digest found at {sum_url}."),
        fix: Some("Try again later when getcomposer.org is reachable.".into()),
    })?;

    // If the file is already on disk with this exact hash, no need to re-download.
    if phar_path.exists() && file_matches_sha(&phar_path, &expected_sha) {
        return Ok(ComposerState {
            channel: channel.as_str().to_string(),
            version: channel.as_str().to_string(),
            sha256: expected_sha,
        });
    }

    let bytes = rt
        .fetch_with_timeout(phar_url, 120)
        .map_err(|e| Diagnostic {
            problem: "Could not download Composer.".into(),
            cause: format!("{phar_url}: {e}"),
            fix: Some("Check your internet connection and try again.".into()),
        })?;
    let actual_sha = sha256_hex(&bytes);
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(&phar_path);
        return Err(Diagnostic {
            problem: "Composer download failed SHA-256 verification.".into(),
            cause: format!("Expected {expected_sha}, got {actual_sha}."),
            fix: Some("The partial file was deleted. Retry the operation.".into()),
        });
    }

    let tmp = composer_dir.join(format!(
        ".{}.tmp.{}",
        channel.phar_filename(),
        std::process::id()
    ));
    std::fs::write(&tmp, &bytes).map_err(|e| Diagnostic {
        problem: "Could not write Composer phar file.".into(),
        cause: format!("{}: {e}", tmp.display()),
        fix: Some("Check disk space and write permissions.".into()),
    })?;
    if let Err(e) = std::fs::rename(&tmp, &phar_path) {
        let _ = std::fs::remove_file(&phar_path);
        std::fs::rename(&tmp, &phar_path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            Diagnostic {
                problem: "Could not save Composer phar file.".into(),
                cause: format!("{}: {e}", phar_path.display()),
                fix: Some("Close any running composer process and retry.".into()),
            }
        })?;
    }

    Ok(ComposerState {
        channel: channel.as_str().to_string(),
        version: channel.as_str().to_string(),
        sha256: expected_sha,
    })
}

/// Return `(composer.bat, composer)` paths inside `composer_dir`.
pub fn shim_paths(composer_dir: &Path) -> (PathBuf, PathBuf) {
    (
        composer_dir.join("composer.bat"),
        composer_dir.join("composer"),
    )
}

/// Render `composer.bat` (CRLF), calling our PHP junction with isolated `PHPRC`.
pub fn render_bat_shim(channel: ComposerChannel) -> String {
    format!(
        "@echo off\r\nsetlocal\r\nset \"PHPRC=\"\r\nif exist \"%~dp0..\\current\\php-ini\\php.ini\" set \"PHPRC=%~dp0..\\current\\php-ini\"\r\n\"%~dp0..\\current\\php\\php.exe\" \"%~dp0{}\" %*\r\nexit /b %ERRORLEVEL%\r\n",
        channel.phar_filename()
    )
}

/// Render `composer` POSIX shell shim (LF) for Git Bash with isolated `PHPRC`.
pub fn render_sh_shim(channel: ComposerChannel) -> String {
    format!(
        "#!/bin/sh\ndir=$(cd \"$(dirname \"$0\")\" && pwd)\nunset PHPRC\nif [ -f \"$dir/../current/php-ini/php.ini\" ]; then\n  PHPRC=\"$dir/../current/php-ini\"\n  export PHPRC\nfi\nexec \"$dir/../current/php/php.exe\" \"$dir/{}\" \"$@\"\n",
        channel.phar_filename()
    )
}

/// Returns `true` when either Composer shim is missing or does not match the current template.
pub fn shims_need_refresh(composer_dir: &Path, channel: ComposerChannel) -> bool {
    let (bat, sh) = shim_paths(composer_dir);
    let bat_ok = std::fs::read_to_string(&bat)
        .map(|c| c == render_bat_shim(channel))
        .unwrap_or(false);
    let sh_ok = std::fs::read_to_string(&sh)
        .map(|c| c == render_sh_shim(channel))
        .unwrap_or(false);
    !(bat_ok && sh_ok)
}

/// Write `composer.bat` and `composer` shims atomically.
pub fn write_shims(composer_dir: &Path, channel: ComposerChannel) -> Result<(), Diagnostic> {
    std::fs::create_dir_all(composer_dir).map_err(|e| Diagnostic {
        problem: "Could not create the Composer directory.".into(),
        cause: format!("{}: {e}", composer_dir.display()),
        fix: Some("Check write permissions in the OLS data directory.".into()),
    })?;
    let (bat, sh) = shim_paths(composer_dir);
    for (path, content) in [
        (bat, render_bat_shim(channel)),
        (sh, render_sh_shim(channel)),
    ] {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let tmp = super::unique_tmp_path(composer_dir, &name);
        std::fs::write(&tmp, content).map_err(|e| Diagnostic {
            problem: "Could not write Composer shim.".into(),
            cause: format!("{}: {e}", tmp.display()),
            fix: Some("Check disk space and permissions.".into()),
        })?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&path);
            std::fs::rename(&tmp, &path).map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                Diagnostic {
                    problem: "Could not install Composer shim.".into(),
                    cause: format!("{}: {e}", path.display()),
                    fix: Some("Close any running composer process and retry.".into()),
                }
            })?;
        }
    }
    Ok(())
}

/// Remove the `composer.bat` and `composer` shims, leaving downloaded phars cached on disk.
pub fn remove_shims(composer_dir: &Path) -> Result<(), Diagnostic> {
    let (bat, sh) = shim_paths(composer_dir);
    for p in [bat, sh] {
        if p.exists() {
            std::fs::remove_file(&p).map_err(|e| Diagnostic {
                problem: "Could not remove Composer shim.".into(),
                cause: format!("{}: {e}", p.display()),
                fix: Some("Close any running composer process and retry.".into()),
            })?;
        }
    }
    Ok(())
}
