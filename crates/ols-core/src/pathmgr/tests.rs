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
        "@echo off\r\nsetlocal\r\nset \"PHPRC=\"\r\nset \"PATH=C:\\OLS%%1\\runtimes\\php\\8.3.8;C:\\OLS%%1\\runtimes\\php\\8.3.8\\Scripts;%PATH%\"\r\n\"C:\\OLS%%1\\runtimes\\php\\8.3.8\\php.exe\" %*\r\nexit /b %ERRORLEVEL%\r\n"
    );
    let sh = alias::render_sh_shim(
        std::path::Path::new(r"C:\OLS\runtimes\php\8.3.8"),
        "php.exe",
    )
    .unwrap();
    assert_eq!(
        sh,
        "#!/bin/sh\nunset PHPRC\nexec \"/c/OLS/runtimes/php/8.3.8/php.exe\" \"$@\"\n"
    );
    let node_cmd = alias::render_cmd_shim(bin, "node.exe").unwrap();
    assert!(!node_cmd.contains("PHPRC"));
    let node_sh = alias::render_sh_shim(bin, "node.exe").unwrap();
    assert!(!node_sh.contains("PHPRC"));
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

#[test]
fn migrate_patch_state_preserves_php_python_and_node_user_data() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::resolve_at(dir.path());
    let rt = Arc::new(RuntimeManager::new(paths.clone()));

    // PHP: overrides.ini, extensions.json, xdebug.json, conf.d, and extra PECL DLL
    let old_ini = paths.services_dir().join("php").join("8.3.35");
    std::fs::create_dir_all(old_ini.join("conf.d")).unwrap();
    std::fs::write(old_ini.join("overrides.ini"), "memory_limit = 1024M\n").unwrap();
    std::fs::write(old_ini.join("extensions.json"), "{\"redis\":true}\n").unwrap();
    std::fs::write(old_ini.join("xdebug.json"), "{\"enabled\":true}\n").unwrap();
    std::fs::write(
        old_ini.join("conf.d").join("custom.ini"),
        "display_errors = On\n",
    )
    .unwrap();

    let old_ext = paths.runtimes_dir().join("php").join("8.3.35").join("ext");
    let new_ext = paths.runtimes_dir().join("php").join("8.3.36").join("ext");
    std::fs::create_dir_all(&old_ext).unwrap();
    std::fs::create_dir_all(&new_ext).unwrap();
    std::fs::write(old_ext.join("php_redis.dll"), b"pecl").unwrap();
    std::fs::write(old_ext.join("php_curl.dll"), b"old-curl").unwrap();
    std::fs::write(new_ext.join("php_curl.dll"), b"new-curl").unwrap();

    let r =
        migrate::migrate_patch_state(&paths, rt.clone(), Tool::Php, "8.3.35", "8.3.36").unwrap();
    assert!(!r.copied_items.is_empty());
    let new_ini = paths.services_dir().join("php").join("8.3.36");
    assert_eq!(
        std::fs::read_to_string(new_ini.join("overrides.ini")).unwrap(),
        "memory_limit = 1024M\n"
    );
    assert!(new_ini.join("extensions.json").exists());
    assert!(new_ini.join("xdebug.json").exists());
    assert!(new_ini.join("conf.d").join("custom.ini").exists());
    assert!(new_ext.join("php_redis.dll").exists());
    // Must never overwrite the newer patch's bundled DLL
    assert_eq!(
        std::fs::read(new_ext.join("php_curl.dll")).unwrap(),
        b"new-curl"
    );

    // Python: site-packages + Scripts + enable import site
    let old_py = paths.runtimes_dir().join("python").join("3.12.6");
    let new_py = paths.runtimes_dir().join("python").join("3.12.7");
    std::fs::create_dir_all(old_py.join("Lib").join("site-packages").join("requests")).unwrap();
    std::fs::write(
        old_py
            .join("Lib")
            .join("site-packages")
            .join("requests")
            .join("__init__.py"),
        b"",
    )
    .unwrap();
    std::fs::create_dir_all(old_py.join("Scripts")).unwrap();
    std::fs::write(old_py.join("Scripts").join("pip.exe"), b"pip").unwrap();
    std::fs::create_dir_all(&new_py).unwrap();
    std::fs::write(
        new_py.join("python312._pth"),
        "python312.zip\r\n#import site\r\n",
    )
    .unwrap();

    migrate::migrate_patch_state(&paths, rt.clone(), Tool::Python, "3.12.6", "3.12.7").unwrap();
    assert!(new_py
        .join("Lib")
        .join("site-packages")
        .join("requests")
        .join("__init__.py")
        .exists());
    assert!(new_py.join("Scripts").join("pip.exe").exists());
    assert!(std::fs::read_to_string(new_py.join("python312._pth"))
        .unwrap()
        .contains("\r\nimport site"));

    // Node: copies user global package, skips bundled npm/corepack
    let old_nm = paths
        .runtimes_dir()
        .join("node")
        .join("20.11.0")
        .join("node_modules");
    let new_nm = paths
        .runtimes_dir()
        .join("node")
        .join("20.18.1")
        .join("node_modules");
    std::fs::create_dir_all(old_nm.join("pnpm")).unwrap();
    std::fs::write(old_nm.join("pnpm").join("index.js"), b"pnpm").unwrap();
    std::fs::create_dir_all(old_nm.join("npm")).unwrap();
    std::fs::write(old_nm.join("npm").join("old.js"), b"old").unwrap();
    std::fs::create_dir_all(&new_nm).unwrap();

    migrate::migrate_patch_state(&paths, rt, Tool::Node, "20.11.0", "20.18.1").unwrap();
    assert!(new_nm.join("pnpm").join("index.js").exists());
    assert!(!new_nm.join("npm").exists());
}

#[test]
fn app_cache_scan_and_clean_only_selected_categories() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::resolve_at(dir.path());
    std::fs::create_dir_all(paths.cache_dir()).unwrap();
    std::fs::write(paths.cache_dir().join("php.zip"), vec![0u8; 1024]).unwrap();

    let comp = composer_dir(&paths);
    std::fs::create_dir_all(&comp).unwrap();
    std::fs::write(comp.join("composer-lts.phar"), vec![1u8; 512]).unwrap();
    std::fs::write(comp.join("composer-latest.phar"), vec![2u8; 512]).unwrap();
    state::save(
        &state_file(&paths),
        &PathState {
            composer: Some(ComposerState {
                channel: "latest".into(),
                version: "2.8.4".into(),
                sha256: "abc".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();

    let report = cache::scan_app_cache(&paths);
    let dl = report.items.iter().find(|i| i.id == "downloads").unwrap();
    assert_eq!(dl.bytes, 1024);
    let unused = report
        .items
        .iter()
        .find(|i| i.id == "composer_unused")
        .unwrap();
    assert_eq!(unused.bytes, 512);

    let cleaned = cache::clean_app_cache(&paths, &["composer_unused".into()]).unwrap();
    assert_eq!(cleaned.freed_bytes, 512);
    assert!(!comp.join("composer-lts.phar").exists());
    assert!(comp.join("composer-latest.phar").exists());
    assert!(paths.cache_dir().join("php.zip").exists());

    // Reject unknown category
    assert!(cache::clean_app_cache(&paths, &["../evil".into()]).is_err());
    // WebView cache option removed (locked while running)
    assert!(!report.items.iter().any(|i| i.id == "webview_vm"));
}

#[test]
fn plugins_enable_disable_add_duplicate_guard_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::resolve_at(dir.path());
    let rt = Arc::new(RuntimeManager::new(paths.clone()));

    let entries = plugins::list_entries(&paths, &rt);
    assert!(entries
        .iter()
        .any(|e| e.id == "php" && e.source == "core" && e.enabled));
    assert!(entries
        .iter()
        .any(|e| e.id == "go" && e.source == "official" && !e.enabled));

    // Toggle official plugin on/off
    let entries = plugins::set_enabled(&paths, "go", true, &rt).unwrap();
    assert!(entries.iter().any(|e| e.id == "go" && e.enabled));
    let entries = plugins::set_enabled(&paths, "php", false, &rt).unwrap();
    assert!(entries.iter().any(|e| e.id == "php" && !e.enabled));

    // Add valid custom plugin
    let yaml = r#"
id: demo-cli
name: Demo CLI
version: 1.0.0
description: Demo tool
author: Test
permissions: [download]
contributes:
  runtimes:
    - id: demo-cli
      name: Demo CLI
      version: "1.0.0"
      url: https://example.com/demo-1.0.0.zip
      sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
      archive_root: ""
      binary: demo.exe
"#;
    let added = plugins::add_custom_yaml(&paths, yaml, &rt).unwrap();
    assert_eq!(added.id, "demo-cli");
    assert!(added.enabled);
    assert!(added.removable);

    // Duplicate ID rejected
    assert!(plugins::add_custom_yaml(&paths, yaml, &rt).is_err());

    // Cannot remove core or official plugin
    assert!(plugins::remove_custom(&paths, "php", &rt).is_err());
    assert!(plugins::remove_custom(&paths, "go", &rt).is_err());

    // Can remove custom plugin
    let after = plugins::remove_custom(&paths, "demo-cli", &rt).unwrap();
    assert!(!after.iter().any(|e| e.id == "demo-cli"));
}

#[test]
fn composer_shims_isolate_phprc_and_detect_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let bat = composer::render_bat_shim(ComposerChannel::Latest);
    assert!(bat.contains("set \"PHPRC=\"\r\n"));
    assert!(bat.contains("current\\php-ini\\php.ini"));
    assert!(bat.contains("current\\php-ini"));
    assert!(bat.contains("composer-latest.phar"));

    let sh = composer::render_sh_shim(ComposerChannel::Lts22);
    assert!(sh.contains("unset PHPRC\n"));
    assert!(sh.contains("current/php-ini/php.ini"));
    assert!(sh.contains("composer-lts.phar"));

    // Legacy shim without PHPRC must trigger refresh.
    let comp_dir = dir.path().join("composer");
    std::fs::create_dir_all(&comp_dir).unwrap();
    std::fs::write(
        comp_dir.join("composer.bat"),
        "@echo off\r\n\"%~dp0..\\current\\php\\php.exe\" \"%~dp0composer-latest.phar\" %*\r\n",
    )
    .unwrap();
    assert!(composer::shims_need_refresh(
        &comp_dir,
        ComposerChannel::Latest
    ));
    composer::write_shims(&comp_dir, ComposerChannel::Latest).unwrap();
    assert!(!composer::shims_need_refresh(
        &comp_dir,
        ComposerChannel::Latest
    ));
}

#[test]
fn status_heals_stale_user_phprc_and_reports_composer_php() {
    let (dir, mgr, store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let php_dir = fake_install(dir.path(), "php", "8.4.29", "php.exe");
    std::fs::create_dir_all(php_dir.join("ext")).unwrap();
    std::fs::write(php_dir.join("ext").join("php_curl.dll"), b"dll").unwrap();

    // Seed state with default PHP + Composer and a legacy composer.bat shim.
    let mut st = PathState::default();
    st.defaults.insert("php".into(), "8.4.29".into());
    st.composer = Some(ComposerState {
        channel: "latest".into(),
        version: "2.11.4".into(),
        sha256: "abc".into(),
    });
    state::save(&mgr.state_path(), &st).unwrap();
    let comp_dir = composer_dir(mgr.paths());
    std::fs::create_dir_all(&comp_dir).unwrap();
    std::fs::write(
        comp_dir.join("composer.bat"),
        "@echo off\r\n\"%~dp0..\\current\\php\\php.exe\" \"%~dp0composer-latest.phar\" %*\r\n",
    )
    .unwrap();

    // Simulate stale User PHPRC pointing to deleted 8.4.27-1.
    let stale = mgr.paths().services_dir().join("php").join("8.4.27-1");
    store.set_var(
        EnvScope::User,
        "PHPRC",
        &stale.to_string_lossy(),
        RegKind::Sz,
    );

    let status = mgr.status().unwrap();
    // Stale OLS User PHPRC cleared and broadcast sent.
    assert!(store.read_var(EnvScope::User, "PHPRC").unwrap().is_none());
    assert!(store.broadcast_count() >= 1);
    assert!(status.phprc_warning.is_none());
    // php.ini generated in both services/php and runtimes/php.
    assert!(mgr
        .paths()
        .services_dir()
        .join("php")
        .join("8.4.29")
        .join("php.ini")
        .is_file());
    assert!(php_dir.join("php.ini").is_file());
    // Composer shims refreshed to isolate PHPRC.
    assert!(!composer::shims_need_refresh(
        &comp_dir,
        ComposerChannel::Latest
    ));
    // composer_php reports exact active version and healthy state.
    let cp = status.composer_php.expect("composer_php expected");
    assert_eq!(cp.version, "8.4.29");
    assert!(cp.healthy);
    assert!(cp.ini_dir.is_some());
    assert!(cp.phprc_override.is_none());
}

#[test]
fn status_warns_on_stale_system_phprc_and_preserves_custom_user_phprc() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::resolve_at(dir.path());
    let rt = Arc::new(RuntimeManager::new(paths.clone()));
    let store = MemEnvStore::new(
        r"C:\Windows\System32",
        RegKind::ExpandSz,
        r"C:\Windows\System32",
        RegKind::ExpandSz,
    )
    .with_system_writable(false);
    let mgr = PathMgr::new(paths, Box::new(store.clone()), rt);
    let php_dir = fake_install(dir.path(), "php", "8.4.29", "php.exe");
    std::fs::create_dir_all(php_dir.join("ext")).unwrap();

    let mut st = PathState::default();
    st.defaults.insert("php".into(), "8.4.29".into());
    st.composer = Some(ComposerState {
        channel: "latest".into(),
        version: "2.11.4".into(),
        sha256: "abc".into(),
    });
    state::save(&mgr.state_path(), &st).unwrap();

    // Unrelated user custom PHPRC must NEVER be deleted.
    let custom_dir = dir.path().join("my-custom-php-ini");
    std::fs::create_dir_all(&custom_dir).unwrap();
    let custom_str = custom_dir.to_string_lossy().to_string();
    store.set_var(EnvScope::User, "PHPRC", &custom_str, RegKind::Sz);

    // Stale system PHPRC pointing to deleted OLS version must trigger a warning.
    let stale_sys = mgr
        .paths()
        .services_dir()
        .join("php")
        .join("8.4.27-1")
        .to_string_lossy()
        .to_string();
    store.set_var(EnvScope::System, "PHPRC", &stale_sys, RegKind::Sz);

    let status = mgr.status().unwrap();
    assert_eq!(
        store.read_var(EnvScope::User, "PHPRC").unwrap().unwrap().0,
        custom_str
    );
    assert!(status.phprc_warning.is_some());
    let cp = status.composer_php.expect("composer_php expected");
    assert!(!cp.healthy);
    assert_eq!(cp.phprc_override.as_deref(), Some(stale_sys.as_str()));
}

#[test]
fn status_heals_stale_user_phprc_from_another_ols_install() {
    let (dir, mgr, store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let php_dir = fake_install(dir.path(), "php", "8.6.1", "php.exe");
    std::fs::create_dir_all(php_dir.join("ext")).unwrap();

    let mut st = PathState::default();
    st.defaults.insert("php".into(), "8.6.1".into());
    st.composer = Some(ComposerState {
        channel: "latest".into(),
        version: "2.11.4".into(),
        sha256: "abc".into(),
    });
    state::save(&mgr.state_path(), &st).unwrap();

    // Simulate another OLS install's deleted PHP version left in User PHPRC.
    let other_dir = tempfile::tempdir().unwrap();
    let other_ini = other_dir
        .path()
        .join("services")
        .join("php")
        .join("8.4.27-1");
    std::fs::create_dir_all(&other_ini).unwrap();
    std::fs::write(other_dir.path().join("app.db"), b"").unwrap();
    std::fs::write(
        other_ini.join("php.ini"),
        "; Generated by OLS - regenerated on every start.\n",
    )
    .unwrap();
    store.set_var(
        EnvScope::User,
        "PHPRC",
        &other_ini.to_string_lossy(),
        RegKind::Sz,
    );

    let status = mgr.status().unwrap();
    assert!(store.read_var(EnvScope::User, "PHPRC").unwrap().is_none());
    assert!(status.phprc_warning.is_none());
    assert!(status.composer_php.expect("composer_php").healthy);
}

#[test]
fn clear_system_phprc_only_deletes_ols_managed_entry() {
    let (dir, mgr, store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let php_dir = fake_install(dir.path(), "php", "8.6.1", "php.exe");
    std::fs::create_dir_all(php_dir.join("ext")).unwrap();

    // Unrelated custom system PHPRC must be preserved.
    let custom = dir.path().join("custom-sys-php");
    std::fs::create_dir_all(&custom).unwrap();
    let custom_str = custom.to_string_lossy().to_string();
    store.set_var(EnvScope::System, "PHPRC", &custom_str, RegKind::Sz);
    let _ = mgr.clear_system_phprc().unwrap();
    assert_eq!(
        store
            .read_var(EnvScope::System, "PHPRC")
            .unwrap()
            .unwrap()
            .0,
        custom_str
    );

    // OLS-managed system PHPRC (even from another install) must be removed.
    let other_dir = tempfile::tempdir().unwrap();
    let other_ini = other_dir
        .path()
        .join("services")
        .join("php")
        .join("8.4.27-1");
    std::fs::create_dir_all(&other_ini).unwrap();
    std::fs::write(other_dir.path().join("app.db"), b"").unwrap();
    store.set_var(
        EnvScope::System,
        "PHPRC",
        &other_ini.to_string_lossy(),
        RegKind::Sz,
    );
    let st = mgr.clear_system_phprc().unwrap();
    assert!(store.read_var(EnvScope::System, "PHPRC").unwrap().is_none());
    assert!(st.phprc_warning.is_none());
}

#[test]
fn exe_path_in_dir_matches_full_path_not_name() {
    let old_dir = Path::new(r"I:\OLS\data\runtimes\php\8.5.13");
    assert!(migrate::exe_path_in_dir(
        Path::new(r"I:\OLS\data\runtimes\php\8.5.13\php.exe"),
        old_dir
    ));
    assert!(migrate::exe_path_in_dir(
        Path::new("i:/ols/data/runtimes/php/8.5.13/ext/php-cgi.exe"),
        old_dir
    ));
    // Different PHP minor/patch with the same executable name must NOT match.
    assert!(!migrate::exe_path_in_dir(
        Path::new(r"I:\OLS\data\runtimes\php\8.4.29\php.exe"),
        old_dir
    ));
    assert!(!migrate::exe_path_in_dir(
        Path::new(r"I:\OLS\data\runtimes\php\8.5.130\php.exe"),
        old_dir
    ));
}

#[test]
fn friendly_remove_error_hides_raw_windows_errors() {
    let msg = migrate::friendly_remove_error(
        Tool::Php,
        "8.5.13",
        "could not remove php 8.5.13: Access is denied. (os error 5)",
    );
    assert!(msg.contains("still in use"));
    assert!(!msg.contains("os error"));

    let locked = migrate::friendly_remove_error(
        Tool::Php,
        "8.5.13",
        "The process cannot access the file because it is being used by another process. (os error 32)",
    );
    assert!(locked.contains("kept until stopped"));
    assert!(!locked.contains("os error"));
}

#[test]
fn replace_patch_moves_aliases_default_and_removes_old_when_idle() {
    let (dir, mgr, _store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let old_php = fake_install(dir.path(), "php", "8.5.13", "php.exe");
    let new_php = fake_install(dir.path(), "php", "8.5.14", "php.exe");
    std::fs::create_dir_all(old_php.join("ext")).unwrap();
    std::fs::create_dir_all(new_php.join("ext")).unwrap();
    std::fs::write(new_php.join("ext").join("php_openssl.dll"), b"dll").unwrap();

    // Seed a cached Composer phar so set_default(Tool::Php) stays offline in tests.
    let comp_dir = composer_dir(mgr.paths());
    std::fs::create_dir_all(&comp_dir).unwrap();
    let phar_bytes = b"fake-phar";
    std::fs::write(comp_dir.join("composer-latest.phar"), phar_bytes).unwrap();
    let sha = composer::sha256_hex(phar_bytes);

    let old_ini = mgr.paths().services_dir().join("php").join("8.5.13");
    std::fs::create_dir_all(old_ini.join("opcache")).unwrap();
    std::fs::write(old_ini.join("php.ini"), "; old\n").unwrap();
    std::fs::write(old_ini.join("overrides.ini"), "memory_limit = 1G\n").unwrap();

    let mut st = PathState::default();
    st.defaults.insert("php".into(), "8.5.13".into());
    st.composer = Some(ComposerState {
        channel: "latest".into(),
        version: "2.11.4".into(),
        sha256: sha,
    });
    st.aliases.push(Alias {
        name: "php85".into(),
        tool: "php".into(),
        version: "8.5.13".into(),
    });
    state::save(&mgr.state_path(), &st).unwrap();

    let outcome = mgr
        .replace_patch(Tool::Php, "8.5.13", "8.5.14", vec![])
        .unwrap();
    assert!(outcome.removed);
    assert!(!outcome.pending_removal);
    assert!(!old_php.exists());
    // Stale php.ini & opcache cleaned up; custom overrides migrated and preserved.
    assert!(!old_ini.join("php.ini").exists());
    let new_ini = mgr.paths().services_dir().join("php").join("8.5.14");
    assert_eq!(
        std::fs::read_to_string(new_ini.join("overrides.ini")).unwrap(),
        "memory_limit = 1G\n"
    );

    let after = state::load(&mgr.state_path()).unwrap();
    assert_eq!(
        after.defaults.get("php").map(String::as_str),
        Some("8.5.14")
    );
    assert_eq!(after.aliases[0].version, "8.5.14");
    assert!(after.pending_removals.is_empty());
}

#[test]
fn replace_patch_refuses_when_new_version_missing() {
    let (dir, mgr, _store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let _old_php = fake_install(dir.path(), "php", "8.5.13", "php.exe");

    let mut st = PathState::default();
    st.aliases.push(Alias {
        name: "php85".into(),
        tool: "php".into(),
        version: "8.5.13".into(),
    });
    state::save(&mgr.state_path(), &st).unwrap();

    assert!(mgr
        .replace_patch(Tool::Php, "8.5.13", "8.5.14", vec![])
        .is_err());
    // Alias must remain pointing to the existing 8.5.13 folder.
    let after = state::load(&mgr.state_path()).unwrap();
    assert_eq!(after.aliases[0].version, "8.5.13");
}

#[test]
fn pending_removal_auto_flushes_when_idle() {
    let (dir, mgr, _store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let old_php = fake_install(dir.path(), "php", "8.5.13", "php.exe");
    let _new_php = fake_install(dir.path(), "php", "8.5.14", "php.exe");

    migrate::mark_pending_removal(mgr.paths(), Tool::Php, "8.5.13", Some("8.5.14"));
    let before = state::load(&mgr.state_path()).unwrap();
    assert_eq!(before.pending_removals.len(), 1);

    // Calling status() auto-flushes idle pending removals.
    let status = mgr.status().unwrap();
    assert!(!old_php.exists());
    assert!(status.pending_removals.is_empty());

    // When auto_delete_old_patches is off, pending removals are kept until re-enabled.
    let old_php2 = fake_install(dir.path(), "php", "8.5.12", "php.exe");
    let st = mgr.set_auto_delete_old_patches(false).unwrap();
    assert!(!st.auto_delete_old_patches);
    migrate::mark_pending_removal(mgr.paths(), Tool::Php, "8.5.12", Some("8.5.14"));
    let st = mgr.status().unwrap();
    assert!(old_php2.exists());
    assert_eq!(st.pending_removals.len(), 1);

    let st = mgr.set_auto_delete_old_patches(true).unwrap();
    assert!(st.auto_delete_old_patches);
    assert!(!old_php2.exists());
    assert!(st.pending_removals.is_empty());
}

#[test]
fn auto_delete_cleans_unreferenced_older_patches_and_keeps_aliased_ones() {
    let (dir, mgr, _store) = make_mgr(r"C:\Windows\System32", r"C:\Windows\System32");
    let old_unaliased = fake_install(dir.path(), "php", "8.5.12-1", "php.exe");
    let old_aliased = fake_install(dir.path(), "php", "8.5.13", "php.exe");
    let newest = fake_install(dir.path(), "php", "8.5.14", "php.exe");

    let mut st = PathState::default();
    st.auto_delete_old_patches = true;
    st.aliases.push(Alias {
        name: "php8513".into(),
        tool: "php".into(),
        version: "8.5.13".into(),
    });
    state::save(&mgr.state_path(), &st).unwrap();

    // Unaliased older patch (even without pending_removals entry) is auto-deleted;
    // aliased older patch and newest patch are kept.
    let _ = mgr.status().unwrap();
    assert!(!old_unaliased.exists());
    assert!(old_aliased.exists());
    assert!(newest.exists());
}

#[test]
fn system_priority_moves_entries_between_user_and_system_without_duplicates() {
    let (_dir, mgr, store) = make_mgr(r"C:\Tools", r"C:\Windows\System32");
    let ours = mgr.our_entries();

    // Start with OLS on User PATH.
    assert!(mgr.ensure_path_entries().unwrap());
    assert!(contains_all(&store.read(EnvScope::User).unwrap().0, &ours));

    // Applying system priority puts OLS first on System PATH and removes User copies.
    let st = mgr.apply_system_priority().unwrap();
    assert!(st.system_priority);
    assert!(contains_all_first(
        &store.read(EnvScope::System).unwrap().0,
        &ours
    ));
    let user_after_apply = store.read(EnvScope::User).unwrap().0;
    assert_eq!(user_after_apply, r"C:\Tools");

    // Calling ensure_path_entries while System priority is active must NOT re-add User duplicates.
    assert!(!mgr.ensure_path_entries().unwrap());
    assert_eq!(store.read(EnvScope::User).unwrap().0, r"C:\Tools");

    // Reverting system priority removes System entries and restores User PATH entries.
    let st = mgr.revert_system_priority().unwrap();
    assert!(!st.system_priority);
    assert_eq!(
        store.read(EnvScope::System).unwrap().0,
        r"C:\Windows\System32"
    );
    assert!(contains_all(&store.read(EnvScope::User).unwrap().0, &ours));
}

#[test]
fn ensure_path_entries_skips_missing_dirs_when_active_dirs_exist() {
    let (_dir, mgr, store) = make_mgr(r"C:\Tools", r"C:\Windows\System32");
    let php_dir = current_dir(mgr.paths()).join("php");
    std::fs::create_dir_all(&php_dir).unwrap();
    let py_dir = current_dir(mgr.paths()).join("python");
    let py_scripts = py_dir.join("Scripts");

    assert!(mgr.ensure_path_entries().unwrap());
    let user_path = store.read(EnvScope::User).unwrap().0;
    assert!(user_path.contains(&php_dir.to_string_lossy().to_string()));
    assert!(!user_path.contains(&py_dir.to_string_lossy().to_string()));
    assert!(!user_path.contains(&py_scripts.to_string_lossy().to_string()));

    // Applying system priority with only active dirs must report system_priority=true
    // and clear shadowed warnings even when python dirs do not exist.
    let st = mgr.apply_system_priority().unwrap();
    assert!(st.system_priority);
    assert!(st.shadowed.is_empty());
}
