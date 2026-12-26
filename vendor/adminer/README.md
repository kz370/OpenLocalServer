# Adminer (vendored)

`adminer.php` is the single-file database web manager bundled with OpenLocalServer so Adminer
works immediately on fresh installs (including offline). Users can still install or update to
newer Adminer releases on demand anytime from **Runtimes → Adminer**.

## Provenance

| | |
|---|---|
| Upstream | `vrana/adminer` release `v6.3.4` |
| Source | `https://github.com/vrana/adminer/releases/download/v6.3.4/adminer-6.3.4.php` |
| Version | `6.3.4` |
| Size | `595805` bytes |
| SHA-256 | `97c850d110c9b3207ccdea5f83c6314f2e4faacff2607e9d9d143ac89a826b70` |

Verify after any update:

```powershell
Get-FileHash vendor\adminer\adminer.php -Algorithm SHA256
```

When updating the bundled Adminer version, update `vendor/adminer/version.txt`,
`ADMINER_SHA` in `scripts/build-installer.bat`, and the catalog pin in
`crates/ols-core/src/catalog.rs` (plus plugin hashes in `crates/ols-core/src/adminer.rs`)
in the same commit.

## Where it goes

- `scripts/build-installer.bat` verifies `ADMINER_SHA` and stages `adminer.php` +
  `adminer-version.txt` in `release\<version>\`.
- `installer/open-local-server.iss` installs it to `{app}\data\runtimes\adminer\<version>\adminer.php`
  and cleans up legacy `{app}\adminer\` folders on upgrade.
- `.github/workflows/build.yml` packages it into the portable zip under `data\runtimes\adminer\<version>\adminer.php`.
- On launch, OLS seeds the bundled version into `runtimes/adminer/<version>/adminer.php`
  once per bundled version when no equal or newer version is already installed.
