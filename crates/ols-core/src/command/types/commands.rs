use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::app::StartupSettings;
use crate::dbtools::ExternalTool;
use crate::domain::{Domain, Ownership};
use crate::process::{ProcessId, ProcessSpec};
use crate::quickapp::commands::QuickCommand;
use crate::web::manager::ConfigPart;
use crate::xdebug::XdebugSettings;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreCommand {
    Ping,
    GetSetting {
        key: String,
    },
    SetSetting {
        key: String,
        value: Value,
    },
    StartProcess {
        spec: ProcessSpec,
    },
    StopProcess {
        id: ProcessId,
    },
    ListProcesses,
    GetProcessOutput {
        id: ProcessId,
    },
    RunCommand {
        executable: String,
        args: Vec<String>,
        cwd: Option<String>,
        timeout_ms: u64,
    },
    ListCommandHistory,
    CheckPort {
        port: u16,
    },
    InspectPortConflict {
        port: u16,
    },
    FreePort {
        port: u16,
    },
    StartServiceOnPort {
        id: String,
        port: u16,
    },
    SetServicePort {
        id: String,
        port: Option<u16>,
    },
    ListRuntimeCatalog,
    RefreshRuntimeCatalog {
        id: String,
    },
    InstallRuntime {
        id: String,
        version: String,
    },
    PauseRuntime {
        id: String,
        version: String,
        paused: bool,
    },
    CancelRuntime {
        id: String,
        version: String,
    },
    RemoveRuntime {
        id: String,
        version: String,
        /// Stop whatever runs from this version first; without it a running one is refused.
        #[serde(default)]
        stop_running: bool,
    },
    /// What is running from an installed version, to ask before removing it.
    ListRuntimeProcesses {
        id: String,
        version: String,
    },
    RegisterProject {
        path: String,
    },
    AddProject {
        path: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        project_type: Option<String>,
        #[serde(default)]
        auto_site: bool,
    },
    UpdateProject {
        id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        clear_icon: Option<bool>,
        #[serde(default)]
        project_type: Option<String>,
        #[serde(default)]
        clear_project_type: Option<bool>,
    },
    CreateSiteForProject {
        project_id: String,
    },
    OpenProjectTerminal {
        project_id: String,
    },
    ListProjectTypes,
    InspectProjectFolder {
        path: String,
    },
    ListCustomProjectTypes,
    AddCustomProjectType {
        name: String,
    },
    RenameCustomProjectType {
        old_name: String,
        new_name: String,
    },
    RemoveCustomProjectType {
        name: String,
    },
    TakePendingAddProject,
    AddEditor {
        name: String,
        path: String,
    },
    UpdateEditor {
        id: String,
        name: String,
        path: String,
    },
    RemoveEditor {
        id: String,
    },
    SetEditorHidden {
        id: String,
        hidden: bool,
    },
    ScanAndRegisterProjects {
        path: String,
    },
    ListProjects,
    SyncAutoDomains,
    RemoveProject {
        id: String,
    },
    IgnoreProject {
        id: String,
    },
    /// Ignore several projects at once: one reconcile and one UI refresh for the whole batch.
    IgnoreProjects {
        ids: Vec<String>,
    },
    UnignoreSite {
        project_id: String,
    },
    RemoveSiteFromList {
        hostname: String,
    },
    RelocateProject {
        id: String,
        path: String,
    },
    DeleteProject {
        id: String,
    },
    RenameIgnoredFolder {
        old_name: String,
        new_name: String,
    },
    ListDeletedItems,
    ForgetDeletedItem {
        value: String,
    },
    ClearDeletedItems,
    GetProjectDetail {
        id: String,
    },
    InspectSiteFolder {
        path: String,
    },
    RunInProject {
        project_id: String,
        runtime_id: String,
        args: Vec<String>,
    },
    ListWpProjects,
    /// §166: Docker engine status for the Docker page (never fails; "stopped" is a status).
    GetDockerStatus,
    /// §167: the Docker page is open (`on`) or closed: starts / stops the live events stream.
    /// Ref-counted; UI only (not on the HTTP API).
    DockerWatch {
        on: bool,
    },
    /// §166: Launch Docker Desktop and wait for the engine, as a background task.
    StartDockerDesktop,
    /// §166: Containers, `all` includes stopped ones. Cached for 2 s.
    ListDockerContainers {
        #[serde(default)]
        all: bool,
    },
    /// §166: start / stop / restart / pause / unpause one container.
    DockerContainerAction {
        id: String,
        action: crate::docker::ContainerAction,
    },
    /// §166: last log lines of a container (secrets redacted).
    GetDockerContainerLogs {
        id: String,
        #[serde(default)]
        tail: Option<u32>,
    },
    /// §166: compose files in project folders plus running Compose stacks.
    ListDockerComposeStacks,
    /// §166: a compose file's text for the editor (UI only; not over the HTTP API).
    ReadDockerComposeFile {
        path: String,
    },
    /// §166: checks unsaved compose text (YAML, services, ports, then `docker compose config`).
    ValidateDockerCompose {
        path: String,
        content: String,
    },
    /// §166: saves compose text after the same checks; the old file is backed up.
    SaveDockerComposeFile {
        path: String,
        content: String,
    },
    /// §166: up / down / stop / start / restart / pull / build, as a background task.
    DockerComposeAction {
        path: String,
        action: crate::docker::compose::ComposeAction,
        #[serde(default)]
        service: Option<String>,
    },
    /// §166: the compose builder's service catalog.
    ListDockerComposePresets,
    /// §166: save one of the user's own builder presets ("My presets"). `previous_id`
    /// renames an existing one.
    SaveDockerComposePreset {
        preset: crate::docker::builder::ServicePreset,
        #[serde(default)]
        previous_id: Option<String>,
    },
    /// §166: delete one of the user's own presets (built-in ones cannot be deleted).
    DeleteDockerComposePreset {
        id: String,
    },
    /// §166: the compose file the builder would write (nothing is written).
    PlanDockerCompose {
        spec: crate::docker::builder::BuildSpec,
    },
    /// §166: writes the builder's compose file and stores generated passwords.
    CreateDockerCompose {
        spec: crate::docker::builder::BuildSpec,
        #[serde(default)]
        overwrite: bool,
    },
    /// 2.11.0: what Dockerize would write for a project (nothing is written).
    PlanDockerize {
        project_id: String,
        /// 2.11.0: dev or production, and which services to add.
        #[serde(default)]
        options: crate::docker::dockerize::DockerizeOptions,
    },
    /// 2.11.0: writes a Dockerfile, compose file and .dockerignore for a project. A Dockerfile
    /// that exists is kept; an existing compose file needs `overwrite_compose` (backed up).
    CreateDockerize {
        project_id: String,
        #[serde(default)]
        overwrite_compose: bool,
        #[serde(default)]
        options: crate::docker::dockerize::DockerizeOptions,
    },
    /// §166: the generated passwords of a stack, for connection details (UI only).
    RevealDockerComposeSecrets {
        path: String,
    },
    /// §166: container settings (`docker inspect`; password-like env values removed).
    GetDockerContainer {
        id: String,
    },
    /// §166 Images tab.
    ListDockerImages,
    /// §166 Volumes tab (sizes when disk usage was read in the last minute).
    ListDockerVolumes,
    /// §166 disk usage (`/system/df`, cached 60 s unless `fresh`).
    GetDockerDiskUsage {
        #[serde(default)]
        fresh: bool,
    },
    /// §166: remove an image (UI only). `force` also untags it from stopped containers.
    RemoveDockerImage {
        id: String,
        #[serde(default)]
        force: bool,
    },
    /// §166: remove a volume and its data (UI only).
    RemoveDockerVolume {
        name: String,
    },
    /// §166: what Reclaim space would remove (nothing is removed).
    PlanDockerPrune {
        targets: crate::docker::storage::PruneTargets,
    },
    /// §166: Reclaim space, as a background task (UI only).
    PruneDocker {
        targets: crate::docker::storage::PruneTargets,
    },
    /// §166: `docker pull`, as a background task with live output.
    PullDockerImage {
        reference: String,
    },
    /// §166: create and start a container from an image (ports on 127.0.0.1 only).
    RunDockerImage {
        spec: crate::docker::storage::RunSpec,
    },
    /// §166: a terminal running a shell inside a container (`docker exec -it`). UI only.
    OpenDockerShell {
        id: String,
        rows: u16,
        cols: u16,
    },
    /// §166: restart policy and memory / CPU limits, applied without recreating.
    UpdateDockerContainer {
        id: String,
        update: crate::docker::details::ContainerUpdate,
    },
    /// §166: rename a container; sites linked to it follow the new name.
    RenameDockerContainer {
        id: String,
        name: String,
    },
    /// §166: change a (non-Compose) container's environment by recreating it, as a
    /// background task that restores the old container on any failure (UI only).
    RecreateDockerContainer {
        id: String,
        env: Vec<crate::docker::details::EnvEdit>,
    },
    /// §166: remove a container (UI only). `force` stops it first; `volumes` also removes
    /// its anonymous volumes.
    RemoveDockerContainer {
        id: String,
        #[serde(default)]
        force: bool,
        #[serde(default)]
        volumes: bool,
    },
    /// §166: what "Connect to OLS" does for a stack (site names, CA, OLS services).
    GetDockerComposeConnect {
        path: String,
    },
    /// §166: turn "Connect to OLS" on or off for a stack; answers the new state.
    SetDockerComposeConnect {
        path: String,
        enabled: bool,
    },
    /// §166: a `.test` site (proxy) for a container's published port.
    DockerCreateSite {
        request: crate::docker::sites::DockerSiteRequest,
    },
    WpSignIn {
        project_id: String,
        hostname: Option<String>,
        theme: Option<String>,
    },
    WpSignInRevoke {
        project_id: String,
    },
    WpCoreRepair {
        project_id: String,
    },
    ListServices,
    GetServiceAggregate,
    ListCustomServices,
    SaveCustomService {
        service: crate::custom_service::CustomService,
    },
    RemoveCustomService {
        id: String,
    },
    StartService {
        id: String,
    },
    StopService {
        id: String,
    },
    StopAll,
    SetSecret {
        key: String,
        value: String,
    },
    GetSecret {
        key: String,
    },
    DeleteSecret {
        key: String,
    },
    ListDbTools,
    OpenDbTool {
        id: String,
    },
    AdminerStatus,
    OpenAdminer {
        engine: String,
        database: Option<String>,
        path: Option<String>,
    },
    ListAdminerPlugins,
    InstallAdminerPlugin {
        id: String,
    },
    SetAdminerPluginEnabled {
        id: String,
        enabled: bool,
    },
    ImportAdminerPlugin {
        path: String,
    },
    RemoveAdminerPlugin {
        id: String,
    },
    SetCustomInstall {
        id: String,
        label: String,
        path: String,
    },
    RemoveCustomInstall {
        id: String,
        label: String,
    },
    ListCustomInstalls,
    ScanPhpFolder {
        dir: String,
    },
    ListPhpExtensions {
        version: String,
    },
    SetPhpExtension {
        version: String,
        name: String,
        enabled: bool,
    },
    InstallPhpExtension {
        version: String,
        name: String,
    },
    ListPeclPackages,
    GetWebStatus,
    GetWebConfig,
    ListDomains,
    GetDomain {
        hostname: String,
    },
    AddDomain {
        domain: Domain,
    },
    UpdateDomain {
        domain: Domain,
    },
    RemoveDomain {
        hostname: String,
    },
    DeleteSite {
        hostname: String,
    },
    RestoreExcludedSite {
        hostname: String,
    },
    SetDomainEnabled {
        hostname: String,
        enabled: bool,
    },
    SetSiteLiveReload {
        hostname: String,
        enabled: bool,
    },
    BulkSetDomainsEnabled {
        hostnames: Vec<String>,
        enabled: bool,
    },
    BulkRemoveDomains {
        hostnames: Vec<String>,
    },
    BulkDeleteSites {
        hostnames: Vec<String>,
    },
    BulkSetDomainServer {
        hostnames: Vec<String>,
        server: Option<String>,
    },
    DuplicateDomain {
        hostname: String,
        new_hostname: String,
    },
    RenameDomain {
        hostname: String,
        new_hostname: String,
    },
    SetDomainIcon {
        hostname: String,
        icon: Option<String>,
    },
    SetSiteIconImage {
        hostname: Option<String>,
        folder: Option<String>,
        webp_base64: String,
    },
    RemoveSiteIconImage {
        hostname: Option<String>,
        folder: Option<String>,
    },
    ReadImageFile {
        path: String,
    },
    ListSiteIconLibrary,
    SuggestDomain {
        project_id: String,
        template: String,
    },
    ApplyWeb {
        overwrite: Vec<String>,
    },
    StopWeb,
    ValidateWeb,
    RestartSiteApp {
        hostname: String,
    },
    SyncHosts,
    GetCaInfo,
    TrustCa,
    UntrustCa,
    TrustCaAllUsers,
    UntrustCaAllUsers,
    ListCertificates,
    RegenerateCertificate {
        hostname: String,
    },
    RevokeCertificate {
        hostname: String,
    },
    VerifySslFiles {
        cert_path: String,
        key_path: String,
    },
    IssueLetsEncrypt {
        hostname: String,
    },
    SyncDdns {
        hostname: String,
        force: bool,
    },
    DetectPublicIp,
    SyncAllDdns {
        force: bool,
    },
    HealthCheck {
        hostname: String,
    },
    ListWebConfigs,
    ReadWebConfig {
        hostname: Option<String>,
        part: ConfigPart,
        server: Option<String>,
    },
    WriteWebConfig {
        hostname: String,
        part: ConfigPart,
        content: String,
    },
    SetOwnership {
        hostname: String,
        ownership: Ownership,
    },
    ListConfigHistory {
        hostname: String,
    },
    ReadConfigHistory {
        hostname: String,
        id: String,
    },
    RestoreConfigHistory {
        hostname: String,
        id: String,
    },
    ExportWebConfig {
        hostname: String,
        part: ConfigPart,
        dest: String,
    },
    CreateDatabase {
        engine: String,
        name: String,
        user: Option<String>,
        password: Option<String>,
    },
    ListDatabases {
        engine: String,
    },
    ListDatabaseTables {
        engine: String,
        database: String,
    },
    ExecuteSql {
        engine: String,
        database: Option<String>,
        sql: String,
    },
    CreateDbUser {
        engine: String,
        user: String,
        password: String,
        database: String,
    },
    ListDbUsers {
        engine: String,
    },
    GetConnectionInfo {
        engine: String,
        database: Option<String>,
        path: Option<String>,
    },
    BackupDatabase {
        engine: String,
        database: String,
    },
    ListDbBackups {
        engine: String,
        database: Option<String>,
    },
    RestoreDatabase {
        engine: String,
        database: String,
        file: String,
    },
    DeleteDbBackup {
        engine: String,
        file: String,
    },
    /// §168: database copies saved before migrations, newest first.
    /// §170: scans registered projects for folders that can be rebuilt (background task).
    /// §171: what would break if this site ran `target` (background task).
    /// §173: Defender state, OLS's exclusions, suggestions and Dev Drive info (runs PowerShell).
    /// §174: Xdebug profiles written by requests (read-only).
    ListXdebugProfiles,
    GetXdebugProfile {
        file: String,
    },
    DeleteXdebugProfiles {
        files: Vec<String>,
    },
    /// §174: turns the `profile` Xdebug mode on or off for the PHP version a site runs on.
    SetSiteProfiling {
        hostname: String,
        on: bool,
    },
    GetDefenderStatus,
    /// §173: excludes one suggested folder (needs the helper; consent happens in the UI).
    AddDefenderExclusion {
        path: String,
    },
    RemoveDefenderExclusion {
        path: String,
    },
    CheckPhpUpgrade {
        hostname: String,
        target: String,
    },
    GetPhpUpgradeReport {
        hostname: String,
    },
    ScanReclaim,
    GetReclaimReport,
    /// §170: permanently deletes chosen rebuildable folders (background task).
    ReclaimFolders {
        items: Vec<crate::reclaim::ReclaimItem>,
    },
    ListGuardSnapshots {
        #[serde(default)]
        project_id: Option<String>,
    },
    /// §168: puts a saved copy back (background task `guard-rewind`).
    RewindGuardSnapshot {
        id: String,
    },
    DeleteGuardSnapshot {
        id: String,
    },
    ListSqlite,
    DetectSqlite {
        project_id: String,
    },
    CreateSqlite {
        path: String,
        project_id: Option<String>,
    },
    AssociateSqlite {
        path: String,
        project_id: Option<String>,
    },
    ForgetSqlite {
        path: String,
    },
    BackupSqlite {
        path: String,
    },
    RestoreSqlite {
        path: String,
        backup: String,
    },
    CheckSqlite {
        path: String,
    },
    ListExternalTools,
    SaveExternalTool {
        tool: ExternalTool,
    },
    RemoveExternalTool {
        id: String,
    },
    TestExternalTool {
        id: String,
    },
    OpenDatabase {
        engine: String,
        database: Option<String>,
        path: Option<String>,
        tool_id: Option<String>,
    },
    ListQuickApps,
    GetQuickApp {
        id: String,
    },
    SaveQuickApp {
        yaml: String,
    },
    DuplicateQuickApp {
        id: String,
        new_id: String,
        new_name: String,
    },
    DeleteQuickApp {
        id: String,
    },
    FavoriteQuickApp {
        id: String,
        favorite: bool,
    },
    ExportQuickApp {
        id: String,
        dest: String,
    },
    ImportQuickApp {
        source: String,
    },
    TrustQuickAppSource {
        origin: String,
    },
    PlanQuickApp {
        id: String,
        values: BTreeMap<String, String>,
    },
    StartQuickApp {
        id: String,
        values: BTreeMap<String, String>,
        approval: Option<String>,
        allow_elevated: bool,
    },
    GetQuickRun {
        id: String,
    },
    ListQuickRuns,
    CancelQuickRun {
        id: String,
    },
    ListQuickCommands,
    SaveQuickCommand {
        command: QuickCommand,
    },
    DeleteQuickCommand {
        id: String,
    },
    RunQuickCommand {
        id: String,
        project_id: Option<String>,
    },
    RunCommandLine {
        line: String,
        cwd: Option<String>,
        project_id: Option<String>,
    },
    ListHistory,
    DeleteHistory {
        id: u64,
    },
    ClearHistory,
    SaveHistoryAsQuickCommand {
        id: u64,
        command_id: String,
        name: String,
    },
    GetDashboard,
    GetEnvironmentHealth,
    ListLogSources,
    ReadLog {
        source: String,
        max_lines: usize,
    },
    ExportLog {
        source: String,
        dest: String,
    },
    ClearLog {
        source: String,
    },
    GetStartupSettings,
    SetStartupSettings {
        settings: StartupSettings,
    },
    OpenPath {
        path: String,
    },
    OpenUrl {
        url: String,
    },
    OpenInEditor {
        path: String,
    },
    /// §179: services sleep when unused. Never on the API or MCP.
    GetIdleSettings,
    SetIdleSettings {
        settings: crate::idle::IdleSettings,
    },
    /// §178: open a site on your phone. Never on the API or MCP.
    SetSiteLan {
        hostname: String,
        on: bool,
    },
    GetLanInfo {
        hostname: String,
    },
    /// Phone link over plain HTTP (no certificate on the phone) instead of HTTPS.
    SetSiteLanHttp {
        hostname: String,
        http: bool,
    },
    /// Keep a site shared on the network across app restarts.
    SetSiteLanAlways {
        hostname: String,
        always: bool,
    },
    StartCaShare,
    StopCaShare,
    /// An SVG QR code for a text (a tunnel's public address). Pure; nothing is shared.
    MakeQr {
        text: String,
    },
    /// §169: security and end-of-life checks.
    AuditProject {
        project_id: String,
    },
    AuditAllProjects,
    ListAuditResults,
    GetEolReport,
    /// §177: pull a server database over SSH, with anonymizing. Never on the API or MCP.
    ListRemoteDbs {
        project_id: String,
    },
    SaveRemoteDb {
        project_id: String,
        remote: crate::remote_db::RemoteDb,
        #[serde(default)]
        password: Option<String>,
    },
    DeleteRemoteDb {
        project_id: String,
        id: String,
    },
    TestRemoteDb {
        project_id: String,
        id: String,
    },
    GetAnonymizeRules {
        project_id: String,
    },
    SuggestAnonymizeRules {
        project_id: String,
    },
    SaveAnonymizeRules {
        project_id: String,
        yaml: String,
    },
    PullRemoteDb {
        project_id: String,
        remote_id: String,
        mode: String,
        anonymize: bool,
        #[serde(default)]
        confirm_real_data: bool,
    },
    /// §176: Database per Git branch.
    GetBranchDb {
        project_id: String,
    },
    SetBranchDb {
        project_id: String,
        enabled: bool,
        #[serde(default)]
        clone_from: Option<String>,
    },
    DeleteBranchDb {
        project_id: String,
        database: String,
    },
    /// §175: turn the dump viewer on or off for every site.
    SetDumpCapture {
        on: bool,
    },
    GetDumpStatus {
        project_id: String,
    },
    StartDumpServer {
        project_id: String,
    },
    StopDumpServer {
        project_id: String,
    },
    OpenInEditorAt {
        path: String,
        line: u32,
    },
    OpenWith {
        path: String,
        app: String,
    },
    ListProjectShortcuts {
        project_id: String,
    },
    OpenTerminal {
        project_id: Option<String>,
        shell: Option<String>,
        rows: u16,
        cols: u16,
    },
    TerminalInput {
        id: u32,
        data: String,
    },
    ResizeTerminal {
        id: u32,
        rows: u16,
        cols: u16,
    },
    CloseTerminal {
        id: u32,
    },
    ListEditors,
    GetSystemStats,
    /// §172: sites found in Laragon, XAMPP and WampServer (read-only).
    ListSiteImportCandidates,
    /// §172: adds chosen sites from those tools (background task `site-import`).
    ImportSiteCandidates {
        items: Vec<crate::migrate_sites::SiteImportChoice>,
    },
    ListMigrationSources,
    InspectMigrationSource {
        path: String,
    },
    ListForeignDatabases {
        source_id: String,
        password: String,
    },
    MigrateDatabases {
        source_id: String,
        password: String,
        databases: Vec<String>,
        target: String,
    },
    MigrateDatabasesResolved {
        source_id: String,
        password: String,
        databases: Vec<String>,
        target: String,
        conflict_policy: crate::migrate::ConflictPolicy,
    },
    GetMigrationProgress,
    GetHelperService,
    InstallHelperService,
    UninstallHelperService,
    GetXdebug {
        version: String,
    },
    SetXdebug {
        version: String,
        settings: XdebugSettings,
    },
    XdebugIdeConfig {
        project_id: String,
        ide: String,
        version: String,
    },
    DiscoverCommands {
        project_id: String,
    },
    GetComposerInfo {
        project_id: String,
    },
    RunComposer {
        project_id: String,
        action: String,
        target: Option<String>,
    },
    GetPackageManagers {
        project_id: String,
    },
    EnablePackageManager {
        project_id: String,
        manager: String,
    },
    GetVenv {
        project_id: String,
    },
    CreateVenv {
        project_id: String,
        recreate: bool,
    },
    InstallVenvRequirements {
        project_id: String,
        what: String,
    },
    RunDiagnostics,
    IgnoreDiagnostic {
        id: String,
        ignore: bool,
    },
    RestartService {
        id: String,
    },
    ListEnvFiles {
        project_id: String,
    },
    ReadEnvFile {
        project_id: String,
        file: String,
    },
    SaveEnvFile {
        project_id: String,
        file: String,
        content: String,
    },
    SetEnvValue {
        project_id: String,
        file: String,
        key: String,
        value: String,
    },
    DeleteEnvKey {
        project_id: String,
        file: String,
        key: String,
    },
    CompareEnvFiles {
        project_id: String,
        a: String,
        b: String,
    },
    ImportEnvFile {
        project_id: String,
        file: String,
        source: String,
        mode: String,
    },
    ExportEnvFile {
        project_id: String,
        file: String,
        dest: String,
    },
    CreateEnvFile {
        project_id: String,
        file: String,
        from: Option<String>,
    },
    /// Writes a new Laravel APP_KEY into `.env` without running artisan; refuses to replace a set key.
    GenerateAppKey {
        project_id: String,
    },
    ListOperations,
    DismissOperation {
        id: u64,
    },
    MailpitEnvPlan {
        project_id: String,
        file: String,
    },
    ApplyMailpitEnv {
        project_id: String,
        file: String,
    },
    MailDiagnostics {
        project_id: Option<String>,
    },
    SendTestMail {
        to: String,
    },
    GetManifest {
        project_id: String,
    },
    SaveManifest {
        project_id: String,
        manifest: Option<crate::manifest::EnvironmentManifest>,
    },
    SaveManifestText {
        project_id: String,
        text: String,
    },
    PlanSetup {
        project_id: String,
    },
    ApplySetup {
        project_id: String,
        dry_run: bool,
    },
    GetSetupProgress,
    ImportProcfile {
        project_id: String,
        dry_run: bool,
    },
    ReadSiteFile {
        hostname: String,
        name: String,
    },
    WriteSiteFile {
        hostname: String,
        name: String,
        content: String,
    },
    ListProfiles,
    SaveProfile {
        profile: crate::profiles::Profile,
    },
    DeleteProfile {
        id: String,
    },
    ExportProfile {
        id: String,
        dest: String,
    },
    ReadProfileFile {
        source: String,
    },
    ImportProfile {
        source: String,
    },
    ApplyProfile {
        project_id: String,
        profile_id: String,
    },
    ProfileFromProject {
        project_id: String,
        name: String,
    },
    ProfileYaml {
        id: String,
    },
    SaveProfileYaml {
        yaml: String,
    },
    GetProjectModes {
        project_id: String,
    },
    SetProjectMode {
        project_id: String,
        mode: String,
    },
    ListWorkers {
        project_id: Option<String>,
    },
    ListWorkerPresets,
    SaveWorker {
        worker: crate::workers::Worker,
    },
    RemoveWorker {
        id: String,
    },
    StartWorker {
        id: String,
    },
    StopWorker {
        id: String,
    },
    RestartWorker {
        id: String,
    },
    StartProjectWorkers {
        project_id: String,
    },
    StopProjectWorkers {
        project_id: String,
    },
    GetReverbStatus {
        project_id: String,
    },
    SetupReverb {
        project_id: String,
        port: Option<u16>,
        #[serde(default)]
        install_package: bool,
    },
    RemoveReverb {
        project_id: String,
    },
    ListSchedules {
        project_id: Option<String>,
    },
    SaveSchedule {
        task: crate::scheduler::ScheduledTask,
    },
    RemoveSchedule {
        id: String,
    },
    RunScheduleNow {
        id: String,
    },
    DescribeSchedule {
        schedule: String,
    },
    ListSnapshots {
        project_id: String,
    },
    CreateSnapshot {
        project_id: String,
        label: String,
        options: crate::snapshots::SnapshotOptions,
    },
    DeleteSnapshot {
        project_id: String,
        id: String,
    },
    RestoreSnapshot {
        project_id: String,
        id: String,
        options: crate::snapshots::RestoreOptions,
    },
    ExportSnapshot {
        project_id: String,
        id: String,
        dest: String,
    },
    PreviewImport {
        source: String,
    },
    ImportEnvironment {
        source: String,
        target: String,
        name: String,
    },
    CloneEnvironment {
        project_id: String,
        target: String,
        name: String,
        what: String,
    },
    BackupSettings,
    ListSettingsBackups,
    RestoreSettings {
        id: String,
    },
    ExportSites {
        hostnames: Vec<String>,
        options: crate::sitebundle::BundleOptions,
        dest: String,
        password: Option<String>,
    },
    PreviewSiteBundle {
        source: String,
    },
    ImportSites {
        source: String,
        password: Option<String>,
        on_conflict: crate::sitebundle::OnConflict,
        name: Option<String>,
        options: crate::snapshots::RestoreOptions,
    },
    ListTasks,
    CancelTask {
        id: String,
    },
    DismissTask {
        id: String,
    },
    ClearFinishedTasks,
    GetResourceLimits,
    SetResourceLimits {
        limits: crate::resources::ResourceLimits,
    },
    GetAutoBackup,
    SetAutoBackup {
        settings: crate::auto_backup::AutoBackupSettings,
    },
    SetSiteAutoBackup {
        hostname: String,
        site: crate::auto_backup::AutoBackupSiteSettings,
    },
    RunAutoBackup,
    ListTunnelProviders,
    ListTunnels,
    SaveTunnel {
        tunnel: crate::tunnel::TunnelConfig,
    },
    RemoveTunnel {
        id: String,
    },
    StartTunnel {
        id: String,
        confirm_exposure: bool,
    },
    StopTunnel {
        id: String,
    },
    CheckTunnel {
        id: String,
    },
    TunnelLog {
        id: String,
    },
    SetTunnelToken {
        provider: String,
        token: Option<String>,
    },
    SetTunnelPassword {
        id: String,
        password: Option<String>,
    },
    ListTunnelRequests {
        id: String,
    },
    ClearTunnelRequests {
        id: String,
    },
    ReplayTunnelRequest {
        id: String,
        request_id: u64,
    },
    SendTunnelTestRequest {
        id: String,
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: String,
    },
    GlobalSearch {
        query: String,
    },
    Doctor,
    DiagnoseProject {
        project_id: String,
    },
    PlanRepair {
        project_id: Option<String>,
    },
    ApplyRepair {
        project_id: Option<String>,
        ids: Vec<String>,
        confirm_destructive: bool,
    },
    GitStatus {
        project_id: String,
    },
    GitInit {
        project_id: String,
    },
    GitBranches {
        project_id: String,
    },
    GitCreateBranch {
        project_id: String,
        name: String,
        checkout: bool,
    },
    GitSwitchBranch {
        project_id: String,
        name: String,
    },
    GitDeleteBranch {
        project_id: String,
        name: String,
        force: bool,
    },
    GitStage {
        project_id: String,
        paths: Vec<String>,
    },
    GitUnstage {
        project_id: String,
        paths: Vec<String>,
    },
    GitDiscard {
        project_id: String,
        paths: Vec<String>,
    },
    GitCommit {
        project_id: String,
        message: String,
        amend: bool,
    },
    GitSync {
        project_id: String,
        action: String,
        remote: Option<String>,
    },
    GitDiff {
        project_id: String,
        path: String,
        staged: bool,
    },
    GitLog {
        project_id: String,
        limit: usize,
    },
    GitShow {
        project_id: String,
        hash: String,
    },
    GitAddRemote {
        project_id: String,
        name: String,
        url: String,
    },
    GitRemoveRemote {
        project_id: String,
        name: String,
    },
    GitStash {
        project_id: String,
        action: String,
        message: Option<String>,
        index: Option<u32>,
    },
    GitAddIgnore {
        project_id: String,
        template: String,
    },
    GitSetCredentials {
        host: String,
        username: String,
        token: Option<String>,
    },
    ListSshKeys,
    GitClone {
        url: String,
        target: String,
        branch: Option<String>,
        auth: Option<crate::git::GitAuth>,
        #[serde(default)]
        standalone: Option<bool>,
    },
    ListPlugins,
    InstallPlugin {
        source: String,
    },
    SetPluginEnabled {
        id: String,
        enabled: bool,
        approve: Vec<String>,
    },
    RemovePlugin {
        id: String,
    },
    PluginDetect {
        project_id: String,
    },
    ListCatalogSources,
    AddCatalogSource {
        name: String,
        url: String,
        public_key: String,
    },
    RemoveCatalogSource {
        id: String,
    },
    RefreshCatalogs {
        id: Option<String>,
    },
    InstallCatalogPlugin {
        source_id: String,
        plugin_id: String,
    },
    GetApiStatus,
    SetApiSettings {
        enabled: bool,
        port: u16,
        mode: String,
    },
    RotateApiToken,
    ClearApiToken,
    GetUpdaterStatus,
    SetUpdaterSettings {
        endpoint: String,
        public_key: String,
    },
    CheckUpdate,
    DownloadUpdate,
    InstallUpdate,
    GetShellMenu,
    InstallShellMenu,
    RemoveShellMenu,
    CheckNetwork {
        force: bool,
    },
    ExportSupportBundle {
        dest: String,
    },
    LoadOverview {
        project_id: String,
    },
    LoadReadScript {
        project_id: String,
        name: String,
    },
    LoadSaveScript {
        project_id: String,
        name: String,
        content: String,
    },
    LoadDeleteScript {
        project_id: String,
        name: String,
    },
    LoadListProfiles,
    LoadSaveProfile {
        profile: crate::loadtest::LoadProfile,
    },
    LoadDeleteProfile {
        id: String,
    },
    LoadGenerate {
        project_id: String,
        profile: crate::loadtest::LoadProfile,
        name: Option<String>,
    },
    LoadRun {
        project_id: String,
        script: String,
        target: Option<String>,
        confirm_public: bool,
        env: Vec<(String, String)>,
    },
    LoadStatus {
        run_id: String,
    },
    LoadStop {
        run_id: String,
    },
    LoadRuns {
        project_id: String,
    },
    LoadDeleteRun {
        project_id: String,
        run_id: String,
    },
    AiGetState,
    AiSaveSettings {
        enabled: bool,
        features: BTreeMap<String, String>,
    },
    AiSaveProvider {
        provider: crate::ai::AiProvider,
        api_key: Option<String>,
    },
    AiRemoveProvider {
        id: String,
    },
    AiDetectLocal,
    AiTest {
        provider_id: String,
    },
    AiModels {
        provider_id: String,
    },
    AiProbe {
        provider: crate::ai::AiProvider,
        api_key: Option<String>,
    },
    AiPreview {
        request: crate::ai::AiRequest,
    },
    AiStart {
        request: crate::ai::AiRequest,
        confirm_remote: bool,
    },
    AiJob {
        job_id: String,
    },
    AiCancel {
        job_id: String,
    },
    AiApply {
        actions: Vec<CoreCommand>,
        confirm_destructive: bool,
    },
    GetAppGuide {
        version: Option<String>,
    },
    RuntimeVersionsList {
        #[serde(default)]
        tool: Option<String>,
    },
    RuntimeVersionInstall {
        tool: String,
        version: String,
    },
    RuntimeInstallStatus {
        tool: String,
        version: String,
    },
    RuntimeDefaultSet {
        tool: String,
        version: String,
    },
    RuntimeDefaultClear {
        tool: String,
    },
    RuntimeVersionRemove {
        tool: String,
        version: String,
        #[serde(default)]
        remove_aliases: bool,
    },
    RuntimeAliasSet {
        name: String,
        tool: String,
        version: String,
    },
    RuntimeAliasRemove {
        name: String,
    },
    RuntimeAliasList,
    MigrateRuntimePatch {
        tool: String,
        old_version: String,
        new_version: String,
    },
    CheckRuntimeUsage {
        tool: String,
        version: String,
    },
    ReplaceRuntimePatch {
        tool: String,
        old_version: String,
        new_version: String,
        #[serde(default)]
        stop_running: bool,
    },
    RestartRuntimeUsers {
        tool: String,
        version: String,
    },
    ScanAppCache,
    CleanAppCache {
        item_ids: Vec<String>,
    },
    ListMcpClients,
    PreviewMcpClientSetup {
        client_id: String,
        #[serde(default)]
        include_token: bool,
    },
    ApplyMcpClientSetup {
        client_id: String,
        #[serde(default)]
        include_token: bool,
    },
    RemoveMcpClientSetup {
        client_id: String,
    },
}
