import { invoke } from '@tauri-apps/api/core'

export type VmTool = 'python' | 'node' | 'php'

export interface Diagnostic {
  problem: string
  cause: string
  fix?: string | null
}

export interface Shadow {
  dir: string
  tool: string
  alias_stub: boolean
}

export interface AliasStatus {
  name: string
  tool: string
  version: string
  broken: boolean
  warning?: string | null
}

export interface ComposerState {
  channel: string
  version: string
  sha256: string
}

export interface ComposerPhpInfo {
  version: string
  ini_dir?: string | null
  healthy: boolean
  phprc_override?: string | null
}

export interface PendingRemoval {
  tool: string
  version: string
  replaced_by?: string | null
}

export interface RunningProcess {
  pid: number
  name: string
  exe: string
}

export interface RuntimeUsage {
  running: RunningProcess[]
  sites: string[]
}

export interface PatchReplaceOutcome {
  tool: string
  old_version: string
  new_version: string
  removed: boolean
  pending_removal: boolean
  running: RunningProcess[]
  sites: string[]
  note?: string | null
  copied_items: string[]
  warnings: string[]
}

export interface PathStatus {
  defaults: Record<string, string | null>
  aliases: AliasStatus[]
  composer?: ComposerState | null
  composer_php?: ComposerPhpInfo | null
  phprc_warning?: string | null
  pending_removals?: PendingRemoval[]
  auto_delete_old_patches?: boolean
  path_ok: boolean
  system_priority: boolean
  shadowed: Shadow[]
  managed_dirs: string[]
}

export interface ToolListResponse {
  tool: VmTool
  installed: string[]
  available: string[]
  default: string | null
  aliases: AliasStatus[]
  composer?: ComposerState | null
  composer_php?: ComposerPhpInfo | null
  pip_installed?: boolean
}

export type InstallState =
  | 'downloading'
  | 'paused'
  | 'verifying'
  | 'extracting'
  | 'installed'
  | 'cancelled'
  | 'failed'

export type RuntimeEvent =
  | {
      kind: 'progress'
      id: string
      version: string
      state: InstallState
      downloaded: number
      total?: number | null
    }
  | { kind: 'installed'; id: string; version: string; path: string }
  | { kind: 'failed'; id: string; version: string; message: string }
  | { kind: 'cancelled'; id: string; version: string }

export const TOOL_META: Record<
  VmTool,
  { id: VmTool; label: string; exe: string; exampleCmd: string; runExample: string }
> = {
  python: {
    id: 'python',
    label: 'Python',
    exe: 'python.exe',
    exampleCmd: '-m venv .venv',
    runExample: 'olsc python@3.12 --version',
  },
  node: {
    id: 'node',
    label: 'Node.js',
    exe: 'node.exe',
    exampleCmd: 'app.js',
    runExample: 'olsc node@22 -v',
  },
  php: {
    id: 'php',
    label: 'PHP',
    exe: 'php.exe',
    exampleCmd: 'artisan serve',
    runExample: 'olsc php@8.3 -v',
  },
}

const RESERVED_WIN_NAMES = new Set([
  'con', 'prn', 'aux', 'nul',
  'com1', 'com2', 'com3', 'com4', 'com5', 'com6', 'com7', 'com8', 'com9',
  'lpt1', 'lpt2', 'lpt3', 'lpt4', 'lpt5', 'lpt6', 'lpt7', 'lpt8', 'lpt9',
])

const OWNED_NAMES = new Set([
  'php', 'python', 'python3', 'py', 'pip', 'pip3',
  'node', 'npm', 'npx', 'corepack', 'composer',
  'cmd', 'powershell', 'pwsh', 'olsc', 'ols',
])

const ALIAS_RE = /^[A-Za-z][A-Za-z0-9_-]{0,31}$/

/** Pure mirror of backend `alias::validate_name` for instant inline feedback. */
export function validateAliasName(raw: string): string | null {
  const name = raw.trim()
  if (!name) return 'Enter a command name.'
  if (!ALIAS_RE.test(name)) {
    return "Start with a letter, use only letters, numbers, '-' or '_' (max 32 characters)."
  }
  const lower = name.toLowerCase()
  if (RESERVED_WIN_NAMES.has(lower)) {
    return `"${name}" is a Windows reserved device name.`
  }
  if (OWNED_NAMES.has(lower)) {
    return `"${name}" is already owned by OLS or Windows. Add a version number (e.g. php83).`
  }
  return null
}

/** Suggest a default alias command name such as `php83`, `node22`, `py312`. */
export function suggestAliasName(tool: VmTool, version: string): string {
  const core = version.trim().replace(/^v/i, '').split('-')[0] ?? ''
  const digits = core
    .split('.')
    .filter((p) => p.length > 0 && /^\d+$/.test(p))
  if (tool === 'php') return `php${digits[0] ?? ''}${digits[1] ?? ''}`
  if (tool === 'node') return `node${digits[0] ?? ''}`
  return `py${digits[0] ?? ''}${digits[1] ?? ''}`
}

/**
 * Pick a unique, valid auto-alias name for `tool` + `version`, avoiding collisions
 * with existing `takenNames` (case-insensitive) and adding it to `takenNames`.
 */
export function pickAutoAliasName(
  tool: VmTool,
  version: string,
  takenNames: Set<string>,
): string {
  const core = version.trim().replace(/^v/i, '').split('-')[0] ?? ''
  const parts = core.split('.').filter((p) => p.length > 0 && /^\d+$/.test(p))
  const base = suggestAliasName(tool, version)
  const candidates = [base]
  if (tool === 'node' && parts[1]) {
    candidates.push(`node${parts[0]}${parts[1]}`)
    if (parts[2]) candidates.push(`node${parts[0]}${parts[1]}${parts[2]}`)
  } else if (parts[2]) {
    candidates.push(`${base}${parts[2]}`)
  }
  for (const c of candidates) {
    if (!takenNames.has(c.toLowerCase()) && validateAliasName(c) === null) {
      takenNames.add(c.toLowerCase())
      return c
    }
  }
  for (let n = 2; n < 100; n++) {
    const candidate = `${base}_${n}`
    if (!takenNames.has(candidate.toLowerCase()) && validateAliasName(candidate) === null) {
      takenNames.add(candidate.toLowerCase())
      return candidate
    }
  }
  return base
}

/** Compare two version strings numerically (descending-friendly when called as b, a). */
export function compareVersions(a: string, b: string): number {
  const parse = (v: string) => {
    const trimmed = v.trim().replace(/^v/i, '')
    const dash = trimmed.indexOf('-')
    const core = dash >= 0 ? trimmed.slice(0, dash) : trimmed
    const rev = dash >= 0 ? Number.parseInt(trimmed.slice(dash + 1), 10) || 0 : 0
    const parts = core.split('.').map((p) => Number.parseInt(p, 10) || 0)
    return { parts, rev }
  }
  const pa = parse(a)
  const pb = parse(b)
  const len = Math.max(pa.parts.length, pb.parts.length)
  for (let i = 0; i < len; i++) {
    const diff = (pa.parts[i] ?? 0) - (pb.parts[i] ?? 0)
    if (diff !== 0) return diff
  }
  return pa.rev - pb.rev
}

/** Branch key: major for Node.js, major.minor for Python and PHP. */
export function branchKey(tool: VmTool, version: string): string {
  const parts = version.trim().split('.')
  return tool === 'node'
    ? parts[0] ?? version
    : parts.length >= 2
      ? `${parts[0]}.${parts[1]}`
      : parts[0] ?? version
}

/**
 * Keep only the latest patched version per release line:
 * - Node.js: per major (`22.x`, `20.x`, `18.x`, ...)
 * - Python / PHP: per major.minor (`8.4.x`, `8.3.x`, `3.12.x`, ...)
 * Sorted newest first.
 */
export function filterLatestPatchPerBranch(tool: VmTool, versions: string[]): string[] {
  const byBranch = new Map<string, string>()
  for (const v of versions) {
    const key = branchKey(tool, v)
    const current = byBranch.get(key)
    if (!current || compareVersions(v, current) > 0) {
      byBranch.set(key, v)
    }
  }
  return Array.from(byBranch.values()).sort((a, b) => compareVersions(b, a))
}

/**
 * Map each installed version to the newest available patch in its same release line
 * (when strictly newer than the installed version).
 */
export function findPatchUpdates(
  tool: VmTool,
  installed: string[],
  available: string[],
): Record<string, string> {
  const latestAvail = new Map<string, string>()
  for (const v of available) {
    const key = branchKey(tool, v)
    const cur = latestAvail.get(key)
    if (!cur || compareVersions(v, cur) > 0) {
      latestAvail.set(key, v)
    }
  }
  const updates: Record<string, string> = {}
  for (const inst of installed) {
    const key = branchKey(tool, inst)
    const newest = latestAvail.get(key)
    if (newest && compareVersions(newest, inst) > 0) {
      updates[inst] = newest
    }
  }
  return updates
}

/**
 * Find older installed patches in the same release line when a newer patch of that
 * same line is already installed (e.g. `8.5.13` and `8.5.12-1` superseded by `8.5.14`).
 */
export function findSupersededInstalled(
  tool: VmTool,
  installed: string[],
): { oldVersion: string; targetVersion: string }[] {
  const newestByBranch = new Map<string, string>()
  for (const v of installed) {
    const key = branchKey(tool, v)
    const cur = newestByBranch.get(key)
    if (!cur || compareVersions(v, cur) > 0) {
      newestByBranch.set(key, v)
    }
  }
  return installed
    .map((v) => {
      const target = newestByBranch.get(branchKey(tool, v))
      return target && compareVersions(target, v) > 0
        ? { oldVersion: v, targetVersion: target }
        : null
    })
    .filter((item): item is { oldVersion: string; targetVersion: string } => item !== null)
    .sort((a, b) => compareVersions(b.oldVersion, a.oldVersion))
}

/** Convert an unknown Tauri rejection into a structured `Diagnostic`. */
export function parseDiagnostic(err: unknown): Diagnostic {
  if (err && typeof err === 'object' && 'problem' in err && 'cause' in err) {
    const d = err as Diagnostic
    return { problem: String(d.problem), cause: String(d.cause), fix: d.fix ?? null }
  }
  return {
    problem: 'Operation failed.',
    cause: err instanceof Error ? err.message : String(err),
    fix: null,
  }
}

export interface CacheFileEntry {
  name: string
  bytes: number
}

export interface CacheItem {
  id: string
  label: string
  description: string
  bytes: number
  files: number
  default_selected: boolean
  entries?: CacheFileEntry[]
}

export interface CacheScanReport {
  items: CacheItem[]
  total_bytes: number
}

export interface CacheCleanReport {
  freed_bytes: number
  removed_files: number
  warnings: string[]
}

export interface VmRuntimeEntry {
  id: string
  name: string
  description: string
  source: 'core' | 'official' | 'ols' | 'local' | 'custom'
  enabled: boolean
  removable: boolean
  author: string
  plugin_version: string
  versions: string[]
  installed: string[]
  raw_yaml?: string | null
}

export const vmApi = {
  status: () => invoke<PathStatus>('vm_status'),
  list: (tool: VmTool) => invoke<ToolListResponse>('vm_list', { tool }),
  refresh: (tool: VmTool) => invoke<void>('vm_refresh', { tool }),
  install: (tool: VmTool, version: string) => invoke<void>('vm_install', { tool, version }),
  pause: (tool: VmTool, version: string, paused: boolean) =>
    invoke<void>('vm_pause', { tool, version, paused }),
  cancel: (tool: VmTool, version: string) => invoke<void>('vm_cancel', { tool, version }),
  setDefault: (tool: VmTool, version: string) =>
    invoke<PathStatus>('vm_set_default', { tool, version }),
  clearDefault: (tool: VmTool) => invoke<PathStatus>('vm_clear_default', { tool }),
  remove: (tool: VmTool, version: string, removeAliases: boolean) =>
    invoke<PathStatus>('vm_remove', { tool, version, removeAliases }),
  aliasSet: (name: string, tool: VmTool, version: string) =>
    invoke<PathStatus>('vm_alias_set', { name, tool, version }),
  aliasRemove: (name: string) => invoke<PathStatus>('vm_alias_remove', { name }),
  aliasList: () => invoke<AliasStatus[]>('vm_alias_list'),
  systemPriority: (apply: boolean) => invoke<PathStatus>('vm_system_priority', { apply }),
  clearSystemPhprc: () => invoke<PathStatus>('vm_clear_system_phprc'),
  revertAll: () => invoke<PathStatus>('vm_revert_all'),
  repairPath: () => invoke<PathStatus>('vm_repair_path'),
  installPip: (version: string) => invoke<void>('vm_install_pip', { version }),
  migratePatch: (tool: VmTool, oldVersion: string, newVersion: string) =>
    invoke<{ copied_items: string[]; warnings: string[] }>('vm_migrate_patch', {
      tool,
      oldVersion,
      newVersion,
    }),
  checkRuntimeUsage: (tool: VmTool, version: string) =>
    invoke<RuntimeUsage>('vm_check_runtime_usage', { tool, version }),
  replacePatch: (tool: VmTool, oldVersion: string, newVersion: string, stopRunning = false) =>
    invoke<PatchReplaceOutcome>('vm_replace_patch', {
      tool,
      oldVersion,
      newVersion,
      stopRunning,
    }),
  restartRuntimeUsers: (tool: VmTool, version: string) =>
    invoke<string[]>('vm_restart_runtime_users', { tool, version }),
  scanCache: () => invoke<CacheScanReport>('vm_scan_cache'),
  cleanCache: (itemIds: string[]) => invoke<CacheCleanReport>('vm_clean_cache', { itemIds }),
  pluginsList: () => invoke<VmRuntimeEntry[]>('vm_plugins_list'),
  pluginSetEnabled: (id: string, enabled: boolean) =>
    invoke<VmRuntimeEntry[]>('vm_plugin_set_enabled', { id, enabled }),
  pluginAddYaml: (yaml: string) => invoke<VmRuntimeEntry>('vm_plugin_add_yaml', { yaml }),
  pluginAddLocal: (params: {
    id: string
    name: string
    version: string
    binDir: string
    binary: string
  }) => invoke<VmRuntimeEntry>('vm_plugin_add_local', params),
  pluginRemove: (id: string) => invoke<VmRuntimeEntry[]>('vm_plugin_remove', { id }),
  pluginInstallVersion: (pluginId: string, version: string) =>
    invoke<string>('vm_plugin_install_version', { pluginId, version }),
  pluginRemoveVersion: (pluginId: string, version: string) =>
    invoke<void>('vm_plugin_remove_version', { pluginId, version }),
  openFolder: () => invoke<void>('vm_open_folder'),
  getTheme: () => invoke<unknown>('vm_get_theme'),
  getMcpWrite: () => invoke<boolean>('vm_get_mcp_write'),
  setMcpWrite: (enabled: boolean) => invoke<void>('vm_set_mcp_write', { enabled }),
  setAutoDeleteOldPatches: (enabled: boolean) =>
    invoke<PathStatus>('vm_set_auto_delete_old_patches', { enabled }),
  getCloseToTray: () => invoke<boolean>('vm_get_close_to_tray'),
  setCloseToTray: (enabled: boolean) => invoke<void>('vm_set_close_to_tray', { enabled }),
}
