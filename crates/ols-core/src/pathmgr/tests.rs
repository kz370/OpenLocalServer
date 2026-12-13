use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::pathmgr::alias;
use crate::pathmgr::composer::{self, ComposerChannel};
use crate::pathmgr::envstore::{backup_once, validate_path_value, MemEnvStore};
use crate::pathmgr::pathstr::{
    choose_reg_kind, contains_all, contains_all_first, find_shadowing, prepend_unique, remove_ours,
    RegKind,
};
use crate::paths::AppPaths;
use crate::runtime::RuntimeManager;

fn make_mgr(user: &str, sys: &str) -> (tempfile::TempDir, PathMgr, MemEnvStore) {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::resolve_at(dir.path());
    let rt = Arc::new(RuntimeManager::new(paths.clone()));
    let store = MemEnvStore::new(user, RegKind::ExpandSz, sys, RegKind::ExpandSz);
    let mgr = PathMgr::new(paths, Box::new(store.clone()), rt);
    (dir, mgr, store)
}

fn fake_install(root: &std::path::Path, tool: &str, version: &str, exe: &str) -> PathBuf {
    let dir = root.join("runtimes").join(tool).join(version);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(exe), b"fake").unwrap();
    dir
}

// ------------------------------------------------------------ pathstr tests

#[test]
fn prepend_unique_dedupes_case_insensitively_and_preserves_order() {
    let ours = vec![
        PathBuf::from(r"C:\OLS\pathmgr\current\php"),
        PathBuf::from(r"C:\OLS\pathmgr\aliases"),
    ];
    let input =
        r"%SystemRoot%\system32;c:\ols\pathmgr\current\php\;C:\Tools;C:\OLS\PATHMGR\ALIASES;D:\App";
    let out = prepend_unique(input, &ours);
    assert_eq!(
        out,
        r"C:\OLS\pathmgr\current\php;C:\OLS\pathmgr\aliases;%SystemRoot%\system32;C:\Tools;D:\App"
    );
    assert!(contains_all(&out, &ours));
    assert!(contains_all_first(&out, &ours));
}

#[test]
fn remove_ours_leaves_everything_else_intact() {
    let ours = vec![PathBuf::from(r"C:\OLS\pathmgr\current\node")];
    let input = r"C:\ols\pathmgr\current\node\;%SystemRoot%\system32;C:\Program Files\Git\cmd";
    assert_eq!(
        remove_ours(input, &ours),
        r"%SystemRoot%\system32;C:\Program Files\Git\cmd"
    );
}

#[test]
fn reg_kind_preserves_expand_sz_or_upgrades_when_percent_present() {
    assert_eq!(
        choose_reg_kind(RegKind::ExpandSz, r"C:\Plain"),
        RegKind::ExpandSz
    );
    assert_eq!(
        choose_reg_kind(RegKind::Sz, r"%SystemRoot%\system32"),
        RegKind::ExpandSz
    );
    assert_eq!(choose_reg_kind(RegKind::Sz, r"C:\Plain"), RegKind::Sz);
}

#[test]
fn validate_path_value_rejects_empty_and_too_long() {
    assert!(validate_path_value("").is_err());
    assert!(validate_path_value("   ").is_err());
    let huge = "a".repeat(32_001);
    assert!(validate_path_value(&huge).is_err());
    assert!(validate_path_value(r"C:\Windows\System32").is_ok());
}

#[test]
fn backup_written_once_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemEnvStore::new(r"C:\Orig", RegKind::Sz, r"C:\Sys", RegKind::ExpandSz);
    assert!(backup_once(dir.path(), &store, true).unwrap());
    let files1: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert_eq!(files1.len(), 1);
    let first_contents = std::fs::read_to_string(&files1[0]).unwrap();
    assert!(first_contents.contains(r"C:\\Orig"));

    store
        .write(EnvScope::User, r"C:\Changed", RegKind::Sz)
        .unwrap();
    assert!(!backup_once(dir.path(), &store, true).unwrap());
    assert_eq!(std::fs::read_to_string(&files1[0]).unwrap(), first_contents);
}

#[test]
fn invalid_tool_and_version_rejected() {
    assert!(Tool::parse("ruby").is_err());
    assert!(Tool::parse("python").is_ok());
    assert!(Tool::parse("NODE").is_ok());
    assert!(Tool::parse("php").is_ok());

    assert!(validate_version("").is_err());
    assert!(validate_version(r"..\evil").is_err());
    assert!(validate_version("3.12;calc").is_err());
    assert!(validate_version(&"1".repeat(41)).is_err());
    assert!(validate_version("3.12.4").is_ok());
    assert!(validate_version("8.3.14").is_ok());
}

#[test]
fn find_shadowing_detects_other_exes_and_marks_windowsapps_stub() {
    let dir = tempfile::tempdir().unwrap();
    let sys_node = dir.path().join("nodejs");
    std::fs::create_dir_all(&sys_node).unwrap();
    std::fs::write(sys_node.join("node.exe"), b"MZ").unwrap();

    let win_apps = dir.path().join("WindowsApps");
    std::fs::create_dir_all(&win_apps).unwrap();
    std::fs::write(win_apps.join("python.exe"), b"").unwrap(); // 0-byte stub

    let ours = dir.path().join("ours");
    std::fs::create_dir_all(&ours).unwrap();
    std::fs::write(ours.join("php.exe"), b"MZ").unwrap();

    let entries = [
        sys_node.to_str().unwrap(),
        win_apps.to_str().unwrap(),
        ours.to_str().unwrap(),
    ];
    let shadows = find_shadowing(
        &entries,
        &[
            ("python", "python.exe"),
            ("node", "node.exe"),
            ("php", "php.exe"),
        ],
        &[ours.clone()],
    );
    assert_eq!(shadows.len(), 2);
    assert!(shadows.iter().any(|s| s.tool == "node" && !s.alias_stub));
    assert!(shadows.iter().any(|s| s.tool == "python" && s.alias_stub));
}

// ------------------------------------------------------------ alias tests (Phase 1B)

#[test]
fn alias_validate_name_rules() {
    for good in ["php83", "PHP83", "node_22", "py-311", "a"] {
        assert!(alias::validate_name(good).is_ok(), "expected ok: {good}");
    }
    for bad in [
        "",
        "83php",
        "php 83",
        "php83;calc",
        "con",
        "CON",
        "nul",
        "com1",
        "lpt9",
        "php",
        "python",
        "node",
        "composer",
        "olsc",
        "ols",
        "café",
    ] {
        assert!(alias::validate_name(bad).is_err(), "expected err: {bad}");
    }
    assert!(alias::validate_name(&"a".repeat(33)).is_err());
    assert!(alias::validate_name(&"a".repeat(32)).is_ok());
}

#[test]
fn alias_suggest_name_formats_correctly() {
    assert_eq!(alias::suggest_name("php", "8.3.14"), "php83");
    assert_eq!(alias::suggest_name("node", "22.11.0"), "node22");
    assert_eq!(alias::suggest_name("python", "3.12.7"), "py312");
}

#[test]
fn alias_shim_rendering_crlf_and_percent_doubling() {
    let bin = std::path::Path::new(r"C:\OLS%1\runtimes\php\8.3.8");
    let cmd = alias::render_cmd_shim(bin, "php.exe").unwrap();
    assert_eq!(
        cmd,
        "@echo off\r\nsetlocal\r\nset \"PATH=C:\\OLS%%1\\runtimes\\php\\8.3.8;C:\\OLS%%1\\runtimes\\php\\8.3.8\\Scripts;%PATH%\"\r\n\"C:\\OLS%%1\\runtimes\\php\\8.3.8\\php.exe\" %*\r\nexit /b %ERRORLEVEL%\r\n"
    );
    let sh = alias::render_sh_shim(
        std::path::Path::new(r"C:\OLS\runtimes\php\8.3.8"),
        "php.exe",
    )
    .unwrap();
    assert_eq!(
        sh,
        "#!/bin/sh\nexec \"/c/OLS/runtimes/php/8.3.8/php.exe\" \"$@\"\n"
    );
}

#[test]
fn alias_crud_self_heal_and_remove_version_guard() {
    let (dir, mgr, _store) = make_mgr(r"%SystemRoot%\system32", r"C:\Windows\System32");
    fake_install(dir.path(), "node", "20.11.0", "node.exe");
    fake_install(dir.path(), "node", "22.3.0", "node.exe");

    // Set default to 22.3.0 and alias node20 -> 20.11.0.
    let _st = mgr.set_default(Tool::Node, "22.3.0").unwrap();
    let st = mgr.set_alias("node20", Tool::Node, "20.11.0").unwrap();
    assert_eq!(st.aliases.len(), 1);
    assert_eq!(st.aliases[0].name, "node20");
    assert!(!st.aliases[0].broken);

    let (cmd_p, sh_p) = alias::shim_paths(&aliases_dir(mgr.paths()), "node20");
    assert!(cmd_p.exists());
    assert!(sh_p.exists());

    // Delete shim and verify status() self-heals it.
    std::fs::remove_file(&cmd_p).unwrap();
    let _ = mgr.status().unwrap();
    assert!(cmd_p.exists());

    // Cannot remove default version.
    assert!(mgr.remove_version(Tool::Node, "22.3.0", false).is_err());

    // Cannot remove aliased version without remove_aliases=true.
    assert!(mgr.remove_version(Tool::Node, "20.11.0", false).is_err());

    // Removing with remove_aliases=true deletes shim and folder.
    let st = mgr.remove_version(Tool::Node, "20.11.0", true).unwrap();
    assert!(st.aliases.is_empty());
    assert!(!cmd_p.exists());
}

// ------------------------------------------------------------ composer tests (Phase 2)

#[test]
fn composer_channel_rule() {
    assert_eq!(composer::choose_channel("5.6.40"), ComposerChannel::Lts22);
    assert_eq!(composer::choose_channel("7.1.33"), ComposerChannel::Lts22);
    assert_eq!(composer::choose_channel("7.2.4"), ComposerChannel::Lts22);
    assert_eq!(composer::choose_channel("7.2.5"), ComposerChannel::Latest);
    assert_eq!(composer::choose_channel("7.4.33"), ComposerChannel::Latest);
    assert_eq!(composer::choose_channel("8.3.8"), ComposerChannel::Latest);
}

#[test]
fn composer_parse_sha256sum() {
    let valid = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  composer.phar\n";
    assert_eq!(
        composer::parse_sha256sum(valid).as_deref(),
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    );
    assert!(composer::parse_sha256sum("not-a-hash").is_none());
    assert_eq!(
        composer::parse_version_output("Composer version 2.8.4 2024-12-11 11:57:47\n").as_deref(),
        Some("2.8.4")
    );
    assert_eq!(
        composer::parse_version_output("Composer version 2.2.24 2024-06-10 22:55:27\n").as_deref(),
        Some("2.2.24")
    );
}

#[test]
fn composer_shims_write_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    composer::write_shims(dir.path(), ComposerChannel::Lts22).unwrap();
    let (bat, sh) = composer::shim_paths(dir.path());
    assert!(std::fs::read_to_string(&bat)
        .unwrap()
        .contains("composer-lts.phar"));
    assert!(std::fs::read_to_string(&sh)
        .unwrap()
        .contains("composer-lts.phar"));
    composer::remove_shims(dir.path()).unwrap();
    assert!(!bat.exists());
    assert!(!sh.exists());
}

#[cfg(windows)]
#[test]
fn junction_retarget_and_reject_outside_parent() {
    let dir = tempfile::tempdir().unwrap();
    let runtimes = dir.path().join("runtimes").join("node");
    let v1 = runtimes.join("20.0.0");
    let v2 = runtimes.join("22.0.0");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&v1).unwrap();
    std::fs::create_dir_all(&v2).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let link = dir.path().join("current").join("node");

    // Reject target outside runtimes/node.
    assert!(junction::retarget(&link, &outside, &runtimes).is_err());

    // Create junction to v1.
    junction::retarget(&link, &v1, &runtimes).unwrap();
    let t1 = junction::read_target(&link).unwrap().unwrap();
    assert!(t1.ends_with("20.0.0"));

    // Retarget to v2; v1 must remain intact!
    junction::retarget(&link, &v2, &runtimes).unwrap();
    let t2 = junction::read_target(&link).unwrap().unwrap();
    assert!(t2.ends_with("22.0.0"));
    assert!(v1.is_dir());

    // Remove junction; v2 must remain intact!
    junction::remove_junction(&link).unwrap();
    assert!(!link.exists());
    assert!(v2.is_dir());
}

#[test]
fn python_enable_site_packages_and_repair_path() {
    let dir = tempfile::tempdir().unwrap();
    let py_dir = dir.path().join("runtimes").join("python").join("3.12.4");
    std::fs::create_dir_all(&py_dir).unwrap();
    let pth = py_dir.join("python312._pth");
    std::fs::write(&pth, "python312.zip\r\n.\r\n#import site\r\n").unwrap();
    assert!(!python_pip::has_pip(&py_dir));

    assert!(python_pip::enable_site_packages(&py_dir).unwrap());
    let updated = std::fs::read_to_string(&pth).unwrap();
    assert!(updated.contains("import site"));
    assert!(!updated.contains("#import site"));
    assert!(!python_pip::enable_site_packages(&py_dir).unwrap());

    // repair_path works even when no default is set
    let (_tmp, mgr, store) = make_mgr(r"%SystemRoot%\system32", r"C:\Windows\System32");
    let st = mgr.repair_path().unwrap();
    assert!(st.path_ok);
    assert!(store.broadcast_count() >= 1);
}

#[test]
fn node_alias_creates_and_removes_npm_npx_companions() {
    let (dir, mgr, _store) = make_mgr(r"%SystemRoot%\system32", r"C:\Windows\System32");
    let node_dir = fake_install(dir.path(), "node", "18.20.4", "node.exe");
    std::fs::write(node_dir.join("npm.cmd"), b"@echo off\r\n").unwrap();
    std::fs::write(node_dir.join("npx.cmd"), b"@echo off\r\n").unwrap();

    mgr.set_alias("node18", Tool::Node, "18.20.4").unwrap();
    let a_dir = aliases_dir(mgr.paths());
    assert!(a_dir.join("node18.cmd").exists());
    assert!(a_dir.join("npm18.cmd").exists());
    assert!(a_dir.join("npx18.cmd").exists());
    assert!(std::fs::read_to_string(a_dir.join("npm18.cmd"))
        .unwrap()
        .contains("call "));

    mgr.remove_alias("node18").unwrap();
    assert!(!a_dir.join("node18.cmd").exists());
    assert!(!a_dir.join("npm18.cmd").exists());
    assert!(!a_dir.join("npx18.cmd").exists());
}
