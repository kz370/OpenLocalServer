import { CheckCircle2, Loader2, Puzzle, Settings as SettingsIcon, ShieldAlert, X } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'

import { GlobalAuroraBackground } from '@/components/layout/GlobalAuroraBackground'
import { PatchReplaceDialog, type PatchReplacePrompt } from '@/components/PatchReplaceDialog'
import { TechIcon } from '@/components/TechIcon'
import { Button } from '@/components/ui/button'
import { backgroundSuitsMode } from '@/lib/theme/background'
import { cn } from '@/lib/utils'
import {
  findPatchUpdates,
  parseDiagnostic,
  TOOL_META,
  vmApi,
  type CacheScanReport,
  type Diagnostic,
  type PathStatus,
  type RuntimeEvent,
  type ToolListResponse,
  type VmRuntimeEntry,
  type VmTool,
} from './api'
import { AddPluginDialog } from './components/AddPluginDialog'
import { CleanCacheDialog } from './components/CleanCacheDialog'
import { SystemPriorityDialog } from './components/SystemPriorityDialog'
import { VmTitlebar } from './components/VmTitlebar'
import vmIcon from './vm-icon.png'
import type { ActiveInstall } from './components/InstallProgress'
import { OlsToolPage } from './OlsToolPage'
import { PluginsPage } from './PluginsPage'
import { PluginToolPage } from './PluginToolPage'
import { SettingsPage } from './SettingsPage'
import { ToolPage } from './ToolPage'
import { useVmTheme } from './useVmTheme'

type VmView = VmTool | 'plugins' | 'settings' | `plugin:${string}`

const TOOLS: { id: VmTool; label: string }[] = [
  { id: 'python', label: 'Python' },
  { id: 'node', label: 'Node.js' },
  { id: 'php', label: 'PHP' },
]

const VM_SNAPSHOT_KEY = 'ols-vm-snapshot-v1'

function vmNavBtnClass(active: boolean): string {
  return cn(
    'group relative flex w-full cursor-pointer items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm font-medium transition-all duration-150',
    active
      ? 'border border-primary/70 bg-gradient-to-r from-primary/15 via-primary/5 to-transparent font-semibold text-foreground shadow-xs dark:border-primary/80 dark:from-primary/20 dark:via-primary/5 dark:to-transparent dark:text-white dark:shadow-[0_0_15px_var(--ring)]'
      : 'border border-transparent text-sidebar-foreground/75 hover:bg-sidebar-accent/50 hover:text-sidebar-foreground',
  )
}

function VmNavActivePill() {
  return (
    <span
      aria-hidden="true"
      className="absolute top-1.5 bottom-1.5 left-0 w-1 rounded-r-full bg-primary shadow-[0_0_8px_var(--primary)]"
    />
  )
}

interface VmSnapshot {
  status?: PathStatus | null
  lists?: Partial<Record<VmTool, ToolListResponse>>
  pluginEntries?: VmRuntimeEntry[]
  mcpWrite?: boolean
  closeToTray?: boolean
  lastTool?: VmTool
}

function readVmSnapshot(): VmSnapshot {
  try {
    const raw = localStorage.getItem(VM_SNAPSHOT_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw) as VmSnapshot
    return parsed && typeof parsed === 'object' ? parsed : {}
  } catch {
    return {}
  }
}

function writeVmSnapshot(next: VmSnapshot) {
  try {
    localStorage.setItem(VM_SNAPSHOT_KEY, JSON.stringify(next))
  } catch {
    // ignore storage quota or privacy errors
  }
}

export function VersionManagerWindow() {
  const vmTheme = useVmTheme()
  const isGradient =
    vmTheme.options.background.type === 'gradient' &&
    backgroundSuitsMode(vmTheme.options.background, vmTheme.mode)

  const initialSnap = useRef<VmSnapshot>(readVmSnapshot()).current
  const [activeView, setActiveView] = useState<VmView>(initialSnap.lastTool ?? 'php')
  const [lastTool, setLastTool] = useState<VmTool>(initialSnap.lastTool ?? 'php')
  const [status, setStatus] = useState<PathStatus | null>(initialSnap.status ?? null)
  const [lists, setLists] = useState<Partial<Record<VmTool, ToolListResponse>>>(
    initialSnap.lists ?? {},
  )
  const [activeInstalls, setActiveInstalls] = useState<Record<string, ActiveInstall>>({})
  const [mcpWrite, setMcpWrite] = useState(initialSnap.mcpWrite ?? true)
  const [pluginEntries, setPluginEntries] = useState<VmRuntimeEntry[]>(
    initialSnap.pluginEntries ?? [],
  )
  const [addPluginOpen, setAddPluginOpen] = useState(false)
  const [confirmRemovePlugin, setConfirmRemovePlugin] = useState<VmRuntimeEntry | null>(null)
  const [autoUpdate, setAutoUpdate] = useState<boolean>(() => {
    try {
      return localStorage.getItem('ols-vm-auto-update') === 'true'
    } catch {
      return false
    }
  })
  const [closeToTray, setCloseToTray] = useState(initialSnap.closeToTray ?? false)
  const autoUpdatedTools = useRef<Partial<Record<VmTool, boolean>>>({})
  const [busyLabel, setBusyLabel] = useState<string | null>(null)
  const [busyRows, setBusyRows] = useState<Record<string, boolean>>({})
  const [refreshing, setRefreshing] = useState(false)
  const autoRefreshed = useRef<Partial<Record<VmTool, boolean>>>({})
  const pendingUpdates = useRef<
    Record<
      string,
      {
        tool: VmTool
        oldVersion: string
        aliases: string[]
        wasDefault: boolean
        stopRunning?: boolean
      }[]
    >
  >({})
  const [patchPrompt, setPatchPrompt] = useState<{
    prompt: PatchReplacePrompt
    tool: VmTool
    remainingUpdates: {
      oldVersion: string
      newVersion: string
      aliasNames: string[]
      wasDefault: boolean
    }[]
    cleanupItems?: {
      oldVersion: string
      targetVersion: string
      aliasNames: string[]
      wasDefault: boolean
    }[]
  } | null>(null)
  const [restartOffer, setRestartOffer] = useState<{
    tool: VmTool
    version: string
    sites: string[]
  } | null>(null)
  const [error, setError] = useState<Diagnostic | null>(null)
  const [toast, setToast] = useState<string | null>(null)
  const [showSysDialog, setShowSysDialog] = useState(false)
  const [confirmRevertAll, setConfirmRevertAll] = useState(false)
  const [cacheDialogOpen, setCacheDialogOpen] = useState(false)
  const [cacheScanning, setCacheScanning] = useState(false)
  const [cacheReport, setCacheReport] = useState<CacheScanReport | null>(null)
  const [confirmRemove, setConfirmRemove] = useState<{
    tool: VmTool
    version: string
    aliases: string[]
  } | null>(null)
  const [confirmDefault, setConfirmDefault] = useState<{
    tool: VmTool
    version: string
  } | null>(null)
  const [confirmClearDefault, setConfirmClearDefault] = useState<VmTool | null>(null)
  const [confirmRemoveAlias, setConfirmRemoveAlias] = useState<{
    name: string
    tool: VmTool
  } | null>(null)
  const [confirmResetAliases, setConfirmResetAliases] = useState<{
    tool: VmTool
    names: string[]
  } | null>(null)

  const busy = busyLabel !== null
  const activeTool: VmTool =
    activeView === 'python' || activeView === 'node' || activeView === 'php'
      ? activeView
      : lastTool
  const activePluginId = activeView.startsWith('plugin:') ? activeView.slice(7) : null
  const activePlugin = activePluginId
    ? pluginEntries.find((p) => p.id === activePluginId) ?? null
    : null
  const isCoreEnabled = (id: VmTool) =>
    pluginEntries.length === 0 ||
    pluginEntries.find((e) => e.id === id)?.enabled !== false
  const enabledPlugins = pluginEntries.filter((e) => e.source !== 'core' && e.enabled)

  const showToast = useCallback((msg: string) => {
    setToast(msg)
    setTimeout(() => setToast((prev) => (prev === msg ? null : prev)), 3500)
  }, [])

  const loadAll = useCallback(async (tool: VmTool) => {
    try {
      const [st, list, mcp, tray, plugins] = await Promise.all([
        vmApi.status(),
        vmApi.list(tool),
        vmApi.getMcpWrite(),
        vmApi.getCloseToTray(),
        vmApi.pluginsList(),
      ])
      setStatus(st)
      setLists((prev) => {
        const nextLists = { ...prev, [tool]: list }
        writeVmSnapshot({
          status: st,
          lists: nextLists,
          pluginEntries: plugins,
          mcpWrite: mcp,
          closeToTray: tray,
          lastTool: tool,
        })
        return nextLists
      })
      setMcpWrite(mcp)
      setCloseToTray(tray)
      setPluginEntries(plugins)
    } catch (err) {
      setError(parseDiagnostic(err))
    }
  }, [])

  useEffect(() => {
    void loadAll(activeTool)
  }, [activeTool, loadAll])

  const startUpdatesWithPlan = useCallback(
    (
      tool: VmTool,
      updates: { oldVersion: string; newVersion: string; aliasNames: string[]; wasDefault: boolean }[],
      stopVersion?: string,
    ) => {
      if (updates.length === 0) return
      const uniqueTargets: string[] = []
      for (const u of updates) {
        const key = `${tool}@${u.newVersion}`
        const list = pendingUpdates.current[key] ?? []
        const existing = list.find((item) => item.oldVersion === u.oldVersion)
        if (existing) {
          if (stopVersion === u.oldVersion) existing.stopRunning = true
        } else {
          list.push({
            tool,
            oldVersion: u.oldVersion,
            aliases: u.aliasNames,
            wasDefault: u.wasDefault,
            stopRunning: stopVersion === u.oldVersion,
          })
          // Keep newest old patch first so migrate_patch preserves the latest user config.
          list.sort((a, b) =>
            b.oldVersion.localeCompare(a.oldVersion, undefined, { numeric: true }),
          )
        }
        pendingUpdates.current[key] = list
        if (!uniqueTargets.includes(u.newVersion)) {
          uniqueTargets.push(u.newVersion)
        }
      }
      const label =
        updates.length === 1
          ? `Starting update ${TOOL_META[tool].label} ${updates[0].oldVersion} → ${updates[0].newVersion}…`
          : `Starting ${uniqueTargets.length} ${TOOL_META[tool].label} patch update(s)…`
      void runAction(label, async () => {
        for (const targetVersion of uniqueTargets) {
          await vmApi.install(tool, targetVersion)
        }
      })
    },
    [],
  )

  const runUpdates = useCallback(
    (
      tool: VmTool,
      updates: { oldVersion: string; newVersion: string; aliasNames: string[]; wasDefault: boolean }[],
      skipRunningCheck = false,
    ) => {
      if (updates.length === 0) return
      if (skipRunningCheck) {
        startUpdatesWithPlan(tool, updates)
        return
      }
      void (async () => {
        for (const u of updates) {
          try {
            const usage = await vmApi.checkRuntimeUsage(tool, u.oldVersion)
            if (usage.running.length > 0) {
              setPatchPrompt({
                tool,
                prompt: {
                  toolLabel: TOOL_META[tool].label,
                  oldVersion: u.oldVersion,
                  newVersion: u.newVersion,
                  running: usage.running,
                  sites: usage.sites,
                },
                remainingUpdates: updates,
              })
              return
            }
          } catch {
            // If usage check fails, proceed safely — replacePatch still checks before deleting.
          }
        }
        startUpdatesWithPlan(tool, updates)
      })()
    },
    [startUpdatesWithPlan],
  )

  const runCleanupOlderPatches = useCallback(
    async (
      tool: VmTool,
      items: {
        oldVersion: string
        targetVersion: string
        aliasNames: string[]
        wasDefault: boolean
      }[],
      stopVersion?: string,
    ) => {
      if (items.length === 0) return
      if (!stopVersion) {
        for (const item of items) {
          try {
            const usage = await vmApi.checkRuntimeUsage(tool, item.oldVersion)
            if (usage.running.length > 0) {
              setPatchPrompt({
                tool,
                prompt: {
                  toolLabel: TOOL_META[tool].label,
                  oldVersion: item.oldVersion,
                  newVersion: item.targetVersion,
                  running: usage.running,
                  sites: usage.sites,
                  cleanupOnly: true,
                },
                remainingUpdates: [],
                cleanupItems: items,
              })
              return
            }
          } catch {
            // Fall through to replacePatch which also checks live processes.
          }
        }
      }
      await runAction(
        `Cleaning up ${items.length} older ${TOOL_META[tool].label} patch(es)…`,
        async () => {
          const removed: string[] = []
          const kept: string[] = []
          const failed: string[] = []
          for (const item of items) {
            try {
              const outcome = await vmApi.replacePatch(
                tool,
                item.oldVersion,
                item.targetVersion,
                stopVersion === item.oldVersion,
              )
              if (outcome.removed) {
                removed.push(item.oldVersion)
              } else if (outcome.pending_removal) {
                kept.push(item.oldVersion)
              }
            } catch (err) {
              const d = parseDiagnostic(err)
              failed.push(`${item.oldVersion}: ${d.problem}`)
            }
          }
          await loadAll(tool)
          if (removed.length > 0) {
            showToast(
              `Removed older ${TOOL_META[tool].label} patch(es): ${removed.join(', ')}.`,
            )
          } else if (kept.length > 0) {
            showToast(
              `Kept ${TOOL_META[tool].label} ${kept.join(', ')} (marked Pending removal until stopped).`,
            )
          }
          if (failed.length > 0) {
            setError({
              problem: `Some older ${TOOL_META[tool].label} patches could not be removed.`,
              cause: failed.join(' · '),
              fix: 'Stop any site or process using those versions, then try again.',
            })
          }
        },
      )
    },
    [loadAll, showToast],
  )

  // Auto-update patches when enabled (off by default).
  useEffect(() => {
    if (!autoUpdate || activeView === 'settings') return
    const current = lists[activeTool]
    if (!current || current.available.length === 0 || autoUpdatedTools.current[activeTool]) return
    const patchUpdates = findPatchUpdates(activeTool, current.installed, current.available)
    const entries = Object.entries(patchUpdates).map(([oldVersion, newVersion]) => ({
      oldVersion,
      newVersion,
      aliasNames: current.aliases.filter((a) => a.version === oldVersion).map((a) => a.name),
      wasDefault: current.default === oldVersion,
    }))
    if (entries.length > 0) {
      autoUpdatedTools.current[activeTool] = true
      // Auto-update never prompts or stops running services; kept old patches become "Pending removal".
      runUpdates(activeTool, entries, true)
    }
  }, [autoUpdate, activeTool, activeView, lists, runUpdates])

  // Auto-scan app cache when viewing Settings so "Clean cache…" disables when nothing is left.
  useEffect(() => {
    if (activeView !== 'settings') return
    setCacheScanning(true)
    void vmApi
      .scanCache()
      .then((r) => setCacheReport(r))
      .catch(() => undefined)
      .finally(() => setCacheScanning(false))
  }, [activeView])

  // Auto-refresh the online catalog once per core tool when opened (quietly if offline),
  // even when cached/built-in available versions are already shown.
  useEffect(() => {
    if (activeView !== 'python' && activeView !== 'node' && activeView !== 'php') return
    if (autoRefreshed.current[activeTool]) return
    autoRefreshed.current[activeTool] = true
    setRefreshing(true)
    void vmApi
      .refresh(activeTool)
      .then(() => loadAll(activeTool))
      .catch(() => {
        // Stay quiet if offline; user can retry with Refresh button.
      })
      .finally(() => setRefreshing(false))
  }, [activeTool, activeView, loadAll])

  // Live sync on window focus and external state.json changes (MCP / CLI).
  useEffect(() => {
    const onFocus = () => {
      void loadAll(activeTool)
    }
    window.addEventListener('focus', onFocus)

    let unlistenState: (() => void) | undefined
    void listen('ols:vm-state-changed', () => {
      void loadAll(activeTool)
    })
      .then((fn) => {
        unlistenState = fn
      })
      .catch(() => undefined)

    return () => {
      window.removeEventListener('focus', onFocus)
      unlistenState?.()
    }
  }, [activeTool, loadAll])

  // Live install progress events from RuntimeManager.
  useEffect(() => {
    let unlisten: (() => void) | undefined
    void listen<RuntimeEvent>('ols:vm-runtime-event', (event) => {
      const evt = event.payload
      const key = `${evt.id}@${evt.version}`
      if (evt.kind === 'progress') {
        setActiveInstalls((prev) => ({
          ...prev,
          [key]: {
            state: evt.state,
            downloaded: evt.downloaded,
            total: evt.total,
          },
        }))
      } else if (evt.kind === 'installed') {
        setActiveInstalls((prev) => {
          const next = { ...prev }
          delete next[key]
          return next
        })
        const replacements = pendingUpdates.current[key]
        if (replacements && replacements.length > 0) {
          delete pendingUpdates.current[key]
          void (async () => {
            const targetTool = replacements[0].tool
            const removed: string[] = []
            const kept: string[] = []
            const notes: string[] = []
            const warnings: string[] = []
            let restartSites: string[] = []
            try {
              for (const replacement of replacements) {
                const outcome = await vmApi.replacePatch(
                  replacement.tool,
                  replacement.oldVersion,
                  evt.version,
                  Boolean(replacement.stopRunning),
                )
                if (outcome.removed) {
                  removed.push(replacement.oldVersion)
                } else if (outcome.pending_removal) {
                  kept.push(replacement.oldVersion)
                  if (outcome.note) warnings.push(outcome.note)
                }
                if (outcome.sites.length > 0 && outcome.pending_removal) {
                  restartSites = Array.from(new Set([...restartSites, ...outcome.sites]))
                }
                for (const item of outcome.copied_items) {
                  if (!notes.includes(item)) notes.push(item)
                }
                warnings.push(...outcome.warnings)
              }
              const note = notes.length > 0 ? ` (kept ${notes.join(', ')})` : ''
              if (removed.length > 0 && kept.length === 0) {
                showToast(`Updated ${evt.id} ${removed.join(', ')} → ${evt.version}${note}.`)
              } else if (kept.length > 0) {
                showToast(
                  `Installed ${evt.id} ${evt.version}${note}. ${kept.join(', ')} kept as Pending removal until stopped.`,
                )
                if (targetTool === 'php') {
                  setRestartOffer({ tool: 'php', version: evt.version, sites: restartSites })
                }
              }
              if (warnings.length > 0) {
                setError({
                  problem: `Update completed with notices for ${evt.id} ${evt.version}.`,
                  cause: warnings.join('; '),
                  fix: 'Check running processes or PHP settings if needed.',
                })
              }
            } catch (err) {
              setError(parseDiagnostic(err))
            } finally {
              await loadAll(targetTool)
            }
          })()
        } else {
          showToast(`${evt.id} ${evt.version} installed.`)
          void loadAll(activeTool)
        }
      } else if (evt.kind === 'failed') {
        setActiveInstalls((prev) => {
          const next = { ...prev }
          delete next[key]
          return next
        })
        setError({
          problem: `Failed to install ${evt.id} ${evt.version}.`,
          cause: evt.message,
          fix: 'Check your connection and retry.',
        })
      } else if (evt.kind === 'cancelled') {
        setActiveInstalls((prev) => {
          const next = { ...prev }
          delete next[key]
          return next
        })
        showToast(`Cancelled ${evt.id} ${evt.version}.`)
      }
    })
      .then((fn) => {
        unlisten = fn
      })
      .catch(() => undefined)

    return () => unlisten?.()
  }, [activeTool, loadAll, showToast])

  const runAction = async (label: string, fn: () => Promise<void>) => {
    setBusyLabel(label)
    setError(null)
    try {
      await fn()
    } catch (err) {
      setError(parseDiagnostic(err))
    } finally {
      setBusyLabel(null)
    }
  }

  const handleRemoveConfirmed = async (tool: VmTool, version: string, removeAliases: boolean) => {
    await runAction(`Removing ${TOOL_META[tool].label} ${version}…`, async () => {
      const st = await vmApi.remove(tool, version, removeAliases)
      setStatus(st)
      await loadAll(tool)
      showToast(`Removed ${TOOL_META[tool].label} ${version}.`)
    })
    setConfirmRemove(null)
  }

  return (
    <div className="vm-window-enter relative isolate flex h-screen flex-col overflow-hidden text-foreground">
      <GlobalAuroraBackground
        backgroundType={vmTheme.options.background.type}
        presetId={vmTheme.preset.id}
      />
      <VmTitlebar isGradient={isGradient} />
      <div className="relative z-10 flex min-h-0 flex-1">
        <aside
          className={cn(
            'flex w-48 shrink-0 flex-col border-r border-sidebar-border p-3 text-sidebar-foreground backdrop-blur-xl transition-colors duration-300',
            isGradient ? 'bg-sidebar/40' : 'bg-sidebar/85',
          )}
        >
          <div className="mb-4 flex items-center gap-2 px-2 pt-1">
            <img src={vmIcon} alt="" className="size-5 shrink-0 rounded-full" aria-hidden />
            <p className="text-sm font-semibold tracking-tight">Version Manager</p>
          </div>
          <nav className="flex flex-col gap-1" aria-label="Runtimes">
            {TOOLS.filter(({ id }) => isCoreEnabled(id)).map(({ id, label }) => {
              const active = activeView === id
              return (
                <button
                  key={id}
                  type="button"
                  aria-current={active ? 'page' : undefined}
                  onClick={() => {
                    setLastTool(id)
                    setActiveView(id)
                  }}
                  className={vmNavBtnClass(active)}
                >
                  {active && <VmNavActivePill />}
                  <TechIcon id={id} className="size-4 shrink-0 transition-transform duration-150 group-hover:scale-105" />
                  {label}
                </button>
              )
            })}
            {enabledPlugins.map((p) => {
              const viewKey: VmView = `plugin:${p.id}`
              const active = activeView === viewKey
              return (
                <button
                  key={p.id}
                  type="button"
                  aria-current={active ? 'page' : undefined}
                  onClick={() => setActiveView(viewKey)}
                  className={vmNavBtnClass(active)}
                >
                  {active && <VmNavActivePill />}
                  <TechIcon id={p.id} className="size-4 shrink-0 transition-transform duration-150 group-hover:scale-105" />
                  <span className="truncate">{p.name}</span>
                </button>
              )
            })}
          </nav>

          <div className="mt-auto flex flex-col gap-1 border-t border-sidebar-border/60 pt-2">
            <button
              type="button"
              aria-current={activeView === 'plugins' ? 'page' : undefined}
              onClick={() => setActiveView('plugins')}
              className={vmNavBtnClass(activeView === 'plugins')}
            >
              {activeView === 'plugins' && <VmNavActivePill />}
              <Puzzle className="size-4 shrink-0 transition-transform duration-150 group-hover:scale-105" />
              Plugins
            </button>
            <button
              type="button"
              aria-current={activeView === 'settings' ? 'page' : undefined}
              onClick={() => setActiveView('settings')}
              className={vmNavBtnClass(activeView === 'settings')}
            >
              {activeView === 'settings' && <VmNavActivePill />}
              <SettingsIcon className="size-4 shrink-0 transition-transform duration-150 group-hover:scale-105" />
              Settings
            </button>
          </div>
        </aside>

        <main className="flex min-w-0 flex-1 flex-col overflow-hidden">
          {activeView === 'plugins' ? (
            <PluginsPage
              entries={pluginEntries}
              busy={busy}
              onToggleEnabled={(id, enabled) => {
                void runAction(
                  `${enabled ? 'Enabling' : 'Disabling'} ${id}…`,
                  async () => {
                    const updated = await vmApi.pluginSetEnabled(id, enabled)
                    setPluginEntries(updated)
                    if (!enabled && activeView === `plugin:${id}`) {
                      setActiveView('plugins')
                    }
                    showToast(`${id} ${enabled ? 'enabled' : 'disabled'}.`)
                  },
                )
              }}
              onOpenAdd={() => setAddPluginOpen(true)}
              onRequestRemove={(entry) => setConfirmRemovePlugin(entry)}
            />
          ) : activePlugin ? (
            activePlugin.source === 'ols' ? (
              <OlsToolPage
                key={activePlugin.id}
                entry={activePlugin}
                activeInstalls={activeInstalls}
                busy={busy}
                onError={(d) => setError(d)}
                onToast={(msg) => showToast(msg)}
                onPauseToggle={(id, ver, paused) =>
                  void vmApi
                    .pause(id as VmTool, ver, paused)
                    .catch((e) => setError(parseDiagnostic(e)))
                }
                onCancelInstall={(id, ver) =>
                  void vmApi
                    .cancel(id as VmTool, ver)
                    .catch((e) => setError(parseDiagnostic(e)))
                }
              />
            ) : (
              <PluginToolPage
                key={activePlugin.id}
                entry={activePlugin}
                busy={busy}
                onToast={(msg) => showToast(msg)}
                onInstall={(ver) => {
                  void runAction(
                    `Downloading & verifying ${activePlugin.name} ${ver}…`,
                    async () => {
                      await vmApi.pluginInstallVersion(activePlugin.id, ver)
                      const updated = await vmApi.pluginsList()
                      setPluginEntries(updated)
                      showToast(`Installed ${activePlugin.name} ${ver}.`)
                    },
                  )
                }}
                onRemove={(ver) => {
                  void runAction(`Removing ${activePlugin.name} ${ver}…`, async () => {
                    await vmApi.pluginRemoveVersion(activePlugin.id, ver)
                    const updated = await vmApi.pluginsList()
                    setPluginEntries(updated)
                    showToast(`Removed ${activePlugin.name} ${ver}.`)
                  })
                }}
              />
            )
          ) : activeView === 'settings' ? (
            <SettingsPage
              status={status}
              mcpWrite={mcpWrite}
              busy={busy}
              onToggleMcpWrite={(next) => {
                setMcpWrite(next)
                void runAction('Saving AI (MCP) permission…', async () => {
                  try {
                    await vmApi.setMcpWrite(next)
                    showToast(
                      next
                        ? 'AI tools (MCP) can now change versions.'
                        : 'AI tools (MCP) are now read-only.',
                    )
                  } catch (e) {
                    setMcpWrite(!next)
                    throw e
                  }
                })
              }}
              autoUpdate={autoUpdate}
              onToggleAutoUpdate={(next) => {
                setAutoUpdate(next)
                autoUpdatedTools.current = {}
                try {
                  localStorage.setItem('ols-vm-auto-update', String(next))
                } catch {
                  // ignore storage errors
                }
                showToast(
                  next
                    ? 'Auto-update enabled for patch versions.'
                    : 'Auto-update turned off.',
                )
              }}
              closeToTray={closeToTray}
              onToggleCloseToTray={(next) => {
                setCloseToTray(next)
                void runAction('Saving tray preference…', async () => {
                  try {
                    await vmApi.setCloseToTray(next)
                    showToast(
                      next
                        ? 'Closing Version Manager will minimize it to the tray.'
                        : 'Closing Version Manager will exit.',
                    )
                  } catch (e) {
                    setCloseToTray(!next)
                    throw e
                  }
                })
              }}
              onOpenSystemPriority={() => setShowSysDialog(true)}
              onRevertAllPath={() => setConfirmRevertAll(true)}
              onRepairPath={() =>
                void runAction('Adding OLS to Windows PATH…', async () => {
                  const st = await vmApi.repairPath()
                  setStatus(st)
                  showToast('Added OLS to Windows PATH. Open a new terminal to apply.')
                })
              }
              cacheReport={cacheReport}
              cacheScanning={cacheScanning}
              onOpenCleanCache={() => {
                if (cacheReport && cacheReport.total_bytes === 0) {
                  showToast('Cache is already clean — nothing to remove.')
                  return
                }
                setCacheDialogOpen(true)
                setCacheScanning(true)
                void vmApi
                  .scanCache()
                  .then((r) => {
                    setCacheReport(r)
                    if (r.total_bytes === 0) {
                      setCacheDialogOpen(false)
                      showToast('Cache is already clean — nothing to remove.')
                    }
                  })
                  .catch((e) => setError(parseDiagnostic(e)))
                  .finally(() => setCacheScanning(false))
              }}
              onOpenFolder={() =>
                void vmApi.openFolder().catch((e) => setError(parseDiagnostic(e)))
              }
            />
          ) : (
            status && (
              <ToolPage
                key={activeTool}
                tool={activeTool}
                status={status}
                data={lists[activeTool] ?? null}
                activeInstalls={activeInstalls}
                busy={busy}
                busyRows={busyRows}
                refreshing={refreshing}
                onRefresh={() => {
                  setRefreshing(true)
                  void vmApi
                    .refresh(activeTool)
                    .then(() => loadAll(activeTool))
                    .catch((err) => setError(parseDiagnostic(err)))
                    .finally(() => setRefreshing(false))
                }}
                onRepairPath={() =>
                  void runAction('Repairing user PATH…', async () => {
                    const st = await vmApi.repairPath()
                    setStatus(st)
                    showToast('PATH entries repaired. Open a new terminal to pick up the change.')
                  })
                }
                onClearSystemPhprc={() =>
                  void runAction('Removing stale system PHPRC…', async () => {
                    const st = await vmApi.clearSystemPhprc()
                    setStatus(st)
                    await loadAll(activeTool)
                    showToast(
                      st.phprc_warning
                        ? 'System PHPRC could not be removed automatically (it may be a custom path).'
                        : 'Removed stale system PHPRC. Open a new terminal to pick up the change.',
                    )
                  })
                }
                onOpenSystemPriority={() => setShowSysDialog(true)}
                onSetDefault={(version) => setConfirmDefault({ tool: activeTool, version })}
                onUpdateVersion={(oldVersion, newVersion, aliasNames, wasDefault) =>
                  runUpdates(activeTool, [{ oldVersion, newVersion, aliasNames, wasDefault }])
                }
                onUpdateAll={(updates) => runUpdates(activeTool, updates)}
                onCleanupOlderPatches={(items) => void runCleanupOlderPatches(activeTool, items)}
                restartOffer={
                  restartOffer && restartOffer.tool === activeTool ? restartOffer : null
                }
                onDismissRestartOffer={() => setRestartOffer(null)}
                onRestartServices={(version) =>
                  void runAction(`Restarting services using PHP ${version}…`, async () => {
                    const restarted = await vmApi.restartRuntimeUsers('php', version)
                    setRestartOffer(null)
                    await loadAll('php')
                    showToast(
                      restarted.length > 0
                        ? `Restarted PHP services for: ${restarted.join(', ')}.`
                        : `Restarted PHP ${version} services.`,
                    )
                  })
                }
                onClearDefault={() => setConfirmClearDefault(activeTool)}
                onInstall={(version) =>
                  void runAction(
                    `Starting ${TOOL_META[activeTool].label} ${version} download…`,
                    async () => {
                      await vmApi.install(activeTool, version)
                    },
                  )
                }
                onPauseToggle={(version, paused) =>
                  void vmApi
                    .pause(activeTool, version, paused)
                    .catch((e) => setError(parseDiagnostic(e)))
                }
                onCancelInstall={(version) =>
                  void vmApi
                    .cancel(activeTool, version)
                    .catch((e) => setError(parseDiagnostic(e)))
                }
                onRemoveVersion={(version, aliasNames) => {
                  setConfirmRemove({ tool: activeTool, version, aliases: aliasNames })
                }}
                onSaveAlias={async (name, version, previousName) => {
                  const rowKey = `${activeTool}@${version}`
                  setBusyRows((prev) => ({ ...prev, [rowKey]: true }))
                  setError(null)
                  try {
                    let st = await vmApi.aliasSet(name, activeTool, version)
                    if (previousName && previousName.toLowerCase() !== name.toLowerCase()) {
                      st = await vmApi.aliasRemove(previousName)
                    }
                    setStatus(st)
                    await loadAll(activeTool)
                    showToast(`Saved command name "${name}". Open a new terminal to use it.`)
                  } catch (err) {
                    setError(parseDiagnostic(err))
                  } finally {
                    setBusyRows((prev) => {
                      const next = { ...prev }
                      delete next[rowKey]
                      return next
                    })
                  }
                }}
                onAutoAliasAll={async (items) => {
                  await runAction(
                    `Creating ${items.length} command ${items.length === 1 ? 'name' : 'names'}…`,
                    async () => {
                      let latestStatus = status
                      for (const item of items) {
                        latestStatus = await vmApi.aliasSet(item.name, activeTool, item.version)
                      }
                      if (latestStatus) setStatus(latestStatus)
                      await loadAll(activeTool)
                      showToast(
                        items.length === 1
                          ? `Saved command name "${items[0].name}". Open a new terminal to use it.`
                          : `Created ${items.length} aliases (${items.map((i) => i.name).join(', ')}). Open a new terminal to use them.`,
                      )
                    },
                  )
                }}
                onRemoveAlias={(name) => setConfirmRemoveAlias({ name, tool: activeTool })}
                onResetAliases={(names) => setConfirmResetAliases({ tool: activeTool, names })}
                onInstallPip={(version) =>
                  void runAction(`Installing pip for Python ${version}…`, async () => {
                    await vmApi.installPip(version)
                    await loadAll('python')
                    showToast(`pip installed for Python ${version}. Open a new terminal to use it.`)
                  })
                }
              />
            )
          )}
        </main>
      </div>

      {/* Floating notifications (never shift page layout; hide busy toast while modal shows spinner) */}
      {((busyLabel && !showSysDialog && !confirmRevertAll) || error || toast) && (
        <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-full max-w-sm flex-col gap-2">
          {busyLabel && !showSysDialog && !confirmRevertAll && (
            <div
              role="status"
              aria-live="polite"
              className="pointer-events-auto flex items-center gap-2.5 rounded-xl border border-primary/30 bg-card/95 px-4 py-3 text-xs font-medium text-card-foreground shadow-lg backdrop-blur-md"
            >
              <Loader2 className="size-4 shrink-0 animate-spin text-primary" />
              <span>{busyLabel}</span>
            </div>
          )}

          {error && (
            <div
              role="alert"
              className="pointer-events-auto flex items-start gap-2.5 rounded-xl border border-destructive/40 bg-card/95 px-4 py-3 text-xs text-card-foreground shadow-lg backdrop-blur-md"
            >
              <ShieldAlert className="mt-0.5 size-4 shrink-0 text-destructive" />
              <div className="min-w-0 flex-1">
                <p className="font-semibold text-foreground">{error.problem}</p>
                <p className="mt-0.5 text-muted-foreground">{error.cause}</p>
                {error.fix && <p className="mt-1 text-foreground/80">Fix: {error.fix}</p>}
              </div>
              <button
                type="button"
                aria-label="Dismiss error"
                onClick={() => setError(null)}
                className="rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <X className="size-3.5" />
              </button>
            </div>
          )}

          {toast && (
            <div
              role="status"
              className="pointer-events-auto flex items-center gap-2.5 rounded-xl border border-primary/30 bg-card/95 px-4 py-3 text-xs font-medium text-card-foreground shadow-lg backdrop-blur-md"
            >
              <CheckCircle2 className="size-4 shrink-0 text-success" />
              <span className="min-w-0 flex-1">{toast}</span>
              <button
                type="button"
                aria-label="Dismiss notification"
                onClick={() => setToast(null)}
                className="rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <X className="size-3.5" />
              </button>
            </div>
          )}
        </div>
      )}

      <AddPluginDialog
        open={addPluginOpen}
        busy={busy}
        onCancel={() => setAddPluginOpen(false)}
        onSaveYaml={async (yaml) => {
          await runAction('Validating and adding plugin YAML…', async () => {
            const added = await vmApi.pluginAddYaml(yaml)
            const updated = await vmApi.pluginsList()
            setPluginEntries(updated)
            setAddPluginOpen(false)
            showToast(`Added plugin "${added.name}".`)
          })
        }}
        onSaveLocal={async (params) => {
          await runAction(`Adding local runtime "${params.name}"…`, async () => {
            const added = await vmApi.pluginAddLocal(params)
            const updated = await vmApi.pluginsList()
            setPluginEntries(updated)
            setAddPluginOpen(false)
            showToast(`Added local runtime "${added.name}".`)
          })
        }}
      />

      {confirmRemovePlugin && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            style={{ backgroundColor: 'var(--dialog-surface, var(--card))' }}
            className="w-full max-w-md rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Remove plugin &ldquo;{confirmRemovePlugin.name}&rdquo;?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              This removes the custom YAML manifest{' '}
              <code className="rounded bg-muted px-1 py-0.5 font-mono text-foreground">
                {confirmRemovePlugin.id}.yaml
              </code>{' '}
              and hides it from the sidebar. Installed binaries stay on disk.
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmRemovePlugin(null)}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() => {
                  const target = confirmRemovePlugin
                  void runAction(`Removing plugin "${target.name}"…`, async () => {
                    const updated = await vmApi.pluginRemove(target.id)
                    setPluginEntries(updated)
                    setConfirmRemovePlugin(null)
                    showToast(`Removed plugin "${target.name}".`)
                  })
                }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? 'Removing…' : 'Remove plugin'}
              </Button>
            </div>
          </div>
        </div>
      )}

      <CleanCacheDialog
        open={cacheDialogOpen}
        report={cacheReport}
        scanning={cacheScanning}
        busy={busy}
        onCancel={() => setCacheDialogOpen(false)}
        onConfirm={(itemIds) => {
          void runAction('Cleaning selected cache files…', async () => {
            const res = await vmApi.cleanCache(itemIds)
            setCacheDialogOpen(false)
            void vmApi
              .scanCache()
              .then((r) => setCacheReport(r))
              .catch(() => undefined)
            const freedMb = (res.freed_bytes / (1024 * 1024)).toFixed(1)
            showToast(
              `Cleaned ${res.removed_files} file${res.removed_files === 1 ? '' : 's'} (${freedMb} MB freed).`,
            )
            if (res.warnings.length > 0) {
              setError({
                problem: 'Some cache files could not be removed.',
                cause: res.warnings.slice(0, 3).join('; '),
                fix: 'Close any process using those files and try again.',
              })
            }
          })
        }}
      />

      <SystemPriorityDialog
        open={showSysDialog}
        systemPriority={status?.system_priority ?? false}
        shadowed={status?.shadowed ?? []}
        busy={busy}
        onCancel={() => setShowSysDialog(false)}
        onConfirm={() => {
          const apply = !(status?.system_priority ?? false)
          void runAction(
            apply ? 'Updating system PATH…' : 'Removing OLS from system PATH…',
            async () => {
              const st = await vmApi.systemPriority(apply)
              setStatus(st)
              setShowSysDialog(false)
              showToast(
                apply
                  ? 'System PATH priority enabled. Open a new terminal to pick up the change.'
                  : 'System PATH priority removed.',
              )
            },
          )
        }}
      />

      {confirmRevertAll && (
        <div className="modal-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            className="modal-panel w-full max-w-md rounded-xl border border-border bg-card p-5 text-card-foreground shadow-2xl"
          >
            <div className="mb-2 flex items-center gap-2">
              <ShieldAlert className="size-5 shrink-0 text-warning" />
              <h2 className="text-base font-semibold">Remove OLS from Windows PATH?</h2>
            </div>
            <p className="mb-4 text-sm text-muted-foreground">
              This removes OLS from both your <strong>User</strong> and <strong>System</strong>{' '}
              Windows PATH. Windows will ask for administrator permission (UAC). Your installed
              runtimes, sites, and databases will not be deleted.
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmRevertAll(false)}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() =>
                  void runAction('Removing OLS from Windows PATH…', async () => {
                    const st = await vmApi.revertAll()
                    setStatus(st)
                    setConfirmRevertAll(false)
                    showToast('Removed OLS from Windows PATH. Open a new terminal to apply.')
                  })
                }
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? 'Removing…' : 'Remove from PATH (Admin)'}
              </Button>
            </div>
          </div>
        </div>
      )}

      {confirmDefault && (
        <div className="modal-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            className="modal-panel w-full max-w-md rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Set {TOOL_META[confirmDefault.tool].label} {confirmDefault.version} as default?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              Plain <code className="rounded bg-muted px-1 py-0.5 font-mono text-foreground">{TOOL_META[confirmDefault.tool].id}</code>{' '}
              commands in new terminals will point to version{' '}
              <span className="font-mono font-medium text-foreground">
                {confirmDefault.version}
              </span>
              .
              {confirmDefault.tool === 'php' &&
                ' Composer will also be updated automatically (2.2 LTS for PHP < 7.2.5, latest otherwise).'}
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmDefault(null)}
              >
                Cancel
              </Button>
              <Button
                size="sm"
                disabled={busy}
                onClick={() => {
                  const target = confirmDefault
                  setConfirmDefault(null)
                  void runAction(
                    `Setting ${TOOL_META[target.tool].label} ${target.version} as default…`,
                    async () => {
                      const st = await vmApi.setDefault(target.tool, target.version)
                      setStatus(st)
                      await loadAll(target.tool)
                      showToast('Open a new terminal to pick up the change.')
                    },
                  )
                }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? 'Applying…' : 'Set as default'}
              </Button>
            </div>
          </div>
        </div>
      )}

      {confirmRemoveAlias && (
        <div className="modal-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            className="modal-panel w-full max-w-md rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Remove command alias &ldquo;{confirmRemoveAlias.name}&rdquo;?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              The command{' '}
              <code className="rounded bg-muted px-1 py-0.5 font-mono text-foreground">
                {confirmRemoveAlias.name}
              </code>{' '}
              will be deleted from your PATH.
              {confirmRemoveAlias.tool === 'node' &&
                ' Its companion npm and npx shims will also be removed.'}{' '}
              The installed runtime version itself will stay on disk.
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmRemoveAlias(null)}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() => {
                  const target = confirmRemoveAlias
                  void runAction(`Removing command name "${target.name}"…`, async () => {
                    const st = await vmApi.aliasRemove(target.name)
                    setStatus(st)
                    await loadAll(activeTool)
                    setConfirmRemoveAlias(null)
                    showToast(`Removed command name "${target.name}".`)
                  })
                }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? 'Removing…' : 'Remove alias'}
              </Button>
            </div>
          </div>
        </div>
      )}

      {confirmResetAliases && (
        <div className="modal-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            className="modal-panel w-full max-w-md rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Reset all {TOOL_META[confirmResetAliases.tool].label} aliases?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              This will remove{' '}
              <span className="font-mono text-foreground">
                {confirmResetAliases.names.join(', ')}
              </span>{' '}
              from your PATH. Installed versions and your default version will stay untouched.
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmResetAliases(null)}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() => {
                  const target = confirmResetAliases
                  void runAction(
                    `Removing ${target.names.length} ${TOOL_META[target.tool].label} aliases…`,
                    async () => {
                      let latestStatus = status
                      for (const name of target.names) {
                        latestStatus = await vmApi.aliasRemove(name)
                      }
                      if (latestStatus) setStatus(latestStatus)
                      await loadAll(target.tool)
                      setConfirmResetAliases(null)
                      showToast(
                        `Reset ${target.names.length} ${TOOL_META[target.tool].label} ${
                          target.names.length === 1 ? 'alias' : 'aliases'
                        }.`,
                      )
                    },
                  )
                }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? 'Resetting…' : 'Reset aliases'}
              </Button>
            </div>
          </div>
        </div>
      )}

      {confirmClearDefault && (
        <div className="modal-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            className="modal-panel w-full max-w-md rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Clear default {TOOL_META[confirmClearDefault].label} version?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              The default junction for{' '}
              <code className="rounded bg-muted px-1 py-0.5 font-mono text-foreground">
                {confirmClearDefault}
              </code>{' '}
              will be removed from your PATH. Installed versions and custom aliases will stay on
              disk.
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmClearDefault(null)}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() => {
                  const targetTool = confirmClearDefault
                  void runAction(
                    `Clearing default ${TOOL_META[targetTool].label} version…`,
                    async () => {
                      const st = await vmApi.clearDefault(targetTool)
                      setStatus(st)
                      await loadAll(targetTool)
                      setConfirmClearDefault(null)
                      showToast(`Cleared default ${TOOL_META[targetTool].label} version.`)
                    },
                  )
                }}
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy ? 'Clearing…' : 'Clear default'}
              </Button>
            </div>
          </div>
        </div>
      )}

      {confirmRemove && (
        <div className="modal-backdrop fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm">
          <div
            role="dialog"
            aria-modal="true"
            className="modal-panel w-full max-w-md rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <h2 className="mb-2 text-base font-semibold">
              Remove {TOOL_META[confirmRemove.tool].label} {confirmRemove.version}?
            </h2>
            <p className="mb-4 text-sm text-muted-foreground">
              {confirmRemove.aliases.length > 0 ? (
                <>
                  This permanently deletes this runtime folder and also removes the commands:{' '}
                  <span className="font-mono text-foreground">
                    {confirmRemove.aliases.join(', ')}
                  </span>
                </>
              ) : (
                'This permanently deletes this installed runtime folder from disk.'
              )}
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => setConfirmRemove(null)}
              >
                Cancel
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={busy}
                onClick={() =>
                  void handleRemoveConfirmed(
                    confirmRemove.tool,
                    confirmRemove.version,
                    confirmRemove.aliases.length > 0,
                  )
                }
              >
                {busy && <Loader2 className="size-3.5 animate-spin" />}
                {busy
                  ? 'Removing…'
                  : confirmRemove.aliases.length > 0
                    ? 'Remove version & commands'
                    : 'Remove version'}
              </Button>
            </div>
          </div>
        </div>
      )}
      <PatchReplaceDialog
        prompt={patchPrompt?.prompt ?? null}
        busy={busy}
        onCancel={() => setPatchPrompt(null)}
        onKeepOld={() => {
          if (!patchPrompt) return
          const current = patchPrompt
          setPatchPrompt(null)
          if (current.cleanupItems) {
            void runAction(
              `Keeping ${current.prompt.toolLabel} ${current.prompt.oldVersion} as Pending removal…`,
              async () => {
                await vmApi.replacePatch(
                  current.tool,
                  current.prompt.oldVersion,
                  current.prompt.newVersion,
                  false,
                )
                await loadAll(current.tool)
                showToast(
                  `${current.prompt.toolLabel} ${current.prompt.oldVersion} marked Pending removal.`,
                )
              },
            )
          } else {
            startUpdatesWithPlan(current.tool, current.remainingUpdates)
          }
        }}
        onStopAndReplace={() => {
          if (!patchPrompt) return
          const current = patchPrompt
          setPatchPrompt(null)
          if (current.cleanupItems) {
            void runCleanupOlderPatches(
              current.tool,
              current.cleanupItems,
              current.prompt.oldVersion,
            )
          } else {
            startUpdatesWithPlan(
              current.tool,
              current.remainingUpdates,
              current.prompt.oldVersion,
            )
          }
        }}
      />
    </div>
  )
}
