# OpenLocalServer (OLS) — Comprehensive User Manual & Operations Guide

> **Version:** 2.17.0
> **Platform:** Windows 10 / Windows 11 (64-bit)  
> **License:** GPL-3.0-only  
> **CLI Binary:** `olsc`  
> **Desktop Binary:** `OLS.exe`  

---

## Table of Contents

1. [Overview & Core Architecture](#1-overview--core-architecture)
2. [First Run & Quick Start](#2-first-run--quick-start)
3. [Sites & Virtual Hosts Management](#3-sites--virtual-hosts-management)
4. [Domains, Networking & Remote Access](#4-domains-networking--remote-access)
5. [Web Servers (Nginx, Apache, Caddy)](#5-web-servers-nginx-apache-caddy)
6. [Quick Apps (1-Click Deployment)](#6-quick-apps-1-click-deployment)
7. [Commands & Developer Tools](#7-commands--developer-tools)
8. [Runtimes & Extensions (PHP, Node, Python)](#8-runtimes--extensions-php-node-python)
9. [Databases & Infrastructure Services](#9-databases--infrastructure-services)
10. [Public Tunnels & Webhook Inspection](#10-public-tunnels--webhook-inspection)
11. [Backups, Snapshots & Encrypted Site Bundles](#11-backups-snapshots--encrypted-site-bundles)
12. [Monitoring, Logs & Background Tasks](#12-monitoring-logs--background-tasks)
13. [Diagnostics, Health & Doctor Auto-Repair](#13-diagnostics-health--doctor-auto-repair)
14. [AI Assistant & Model Context Protocol (MCP)](#14-ai-assistant--model-context-protocol-mcp)
15. [Command Line Interface (CLI — `olsc`)](#15-command-line-interface-cli--olsc)
16. [Keyboard Shortcuts, Settings, Themes & Documentation](#16-keyboard-shortcuts-settings-themes--documentation)
17. [Version 2.17.0 Specific Notes & What's New](#17-version-2170-specific-notes--whats-new)

---

## 1. Overview & Core Architecture

OpenLocalServer (OLS) is a fast, privacy-first local web development environment built specifically for Windows. It provides a complete alternative to traditional AMP/LEMP stacks, container sprawl, and bloated local dev tooling.

### Key Architectural Pillars
- **Zero-Config `.test` Domains:** Automatic local DNS resolution for `.test` domains without manually editing the Windows `C:\Windows\System32\drivers\etc\hosts` file for every site.
- **Local Certificate Authority (CA):** Seamless HTTPS with trusted local certificates generated on-demand.
- **Multi-Server Flexibility:** Switch between **Nginx**, **Apache**, and **Caddy** with one click.
- **Process Supervision:** Lightweight, non-blocking process management for PHP-FPM pools, database engines, Mailpit, Redis, tunnels, and workers.
- **Privacy & Security:** Zero analytics, zero telemetry. Outbound network traffic occurs only for user-initiated package downloads, catalog updates, tunnels, or configured AI providers.

---

## 2. First Run & Quick Start

Follow these 4 simple steps to set up your environment:

1. **Install a PHP Runtime:**
   - Navigate to the **Runtimes** page from the sidebar.
   - Click **Install** on your desired PHP version (e.g., PHP 8.2 or 8.3).
   - OLS downloads official binaries, verifies the SHA-256 checksum, and sets up isolated configuration.

2. **Trust the Local Certificate Authority:**
   - Go to **Web server** → **Certificates** tab.
   - Click **Trust Certificate Authority**.
   - Windows will prompt for administrative permission once. After approval, all `.test` HTTPS sites will load in Chrome, Edge, and Firefox without security warnings.

3. **Create or Link Your First Site:**
   - Go to the **Sites** page.
   - Click **Add Site / Link Project**.
   - Enter your domain (e.g. `mysite.test`) and choose your project folder.
   - If the folder does not exist, OLS automatically creates the directory and generates an initial welcome `index.html` or `index.php`.

4. **Start the Web Server & Services:**
   - Pick your startup services in **Settings → Start with Windows**, then click **Start all** on the Dashboard (or start a single service from the Services list).
   - Visit `http://mysite.test` or `https://mysite.test` in your browser!

---

## 3. Sites & Virtual Hosts Management

The **Sites** page is your central command hub for managing websites and web applications.

### Adding & Configuring Sites
- **Site Types:**
  - **Static:** Serves HTML, CSS, client-side JS, images directly via Nginx, Apache, or Caddy.
  - **Plain PHP / Framework:** Directs requests to the appropriate PHP-FPM fastcgi pool.
  - **Reverse Proxy:** Forwards traffic to an internal port (e.g. Node.js on port 3000, Vite on 5173, Python FastAPI on 8000).
- **Automatic Folder & Welcome Page Creation (v2.3.0):**
  - If you enter a project folder path that does not yet exist on disk, OLS will automatically create the folder (`std::fs::create_dir_all`).
  - If no index file exists in the folder, OLS automatically generates a beautiful welcome page (`index.html` for static sites, or `index.php` with an interactive PHP Info inspector for PHP sites).
- **Document Root Customization:**
  - Supports modern framework conventions such as `/public` (Laravel, Symfony) or `/dist` (Vite, React, Vue).
- **Domain Aliases:**
  - Add multiple aliases for a single site (e.g. `admin.mysite.test`, `api.mysite.test`).
  - Safety confirmations prevent accidental deletion.
- **Site Logos & Offline Icons:**
  - Assign custom icons or choose from built-in Font Awesome SVGs with custom hex colors.
  - Upload custom images (automatically converted client-side to WebP and saved in the project root as `ols_site_icon.webp`).
- **Missing Folder Detection & "Folder not found" Tab (v2.5.0):**
  - Isolates projects with deleted folders or offline external drives into the dedicated **Folder not found** tab.
  - Keeps the **Enabled** and **Disabled** tabs strictly operational.
  - Provides a 1-click **Locate** action directly in the row to relocate moved folders.
- **Multi-Domain Project Grouping (v2.5.0):**
  - Consolidates multiple domains sharing the same project folder into a single unified row with primary domain focus.
  - Extra domains appear as interactive pill badges with real-time status dots; clicking any pill opens its configuration dialog.
  - Bulk actions and deletion apply cleanly across all domains in the project row.
- **Right-Click Context Menu (v2.5.0):**
  - Right-clicking any site row opens the cursor-positioned actions menu with smart viewport bounds clamping and smooth internal scrolling.

---

## 4. Domains, Networking & Remote Access

OLS provides enterprise-grade local and remote networking capabilities:

### Local DNS & Multi-Interface Web Binding (v2.3.0)
- **Local Resolution:** Resolves all `*.test` domains to `127.0.0.1` locally.
- **Multi-Interface Web Binding (`0.0.0.0`):**
  - In v2.3.0, Web servers bind to `0.0.0.0`, allowing mobile devices, tablets, and other computers on your local WiFi/LAN to access your dev sites via your LAN IP.
- **Host Header Routing Fix:**
  - Public and LAN host headers properly route to virtual hosts across all web servers without falling through to default 404 pages.

### Dynamic DNS (DDNS) & Site Broadcast Controls
- **Site Broadcast Controls:**
  - Directly from the Site Domains panel, toggle site broadcasting and copy public URLs with a single click.
- **Dynamic DNS (12+ DNS Providers):**
  - Synchronizes your custom domain with your live external IP address through Cloudflare, DuckDNS, No-IP, Porkbun, Dynu, Namecheap, FreeDNS, DigitalOcean, Hetzner, and other popular DNS providers.
  - Automatic collision resolution, TTL management, and router port forwarding guidance.

---

## 5. Web Servers (Nginx, Apache, Caddy)

OLS gives you full control over your web server layer:

- **Switching Servers:**
  - Open **Web server** in the sidebar.
  - Switch between **Nginx**, **Apache**, and **Caddy** at any time. Configurations are automatically regenerated and reloaded without port conflicts.
- **Configuration Editing & Syntax Testing:**
  - Edit web server configs directly in the built-in syntax-highlighted editor.
  - Click **Test Config** before applying to verify syntax validity and prevent server crashes.
- **Apache `.htaccess` Support:**
  - Apache sites fully respect local `.htaccess` files.
  - Includes a built-in `.htaccess` editor with AI-assisted review and diff previews.

---

## 6. Quick Apps (1-Click Deployment)

The **Quick Apps** page allows you to spin up production-ready web frameworks in seconds:

### Supported Recipes
- **PHP:** WordPress, Laravel, Symfony, Plain PHP.
- **Node.js / Frontend:** React (Vite), Vue (Vite), Next.js, Express API.
- **Python:** Django, FastAPI, Flask.
- **Custom App:** Reverse proxy or arbitrary scaffold recipes.

### How Quick Apps Work
1. Select a recipe from **Quick Apps**.
2. Specify the project name and domain (e.g. `myblog.test`).
3. OLS creates the site record, provisions databases, executes composer/npm scaffolding, and opens the site ready for development.

---

## 7. Commands & Developer Tools

The **Commands** page provides quick access to framework and project CLI actions:
- **Artisan (Laravel):** `migrate`, `db:seed`, `route:list`, `cache:clear`, `queue:work`.
- **Composer:** `install`, `update`, `dump-autoload`.
- **npm / yarn / pnpm / bun:** `install`, `run dev`, `run build`.
- **WP-CLI (WordPress):** Core update, plugin install, database export.
- **Interactive Terminal:** Open a built-in terminal or launch Windows Terminal / PowerShell with the project environment variables pre-loaded.

### Profiler
**Why is this page slow?** Open the project, choose the **Profiler** tab and switch on **Profile requests that ask for it** (Xdebug must be on for the site's PHP version: Runtimes → PHP). Press **Profile a request**: OLS opens your site with `?XDEBUG_TRIGGER=1`. For pages where that query string confuses the router, use the Xdebug helper browser extension or set a cookie `XDEBUG_TRIGGER=1`. Only requests that ask for profiling are slowed down. Press **Refresh** in the list and **Open** the new profile: you see the total time, the top functions (sort by self time, total time or calls; click one to open its file) and a call chart whose width is the share of the parent. The chart is approximate, because Xdebug records totals per function, not every path. Profiles are plain files in OLS's PHP folder; delete them when you are done.

### Dump viewer
**See `dump()` and `dd()` output inside OLS.** Turn on **Settings → General → PHP dump viewer** (OLS restarts the running PHP pools once). Then open a project, choose the **Dumps** tab and press **Start**. Dumps from web requests, and from commands you start in OLS (artisan tinker, queue workers, tests), appear in the tab instead of on the page. File and line references are links that open your editor at that line. `dd()` still stops the request. Workers that were already running need a restart to send their dumps here too. The tab shows the newest 500 lines; **Clear** only clears the view.
- The project needs `symfony/var-dumper` (Laravel and Symfony already have it). If it is missing the tab says so and gives the Composer command.
- If your own PHP overrides already set `auto_prepend_file`, OLS does not replace it and the dump viewer stays unavailable until you remove that line.
- OLS runs the project's own `var-dump-server` and only shows its text output. It never decodes PHP serialized data, and the output is shown as plain text.
- With the viewer stopped, `dump()` prints on the page as before.

---

## 8. Runtimes & Extensions (PHP, Node, Python)

OLS isolates development runtimes without polluting your Windows system `PATH`:

- **PHP Management:**
  - Supports multiple concurrent PHP versions (7.4, 8.0, 8.1, 8.2, 8.3, 8.4, and 8.5+).
  - **PHP 8.5+ Built-in OPcache & Windows ASLR Fix:** In PHP 8.5+, OPcache is built into the PHP core rather than an external `php_opcache.dll`. OLS automatically configures `opcache.file_cache` and `opcache.file_cache_fallback = 1` for Windows FastCGI workers, preventing Address Space Layout Randomization (ASLR) opcode handler collision crash-loops. OPcache can be toggled in the UI extension dialog (explicitly setting `opcache.enable = 0` and `opcache.enable_cli = 0` when disabled).
  - **User-Defined `php.ini` Directives (`overrides.ini` & `conf.d/`):** Custom PHP configuration directives now survive automatic `php.ini` regenerations across restarts. Users can add custom settings to `<data_dir>/services/php/<version>/overrides.ini` (which OLS automatically scaffolds with common directives like `upload_max_filesize`, `post_max_size`, `memory_limit`, `max_execution_time`) or drop modular `.ini` snippets into `<version>/conf.d/`. These are automatically appended to the generated `php.ini` whenever runtimes start or apply.
  - Enable/disable extensions with a single toggle: `curl`, `gd`, `intl`, `mbstring`, `mysqli`, `pdo_mysql`, `pdo_pgsql`, `pdo_sqlite`, `redis`, `sodium`, `zip`, `opcache`.
  - **Xdebug Integration:** One-click toggle with pre-configured port `9003` for VS Code, PhpStorm, and Sublime Text.
- **Node.js & Package Managers:**
  - Install LTS or Current Node.js runtimes.
  - Built-in support for npm, yarn, pnpm, and bun.
- **Python:**
  - Python venv virtual environments isolated per project with pip package management.
  - Run arbitrary Python scripts or start FastAPI, Flask, and Django apps with process supervision.

### PHP upgrade check
Open a PHP site's settings and pick a newer PHP version: OLS offers **Check this site with PHP 8.4 first?** Press **Check**. OLS runs the new PHP over your project without changing it: it asks Composer whether your packages allow that PHP, compares the extensions your project needs with the ones that PHP has, and compiles every PHP file with it (skipping `vendor`, caches and `storage`). The report lists **blockers** (the site would break), **warnings** (for example a deprecated feature or an extension you must turn on) and notes; click a file name to open it in your editor. Press **Switch to 8.4** (or **Switch anyway** after a confirmation); a toast offers **Switch back** to the old version. If the project already has `phpcompatibility/php-compatibility`, OLS uses it too, but never installs it. From the command line: `olsc php check-upgrade shop.test 8.4`.

---

## 9. Databases & Infrastructure Services

Manage all backend services from the **Databases** and **Services** pages:

- **Relational Databases:**
  - **MariaDB:** Default port `3306`, user `root`, no password by default.
  - **MySQL:** Default port `3307` (runs alongside MariaDB), user `root`, no password by default.
  - **PostgreSQL:** Default port `5432`, user `postgres`.
  - **SQLite:** Dedicated browser, visual manager, and file-based database support.
- **In-Memory Caches & NoSQL:**
  - **Redis:** Port `6379`.
  - **Memcached:** Port `11211`.
  - **MongoDB:** Port `27017`.
- **Mailpit (Email Testing):**
  - Catches all outgoing emails sent via PHP `mail()` or SMTP (`127.0.0.1:1025`).
  - View, inspect, and test emails via the Mailpit web UI at `http://127.0.0.1:8025`.
- **Database Explorers & Query Tools:**
  - Built-in on-demand Adminer web UI plus integration with HeidiSQL, pgAdmin, DBeaver, DB Browser for SQLite, Letos DB Browser, NoSQLBooster, Tiny RDM, and custom `.exe` database tools.
  - Direct database table listing and SQL query execution tools available in CLI (`olsc db tables`, `olsc db query`) and MCP (`ols_list_tables`, `ols_execute_sql`).
- **Dashboard Services Card Grouping (v2.5.0):**
  - Built-in and custom services are automatically organized into 5 canonical categories: **Web servers**, **Databases**, **Cache & queues**, **Mail**, and **Other**.
  - Collapsible section headers feature live running service counters, active green dots, rotating chevrons, and thin divider borders.
  - Collapsed state persists across restarts via backend settings (`dashboard.services.collapsed_groups`) and browser storage.
  - Direct, color-coded action buttons (start: emerald, stop: destructive, restart: amber, reload: sky, logs: violet) with layout-stable states.

### Migration guard
Before OLS runs a command that changes a database's structure (for example `php artisan migrate`, `python manage.py migrate`, `npx prisma migrate dev`), it saves a copy of the project's database. A toast says "Saved <database> before the laravel migration" with a **Rewind** button. Open the project's **Backups** tab → **Before migrations** to see every copy, **Rewind** one (OLS saves the current state first, so a rewind can be undone) or delete it. OLS keeps the newest 10 copies per database. If the copy cannot be made (the database is not running, for example) the command does not start and OLS tells you how to fix it. Databases bigger than the size limit are not copied. Turn it off or change the limit in **Settings → Databases**. Commands typed into the built-in terminal are not covered. From the command line: `olsc db guard list` and `olsc db guard rewind <id>`.

### Database per Git branch
**Switch branches without breaking your data.** Open the project, choose the **Git** tab and turn on **Give each branch its own database**. The branch you are on becomes the main one. When you switch to another branch, OLS makes a copy of the database for it (for example `shop__feature_login`), points `DB_DATABASE` in `.env` at it, and restarts the project's running workers. Switching back to the main branch uses the main database again. Migrations on one branch never touch another branch's data.
- It needs a normal Git repository (`.git` as a folder), a `.env` that Git does **not** track, `DB_DATABASE` set, and a running MariaDB, PostgreSQL or a SQLite file.
- Choose whether new branches are copied from the main database or from the one in use.
- If Laravel's config cache exists, OLS tells you to run `php artisan config:clear` and gives you a button. It never runs it by itself.
- When a branch is deleted in Git, its database stays and is marked **branch is gone**. **Delete** removes it after OLS saves a normal backup. OLS never deletes a database on its own.
- `olsc db branch status|on|off <project>` does the same from the command line.

### Pull a server database (with anonymizing)
**Work on a copy of staging or production, without the real people.** Open the project, choose **Backups**, and in **Pull from a server** press **Add**. Enter the SSH address (`user@host` or a name from your SSH config), the database type, name, user and password. The password goes into the Windows credential store, never into a file or a log. Press **Test** to check the login, then **Pull**.
- **Privacy:** a server database usually holds real people's data. Pull with **Anonymize** whenever you can. Without it OLS asks you to confirm that you understand you are copying personal data onto your computer and are responsible for protecting it. OLS deletes the downloaded file as soon as it is imported (and cleans up leftovers at startup).
- **Anonymizing rules:** `.openlocalserver/anonymize.yaml` lists tables and columns and what to put there: `email`, `name`, `phone`, `password`, `null`, `empty`, `keep` or `fixed:<text>`, or `truncate` for a whole table. **Create rules** reads your local database and drafts them for you to review. The file holds no secrets, so your team can commit it. If a table or column in the rules is missing, the pull stops and names it.
- **Safe by design:** the dump is imported into a temporary database and anonymized there. Your local database is only touched at the end: with **Replace**, OLS saves a normal backup first. With **Keep it and create a new one** nothing existing changes.
- **Limits:** SSH key login only (OLS cannot answer password prompts), a Linux or macOS server with `mysqldump`/`mariadb-dump` or `pg_dump`, MariaDB/MySQL or PostgreSQL. It is not available through the HTTP API or MCP.
- `olsc db remotes <project>` lists the profiles; `olsc db pull <project> <profile> --anonymize` pulls (add `--new` to keep your database; without `--anonymize` you must add `--yes-real-data`).

### Open a site on your phone
**Test a site on a real phone, no internet needed.** Open the site's settings, find **Open on my phone** (in the domains tab) and turn on **Share this site on my network**, or right-click the site on the Sites page → **Share this site on my network**. OLS gives the site its own port on your computer's network address, for example `https://192.168.1.5:8700/`, and shows it with a QR code. Scan the code with a phone on the same Wi-Fi. Nothing is looked up on the internet, so it also works on a Wi-Fi with no internet.
- **Install the certificate once:** press **Install certificate on phone…**. OLS opens a small temporary page on your local network (for at most 10 minutes or 50 requests) and shows its QR code. On Android download `ols-ca.crt` and install it as a CA certificate; on iPhone or iPad open the page in Safari, install the profile, then turn it on under Settings → General → About → Certificate Trust Settings. The dialog lists the steps to remove it again. Closing the dialog stops the page.
- **Security:** installing OLS's certificate makes the phone trust any site certificate OLS creates. Keep your computer safe, and remove the certificate when you are done testing. OLS never shares the certificate's private key; the page only serves the public certificate.
- **HTTPS or HTTP:** with **Use HTTPS** on (the default when the site has HTTPS), the site's certificate also covers your computer's address and the phone installs OLS's certificate once. Turn it off for plain HTTP: nothing to install, but the browser marks the page not secure and blocks things like the camera and location.
- **Sites on a `.local` domain:** OLS also announces the name (for example `shop.local`) on your Wi-Fi (mDNS), so iPhone, iPad, Mac, Windows and newer Android phones can open `https://shop.local/`. Both QR codes are shown: by name, and by address in case the phone does not find the name (older Android phones do not look up `.local`). Sites on other domains (`.test` and so on) can only be opened by address and port. If Windows asks, allow OpenLocalServer on private networks.
- **Only while it is served:** a site can be shared only when it is turned on and its web server is running; otherwise the button is greyed out and says why. Sharing always ends by itself when the web server stops, the site is turned off, or OLS quits or crashes; nothing stays shared after a restart.
- **On the Sites page:** a green phone button marks a shared site; click the grey phone button (or the right-click item) to share: OLS asks first, shares at once and shows the QR codes. Click the green phone button to stop sharing (OLS asks first). To change many sites, select them and use **Share** or **Stop sharing** in the bar above the table. The counter next to the page title shows how many sites are shared; click it to list them. The same controls are in the site's settings, Domains tab.
- **How the address works:** the port alone tells the web server which site you want, so each shared site gets its own port (8700 to 8999). If your computer's address changes, OLS updates the link by itself. Apps that redirect to their own address (WordPress Site URL, a Laravel `APP_URL` redirect) send the phone to the `.test` name, which it cannot open.
- **Firewall:** the phone needs to reach the site's port. OLS does not change the Windows firewall; if the network is set to Public, it warns you and tells you to set it to Private or allow the web server.

### Services sleep when unused
**Save memory and battery on a laptop.** On the **Services** page, open **Sleep when unused** next to MariaDB, PostgreSQL, Redis, MongoDB or Memcached, turn it on and choose how many minutes (5 to 240) the service may sit without any connection. After that time OLS stops it and shows a **Sleeping** badge. With **Start again when an app connects** on, OLS keeps a tiny listener on `127.0.0.1` at the service's port: the first connection starts the service and is passed on to it.
- It is off by default and only covers those five services. Web servers, Mailpit, custom services and Docker are never put to sleep.
- Once a minute, only while some service has it turned on, OLS looks at established connections (one `netstat` run). Nothing runs when the setting is off.
- **Known limit:** the first connection waits a few seconds while the service starts, and a second new connection in that same moment may fail once. Only apps that connect to `127.0.0.1` wake the service; apps that use the network address or `::1` do not.
- Starting or stopping a service yourself always wins: a service you stopped never wakes by itself.

### Bring your sites from Laragon, XAMPP or WampServer
Open the database import dialog (**Databases → Import**) and choose the **Sites** tab. OLS lists the sites it finds in Laragon (its site configs and the folders in `www`), XAMPP and WampServer. Tick the ones you want, change the name if you like, and press **Import**. Each site is added with trusted HTTPS; its files stay where they are and the old tool is not changed. Sites already in OLS and sites whose folder is missing are shown but cannot be picked. Stop the old Apache or nginx before starting OLS's web server, because both want ports 80 and 443.

---

## 10. Public Tunnels & Webhook Inspection

Share your local work with clients, remote teams, or external webhooks:

- **Tunnel Providers:**
  - **Cloudflare Tunnel:** Zero configuration required, generates secure HTTPS URL (`https://*.trycloudflare.com`).
  - **Ngrok:** Connect with your auth token.
  - **Localtunnel:** Free open-source alternative.
- **Traffic Inspector:**
  - Inspect inbound HTTP requests in real-time.
  - View headers, JSON payloads, and response status codes.
  - Replay requests or export them as **k6 load test scripts**.

---

## 11. Backups, Snapshots & Encrypted Site Bundles

Protect your work with built-in backup and export tools:

- **Snapshots:**
  - Create instant, point-in-time snapshots of site configuration, database dumps, and `.env` files before running updates.
- **Encrypted Site Bundles (`.olsbundle`):**
  - Export entire sites (code, settings, database dumps, `.env` files) into a portable package.
  - **Password Protection:** Sealed using **Argon2id** key derivation and **ChaCha20-Poly1305** authenticated encryption.
  - **Import & Clone:** Import bundles onto any computer with automatic conflict resolution and safety snapshots.

### Free up space
**Projects → Free up space** looks through your projects for folders that can be rebuilt: `node_modules`, `vendor`, build caches (`.next`, `.nuxt`, `.turbo` …), Rust `target` and virtual environments. Choose how long a project must be unused (30 to 180 days), press **Scan**, tick the folders you want to clear and press **Delete selected**. Folders are removed permanently (not moved to the Recycle Bin); the rebuild command (`npm install`, `composer install` …) is shown next to each one. Virtual environments are never ticked for you, because the site stops working until they are recreated. Projects with running processes cannot be cleared, and OLS never follows shortcuts or junctions out of a project. From the command line: `olsc project reclaim --days 90`, and add `--delete --yes` to delete.

---

## 12. Monitoring, Logs & Background Tasks

- **Real-Time Logs:**
  - Unified viewer for Web server access logs, error logs, PHP-FPM logs, service journals, and application logs.
- **Process Supervisor:**
  - Monitor CPU and memory usage of running workers, database engines, and web servers.
- **Background Tasks:**
  - Track long-running database dumps, large site exports, and catalog sync operations with real-time step progress.

---

## 13. Diagnostics, Health & Doctor Auto-Repair

When something is not working, OLS diagnoses and fixes it:

- **Doctor (`olsc doctor`):**
  - Inspects port bindings, firewall rules, hosts entries, SSL certificates, runtime health, and service states.
  - Reports issues using the clear format: **Problem**, **Cause**, and **Fix**.
- **Auto-Repair:**
  - One-click automated resolution for port conflicts, broken configs, and missing certificates.
- **Consolidated Missing Folder Alerts & Deduplication (v2.5.0):**
  - Consolidates all missing directories and offline drives into a single collapsible summary card on the Dashboard, eliminating duplicate warning rows.
  - 1-click **Manage in Sites** action opens the Sites table with the `Folder not found` filter pre-selected.
  - 1-click **Ignore all** / **Unignore all** batch toggle to silence or restore alerts in bulk.
  - Expandable details list displays individual paths, offline drive status tags, and per-item ignore controls.
- **Intelligent Disconnected Drive Detection (v2.5.0):**
  - Inspects drive root prefixes (`C:\`, `D:\`, UNC shares) to distinguish missing project folders from unplugged storage drives.
  - Reports *"The drive for <name> is disconnected"* with instructions to reconnect the drive rather than claiming the project was deleted.
- **Support Bundle Generation:**
  - Exports a safe, redacted ZIP bundle containing sanitized diagnostics for bug reporting.

### Security checks
**Know when something you run is out of date or vulnerable.** Two checks, both in plain words:
- **End of life (offline):** Diagnostics warns when an installed PHP, Node.js, Python, MariaDB, PostgreSQL, MongoDB, Redis or Nginx version no longer gets security fixes (and shows an info note while it only gets security fixes). The dates are built into OLS from endoflife.date and are refreshed with each release; nothing is looked up while you work. The Runtimes page shows an **Ended** or **Security fixes only** badge next to each installed version, and `olsc runtime eol` prints the same list.
- **Package vulnerabilities (on demand):** open a project, choose the **Security** tab and press **Check now**. OLS asks Composer (`composer audit`), npm (`npm audit`) and pnpm (`pnpm audit`) what they know about the packages in your lock files, using the project's own PHP and Node, and lists each finding with its severity, a link and a fix. If `pip-audit` is already installed in the project's virtual environment it is used for Python; OLS never installs it. Yarn projects are not checked yet. The Dashboard has a small **Security** card with totals and **Check all projects**. `olsc project audit <project>` or `--all` does the same from the command line. Checks need the internet and never run by themselves.

---

## 14. AI Assistant & Model Context Protocol (MCP)

OLS provides private, opt-in AI tools and native Model Context Protocol (MCP) support:

### Supported AI Providers
- **Local (100% Free & Private):**
  - **LM Studio:** `http://localhost:1234/v1`
  - **Ollama:** `http://localhost:11434/v1`
- **Cloud (Bring Your Own Key):**
  - **OpenRouter:** `https://openrouter.ai/api/v1`
  - **Hugging Face:** `https://router.huggingface.co/v1`
  - **Custom API:** Any OpenAI-compatible endpoint.

### Core Capabilities
- **Ask AI (Sidebar):** Ask any question about using OLS, configuring sites, troubleshooting, and best practices.
- **Explain & Fix:** Explains error messages and proposes safe, executable action plans.
- **Config & .htaccess Review:** Drafts and verifies web server rules and environment manifests.
- **Ask the Logs:** Analyzes recent log lines to pinpoint 500 errors or failed queries.
- **Commit Messages:** Drafts concise Git commit messages from staged changes.

### Model Context Protocol (MCP) Server (`ols-mcp`)
- Connect AI host applications (Claude Desktop, Cursor, VS Code, Goose) directly to OLS via stdio JSON-RPC 2.0.
- Exposes tools to inspect and mutate domains, restart web servers, apply SSL certificates, manage PHP/Node/Python runtimes, list database tables, execute SQL queries, and inspect logs.
- Supports bearer token authentication stored securely in the Windows Credential Manager.

---

## 15. Command Line Interface (CLI — `olsc`)

OLS includes the companion CLI tool `olsc` for terminal lovers:

```bash
# Check status of web server and services
olsc status

# Start / Stop / Restart
olsc start
olsc stop
olsc restart

# Run diagnostic health check
olsc doctor

# Auto-repair issues
olsc repair

# Setup environment from .openlocalserver/environment.yaml
olsc setup

# Ask the AI assistant about the app or an error
olsc ai ask "How do I add a custom domain and SSL?"

# Print or view the full user manual
olsc guide
```

---

## 16. Keyboard Shortcuts, Settings, Themes & Documentation

### Shortcuts
- **Ctrl + K / Ctrl + Shift + P:** Open Command Palette & Search.
- **F5:** Refresh current page while preserving active tabs and sub-panels.
- **Esc:** Close active dialog or modal.

### Privacy & System Security
- **No telemetry, no tracking, no analytics.**
- Secrets are stored in the secure Windows Credential Manager / OS keyring.
- Secrets (`.env` passwords, API keys) are automatically redacted before sending any prompt to AI providers.
- **Direct Win32 Administrator Elevation & PATH Independence (v2.5.0):**
  - Administrative operations (such as installing the background helper or modifying the hosts file) elevate directly via Win32 `ShellExecuteExW` with the `runas` verb, avoiding PowerShell and removing any dependency on system `PATH`.
  - System binaries (`powershell.exe`, `cmd.exe`) are resolved directly from `%SystemRoot%\System32` via `GetSystemDirectoryW`, preventing launcher environment corruption.

### Appearance & Theme Customization (v2.5.0)
- **Settings → Appearance:** Choose between System, Light, and Dark modes.
- **Curated Theme Presets:** 4 built-in presets: Default, High Contrast, Midnight Slate, and Warm Amber.
- **Contrast-Safe Color Engine:** Automatically computes WCAG 2.1 contrast ratios and readable foreground text colors.
- **Custom Accent Colors:** Pick curated swatches or enter any custom hex/CSS color with live contrast warning badges.
- **Icon Style:** Toggle between monochrome subtle icons or vibrant multi-color SVG gradient icons.
- **Background Styles:** Toggle solid colors or ambient gradients with a 360° direction angle slider and live preview strip.

### In-App Documentation & Modernized Release Notes Viewer (v2.5.0)
- **Settings → General → Documentation & Guides:** Toggle between the full in-app **User Manual** and **Release Notes**.
- **Real-Time Text Search:** Filter topics and sections instantly with query highlighting and clear buttons.
- **1-Click Copy Markdown:** Export raw Markdown to your clipboard with visual confirmation.
- **Redesigned Release Notes UI:** Inspired by Linear, Raycast, and GitHub Desktop, featuring dedicated release headers, version metadata badges, categorized feature cards with contextual Lucide icons, expandable technical details, and distraction-free typography.

### Faster installs on Windows (Settings → General)
Windows Defender scans every file that `npm install` and `composer install` write, which makes them slower. **Settings → General** lists the folders OLS manages (your project root folders, the sites folder and OLS's data folder) and lets you exclude them from Defender's real-time scan, one at a time, and remove the exclusion again. **Warning:** Defender does not scan excluded folders in real time, so malware downloaded into one (for example a malicious npm package) is not caught there. Only exclude folders with code you trust. OLS never excludes anything without asking, only adds folders from that list, and only removes exclusions it added. Windows asks for administrator permission once if the OLS helper service is not installed. The card also tells you whether a drive is ReFS (a **Dev Drive**, which Windows scans in a lighter way); OLS never creates or formats drives.

**Another antivirus?** When Windows reports another antivirus and Defender's real-time scan is off, the card lists the same folders with **Copy** buttons. Open your antivirus app and add them to its exclusions (sometimes called Exceptions or Allow list); OLS cannot change another antivirus. The same warning applies.

### Sharing One Install Across Multiple Windows Accounts
On a normal single-user install (`%APPDATA%`), Windows already limits the data folder to your account. If several developers share one portable install (for example, `E:\Programs\OpenLocalServer\data`), **limit the `data` folder to trusted Windows accounts** because it holds databases, configs, and HTTPS keys.

**Option 1 — File Explorer:**
1. Stop OLS and close Apache, Nginx, and Caddy.
2. Right-click the `data` folder → **Properties** → **Security** → **Advanced**.
3. Click **Disable inheritance** → **Convert inherited permissions into explicit permissions on this object**.
4. Remove broad groups you do not want (such as **Users** or **Everyone**).
5. Keep **SYSTEM** and **Administrators** with **Full control**.
6. Click **Add** → **Select a principal** → add each trusted developer account (or a local group such as `OLS-Developers` on Windows Pro/Enterprise) with **Modify** permission.
7. Check **Replace all child object permission entries with inheritable permission entries from this object**.
8. Click **Apply** → **Yes** → **OK**.

**Option 2 — Command Prompt (Administrator):**
Stop OLS first, adjust the path, and replace `Alice` and `Bob` with the real Windows usernames:
```text
icacls "E:\Programs\OpenLocalServer\data" /inheritance:r /grant:r "SYSTEM:(OI)(CI)F" "Administrators:(OI)(CI)F" "Alice:(OI)(CI)M" "Bob:(OI)(CI)M"
```
To reset older certificate or key permissions left by earlier versions:
```text
icacls "E:\Programs\OpenLocalServer\data\certificates\*" /reset /T
```
> **Warning:** Never remove **SYSTEM** or **Administrators**, or you may lock yourself out of the folder and break admin tools or backups. If a single older file still fails with access denied, run `takeown /a /f "<file>"` and `icacls "<file>" /reset` once as Administrator.

---

## 17. Version 2.17.0 Specific Notes & What's New

### What's New in v2.17.0
- **Added:** One-click MCP setup in **Settings → MCP** to preview and configure Claude Desktop, Cursor, VS Code, Windsurf, and Claude Code automatically.
- **Added:** On-demand `cloudflared` downloading in **Tunnels → Providers** so public sharing works without a separate tunnel install.
- **Added:** **Bedrock (WordPress)** and **CodeIgniter 4** starter recipes in **Quick Apps**.
- **Added:** Built-in **Adminer** (`6.3.4`) web database UI in the installer and portable build (ready offline on first launch and updatable anytime from **Runtimes**) for MariaDB, MySQL, PostgreSQL, SQLite, Redis, and MongoDB, with built-in plugin and driver management preserved across updates.
- **Added:** **MySQL 8.4 LTS** runtime, supervised service (default port `3307`), and database management tab alongside MariaDB.
- **Added:** One-click **Laravel Reverb** setup in a project's **Workers** tab to wire `.env`, proxy WebSockets, and run the Reverb server.
- **Added:** Opt-in **Live reload** toggle in **Site Settings** to watch project files and reload browser tabs or hot-swap CSS automatically.
- **Added:** Custom database/service port editing with live availability checks and one-click free port suggestions.
- **Added:** Saved database credentials in Windows Credential Manager (masked with reveal and copy buttons) and automatic local sign-in for **Adminer**.
- **Added:** Drag-and-drop tab ordering, show/hide controls, and a **Sidebar** / **Top tabs** switch inside **Manage database tabs** in **Databases**.
- **Added:** In-place **Install plugin** / **Enable plugin** actions when **Adminer** needs the Redis or MongoDB driver plugin.
- **Added:** **Add runtime** header button and modal in **Runtimes** with live picker and scanning feedback, plus per-app hidden update notices.
- **Added:** **Adminer & OLS Theme** — built-in **OLS theme** enabled by default (toggle back to classic anytime in **Customize Adminer**), **Adminer** listed in **Dashboard**, **Services**, and **Settings → Startup** with **Start with OLS**, a grouped **Adminer ↗** titlebar shortcut, configurable port (default `18080`), safe limits on **Rows/page** (`10000`) and **Port** (`65535`), renamed **Customize** button, major-version compatibility check, hidden sidebar PHP warnings, and safer URLs that keep SQL queries and passwords out of browser history.
- **Changed:** Restricted the background helper service to your Windows account and administrators (one-time upgrade prompt on existing installs).
- **Changed:** MCP now requires an authentication token by default; click **Configure clients** in **Settings → MCP** if an existing AI client prompts for setup.
- **Fixed:** Opening files and code editors now launches apps directly instead of going through Command Prompt.
- **Added:** How the **OLS theme** differs from Adminer's default theme — live-synced frosted glass colors with a subtle **OLS theme** caption, a centered login card with a dedicated **Port** field, grouped icon tabs (**View data**, **Query**, **Show structure**, **Alter table**, **New item**), a scrollable filterable sidebar opening **View data** directly, viewport-fitted tables with pinned headers and drag-resizable columns, instant per-column search, a single-row query bar, **Double-click** inline editing with an **Unsaved changes** comparison dialog (JSON formatted), an in-place row **Edit** modal and inline SQL bar, a centered icon footer with disabled buttons when nothing is selected, evenly spaced dropdown arrows, and **21-language** RTL-ready localization (including Arabic, Persian, and Hebrew).
- **Changed:** Redesigned **Databases** with a vertical sidebar default, instant **Filter databases…** search, unified engine cards, copyable connection strings, clearer `Port <number>` edit buttons, and a streamlined **External tools** manager.
- **Changed:** Updated **Dashboard → Services** to show uniform 2-column tiles in stacked window widths and grouped titlebar quick-launch buttons into one pill.
- **Changed:** Updated database tool menus to show app icons, hide unavailable tools, match the button width, and improve dark-mode icon contrast.
- **Changed:** Collapsed **Connect AI clients (1-click setup)** in **Settings → MCP** into one compact row with a status badge and **Configure clients** modal.
- **Changed:** Added service icons next to every entry in **Settings → Startup**, improved **Customize Adminer** so only the plugin list scrolls while headers, filters, and search stay fixed, and wrapped long plugin integrity error messages inside dialogs.
- **Changed:** Moved saved database credentials into a read-only **Credentials** dialog with per-field inline editing and replaced the legacy SQL header selector with the unified split launcher.
- **Changed:** Aligned **Runtimes** bell and manage icons across rows, automatically collapsing action buttons to compact icons in narrow windows.
- **Changed:** Increased minimum window dimensions and enabled mouse-wheel stepping on focused number inputs.
- **Changed:** Updated the User Manual and welcome page to list on-demand Adminer alongside desktop database explorers.
- **Fixed:** Fixed **Free port** leaving web servers running by closing parent processes together with their workers.
- **Fixed:** Fixed resolved port-conflict, service, and auto-fix notifications staying visible after the issue is fixed.
- **Fixed:** Fixed **View logs** links on database cards and stopped the **Manage database tabs** dialog from flickering when switching layouts.
- **Fixed:** Fixed the port-change dialog re-checking on background refreshes and kept **Reset to default** inside the dialog until you click **Save**.

### What's New in v2.16.0
- **Added:** Administrators can now trust or untrust the local CA for **all Windows accounts** on the PC (standard users keep per-account **Trust CA**).
- **Added:** **Site Settings** now shows **Created by** with the OS user account that created the site (older sites fall back to their Windows folder or key owner).
- **Added:** Added a **port-conflict dialog** across Services, Diagnostics, Dashboard, and Web server settings that previews paired ports, offers **Free port** (always requires Windows administrator approval) or **Use next available port** in the background with a 20-second timeout, and includes a shortcut toggle to always switch automatically.
- **Added:** Temporary service ports are shown compactly (for example, `80 → 81 (temp)`) on both **Services** and **Dashboard**, site links automatically include active temporary ports, and the auto-switch toggle lives in **Settings → General**.
- **Added:** Ports held by another Windows account (whether OLS or another app) cannot be closed from OLS, even by administrators — OLS shows the app and account name if available and offers only **Use next available port**.
- **Fixed:** Leftover OLS processes from a crashed exit under your own Windows account are closed automatically without a prompt.
- **Fixed:** Fixed Apache, Nginx, and Caddy failing to start with an access denied error when another Windows account created an HTTPS site on a shared install.
- **Fixed:** New local CA files and site private keys now inherit the certificates folder's permissions instead of being locked to one user.
- **Fixed:** Older certificates and site keys locked by a previous version are automatically unlocked on startup for the user who owns them (or an administrator).
- **Fixed:** OLS now checks local CA trust by its exact certificate fingerprint instead of name alone, and reissues site certificates automatically when the local CA changes.
- **Fixed:** Fixed false helper elevation prompts when two Windows accounts talk to the helper service at the same time.
- **Fixed:** Fixed web port-conflict handling so stopped servers hide port errors, shared HTTP/HTTPS conflicts appear once, site configs switch to and from temporary ports cleanly, and stale failed toasts clear automatically on success.
- **Fixed:** Fixed **Fix** for missing `.local` hosts entries so it writes entries directly even when web ports are in conflict, and fixed **Settings** section scrolling so card tops are no longer clipped.
- **Security Note:** If several Windows accounts share one portable install, limit the shared `data` folder permissions to trusted accounts only (see Section 16, **Sharing One Install Across Multiple Windows Accounts**, for step-by-step instructions).

### What's New in v2.15.0
- **Added:** **Version Manager** now shows which PHP version Composer is using.
- **Added:** Safe patch updates let you keep the old patch, stop listed services and replace it, or cancel — never stopping sites silently.
- **Added:** Kept old patches show **Pending removal** and are deleted automatically once stopped.
- **Added:** **Remove from PATH…** / **Add to PATH** controls in both **Settings → Resources** and **Version Manager**.
- **Fixed:** Fixed PHP extensions breaking after updating PHP to a new patch version.
- **Fixed:** Old PHP config files are now cleaned up automatically when a version is removed (custom overrides are kept).
- **Fixed:** Composer now always uses the active default PHP config, even if an old `PHPRC` variable exists.
- **Fixed:** Version Manager checks for updates when opening a runtime, labels older patches clearly, fixes overflow in the system priority dialog, and shows clearer progress during admin PATH changes.

### What's New in v2.14.0
- **Added:** Standalone **OLS Version Manager** (`ols-vm.exe`) with its own circular icon, custom titlebar, live theme sync, Start Menu shortcut, tray item (**Open Version Manager**), and quick-open button on **Runtimes**.
- **Added:** Junction-based per-user Windows PATH management (**Set as default**), **Repair PATH**, opt-in UAC **Take priority…**, and automatic cleanup (`--pathmgr-revert`) on uninstall.
- **Added:** Automatic **Composer** on PATH (latest for PHP `>= 7.2.5`, **2.2 LTS** for PHP `< 7.2.5`) and one-click **Install pip** for embeddable Python.
- **Added:** Custom command-name **aliases** (e.g. `php83`, `node18`) with automatic `npm`/`npx` companion shims for Node aliases.
- **Added:** **In-place patch updates** across both Version Manager (core + 12 OLS tools) and the main app **Runtimes** page, with **Update all**, optional **Auto-update**, and migration of PHP extensions/`php.ini`, Python packages, and Node global packages.
- **Added:** **Runtimes & Plugins** page supporting built-in runtimes, 12 OLS CLI/server tools, official/custom YAML plugins, local folder runtimes, and copyable command usage guides.
- **Added:** **App cache cleaner** in both **Settings → Resources** and Version Manager Settings (clean button guarded when empty).
- **Added:** CLI (`olsc version`, `olsc run`) and MCP (`runtime_*`) tools controlled by `pathmgr.mcp_write.enabled`.
- **Added:** Version Manager **Close to tray** setting, button placement option, clear-default confirmation dialog, smooth plugin reorder and modal/window animations, inner-scrollable version lists, and instant snapshot caching with async commands.
- **Fixed:** Installer no longer deletes `ols-vm.exe` after setup, and stops `ols-mcp.exe` and `ols-vm.exe` cleanly before upgrades.
- **Fixed:** Resolved a production bundle chunk cycle (`Cannot access 'F' before initialization`) on window startup.
- **Fixed:** PHP alias shims and `olsc <tool>@<version>` clear `PHPRC` so side-by-side PHP versions load only their own extensions, with race-free alias shim writes.
- **Fixed:** Version Manager now shares the main app's Aurora/gradient background, active sidebar highlight, transparent headers, sidebar app icon, and animated solid confirmation dialogs.
- **Fixed:** Added missing `olsc version clear|remove|migrate|cache` commands and `runtime_patch_migrate` / `app_cache_scan` / `app_cache_clean` MCP tools.
- **Fixed:** Runtime download progress toast no longer stays stuck at `0%`.
- **Fixed:** Tools without online release feeds (`git`, `sqlite`, `k6`, `caddy`) show an inline note instead of an internet error, and patch replacement warnings show the exact reason.

### What's New in v2.13.0
- **Added:** Search box on the Runtimes page.
- **Added:** Removing a running runtime version asks to stop it, then removes it.
- **Changed:** Command options open in a dialog, so the output stays in view.
- **Fixed:** A missing Laravel `APP_KEY` is now repaired, even before `composer install`.
- **Fixed:** Repair finishes follow-up fixes in the same run, and only says "Fixed" when the problem is gone.
- **Fixed:** **Diagnose** retries fixes that failed earlier.
- **Fixed:** Run buttons show progress and stay disabled until the command finishes.
- **Fixed:** Opening a site's `.htaccess` tab no longer leaves a see-through window.
- **Fixed:** If a screen crashes, OLS now shows the error with **Try again** and **Reload app**.
- **Fixed:** Laravel and Symfony sites are served from `public`; existing ones are corrected at startup.
- **Fixed:** Setting `OLS_HOME` to the OLS folder keeps data in its `data` folder.
- **Fixed:** Mailpit 1.34 starts again, and older Mailpit versions keep working.
- **Fixed:** A service that fails to start now shows the real reason.
- **Changed:** A service that fails to start with the app is tried up to three times before OLS reports it.

### What's New in v2.12.1
- **Fixed:** proxy sites no longer offer **Safe delete**. A proxy only forwards requests and manages no files, so its menu now has Hide and Remove from list. Open in your editor and Open folder still work when a folder is linked.
- **Fixed:** Proxy sites no longer get a made-up default folder. The folder field is now "Project folder (optional)" for proxies and can stay empty. A proxy's Start command also starts empty instead of "npm run dev", which fixes Discard not clearing the Unsaved changes bar on a proxy site. A new proxy now starts with no folder at all unless you add one.

### What's New in v2.12.0
- **Migration guard:** OLS saves a project's database before running a migration. **Rewind** puts it back.
- **Free up space:** Projects → Free up space deletes old `node_modules`, `vendor` and build caches you pick.
- **PHP upgrade check:** checks a site's packages and files against a newer PHP before you switch.
- **Import from Laragon, XAMPP or WampServer:** their sites appear in the import dialog.
- **Faster installs on Windows:** exclude project folders from Defender, or see what to exclude in another antivirus (Settings → Resources).
- **Clear a site's logs** from its Logs view.
- **Profiler:** see where a request spent its time, using Xdebug.
- **Dump viewer:** `dump()` / `dd()` output from Laravel and Symfony shows inside OLS.
- **Database per Git branch:** each branch gets its own database copy.
- **Pull a server database** over SSH, with personal data replaced by fake values.
- **Security checks:** warnings for unsupported PHP, Node, Python and database versions, and a Security tab that checks project packages for known vulnerabilities.
- **Open a site on your phone:** scan a QR code on the same Wi-Fi (HTTPS or HTTP).
- **Tunnel QR codes:** each public tunnel address has a QR button on the Tunnels page. Scan it to open the tunnel on your phone.
- **Services sleep when unused:** MariaDB, PostgreSQL, Redis, MongoDB and Memcached can stop when idle and wake on connection. Off by default.
- **Easier Settings:** the sidebar is grouped, related pages share tabs, and there is a search box and an "On this page" bar. Databases and the dump viewer are under Developer tools.
- **More editors found**, with a Refresh button in Settings → Editors.
- **Hide a security warning** with its eye button; **View details** shows every problem and can export a report.
- **Start all** starts the services you picked in Settings → Start with Windows. If you picked none, it no longer starts every installed service; the info button next to it explains why.
- **Fixed:** ticking a startup service no longer shows a false "failed to start" error.
- **Fixed:** the Unsaved changes bar no longer leaves an empty dark band at the bottom of the page.

### What's New in v2.11.0
- **Dockerize a project:** **Docker → Compose → From a project…**, or right-click a project or site → **Dockerize…**. OLS looks at the project (PHP, Node, Python, Go, Rust, Ruby, Java, .NET or a static site), shows what it found, then shows the Dockerfile, compose file and .dockerignore before it writes anything. The project is copied into the image, so it is fast on Windows. Choose **Development** (edits are synced into the container with **Create and watch**) or **Production** (a small multi-stage image that runs as a non-root user). Tick the services your project needs (MariaDB, PostgreSQL, MongoDB, Redis, RabbitMQ, Meilisearch, Mailpit, Adminer): OLS adds them as version-pinned images, generates their passwords and keeps them in the Windows credential store, and passes your app the connection settings. For PHP it adds the extensions the project asks for. Existing files are never overwritten. OLS generated these files from what it could detect in your project. They are a starting point, not a guaranteed working setup. Review them, then build and test before you rely on them. Hide the right-click entry in Settings → Sidebar; it is also hidden when the Docker page is hidden from the sidebar.
- **Site bundles keep Docker details:** an exported site keeps its Docker link, and its compose file when you include Project files. Passwords are never included: after importing, open Docker → Compose → Passwords, or recreate the stack. OLS does not start anything on import.
- **Warnings for Docker sites:** the Dashboard and Repair tell you when a site's container is stopped (press **Start**), missing, or when Docker is not running. OLS only asks Docker when a site is linked to a container, and never starts a container on its own.
- **Command line for Docker:** `olsc docker ps`, `olsc docker start|stop|restart <container>`, `olsc docker logs <container>`, `olsc docker images`, `olsc docker volumes`, `olsc docker df`, `olsc docker pull <image>`, `olsc docker compose up|down|watch|… <file>`, `olsc docker compose check <file>`, `olsc docker dockerize <project>` and `olsc docker prune --dry-run`. `dockerize` only shows the plan (what OLS found, the services, the checklist); add `--create` to write the files, `--mode prod` for a production image, `--services mariadb,redis` to choose services, `--show-files` to print them and `--replace-compose` (with `--create`) to replace an existing compose file, which is backed up first. Existing files are never overwritten otherwise. Removing containers, images and volumes stays in the app.
- **Live Docker page:** the container list refreshes by itself when a container starts, stops or is recreated, and linked sites follow to the new port. OLS only listens while the Docker page is open.

### What's New in v2.10.0
- **Docker page:** under **Sites**. Search and group containers by Compose project, start, stop, restart or pause them, open ports, read logs, open a shell, and edit settings and environment variables. Docker is optional; OLS never installs it, and nothing runs until you open the page.
- **Images and Volumes:** sizes, pull, run and remove. **Reclaim space** shows what a cleanup removes first.
- **Compose:** the **Compose** tab lists stacks (Up, Stop, Down, Pull, Build). **Edit file** opens the editor with **Check**; **New compose file** picks services, free ports and keeps passwords in the Windows credential store. **New preset** saves your own service.
- **Connect to OLS and Create site:** containers reach your OLS sites and services by name, and any container can get a local HTTPS site.
- **AI assistant (MCP):** new tools for Docker.
- **Shorter sidebar:** Settings → **Sidebar** hides pages you don't use. Core pages always stay.
- **Select several projects:** tick projects on **Projects**, then **Create sites**, **Hide** or **Remove from list** for all of them.
- **Group and sort by root folder:** on **Projects** and **Sites**, group rows under their parent folder or sort by it. Your choice is remembered.
- **Faster lists:** Sites and Projects load faster and show a spinner while loading. Remove from list is instant and works when the folder is gone.
- **Import databases report:** when an import finishes, OLS shows a message, clears your selection, and adds step 4 **Import report**: every database as imported, skipped or failed, with the reason. Use **Copy** or **Save report…** to keep it. Passwords are never included.
- **Dismiss all notifications:** when two or more notifications are showing, a **Dismiss all** button under them clears them in one click. Notifications for tasks that are still running stay.

- **Security:** DDNS credentials are kept in the Windows credential store (moved on the first start; not included in snapshots or site bundles). PECL extensions install only when OLS knows their SHA-256. The compose editor saves only stacks OLS knows, and the AI assistant (MCP) can't read stored passwords.
- **Fixes:** Compose **Check** port conflicts, Docker sites switching every container, tunnels starting once, text like `<name>` showing in the notes, and no browser menu on right-click.
### Coming next
- **Command line for Docker:** manage containers, images, volumes and Compose stacks with `olsc docker`.
- **Warnings for Docker sites:** Diagnostics tells you when a site's container is stopped or missing.
- **Site bundles keep Docker details:** exports keep a site's Docker link and compose file, but never its passwords.
- **Dockerize a project:** generate a Dockerfile, compose file and .dockerignore for a project in one click, with real service images, watch mode and a production mode.

### Previous Version Notes (v2.9.0)
- **Import databases from several places at once:** your installed OLS MariaDB versions, other MySQL/MariaDB installs, or any data folder, in the order you choose.
- **Duplicate databases:** choose skip, replace (backed up first), or import under a new name. Interrupted imports are recovered on the next start.
- **Explorer menu:** right-click a folder → Show more options → Open Local Server to add, set up, or ignore a project. Turn it on in Settings.
- **Hide only a site:** an `.ols_ignore_site` file hides a project's site but keeps the project. Use **Unignore site** on Projects to bring it back.
- **More icons:** over 400 icons for sites and projects, in clear categories.
- **Easier to use:** a simpler Import databases window, per-mode backgrounds, Editor settings in their own section, and pages that no longer jump while loading.
- **Faster auto-fix:** safe problems are fixed right away when something changes, and Diagnose on the Repair page fixes what it safely can.
- **Fixes:** project commands use the right PHP version, a site's Repair page shows only its own problems, faster saving, Add Site picks the right folder, correct tray service count, and a more reliable Explorer menu.

### Previous Version Notes (v2.8.0)
- Improved project and site selection and Quick App search; added WordPress core repair, safer database maintenance, retained task history, and staged site health checks.

### Previous Version Notes (v2.6.0)
1. **Installed Software UI Overhaul:**
   - **Accurate Status Display**: Separated installation status from update availability. Accurately communicates "Up to date" (green indicator), "Update available" (sky indicator with non-link neutral text), and "Not installed".
   - **Multi-Version Tracking**: Shows total installed counts (e.g. "2 installed") without mistaking older uninstalled versions for pending updates. Displays the "Default" badge only where relevant.
   - **Standardized Action Column**: Every single row features a uniform right-aligned "Manage" button (`h-8`, `min-w-[90px]`, `text-xs`). When an update exists, the "Update to <version>" button renders directly to its left with identical margins.
   - **WCAG AA Contrast & Typography**: Secondary metadata ("X versions available", "Latest: X", "X installed") is elevated to 12px with 5.8:1 (light) and 9.2:1 (dark) contrast ratios.
   - **Consistent Cells & Compact Layout**: Uniform 4-column layout with em-dash ("—") fallbacks for unversioned tools. Compact fixed column widths reduce eye-travel on wide monitors, paired with subtle row hover highlights and consistent 56px row height.
   - **Filter Toolbar & "Update all" Action**: Added "All", "Updates available", and "Installed" filter tabs above the table, and a bulk "Update all" action with pre-flight major version confirmation.

2. **Semver Major Upgrade Protection:**
   - **Major Boundary Detection**: Upgrades crossing a major semver boundary (e.g. MongoDB 8.x to 9.0) display a "Major" warning badge and amber warning-styled button.
   - **Confirmation Dialog**: Clicking a major upgrade opens a confirmation modal detailing potential breaking changes, configuration deprecations, and data compatibility before downloading. Minor and patch updates remain one-click.

3. **Prerelease Filtering & Channel Selector:**
   - **Stable Default Updates**: Alpha, beta, rc, preview, canary, and dev builds are excluded from default update recommendations.
   - **Node.js LTS Targeting**: Node.js update recommendations strictly target the newest even-numbered LTS line (e.g. 22.x, 20.x).
   - **"Show pre-release versions" Toggle**: Added a channel toggle in the Manage dialog with distinct "Pre-release" badges and secondary button styling, never primary.

4. **Dynamic Upstream SHA-256 Sidecar Resolution:**
   - **Automatic Sidecar Verification**: Resolves vendor in-place archive rebuilds across all runtimes (Apache Lounge, GitHub assets, official mirrors). If an archive fails static catalog verification, OLS automatically queries the upstream provider's live sidecar or API feed. If verified, the checksum updates in-memory and extraction succeeds safely without compromising security.

5. **Scoped Process Supervisor Deletion Guards:**
   - **Process-Level Version Scoping**: Removing an idle or unselected runtime version (e.g. Mailpit 1.32.0 or PHP 8.3) is now permitted even when another version (e.g. Mailpit 1.31.3 or PHP 8.4) is actively running. Only active processes executing from that specific version directory block deletion.

6. **Registered Dynamic Runtime Binaries:**
   - Added executable mappings for Mailpit (`mailpit.exe`), Caddy (`caddy.exe`), SQLite (`sqlite3.exe`), Git (`cmd/git.exe`), and k6 (`k6.exe`), ensuring dynamic online installs are detected on disk.

7. **Port Checker Accuracy:**
   - Filtered PID 0 and TIME_WAIT sockets from netstat output, preventing in-use ports from falsely displaying as "System Idle Process". Added PowerShell `Get-NetTCPConnection` fallback for bound sockets and standard port hints (3306, 5432, 6379, 80, 443).

8. **Instant Persistent UI Caching:**
   - Synchronous 0ms page rendering backed by persistent storage across app restarts; instant optimistic updates for sites, databases, and runtimes without manual page refresh.

9. **Unified Notifications & State Banners:**
   - Centralized toasts with semantic tokens, smart pause/resume on blur/hover, deduplication, auto-resolving condition alerts (`Resolved` history state and automatic toast dismissal when a service recovers), startup grace period, live progress for background tasks and runtimes, and a persistent notification history dropdown.
   - Serialized per-service start/stop operations with port readiness verification and intent tracking so manual stops and slow starts never trigger false failure or crash alerts.
   - Persistent inline banners for active conditions (unapplied web server changes, port collisions); replaced noisy confirmation dialogs for reversible actions with instant Undo toasts.

10. **Dashboard Layout & Service Controls:**
    - Streamlined responsive two-column layout supporting wide content areas up to 1680px for maximized windows, eliminating side gutters.
    - Dedicated full-width Web Server status strip featuring inline configuration attributes and 1-click home page navigation.
    - Borderless service row action buttons with 18px icons, rounded hover tints, and WCAG-compliant ≥ 3:1 contrast tokens.
    - Independent per-service pending states with transitional status indicators, preventing other service rows from dimming while one service starts or stops.

11. **Unified External Database Tools Gallery & Visual Arguments Editor:**
    - **External Tools Gallery**: Consolidated database GUI explorer detection and management into `Databases > External tools`. Auto-detects HeidiSQL, DBeaver, Letos DB Browser, DB Browser for SQLite, pgAdmin 4, NoSQLBooster, and Tiny RDM on disk.
    - **Visual Argument Editor (`ToolArgsEditor`)**: Replaced raw space-delimited text boxes with individual argument inputs, eliminating brittle shell quoting and escaping issues.
    - **Multi-Engine & Per-Engine Arguments**: Allows specifying different launch flags and driver parameters per database engine (e.g. MariaDB, PostgreSQL, SQLite for DBeaver) with a simple mode toggle.
    - **Interactive Placeholder Chips & Command Preview**: One-click chips (`{host}`, `{port}`, `{database}`, `{path}`, `{uri}`) insert placeholders into active argument inputs, paired with a live "Runs as: program ..." command preview.
    - **JSON Import/Export**: Export tools to portable JSON (`schemaVersion: 1`) without machine-specific paths; import tools with drag-and-drop and duplicate conflict resolution (Skip, Overwrite, Rename).
    - **Reliable Windows Launching**: Launches tools with their install folder as working directory (allowing DLLs and plugins to resolve) and passes arguments verbatim to prevent Delphi/HeidiSQL host truncation.

---

### Previous Version Notes (v2.5.0)
1. **Consolidated Missing Folder Alerts & Batch Remediation:**
   - Consolidates all missing directories and offline drives into a single, clean collapsible summary card on the Dashboard.
   - Provides a 1-click **Manage in Sites** action that switches straight to the Sites table with the `Folder not found` filter pre-selected.
   - Provides a 1-click **Ignore all** / **Unignore all** batch toggle to silence or restore alerts in bulk.
   - Expandable details list displays individual paths, offline drive status tags, and per-item ignore controls.
2. **Intelligent Disconnected Drive Detection:**
   - Checks volume root prefixes (`C:\`, `D:\`, UNC shares) to distinguish missing project folders from unplugged storage drives.
   - When an external or network drive is offline, OLS reports *"The drive for <name> is disconnected"* with instructions to reconnect the drive rather than claiming the project was deleted.
3. **Physical Path Deduplication:**
   - Cross-references sites and registered projects by physical disk path, emitting exactly one unified alert per folder (e.g. `chatbot-ta.local (project chatbot-TA)`) and eliminating duplicate Error + Warning rows on the Dashboard.
4. **"Folder not found" Site Management Tab:**
   - Adds a dedicated filter tab (`Folder not found`) isolating sites whose project folder is missing (`status === 'missing'`) or drive is offline (`status === 'offline'`).
   - Ensures the "Enabled" and "Disabled" tabs represent strictly operational projects.
   - Provides a 1-click **Locate** action directly in the row to relocate projects to their new disk location.
5. **Right-Click Context Menu for Sites:**
   - Right-clicking any site row immediately opens the actions dropdown positioned at the mouse cursor.
   - Shares a single unified menu definition with the row's Actions button, keeping all actions 100% in sync.
6. **Smart Viewport Clamping & Internal Scrolling:**
   - Floating menus automatically calculate available viewport space, flip upward or leftward near edges, and enforce clearance below the 36px titlebar (`minTop = 44px`, `z-[95]`).
   - Constrains maximum dropdown height (`calc(100vh - 52px)`) with smooth internal scrolling (`overflow-y-auto`) for small windows and laptop displays, ignoring internal scroll events to prevent accidental closure.
7. **Live System Tray Tooltip Synchronization:**
   - Real-time tray icon tooltip (`OpenLocalServer — X of Y running`) updates immediately when sites or services start, stop, or change health status.
   - Thread-safe tooltip synchronization with cached string deduplication (`TOOLTIP_SHOWS`) decoupled from Win32 menu rebuilds.
8. **Vibrant Navigation & Aurora Themes:**
   - High-contrast, multi-color SVG gradient icons across sidebar and settings navigation.
   - Active neon glowing indicators and fluid Dark Aurora / Light Aurora ambient background meshes.
9. **Token-Based Appearance Customization & Themes:**
   - Dedicated `Settings → Appearance` tab with 4 curated presets (Default, High Contrast, Midnight Slate, Warm Amber).
   - Live OS theme synchronization and customizable dark/light modes.
   - Contrast-safe color engine with WCAG 2.1 contrast math and auto-readable foregrounds.
   - Custom accent color picker with swatches, presets, and hex inputs.
   - Monochrome vs colorful sidebar icon toggles.
   - Solid vs ambient gradient backgrounds with 360° angle sliders and preset directions.
   - Real-time interactive preview strip.
10. **Dashboard Services Card Grouping & Action States:**
    - Redesigned Services card with fluid responsive grid.
    - Clear, fixed ordering of all 9 built-in services organized across Web servers, Databases, Cache & queues, Mail, and Other.
    - Color-coded action buttons with subtle opacity (start: emerald, stop: destructive, restart: amber, reload: sky, logs: violet).
    - Flattened styling for currently unavailable actions to prevent layout shifts.
11. **Multi-Domain Project Grouping:**
    - Multiple hostnames sharing a physical project directory are unified into a single project row.
    - Primary domain leads with interactive pill badges and status dots for secondary/alias domains.
    - Direct 1-click modal navigation to any domain's settings directly from the pill badges.
    - Bulk enable/disable and delete operations apply cleanly across all domains in the project row.
12. **PHP 8.5+ Built-in OPcache & Windows ASLR Fix:**
    - Detects OPcache as built-in for PHP ≥ 8.5 without requiring `ext/php_opcache.dll`.
    - Automatically configures `opcache.file_cache` and `opcache.file_cache_fallback = 1` for Windows FastCGI workers, preventing Address Space Layout Randomization (ASLR) opcode handler collision crash-loops.
    - Exposes OPcache as a toggle in the UI extensions dialog; explicitly emits `opcache.enable = 0` and `opcache.enable_cli = 0` when toggled off.
13. **User-Defined `php.ini` Directives (`overrides.ini` & `conf.d/`):**
    - Custom PHP configuration directives now survive automatic `php.ini` regenerations across restarts.
    - Automatically creates an `overrides.ini` template in `<data_dir>/services/php/<version>/overrides.ini`.
    - Appends all custom settings from `overrides.ini` and any `.ini` files in `<version>/conf.d/` to the bottom of the generated `php.ini`.
14. **Direct Win32 Administrator Elevation & PATH Independence:**
    - Replaced PowerShell `Start-Process -Verb RunAs` elevation with direct Win32 `ShellExecuteExW` (`runas` verb), removing the dependency on `powershell.exe` on system PATH.
    - System executables (`powershell.exe`, `cmd.exe`) are now resolved directly from `%SystemRoot%\System32` via `GetSystemDirectoryW`, ensuring the built-in terminal and background tools run reliably even with missing or corrupted PATH environments.
15. **Modernized In-App Release Notes & Documentation Viewer:**
    - Completely overhauled the Release Notes interface in `Settings → General` with a native application design inspired by Linear, Raycast, and GitHub Desktop.
    - Added dedicated release header with version badge, release date, platform, license, and concise lead summary.
    - Replaced dense markdown lists with visually organized feature cards featuring topic-specific Lucide icons, short descriptions, and collapsible technical deep-dives.
    - Added real-time text search filter with result counts and 1-click raw Markdown copy.
