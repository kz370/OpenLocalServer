use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "olsc", version, about = "OLS from the command line", long_about = None)]
pub struct Cli {
    /// Print the raw JSON response instead of text.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Start the enabled services (or all installed services if none are configured).
    Start,
    /// Stop the web server, every service, worker and tunnel.
    Stop,
    /// Stop, then start.
    Restart,
    /// What is running.
    Status,
    /// Build this project's environment from its manifest (§73).
    Setup {
        /// Show the plan only; change nothing.
        #[arg(long)]
        dry_run: bool,
        /// The project folder (default: the current folder).
        #[arg(long)]
        path: Option<PathBuf>,
        /// Apply without asking.
        #[arg(short, long)]
        yes: bool,
    },
    /// Check everything OLS depends on (§113).
    Doctor,
    /// Diagnose and fix what is safe (§114); a project name limits it to that project.
    Repair {
        project: Option<String>,
        /// Show the fixes that would run; change nothing.
        #[arg(long)]
        dry_run: bool,
        #[arg(short, long)]
        yes: bool,
    },
    /// Search projects, sites, services, commands, configs and logs.
    Search { query: Vec<String> },
    #[command(subcommand)]
    Project(ProjectCmd),
    #[command(subcommand)]
    Runtime(RuntimeCmd),
    #[command(subcommand)]
    Php(PhpCmd),
    #[command(subcommand)]
    Service(ServiceCmd),
    #[command(subcommand)]
    Domain(ListOnly),
    #[command(subcommand)]
    Certificate(ListOnly),
    #[command(subcommand)]
    Tunnel(TunnelCmd),
    #[command(subcommand, name = "quick-app")]
    QuickApp(ListOnly),
    #[command(subcommand, name = "quick-command")]
    QuickCommand(QuickCommandCmd),
    #[command(subcommand)]
    Worker(WorkerCmd),
    #[command(subcommand)]
    Snapshot(SnapshotCmd),
    /// Plugins: extra runtimes, Quick Apps, detections and health checks (§133).
    #[command(subcommand)]
    Plugin(PluginCmd),
    /// Signed catalogs of runtimes and plugins (§87).
    #[command(subcommand)]
    Catalog(CatalogCmd),
    /// The local HTTP API (§137): status, on/off, token.
    #[command(subcommand)]
    Api(ApiCmd),
    /// Signed updates (§145).
    #[command(subcommand)]
    Update(UpdateCmd),
    /// The Explorer right-click menu (§124).
    #[command(subcommand, name = "shell-menu")]
    ShellMenu(ShellMenuCmd),
    /// Write a redacted bundle for a bug report.
    #[command(name = "support-bundle")]
    SupportBundle { dest: PathBuf },
    /// Whether the internet is reachable.
    Network,
    /// Tests: `olsc test load` runs a k6 load test (§ Stage 18).
    #[command(subcommand)]
    Test(TestCmd),
    /// The AI assistant (opt-in, bring your own model): `olsc ai ask`, `olsc ai explain`.
    #[command(subcommand)]
    Ai(AiCmd),
    /// Manage Windows PATH default versions and command-name aliases (python, node, php).
    #[command(subcommand)]
    Version(VersionCmd),
    /// Run a single command with a specific alias or `tool@version` first on PATH.
    Run {
        /// Alias name (e.g. `php83`) or `tool@version` (e.g. `php@8.3`).
        spec: String,
        /// Command and arguments to execute.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// View the OpenLocalServer comprehensive user manual and operations guide.
    Guide {
        /// Specific version to view (default: current version).
        version: Option<String>,
    },
    /// Docker: containers, images, volumes and Compose stacks (nothing is deleted from here).
    #[command(subcommand)]
    Docker(DockerCmd),
    /// Databases: `olsc db guard list|rewind` (copies saved before migrations).
    #[command(subcommand)]
    Db(DbCmd),
    // @@cli-cmds
    /// Run the core in the background without the window (started automatically when needed).
    Daemon {
        /// Stop a running daemon.
        #[arg(long)]
        stop: bool,
    },
}

#[derive(Subcommand)]
pub enum ListOnly {
    List,
}

#[derive(Subcommand)]
pub enum ProjectCmd {
    List,
    /// Register a folder as a project.
    Add {
        path: PathBuf,
    },
    /// Hide a project and its site until this marker is removed.
    Ignore {
        path: PathBuf,
    },
    /// Remove the project-ignore marker from a folder.
    Unignore {
        path: PathBuf,
    },
    /// Hide only the site while keeping its project visible.
    IgnoreSite {
        path: PathBuf,
    },
    /// Restore a site hidden by the site-ignore marker.
    UnignoreSite {
        path: PathBuf,
    },
    /// Forget a project (its files are not touched).
    Remove {
        name: String,
    },
    /// Set it up and start its services and workers.
    Start {
        name: String,
    },
    /// Stop its workers.
    Stop {
        name: String,
    },
    /// Clone a Git repository into a new project.
    Clone {
        url: String,
        path: PathBuf,
    },
    /// Find node_modules, vendor and build caches in projects unused for a while.
    Reclaim {
        /// Only projects unused for at least this many days.
        #[arg(long, default_value_t = 90)]
        days: u64,
        /// Delete the pre-selected folders (not virtual environments). Needs --yes.
        #[arg(long)]
        delete: bool,
        /// Really delete (without it, --delete only shows what it would do).
        #[arg(long)]
        yes: bool,
    },
    /// Check a project's Composer, npm and pnpm packages for known vulnerabilities.
    Audit {
        project: Option<String>,
        /// Check every project, one after another.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand)]
pub enum RuntimeCmd {
    List,
    /// Install a runtime or service; the newest available version when none is given.
    Install {
        id: String,
        version: Option<String>,
    },
    /// Installed versions that no longer get security fixes (offline).
    Eol,
}

#[derive(Subcommand)]
pub enum PhpCmd {
    /// Make a PHP version the default for projects that don't ask for one.
    Use { version: String },
    /// Check what would break if a site ran a newer PHP (nothing is changed).
    CheckUpgrade { hostname: String, version: String },
}

#[derive(Subcommand)]
pub enum ServiceCmd {
    List,
    Start {
        id: String,
    },
    Stop {
        id: String,
    },
    Restart {
        id: String,
    },
    /// The service's recent output.
    Logs {
        id: String,
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: usize,
    },
}

#[derive(Subcommand)]
pub enum TunnelCmd {
    List,
    /// Start a tunnel (by name or project name). Makes the site public.
    Start {
        name: String,
        /// Confirm the first exposure without asking.
        #[arg(short, long)]
        yes: bool,
    },
    Stop {
        name: String,
    },
}

#[derive(Subcommand)]
pub enum QuickCommandCmd {
    List,
    Run {
        id: String,
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum WorkerCmd {
    List,
    Start { project: String },
    Stop { project: String },
}

#[derive(Subcommand)]
pub enum SnapshotCmd {
    List {
        project: String,
    },
    Create {
        project: String,
        #[arg(long, default_value = "From the command line")]
        label: String,
        /// Include .env files.
        #[arg(long)]
        env: bool,
        /// Include database data.
        #[arg(long)]
        databases: bool,
        /// Include project files.
        #[arg(long)]
        files: bool,
    },
}

#[derive(Subcommand)]
pub enum PluginCmd {
    List,
    /// Install from a folder or a .zip. It stays off until you enable it.
    Install {
        source: PathBuf,
    },
    /// Turn a plugin on after reviewing the permissions it asks for.
    Enable {
        id: String,
        /// Approve the listed permissions without asking.
        #[arg(short, long)]
        yes: bool,
    },
    Disable {
        id: String,
    },
    Remove {
        id: String,
    },
}

#[derive(Subcommand)]
pub enum CatalogCmd {
    List,
    /// Add a catalog with its publisher's minisign public key.
    Add {
        name: String,
        url: String,
        public_key: String,
    },
    Remove {
        id: String,
    },
    /// Download and verify one catalog, or all.
    Refresh {
        id: Option<String>,
    },
    /// Install a plugin a catalog lists (it stays off until enabled).
    Install {
        catalog: String,
        plugin: String,
    },
}
#[derive(Subcommand)]
pub enum ApiCmd {
    Status,
    /// Turn the API on (needs a token) or off.
    Enable {
        #[arg(long, default_value_t = ols_core::api::DEFAULT_PORT)]
        port: u16,
        /// Allow starting, stopping and applying, not only reading.
        #[arg(long)]
        operate: bool,
    },
    Disable,
    /// Make a new token (shown once; the old one stops working).
    Token,
}

#[derive(Subcommand)]
pub enum UpdateCmd {
    /// Look for a newer version and verify its signature.
    Check,
    /// Download the update and check it against the signed manifest.
    Download,
    /// Start the downloaded installer.
    Install,
}

#[derive(Subcommand)]
pub enum ShellMenuCmd {
    Status,
    Install,
    Remove,
}
#[derive(Subcommand)]
pub enum TestCmd {
    /// Run a k6 script against the project's site. The exit code follows the script's thresholds, so CI can use it.
    Load {
        /// Project name (default: the project in the current folder).
        project: Option<String>,
        /// Script in .openlocalserver/k6 (default: the only one, or a generated smoke test).
        script: Option<String>,
        /// The site's hostname, when the project has several.
        #[arg(long)]
        site: Option<String>,
        /// A ready-made or saved test plan (smoke, load, stress, spike, soak, ...) to write as the script when there is none.
        #[arg(long, default_value = "smoke")]
        profile: String,
        /// A variable for the script, NAME=VALUE (repeat for more). Read in the script as __ENV.NAME.
        #[arg(long = "var")]
        vars: Vec<String>,
        /// Allow testing a public tunnel address.
        #[arg(long)]
        public: bool,
    },
}
#[derive(Subcommand)]
pub enum AiCmd {
    /// Providers, what is turned on, and where each feature goes.
    Status,
    /// Turn the assistant on (it is off until you do; nothing is sent while it is off).
    On,
    Off,
    /// Check that a provider answers and list its models.
    Test {
        provider: Option<String>,
    },
    /// Ask a question about the logs, or with --feature palette, describe what you want set up.
    Ask {
        question: Vec<String>,
        /// logs (default) or palette.
        #[arg(long, default_value = "logs")]
        feature: String,
        /// Read these logs (ids from `olsc status`/the Logs page, e.g. web:error). Default: app and web error.
        #[arg(long = "log")]
        logs: Vec<String>,
        #[command(flatten)]
        run: AiRun,
    },
    /// Explain a diagnostics finding (its id, or part of its text) and propose a fix.
    Explain {
        finding: String,
        #[command(flatten)]
        run: AiRun,
    },
}

#[derive(clap::Args)]
pub struct AiRun {
    /// Send even if the provider is outside this computer.
    #[arg(long)]
    pub yes: bool,
    /// Run the proposed steps without asking (destructive steps still need --destructive).
    #[arg(long)]
    pub apply: bool,
    #[arg(long)]
    pub destructive: bool,
    /// Show what would be sent and stop.
    #[arg(long)]
    pub preview: bool,
}
// @@cli-enums

#[derive(Subcommand)]
pub enum DbCmd {
    /// Migration guard: the database copies OLS saved before migrations.
    #[command(subcommand)]
    Guard(GuardCmd),
    /// Database per Git branch: each branch gets its own copy of the database.
    #[command(subcommand)]
    Branch(BranchCmd),
    /// Pull a server database over SSH into the project's local database.
    Pull {
        project: String,
        /// The saved server profile (see `olsc db remotes`).
        remote: String,
        /// Replace emails, names, phones and passwords with fake values (needs rules).
        #[arg(long)]
        anonymize: bool,
        /// Keep your database and create a new one instead of replacing it.
        #[arg(long)]
        new: bool,
        /// Confirm that you may copy real personal data (needed without --anonymize).
        #[arg(long)]
        yes_real_data: bool,
    },
    /// List a project's saved server profiles (never shows passwords).
    Remotes { project: String },
}

#[derive(Subcommand)]
pub enum BranchCmd {
    /// Show the setting, the current branch and database, and the branch map.
    Status { project: String },
    /// Turn it on (the current branch becomes the main one).
    On {
        project: String,
        /// Copy new branches from the current database instead of the main one.
        #[arg(long)]
        from_current: bool,
    },
    /// Turn it off and point `.env` back at the main database.
    Off { project: String },
}

#[derive(Subcommand)]
pub enum GuardCmd {
    /// List saved copies, newest first (all projects, or one).
    List { project: Option<String> },
    /// Put a saved copy back (the current state is saved first).
    Rewind { id: String },
}

#[derive(Subcommand)]
pub enum DockerCmd {
    /// Whether the Docker engine is installed and running.
    Status,
    /// Containers (running ones; `--all` adds stopped ones).
    Ps {
        #[arg(short, long)]
        all: bool,
    },
    /// Start a container.
    Start(ContainerArg),
    /// Stop a container.
    Stop(ContainerArg),
    /// Restart a container.
    Restart(ContainerArg),
    /// Pause a container.
    Pause(ContainerArg),
    /// Unpause a container.
    Unpause(ContainerArg),
    /// A container's recent output.
    Logs {
        container: String,
        #[arg(short = 'n', long, default_value_t = 200)]
        tail: u32,
    },
    /// Images and their sizes.
    Images,
    /// Volumes and what uses them.
    Volumes,
    /// Disk used by Docker and how much is reclaimable.
    Df {
        /// Read it again instead of using the last answer (slow on a big engine).
        #[arg(long)]
        fresh: bool,
    },
    /// Download an image.
    Pull { image: String },
    /// Compose stacks.
    #[command(subcommand)]
    Compose(ComposeCmd),
    /// Dockerize a project: shows the plan; `--create` writes the Dockerfile, compose file and
    /// .dockerignore. Existing files are never overwritten.
    Dockerize {
        /// Project name or id (see `olsc project list`).
        project: String,
        /// `dev` (default) copies the project and supports `compose watch`; `prod` builds a lean non-root image.
        #[arg(long, value_enum, default_value_t = DockerizeModeArg::Dev)]
        mode: DockerizeModeArg,
        /// Service ids to add, comma separated (default: what OLS detects). Example: mariadb,redis.
        #[arg(long, value_delimiter = ',')]
        services: Option<Vec<String>>,
        /// Write the files. Without it nothing is written.
        #[arg(long)]
        create: bool,
        /// With --create: replace an existing compose file (the old one is backed up).
        #[arg(long, requires = "create")]
        replace_compose: bool,
        /// Also print the generated files.
        #[arg(long)]
        show_files: bool,
    },
    /// Show what a cleanup would remove. Removing is done in the app, never from here.
    Prune {
        /// Required: this command only shows the plan.
        #[arg(long, required = true)]
        dry_run: bool,
        /// Stopped containers.
        #[arg(long)]
        stopped: bool,
        /// Untagged images nothing uses.
        #[arg(long)]
        dangling: bool,
        /// Every image no container uses.
        #[arg(long)]
        unused_images: bool,
        /// Build cache.
        #[arg(long)]
        build_cache: bool,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum DockerizeModeArg {
    Dev,
    Prod,
}

#[derive(clap::Args)]
pub struct ContainerArg {
    /// Container name or id.
    pub container: String,
}

#[derive(clap::Args)]
pub struct ComposeTarget {
    /// The compose file.
    pub file: PathBuf,
    /// Only this service.
    #[arg(long)]
    pub service: Option<String>,
}

#[derive(Subcommand)]
pub enum ComposeCmd {
    /// Compose stacks found in your projects and running on Docker.
    List,
    /// Create and start the stack.
    Up(ComposeTarget),
    /// Stop and remove the stack's containers (volumes are kept).
    Down(ComposeTarget),
    Stop(ComposeTarget),
    Start(ComposeTarget),
    Restart(ComposeTarget),
    Pull(ComposeTarget),
    Build(ComposeTarget),
    /// Start the stack and keep it in sync with your edits (`docker compose watch`).
    Watch(ComposeTarget),
    /// Check a compose file without changing it.
    Check {
        file: PathBuf,
    },
}

#[derive(Subcommand)]
pub enum VersionCmd {
    /// List installed and available versions, defaults, and aliases.
    List {
        /// Optional filter: python, node, or php.
        tool: Option<String>,
    },
    /// Download and install a version (SHA-256 verified).
    Install { tool: String, version: String },
    /// Set the default version on the Windows user PATH.
    Default { tool: String, version: String },
    /// Clear the default version of a runtime from the Windows user PATH.
    Clear { tool: String },
    /// Remove an installed runtime version from disk.
    Remove {
        tool: String,
        version: String,
        /// Also remove aliases pointing to this version.
        #[arg(long)]
        remove_aliases: bool,
    },
    /// Migrate extensions/packages/config between patch versions of a runtime.
    Migrate {
        tool: String,
        old_version: String,
        new_version: String,
    },
    /// Inspect or clean cached downloads, unused Composer archives, old logs, and temp files.
    #[command(subcommand)]
    Cache(VersionCacheCmd),
    /// Manage custom command-name aliases (e.g. `php83`).
    #[command(subcommand)]
    Alias(AliasCmd),
}

#[derive(Subcommand)]
pub enum VersionCacheCmd {
    /// Scan reclaimable cache categories and sizes.
    Scan,
    /// Clean specific cache categories (or all default-selected ones if none specified).
    Clean {
        /// Category IDs: downloads, composer_unused, old_logs, temp_files.
        items: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum AliasCmd {
    /// Create or re-point an alias command name.
    Add {
        name: String,
        tool: String,
        version: String,
    },
    /// Remove an alias command name.
    Remove { name: String },
    /// List all configured aliases.
    List,
}
