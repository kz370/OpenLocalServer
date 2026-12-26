import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { AlertTriangle, ArrowUpCircle, ArrowUpRight, Bell, BellOff, Bug, Check, Download, FolderSearch, Pause, Play, Plus, Puzzle, Search, Settings2, Square, Trash2, X } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'
import vmIcon from '@/version-manager/vm-icon.png'
import { findPatchUpdates } from '@/version-manager/api'

import { PageLayout } from '@/components/PageLayout'
import { PatchReplaceDialog, type PatchReplacePrompt } from '@/components/PatchReplaceDialog'
import { ScrollableList } from '@/components/ScrollableList'
import { Spinner } from '@/components/Spinner'
import { ErrorCard } from '@/components/ErrorCard'
import { AdminerPluginsDialog } from '@/components/AdminerPluginsDialog'
import { PhpExtensionsDialog } from '@/components/PhpExtensionsDialog'
import { XdebugDialog } from '@/components/XdebugDialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog } from '@/components/ui/dialog'
import { Select } from '@/components/ui/form'
import { Input } from '@/components/ui/input'
import { TechIcon } from '@/components/TechIcon'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Switch } from '@/components/ui/switch'
import { type CatalogEntry, type CustomInstall, type Diagnostic, type EolItem, type RuntimeEvent, runCommand } from '@/core'
import { eolLabel, formatBytes, usePoll } from '@/lib/hooks'
import { createPersistentCache } from '@/lib/cache'
import { confirmAction } from '@/lib/confirm'
import { onOpenAdminerPlugins, onOpenRuntimeManage, takePendingAdminerPlugins, takePendingRuntimeManage } from '@/lib/nav'
import { notify } from '@/lib/notify'
import { useVmShortcutPlacement } from '@/lib/vmShortcut'
import {
  compareVersionsDesc,
  formatAvailableVersions,
  getRuntimeStatus,
  isMajorUpgrade,
  isPrerelease,
  matchesRuntimeSearch,
} from '@/lib/runtimeStatus'
import { cn } from '@/lib/utils'

/** Runtimes a user may already have somewhere else and want to point at. */
const LOCATABLE = ['php', 'node', 'python']
/** Desktop database GUI tools belong in Databases > External tools and should never be listed as runtimes. */
const DB_GUI_TOOL_IDS = new Set([
  'heidisql',
  'pgadmin',
  'tinyrdm',
  'nosqlbooster',
  'dbbrowser',
  'dbeaver',
  'tableplus',
  'redisinsight',
  'datagrip',
  'navicat',
  'sqlitestudio',
  'letos',
])
const ONLINE_CATALOGS = new Set(['nginx', 'node', 'mariadb', 'mysql', 'php', 'apache', 'composer', 'mongodb', 'postgres', 'redis', 'memcached', 'mailpit', 'python', 'cloudflared', 'adminer'])
const ONLINE_CATALOG_CACHE_KEY = 'ols.runtime-catalogs'
const ONLINE_CATALOG_CACHE_TTL = 24 * 60 * 60 * 1000

interface CachedCatalog {
  fetchedAt: number
  versions: Array<{ name: string; version: string }>
}

type CatalogStatus = 'checking' | 'ready' | 'error'

function readCatalogCache(): Record<string, CachedCatalog> {
  try {
    const raw = localStorage.getItem(ONLINE_CATALOG_CACHE_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw) as Record<string, CachedCatalog>
    return Object.fromEntries(Object.entries(parsed).filter(([, value]) =>
      Number.isFinite(value?.fetchedAt) && value.fetchedAt <= Date.now() && Array.isArray(value.versions),
    ))
  } catch {
    return {}
  }
}

interface Row {
  key: string
  version: string
  kind: 'managed' | 'custom'
  entry?: CatalogEntry
  custom?: CustomInstall
}

interface Group {
  id: string
  name: string
  rows: Row[]
}

const runtimeCatalogCache = createPersistentCache<CatalogEntry[]>('runtimes_catalog', [])
const customInstallsCache = createPersistentCache<CustomInstall[]>('runtimes_custom', [])
const hiddenUpdatesCache = createPersistentCache<string[]>('runtimes_hidden_updates', [])
const HIDDEN_UPDATES_KEY = 'ui.runtimes.hidden_updates'
let cachedCatalogStatus: Record<string, CatalogStatus> = {}
let cachedVerifiedKeys: Set<string> = new Set()
let cachedHasLoaded = false

function RuntimeProgress() {
  return (
    <div className="absolute inset-x-0 top-0 z-10" role="status" aria-label="Looking for runtimes on this computer…">
      <div className="h-0.5 overflow-hidden rounded-t-xl bg-muted">
        <div className="h-full w-1/3 animate-[ols-indeterminate_1.4s_ease-in-out_infinite] bg-primary" />
      </div>
      <span className="absolute left-3 top-1 rounded-b bg-card px-2 py-1 text-xs text-muted-foreground shadow-sm">Looking for runtimes on this computer…</span>
    </div>
  )
}

export function RuntimesPage() {
  const [catalog, setCatalog] = useState<CatalogEntry[]>(runtimeCatalogCache.get)
  const [progress, setProgress] = useState<Record<string, RuntimeEvent | undefined>>({})
  const [error, setError] = useState<Diagnostic | null>(null)
  const [loading, setLoading] = useState(() => !cachedHasLoaded && runtimeCatalogCache.get().length === 0)
  const [catalogRefreshing, setCatalogRefreshing] = useState(false)
  const [catalogStatus, setCatalogStatus] = useState<Record<string, CatalogStatus>>(cachedCatalogStatus)
  const [cachedCatalogIds, setCachedCatalogIds] = useState<Set<string>>(new Set())
  const [verifiedKeys, setVerifiedKeys] = useState<Set<string>>(cachedVerifiedKeys)
  const [filter, setFilter] = useState<'all' | 'updates' | 'installed'>('all')
  const [eolItems, setEolItems] = useState<EolItem[]>([])
  const [search, setSearch] = useState('')

  const [installError, setInstallError] = useState<{ id: string; version: string; message: string } | null>(null)
  const [pending, setPending] = useState<Set<string>>(new Set())

  const [customInstalls, setCustomInstalls] = useState<CustomInstall[]>(customInstallsCache.get)
  const [manageId, setManageId] = useState<string | null>(null)
  const [installChoices, setInstallChoices] = useState<Record<string, string>>({})
  const [versionSearch, setVersionSearch] = useState('')
  const [showPrerelease, setShowPrerelease] = useState(false)
  const [customId, setCustomId] = useState('php')
  const [customLabel, setCustomLabel] = useState('')
  const [extVersion, setExtVersion] = useState<string | null>(null)
  const [xdebugVersion, setXdebugVersion] = useState<string | null>(null)
  const [addRuntimeOpen, setAddRuntimeOpen] = useState(false)
  const [addRuntimeBusy, setAddRuntimeBusy] = useState<
    'scan-picking' | 'scan-dialog-open' | 'scanning' | 'locate-picking' | 'locate-dialog-open' | 'locating' | null
  >(null)
  const pickerPendingRef = useRef(false)
  const [adminerPluginsOpen, setAdminerPluginsOpen] = useState(false)

  useEffect(() => {
    if (
      addRuntimeBusy !== 'scan-picking' &&
      addRuntimeBusy !== 'locate-picking' &&
      addRuntimeBusy !== 'scan-dialog-open' &&
      addRuntimeBusy !== 'locate-dialog-open'
    ) {
      return
    }
    const onBlur = () => {
      setAddRuntimeBusy((cur) =>
        cur === 'scan-picking'
          ? 'scan-dialog-open'
          : cur === 'locate-picking'
            ? 'locate-dialog-open'
            : cur,
      )
    }
    const onFocus = () => {
      setAddRuntimeBusy((cur) =>
        cur === 'scan-dialog-open' || cur === 'locate-dialog-open' ? null : cur,
      )
    }
    window.addEventListener('blur', onBlur)
    window.addEventListener('focus', onFocus)
    return () => {
      window.removeEventListener('blur', onBlur)
      window.removeEventListener('focus', onFocus)
    }
  }, [addRuntimeBusy])
  const [hiddenUpdates, setHiddenUpdates] = useState<string[]>(hiddenUpdatesCache.get)

  useEffect(() => {
    if (takePendingAdminerPlugins()) setAdminerPluginsOpen(true)
    const pendingManage = takePendingRuntimeManage()
    if (pendingManage) setManageId(pendingManage)
    const unsubAdminer = onOpenAdminerPlugins(() => setAdminerPluginsOpen(true))
    const unsubManage = onOpenRuntimeManage((id) => setManageId(id))
    void runCommand({ type: 'get_setting', key: HIDDEN_UPDATES_KEY })
      .then((res) => {
        if (res.type === 'setting' && Array.isArray(res.value)) {
          const clean = res.value.filter((v): v is string => typeof v === 'string')
          setHiddenUpdates(clean)
          hiddenUpdatesCache.set(clean)
        }
      })
      .catch(() => undefined)
    return () => {
      unsubAdminer()
      unsubManage()
    }
  }, [])

  const hiddenUpdatesSet = useMemo(() => new Set(hiddenUpdates), [hiddenUpdates])

  async function toggleRuntimeUpdatesHidden(id: string, hide: boolean) {
    const previous = hiddenUpdates
    const next = hide
      ? (previous.includes(id) ? previous : [...previous, id])
      : previous.filter((item) => item !== id)
    setHiddenUpdates(next)
    hiddenUpdatesCache.set(next)
    try {
      await runCommand({ type: 'set_setting', key: HIDDEN_UPDATES_KEY, value: next })
    } catch (err) {
      setHiddenUpdates(previous)
      hiddenUpdatesCache.set(previous)
      setError(err as Diagnostic)
    }
  }
  const lastProgressPaint = useRef(0)
  const vmPlacement = useVmShortcutPlacement()
  const showVmOnRuntimes = vmPlacement === 'runtimes' || vmPlacement === 'both'
  const pendingPatchUpdates = useRef<
    Record<
      string,
      {
        id: string
        name: string
        oldVersion: string
        newVersion: string
        wasDefault: boolean
        stopRunning?: boolean
      }
    >
  >({})
  const [patchPrompt, setPatchPrompt] = useState<{
    prompt: PatchReplacePrompt
    group: Group
    oldVersion: string
    newVersion: string
    wasDefault: boolean
  } | null>(null)
  const [patchPromptBusy, setPatchPromptBusy] = useState(false)

  async function refresh() {
    const res = await runCommand({ type: 'list_runtime_catalog' })
    if (res.type === 'runtime_catalog') {
      const cached = readCatalogCache()
      setCachedCatalogIds(new Set(Object.keys(cached)))
      const cachedEntries = Object.entries(cached).flatMap(([id, value]) =>
        value.versions.map(({ name, version }) => ({
          id,
          name,
          version,
          installed: false,
          is_default: false,
          system: null,
        })),
      )
      const installedSet = new Set(
        res.entries
          .filter((e) => e.installed)
          .map((e) => `${e.id}@${e.version}`),
      )
      const defaultMap = new Map(
        res.entries
          .filter((e) => e.is_default)
          .map((e) => [e.id, e.version]),
      )
      setCatalog((prev) => {
        const byKey = new Map<string, CatalogEntry>()
        for (const entry of cachedEntries) {
          byKey.set(`${entry.id}@${entry.version}`, entry)
        }
        for (const entry of prev) {
          const key = `${entry.id}@${entry.version}`
          const isInstalled = installedSet.has(key)
          const isDefault = defaultMap.get(entry.id) === entry.version
          byKey.set(key, {
            ...entry,
            installed: isInstalled,
            is_default: isDefault,
          })
        }
        for (const entry of res.entries) {
          byKey.set(`${entry.id}@${entry.version}`, entry)
        }
        const next = Array.from(byKey.values())
        runtimeCatalogCache.set(next)
        return next
      })
      const nextKeys = new Set([...verifiedKeys, ...res.entries.map((e) => `${e.id}@${e.version}`)])
      cachedVerifiedKeys = nextKeys
      setVerifiedKeys(nextKeys)
    }
    const custom = await runCommand({ type: 'list_custom_installs' })
    if (custom.type === 'custom_installs') {
      setCustomInstalls(custom.entries)
      customInstallsCache.set(custom.entries)
    }
    cachedHasLoaded = true
    setLoading(false)
  }

  async function refreshOnlineCatalog(id: string) {
    setCatalogStatus((prev) => ({ ...prev, [id]: 'checking' }))
    try {
      const res = await runCommand({ type: 'refresh_runtime_catalog', id })
      if (res.type !== 'runtime_catalog') return
      const entries = res.entries.filter((entry) => entry.id === id)
      setCatalog((prev) => {
        const next = [...prev.filter((entry) => entry.id !== id), ...entries]
        runtimeCatalogCache.set(next)
        return next
      })
      setVerifiedKeys((prev) => new Set([...prev, ...entries.map((e) => `${e.id}@${e.version}`)]))
      setCatalogStatus((prev) => ({ ...prev, [id]: 'ready' }))
      setCachedCatalogIds((prev) => new Set([...prev, id]))
      try {
        const cache = readCatalogCache()
        cache[id] = { fetchedAt: Date.now(), versions: entries.map(({ name, version }) => ({ name, version })) }
        localStorage.setItem(ONLINE_CATALOG_CACHE_KEY, JSON.stringify(cache))
      } catch {
        // The current runtime list remains usable when browser storage is unavailable.
      }
      return entries
    } catch (err) {
      setCatalogStatus((prev) => ({ ...prev, [id]: 'error' }))
      throw err
    }
  }

  async function guarded(fn: () => Promise<void>) {
    setError(null)
    try {
      await fn()
    } catch (err) {
      setError(err as Diagnostic)
    }
  }

  const addCustomInstall = () =>
    guarded(async () => {
      if (addRuntimeBusy || pickerPendingRef.current) return
      pickerPendingRef.current = true
      setAddRuntimeBusy('locate-picking')
      try {
        const picked = await open({
          multiple: false,
          directory: false,
          title: `Locate ${customId}${customLabel ? ` ${customLabel}` : ''}`,
          filters: [{ name: 'Executable', extensions: ['exe'] }],
        })
        if (!picked || Array.isArray(picked)) return
        setAddRuntimeBusy('locating')
        await runCommand({ type: 'set_custom_install', id: customId, label: customLabel, path: picked })
        setCustomLabel('')
        setAddRuntimeOpen(false)
        await refresh()
      } finally {
        pickerPendingRef.current = false
        setAddRuntimeBusy(null)
      }
    })

  const scanPhpFolder = () =>
    guarded(async () => {
      if (addRuntimeBusy || pickerPendingRef.current) return
      pickerPendingRef.current = true
      setAddRuntimeBusy('scan-picking')
      try {
        const picked = await open({ directory: true, multiple: false, title: 'Folder containing your PHP versions' })
        if (!picked || Array.isArray(picked)) return
        setAddRuntimeBusy('scanning')
        const res = await runCommand({ type: 'scan_php_folder', dir: picked })
        if (res.type === 'php_scan') {
          if (res.found.length === 0) {
            notify.warning('No PHP installs found there. A PHP folder needs both php.exe and php-cgi.exe.')
          } else {
            notify.success(`Added ${res.found.length} PHP version${res.found.length === 1 ? '' : 's'}: ${res.found.map((f) => f.version).join(', ')}`)
            setAddRuntimeOpen(false)
          }
        }
        await refresh()
      } finally {
        pickerPendingRef.current = false
        setAddRuntimeBusy(null)
      }
    })

  const removeCustomInstall = (entry: CustomInstall) =>
    guarded(async () => {
      const name = `${entry.id.toUpperCase()} ${entry.label || ''}`.trim()
      if (!(await confirmAction(`Remove ${name} from the list?\n\nThe files at ${entry.path} are not deleted.`))) return
      await runCommand({ type: 'remove_custom_install', id: entry.id, label: entry.label })
      await refresh()
    })

  // §169: end-of-life badges, read once when the page opens (offline data).
  useEffect(() => {
    void runCommand({ type: 'get_eol_report' })
      .then((r) => {
        if (r.type === 'eol_report') setEolItems(r.items)
      })
      .catch(() => undefined)
  }, [])

  useEffect(() => {
    let active = true
    void (async () => {
      try {
        await refresh()
        if (!active) return
        const cached = readCatalogCache()
        const staleIds = [...ONLINE_CATALOGS].filter((id) =>
          !cached[id] || Date.now() - cached[id].fetchedAt >= ONLINE_CATALOG_CACHE_TTL,
        )
        setCatalogStatus(Object.fromEntries([...ONLINE_CATALOGS].map((id) => [
          id,
          staleIds.includes(id) ? 'checking' as const : 'ready' as const,
        ])))
        await Promise.all(staleIds.map(async (id) => {
          try { await refreshOnlineCatalog(id) } catch { /* Keep cached or built-in versions visible offline. */ }
        }))
      } catch {
        setLoading(false)
      }
    })()
    const unlisten = listen<RuntimeEvent>('runtime-event', (event) => {
      const e = event.payload
      const key = `${e.id}@${e.version}`
      setPending((prev) => (prev.has(key) ? new Set([...prev].filter((k) => k !== key)) : prev))
      if (e.kind === 'progress' && e.state === 'downloading') {
        const now = Date.now()
        if (now - lastProgressPaint.current < 250) return
        lastProgressPaint.current = now
      }
      setProgress((prev) => ({ ...prev, [key]: e }))
      if (e.kind === 'failed') setInstallError({ id: e.id, version: e.version, message: e.message })
      if (e.kind === 'installed') {
        setInstallError(null)
        setCatalog((prev) => {
          const next = prev.map((item) =>
            item.id === e.id && item.version === e.version ? { ...item, installed: true } : item
          )
          runtimeCatalogCache.set(next)
          return next
        })
        const patchPlan = pendingPatchUpdates.current[key]
        if (patchPlan) {
          delete pendingPatchUpdates.current[key]
          void (async () => {
            try {
              if (['php', 'node', 'python'].includes(patchPlan.id)) {
                const res = await runCommand({
                  type: 'replace_runtime_patch',
                  tool: patchPlan.id,
                  old_version: patchPlan.oldVersion,
                  new_version: patchPlan.newVersion,
                  stop_running: Boolean(patchPlan.stopRunning),
                })
                if (res.type === 'runtime_patch_replaced') {
                  const outcome = res.outcome
                  if (outcome.removed) {
                    notify.success(
                      `Updated ${patchPlan.name} ${patchPlan.oldVersion} → ${patchPlan.newVersion}.`,
                    )
                  } else {
                    notify.warning(
                      outcome.note ||
                        `Installed ${patchPlan.name} ${patchPlan.newVersion}. ${patchPlan.oldVersion} is still running and was kept until stopped.`,
                    )
                  }
                }
              } else {
                if (patchPlan.wasDefault) {
                  await runCommand({
                    type: 'set_setting',
                    key: `runtime.${patchPlan.id}.global`,
                    value: patchPlan.newVersion,
                  })
                }
                const using = await runCommand({
                  type: 'list_runtime_processes',
                  id: patchPlan.id,
                  version: patchPlan.oldVersion,
                })
                const running = using.type === 'processes' ? using.processes : []
                if (running.length === 0) {
                  await runCommand({
                    type: 'remove_runtime',
                    id: patchPlan.id,
                    version: patchPlan.oldVersion,
                    stop_running: false,
                  })
                  notify.success(
                    `Updated ${patchPlan.name} ${patchPlan.oldVersion} → ${patchPlan.newVersion}.`,
                  )
                } else {
                  notify.warning(
                    `Installed ${patchPlan.name} ${patchPlan.newVersion}. ${patchPlan.oldVersion} is still running and was kept until stopped.`,
                  )
                }
              }
            } catch (err) {
              const diag = err as Diagnostic
              const reason = diag?.cause || diag?.problem || String(err)
              notify.warning(
                `Installed ${patchPlan.name} ${patchPlan.newVersion}, but could not remove ${patchPlan.oldVersion}: ${reason}`,
                { details: diag?.fix || undefined },
              )
            } finally {
              void refresh()
            }
          })()
        }
      }
      if (e.kind === 'failed' || e.kind === 'cancelled') {
        delete pendingPatchUpdates.current[key]
      }
      if (e.kind === 'installed' || e.kind === 'failed' || e.kind === 'cancelled') void refresh()
    })
    return () => {
      active = false
      void unlisten.then((f) => f())
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  usePoll(() => refresh().catch(() => undefined), 3000)

  const install = (entry: CatalogEntry) =>
    guarded(async () => {
      const key = `${entry.id}@${entry.version}`
      setInstallError(null)
      setPending((prev) => new Set([...prev, key]))
      try {
        await runCommand({ type: 'install_runtime', id: entry.id, version: entry.version })
      } catch (err) {
        setPending((prev) => new Set([...prev].filter((k) => k !== key)))
        throw err
      }
    })

  const startPatchReplace = (
    group: Group,
    oldVersion: string,
    newVersion: string,
    wasDefault: boolean,
    stopRunning = false,
  ) => {
    pendingPatchUpdates.current[`${group.id}@${newVersion}`] = {
      id: group.id,
      name: group.name,
      oldVersion,
      newVersion,
      wasDefault,
      stopRunning,
    }
    const row = group.rows.find((r) => r.version === newVersion && r.kind === 'managed')
    const entry: CatalogEntry = row?.entry ?? {
      id: group.id,
      name: group.name,
      version: newVersion,
      installed: false,
      is_default: false,
      system: null,
    }
    void install(entry)
  }

  const handleUpdate = async (group: Group, version: string, isMajor: boolean) => {
    if (isMajor) {
      const ok = await confirmAction(
        `Upgrading ${group.name} to ${version} is a major version upgrade.\n\nMajor upgrades may introduce breaking changes, configuration deprecations, or data format incompatibilities with existing databases and applications.\n\nAre you sure you want to proceed with installing ${group.name} ${version}?`,
        `Major Version Upgrade: ${group.name} ${version}`,
        `Upgrade to ${version}`,
      )
      if (!ok) return
    } else {
      const managedInstalled = group.rows.filter((r) => r.kind === 'managed' && r.entry?.installed)
      const updates = findPatchUpdates(
        group.id === 'node' ? 'node' : 'php',
        managedInstalled.map((r) => r.version),
        [version],
      )
      const oldMatch = managedInstalled.find((r) => updates[r.version] === version)
      if (oldMatch) {
        if (['php', 'node', 'python'].includes(group.id)) {
          try {
            const res = await runCommand({
              type: 'check_runtime_usage',
              tool: group.id,
              version: oldMatch.version,
            })
            if (res.type === 'runtime_usage' && res.usage.running.length > 0) {
              setPatchPrompt({
                group,
                oldVersion: oldMatch.version,
                newVersion: version,
                wasDefault: !!oldMatch.entry?.is_default,
                prompt: {
                  toolLabel: group.name,
                  oldVersion: oldMatch.version,
                  newVersion: version,
                  running: res.usage.running,
                  sites: res.usage.sites,
                },
              })
              return
            }
          } catch {
            // Fall through safely — backend re-checks before deleting.
          }
        }
        startPatchReplace(group, oldMatch.version, version, !!oldMatch.entry?.is_default)
        return
      }
    }
    const row = group.rows.find((r) => r.version === version && r.kind === 'managed')
    const entry: CatalogEntry = row?.entry ?? {
      id: group.id,
      name: group.name,
      version,
      installed: false,
      is_default: false,
      system: null,
    }
    void install(entry)
  }

  const setPaused = (entry: CatalogEntry, paused: boolean) =>
    guarded(async () => {
      await runCommand({ type: 'pause_runtime', id: entry.id, version: entry.version, paused })
    })

  const stopInstall = (entry: CatalogEntry) =>
    guarded(async () => {
      if (!(await confirmAction(`Stop downloading ${entry.name} ${entry.version}? The partial download is deleted and nothing is installed.`, 'Stop download'))) return
      await runCommand({ type: 'cancel_runtime', id: entry.id, version: entry.version })
    })

  const chooseDefault = (entry: CatalogEntry) =>
    guarded(async () => {
      await runCommand({ type: 'set_setting', key: `runtime.${entry.id}.global`, value: entry.version })
      await refresh()
      const msg = entry.id === 'mariadb' || entry.id === 'mysql'
        ? `${entry.name} ${entry.version} is now the default. Older series keep their own data; use Databases → Import databases to migrate it.`
        : ['nginx', 'apache', 'caddy'].includes(entry.id)
          ? `${entry.name} ${entry.version} will be used when you next start the web server.`
          : entry.id === 'php'
            ? `PHP ${entry.version} is now the default. Site/project pins still take precedence; apply web config to update unpinned PHP sites.`
            : ['node', 'python'].includes(entry.id)
              ? `${entry.name} ${entry.version} is now the default. A project's pinned version still takes precedence.`
              : `${entry.name} ${entry.version} will be used the next time its service starts.`
      notify.info(msg)
    })

  const removeRuntime = (entry: CatalogEntry) =>
    guarded(async () => {
      const migrationNote = entry.id === 'mariadb' || entry.id === 'mysql'
        ? ` If you plan to migrate its databases to another ${entry.name} series, do that first; removing this runtime also removes the binaries needed to read its data.`
        : ''
      const using = await runCommand({ type: 'list_runtime_processes', id: entry.id, version: entry.version })
      const running = using.type === 'processes' ? using.processes.map((p) => `• ${p.name}`) : []
      const consequences = `Projects or sites pinned to this version will need another version selected or this version reinstalled. Project files and database data stay in place.${migrationNote}`
      const confirmed = running.length > 0
        ? await confirmAction(`${entry.name} ${entry.version} is running:\n${running.join('\n')}\n\nStop it and remove this version? It stays stopped, and sites that depend on it stop working until you pick another version. ${consequences}`, 'Stop and remove', 'Stop and remove')
        : await confirmAction(`Remove the managed ${entry.name} ${entry.version} files? ${consequences}`, 'Remove version', 'Remove version')
      if (!confirmed) return
      await runCommand({ type: 'remove_runtime', id: entry.id, version: entry.version, stop_running: running.length > 0 })
      setCatalog((prev) => {
        const next = prev.map((e) =>
          e.id === entry.id && e.version === entry.version
            ? { ...e, installed: false, is_default: false }
            : e,
        )
        runtimeCatalogCache.set(next)
        return next
      })
      await refresh()
      notify.success(`Removed ${entry.name} ${entry.version}.`)
    })

  const openVersions = (group: Group, preselectedVersion?: string) => {
    setError(null)
    setInstallError(null)
    setManageId(group.id)
    setVersionSearch('')
    setShowPrerelease(preselectedVersion ? isPrerelease(preselectedVersion) : false)
    const defaultChoice = preselectedVersion ?? group.rows.find((r) => r.kind === 'managed' && !r.entry?.installed && !isPrerelease(r.version))?.version ?? group.rows.find((r) => r.kind === 'managed' && !r.entry?.installed)?.version ?? ''
    setInstallChoices((prev) => ({ ...prev, [group.id]: defaultChoice }))
    if (!ONLINE_CATALOGS.has(group.id)) {
      setCatalogRefreshing(false)
      return
    }
    if (catalogStatus[group.id] === 'checking') {
      setCatalogRefreshing(false)
      return
    }
    setCatalogRefreshing(true)
    void refreshOnlineCatalog(group.id)
      .then((entries) => {
        if (!entries) return
        if (preselectedVersion && entries.some((entry) => entry.version === preselectedVersion && !entry.installed)) {
          setInstallChoices((prev) => ({ ...prev, [group.id]: preselectedVersion }))
          return
        }
        const newest = entries
          .filter((entry) => !entry.installed && !isPrerelease(entry.version))
          .sort((a, b) => compareVersionsDesc(a.version, b.version))[0] ?? entries
            .filter((entry) => !entry.installed)
            .sort((a, b) => compareVersionsDesc(a.version, b.version))[0]
        if (newest) setInstallChoices((prev) => ({ ...prev, [group.id]: newest.version }))
      })
      .catch((err) => setError(err as Diagnostic))
      .finally(() => setCatalogRefreshing(false))
  }

  const groups = useMemo<Group[]>(() => {
    const byId = new Map<string, Group>()
    for (const entry of catalog) {
      if (DB_GUI_TOOL_IDS.has(entry.id.toLowerCase())) continue
      const g = byId.get(entry.id) ?? { id: entry.id, name: entry.name, rows: [] }
      const key = `${entry.id}@${entry.version}`
      const existing = g.rows.find((r) => r.key === key)
      if (!existing) {
        g.rows.push({ key, version: entry.version, kind: 'managed', entry })
      } else {
        existing.entry = entry
      }
      byId.set(entry.id, g)
    }
    for (const c of customInstalls) {
      if (DB_GUI_TOOL_IDS.has(c.id.toLowerCase())) continue
      const g = byId.get(c.id) ?? { id: c.id, name: c.id.toUpperCase(), rows: [] }
      const key = `custom:${c.id}:${c.label}`
      if (!g.rows.some((r) => r.key === key)) {
        g.rows.push({ key, version: c.label || 'custom', kind: 'custom', custom: c })
      }
      byId.set(c.id, g)
    }
    const list = [...byId.values()]
    for (const g of list) g.rows.sort((a, b) => compareVersionsDesc(a.version, b.version))
    const has = (g: Group) => g.rows.some((r) => r.kind === 'custom' || r.entry?.installed)
    return list.sort((a, b) => Number(has(b)) - Number(has(a)) || a.name.localeCompare(b.name))
  }, [catalog, customInstalls])

  const groupStatuses = useMemo(() => {
    const map = new Map<string, ReturnType<typeof getRuntimeStatus>>()
    for (const g of groups) {
      const isChecking = ONLINE_CATALOGS.has(g.id) && catalogStatus[g.id] === 'checking'
      const isError = ONLINE_CATALOGS.has(g.id) && catalogStatus[g.id] === 'error' && !cachedCatalogIds.has(g.id)
      const st = getRuntimeStatus({
        rows: g.rows.map((r) => ({
          key: r.key,
          version: r.version,
          kind: r.kind,
          installed: r.kind === 'custom' || !!r.entry?.installed,
          isDefault: !!r.entry?.is_default,
        })),
        runtimeId: g.id,
        isChecking,
        isError,
      })
      map.set(g.id, st)
    }
    return map
  }, [groups, catalogStatus, cachedCatalogIds])

  const updatesAvailableCount = useMemo(() => {
    let count = 0
    for (const [id, status] of groupStatuses.entries()) {
      if (!hiddenUpdatesSet.has(id) && status.statusKind === 'update_available' && status.targetUpdateVersion) count++
    }
    return count
  }, [groupStatuses, hiddenUpdatesSet])

  const installedRuntimesCount = useMemo(() => {
    let count = 0
    for (const status of groupStatuses.values()) {
      if (status.totalInstalled > 0) count++
    }
    return count
  }, [groupStatuses])

  const tabGroups = useMemo(() => {
    if (filter === 'updates') {
      return groups.filter((g) => {
        if (hiddenUpdatesSet.has(g.id)) return false
        const s = groupStatuses.get(g.id)
        return s?.statusKind === 'update_available' && s?.targetUpdateVersion
      })
    }
    if (filter === 'installed') {
      return groups.filter((g) => {
        const s = groupStatuses.get(g.id)
        return s && s.totalInstalled > 0
      })
    }
    return groups
  }, [groups, filter, groupStatuses, hiddenUpdatesSet])

  const filteredGroups = useMemo(
    () => tabGroups.filter((g) => matchesRuntimeSearch({
      id: g.id,
      name: g.name,
      installedVersions: g.rows.filter((r) => r.kind === 'custom' || r.entry?.installed).map((r) => r.version),
    }, search)),
    [tabGroups, search],
  )

  const handleUpdateAll = async () => {
    const updatable = groups.filter((g) => {
      if (hiddenUpdatesSet.has(g.id)) return false
      const s = groupStatuses.get(g.id)
      return s?.statusKind === 'update_available' && s?.targetUpdateVersion
    })
    if (updatable.length === 0) return

    const majorUpgrades = updatable.filter((g) => {
      const s = groupStatuses.get(g.id)
      return s?.isMajorUpgrade
    })

    let confirmMsg = `Update all ${updatable.length} runtimes to their latest stable version?`
    if (majorUpgrades.length > 0) {
      confirmMsg += `\n\nNotice: ${majorUpgrades.length} runtime(s) have major upgrades which may contain breaking changes:\n`
      for (const g of majorUpgrades) {
        const s = groupStatuses.get(g.id)
        confirmMsg += `• ${g.name} → ${s?.targetUpdateVersion}\n`
      }
    }

    const ok = await confirmAction(confirmMsg, 'Update all runtimes', 'Update all')
    if (!ok) return

    for (const g of updatable) {
      const s = groupStatuses.get(g.id)
      if (s?.targetUpdateVersion) {
        if (!s.isMajorUpgrade) {
          const managedInstalled = g.rows.filter((r) => r.kind === 'managed' && r.entry?.installed)
          const updates = findPatchUpdates(
            g.id === 'node' ? 'node' : 'php',
            managedInstalled.map((r) => r.version),
            [s.targetUpdateVersion],
          )
          const oldMatch = managedInstalled.find((r) => updates[r.version] === s.targetUpdateVersion)
          if (oldMatch) {
            startPatchReplace(g, oldMatch.version, s.targetUpdateVersion, !!oldMatch.entry?.is_default)
            continue
          }
        }
        const row = g.rows.find((r) => r.version === s.targetUpdateVersion && r.kind === 'managed')
        const entry: CatalogEntry = row?.entry ?? {
          id: g.id,
          name: g.name,
          version: s.targetUpdateVersion,
          installed: false,
          is_default: false,
          system: null,
        }
        void install(entry)
      }
    }
  }

  const managedGroup = groups.find((g) => g.id === manageId) ?? null
  const managedStatus = useMemo(() => {
    if (!managedGroup) return null
    return groupStatuses.get(managedGroup.id) ?? null
  }, [managedGroup, groupStatuses])

  const verifiedManaged = managedGroup?.rows.filter((r) => r.kind === 'managed' && verifiedKeys.has(r.key)) ?? []
  const visibleManaged = verifiedManaged.filter((r) => showPrerelease || !isPrerelease(r.version))
  const installedRows = managedGroup?.rows.filter((r) => r.kind === 'custom' || r.entry?.installed) ?? []
  const managedPatchUpdates = useMemo(() => {
    if (!managedGroup) return {} as Record<string, string>
    const installedVers = installedRows
      .filter((r) => r.kind === 'managed' && r.entry?.installed)
      .map((r) => r.version)
    const availVers = visibleManaged
      .filter((r) => !r.entry?.installed)
      .map((r) => r.version)
    return findPatchUpdates(managedGroup.id === 'node' ? 'node' : 'php', installedVers, availVers)
  }, [managedGroup, installedRows, visibleManaged])
  const patchUpdateTargets = new Set(Object.values(managedPatchUpdates))
  const isSearchingVersions = versionSearch.trim() !== ''
  const installable = visibleManaged.filter(
    (r) => !r.entry?.installed && (isSearchingVersions || !patchUpdateTargets.has(r.version)),
  )
  const unverifiedCount = managedGroup?.rows.filter((r) => r.kind === 'managed' && !r.entry?.installed && !verifiedKeys.has(r.key)).length ?? 0
  const filteredOptions = visibleManaged.filter(
    (row) =>
      (isSearchingVersions || !patchUpdateTargets.has(row.version)) &&
      row.version.toLowerCase().includes(versionSearch.trim().toLowerCase()),
  )
  const optionsByMajor = new Map<string, Row[]>()
  for (const row of filteredOptions) {
    const major = row.version.match(/^\d+/)?.[0] ?? 'Other'
    const key = major === 'Other' ? major : `${major}.x`
    optionsByMajor.set(key, [...(optionsByMajor.get(key) ?? []), row])
  }
  const dialogChecking = !!managedGroup && (catalogRefreshing || catalogStatus[managedGroup.id] === 'checking')
  const dialogRefreshFailed = !!managedGroup && !dialogChecking && installable.length === 0 && unverifiedCount === 0 && catalogStatus[managedGroup.id] === 'error'
  const filteredInstallable = installable.filter((row) => row.version.toLowerCase().includes(versionSearch.trim().toLowerCase()))
  const rememberedChoice = installChoices[manageId ?? '']
  const selectedInstall = rememberedChoice && installable.some((r) => r.version === rememberedChoice) ? rememberedChoice : installable[0]?.version ?? ''
  const selectedInstallVisible = filteredInstallable.some((r) => r.version === selectedInstall)
  const selectedInstallEvent = progress[`${manageId}@${selectedInstall}`]
  const selectedInstallRow = installable.find((r) => r.version === selectedInstall)
  const selectedInstallPending = !!manageId && pending.has(`${manageId}@${selectedInstall}`)
  const isSelectedPrerelease = isPrerelease(selectedInstall)
  const installingChoice = selectedInstallEvent?.kind === 'progress' || selectedInstallPending
  const eolFor = (version: string) => {
    const item = eolItems.find((i) => i.runtime === managedGroup?.id && i.version === version)
    return item ? eolLabel(item.status) : null
  }
  const managedInstalledCount = managedGroup?.rows.filter((r) => r.kind === 'managed' && r.entry?.installed).length ?? 0
  const activeDownloads = [...new Set([...Object.keys(progress), ...pending])].flatMap((key) => {
    const [id, version] = [key.slice(0, key.indexOf('@')), key.slice(key.indexOf('@') + 1)]
    const event = progress[key]
    if (event && !(event.kind === 'progress' && (event.state === 'downloading' || event.state === 'paused'))) return []
    if (!event && !pending.has(key)) return []
    if (managedGroup && id !== managedGroup.id) return []
    const entry = catalog.find((c) => c.id === id && c.version === version)
    const live: RuntimeEvent = event ?? { kind: 'progress', id, version, state: 'downloading', downloaded: 0, total: null }
    return entry ? [{ key, entry, live }] : []
  })

  return (
    <PageLayout
      mode="list"
      header={
      <div className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <h1 className="text-xl font-semibold tracking-tight">Runtimes</h1>
          <p className="max-w-2xl text-[13px] leading-relaxed text-muted-foreground">
            Languages, databases, and servers managed by OpenLocalServer. Every version runs from its own directory with vendor SHA-256 integrity verification.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Button
            className="h-9 shrink-0 gap-1.5 rounded-lg px-3.5 text-sm font-medium shadow-sm"
            onClick={() => {
              setError(null)
              setAddRuntimeOpen(true)
            }}
          >
            <Plus className="size-4" />
            <span>Add runtime</span>
          </Button>
          {showVmOnRuntimes && (
            <Button
              size="sm"
              variant="outline"
              className="h-9 shrink-0 gap-2 rounded-lg"
              onClick={() => void invoke('open_version_manager').catch(() => undefined)}
              title="Open OLS Version Manager in a separate window"
            >
              <img src={vmIcon} alt="" className="size-4 rounded-full" aria-hidden />
              <span>Version Manager</span>
              <ArrowUpRight className="size-3.5 text-muted-foreground" />
            </Button>
          )}
        </div>
      </div>
      }
      toolbar={
      <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
        <div className="flex items-center gap-1 rounded-lg border border-border/60 bg-muted/40 p-1">
          <button
            type="button"
            onClick={() => setFilter('all')}
            className={cn(
              "rounded-md px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer",
              filter === 'all'
                ? "bg-background text-foreground shadow-xs"
                : "text-muted-foreground hover:text-foreground"
            )}
          >
            All ({groups.length})
          </button>
          <button
            type="button"
            onClick={() => setFilter('updates')}
            className={cn(
              "rounded-md px-2.5 py-1 text-xs font-medium transition-colors flex items-center gap-1.5 cursor-pointer",
              filter === 'updates'
                ? "bg-background text-foreground shadow-xs"
                : "text-muted-foreground hover:text-foreground"
            )}
          >
            {updatesAvailableCount > 0 && <span className="size-1.5 rounded-full bg-sky-500 shrink-0" />}
            Updates available ({updatesAvailableCount})
          </button>
          <button
            type="button"
            onClick={() => setFilter('installed')}
            className={cn(
              "rounded-md px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer",
              filter === 'installed'
                ? "bg-background text-foreground shadow-xs"
                : "text-muted-foreground hover:text-foreground"
            )}
          >
            Installed ({installedRuntimesCount})
          </button>
        </div>

        <div className="relative ml-auto min-w-48 flex-1 sm:max-w-72">
          <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            aria-label="Search runtimes"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Escape') setSearch('') }}
            placeholder="Search name or installed version…"
            className="h-8 px-8 text-sm"
          />
          {search && (
            <button
              type="button"
              aria-label="Clear search"
              onClick={() => setSearch('')}
              className="absolute top-1/2 right-2 -translate-y-1/2 cursor-pointer rounded p-0.5 text-muted-foreground hover:text-foreground"
            >
              <X className="size-3.5" />
            </button>
          )}
        </div>

        {updatesAvailableCount > 0 && (
          <Button
            size="sm"
            variant="secondary"
            className="h-8 text-xs font-medium gap-1.5"
            onClick={handleUpdateAll}
          >
            <Download className="size-3.5" />
            Update all ({updatesAvailableCount})
          </Button>
        )}
      </div>
      </div>
      }
    >
      {installError && (
        <ErrorCard
          error={{
            problem: `${installError.version} could not be installed.`,
            cause: installError.message,
            fix: null,
          }}
          onDismiss={() => setInstallError(null)}
          overlay
        />
      )}

      <ScrollableList resetKey={`${filter}:${search}`} overlay={loading && <RuntimeProgress />}>
      <Table className="table-fixed" wrapperClassName={cn('@container/runtimes overflow-visible rounded-none border-0 bg-transparent transition-opacity', loading && 'opacity-90')}>
        <TableHeader sticky>
          <TableRow className="hover:bg-transparent">
            <TableHead className="h-9 w-[26%] text-[11px] font-medium uppercase tracking-wider @[920px]/runtimes:w-[20%]">Runtime</TableHead>
            <TableHead className="h-9 w-[29%] text-[11px] font-medium uppercase tracking-wider @[920px]/runtimes:w-[23%]">Installed</TableHead>
            <TableHead className="h-9 w-[25%] text-[11px] font-medium uppercase tracking-wider @[920px]/runtimes:w-[19%]">Status</TableHead>
            <TableHead className="h-9 w-[20%] text-right text-[11px] font-medium uppercase tracking-wider @[920px]/runtimes:w-[38%]">Actions</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {loading && catalog.length === 0 &&
            Array.from({ length: 6 }, (_, i) => (
              <TableRow key={i} className="h-14 hover:bg-transparent">
                {[0, 1, 2, 3].map((c) => (
                  <TableCell key={c}>
                    <div className="h-4 animate-pulse rounded bg-muted" style={{ width: c === 3 ? '72%' : '60%' }} />
                  </TableCell>
                ))}
              </TableRow>
            ))}
          {(!loading || catalog.length > 0) && filteredGroups.map((g) => {
            const isChecking = ONLINE_CATALOGS.has(g.id) && catalogStatus[g.id] === 'checking'
            const status = groupStatuses.get(g.id) ?? getRuntimeStatus({
              rows: g.rows.map((r) => ({
                key: r.key,
                version: r.version,
                kind: r.kind,
                installed: r.kind === 'custom' || !!r.entry?.installed,
                isDefault: !!r.entry?.is_default,
              })),
              runtimeId: g.id,
            })

            return (
              <TableRow key={g.id} className="h-14 transition-colors hover:bg-muted/40">
                <TableCell className="py-3 align-middle">
                  <span className="flex items-center gap-2 text-[13px] font-medium text-foreground">
                    <TechIcon id={g.id} className="size-4 shrink-0 opacity-90" />
                    <span className="truncate">{g.name}</span>
                  </span>
                </TableCell>
                <TableCell className="py-3 align-middle">
                  {status.totalInstalled === 0 ? (
                    <div className="flex flex-col gap-0.5">
                      <span className="flex items-center gap-1.5 text-xs">
                        <span className="font-mono text-muted-foreground">—</span>
                        <span className="text-slate-600 dark:text-slate-400 font-medium">0 installed</span>
                      </span>
                      {status.installableCount > 0 ? (
                        <span className="text-xs text-slate-600 dark:text-slate-400">
                          {formatAvailableVersions(status.installableCount)}
                        </span>
                      ) : (
                        <span className="text-xs text-muted-foreground">—</span>
                      )}
                    </div>
                  ) : (
                    <div className="flex flex-col gap-0.5">
                      <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
                        {status.defaultVersion ? (
                          <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-xs font-medium text-foreground">
                            {status.defaultVersion}
                          </code>
                        ) : (
                          <span className="font-mono text-muted-foreground">—</span>
                        )}
                        {status.hasDefaultBadge && (
                          <Badge variant="secondary" className="px-1.5 py-0 text-[11px] font-normal">
                            Default
                          </Badge>
                        )}
                        <span className="text-xs text-slate-600 dark:text-slate-400 font-medium">
                          {status.totalInstalled} installed
                        </span>
                      </span>
                      {status.installableCount > 0 ? (
                        <span className="text-xs text-slate-600 dark:text-slate-400">
                          {formatAvailableVersions(status.installableCount)}
                        </span>
                      ) : (
                        <span className="text-xs text-muted-foreground">—</span>
                      )}
                    </div>
                  )}
                </TableCell>
                <TableCell className="py-3 align-middle">
                  <div className="flex flex-col gap-0.5">
                    {status.statusKind === 'checking' && (
                      <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
                        <Spinner className="size-3 shrink-0" />
                        <span>Checking…</span>
                      </span>
                    )}
                    {status.statusKind === 'error' && (
                      <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
                        <span className="size-2 rounded-full bg-muted-foreground/60 shrink-0" />
                        <span>Could not check</span>
                      </span>
                    )}
                    {status.statusKind === 'not_installed' && (
                      <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
                        <span className="size-2 rounded-full bg-muted-foreground/40 shrink-0" />
                        <span>Not installed</span>
                        {isChecking && <span className="text-[11px] text-muted-foreground">· checking</span>}
                      </span>
                    )}
                    {status.statusKind === 'up_to_date' && (
                      <span className="flex items-center gap-1.5 text-xs">
                        <span className="size-2 rounded-full bg-emerald-500 shrink-0" />
                        <span className="font-medium text-slate-700 dark:text-slate-300">Up to date</span>
                        {isChecking && <span className="text-[11px] text-muted-foreground">· checking</span>}
                      </span>
                    )}
                    {status.statusKind === 'update_available' && status.targetUpdateVersion && (() => {
                      const updateVersion = status.targetUpdateVersion
                      const isMajor = status.isMajorUpgrade
                      const updateKey = `${g.id}@${updateVersion}`
                      const updateEvt = progress[updateKey]
                      const isUpdating = pending.has(updateKey) || updateEvt?.kind === 'progress'
                      const updatesHidden = hiddenUpdatesSet.has(g.id)
                      if (updatesHidden) {
                        return (
                          <>
                            <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
                              <span className="size-2 rounded-full bg-muted-foreground/40 shrink-0" />
                              <span>Updates hidden</span>
                            </span>
                            <span className="pl-3.5 text-[11px] text-muted-foreground">
                              Latest: {updateVersion}
                            </span>
                          </>
                        )
                      }
                      return (
                        <>
                          <span className="flex items-center gap-1.5 text-xs">
                            <span className={cn("size-2 rounded-full shrink-0", isUpdating ? "animate-pulse bg-sky-500" : "bg-sky-500 dark:bg-sky-400")} />
                            <span className="font-medium text-foreground">{isUpdating ? 'Updating…' : 'Update available'}</span>
                            {isChecking && <span className="text-[11px] text-muted-foreground">· checking</span>}
                          </span>
                          <span className="flex items-center gap-1.5 pl-3.5 text-xs text-slate-600 dark:text-slate-400">
                            {isUpdating && updateEvt?.kind === 'progress' && updateEvt.state === 'downloading' ? (
                              <span>{formatBytes(updateEvt.downloaded)}{updateEvt.total ? ` / ${formatBytes(updateEvt.total)}` : ''}</span>
                            ) : isUpdating ? (
                              <span>Starting {updateVersion}…</span>
                            ) : (
                              <>
                                <span>Latest: {updateVersion}</span>
                                {isMajor && (
                                  <Badge variant="warning" className="px-1.5 py-0 text-[10px] font-semibold uppercase tracking-wider leading-none">
                                    Major
                                  </Badge>
                                )}
                              </>
                            )}
                          </span>
                        </>
                      )
                    })()}
                  </div>
                </TableCell>
                <TableCell className="py-3 text-right align-middle">
                  {(() => {
                    const showUpdate =
                      status.statusKind === 'update_available' &&
                      Boolean(status.targetUpdateVersion) &&
                      !hiddenUpdatesSet.has(g.id)
                    const updateVersion = status.targetUpdateVersion ?? ''
                    const isMajor = status.isMajorUpgrade
                    const updateKey = `${g.id}@${updateVersion}`
                    const updateEvt = progress[updateKey]
                    const isUpdating = showUpdate && (pending.has(updateKey) || updateEvt?.kind === 'progress')
                    return (
                      <div className="flex flex-col items-end gap-2 @[920px]/runtimes:gap-0">
                        <div className="flex items-center justify-end gap-1.5 @[920px]/runtimes:gap-2">
                          {g.id === 'adminer' && (
                            <Button
                              size="sm"
                              variant="ghost"
                              className="h-8 w-8 shrink-0 p-0 text-muted-foreground hover:text-foreground @[920px]/runtimes:w-auto @[920px]/runtimes:gap-1.5 @[920px]/runtimes:px-2.5 @[920px]/runtimes:text-xs @[920px]/runtimes:font-normal"
                              onClick={() => setAdminerPluginsOpen(true)}
                              title="Customize Adminer theme, startup, port, rows per page, plugins, and drivers"
                              aria-label="Customize Adminer"
                            >
                              <Puzzle className="size-3.5 shrink-0 opacity-80" />
                              <span className="hidden @[920px]/runtimes:inline">Customize</span>
                            </Button>
                          )}
                          {showUpdate && (
                            <Button
                              size="sm"
                              disabled={isUpdating}
                              className={cn(
                                'h-8 w-8 shrink-0 whitespace-nowrap p-0 @[920px]/runtimes:w-auto @[920px]/runtimes:gap-1.5 @[920px]/runtimes:px-3 @[920px]/runtimes:text-xs @[920px]/runtimes:font-medium',
                                isMajor && 'border border-amber-500/40 bg-amber-500/10 text-amber-700 shadow-sm hover:bg-amber-500/20 hover:text-amber-800 dark:text-amber-300 dark:hover:text-amber-200',
                              )}
                              onClick={() => void handleUpdate(g, updateVersion, isMajor)}
                              title={isMajor ? `Major update: download and install ${g.name} ${updateVersion}` : `Download and install ${g.name} ${updateVersion}`}
                              aria-label={isMajor ? `Major update ${g.name} to ${updateVersion}` : `Update ${g.name} to ${updateVersion}`}
                            >
                              {isUpdating ? (
                                <Spinner className="size-3.5 shrink-0" />
                              ) : isMajor ? (
                                <>
                                  <AlertTriangle className="size-3.5 shrink-0 @[920px]/runtimes:hidden" />
                                  <Download className="hidden size-3.5 shrink-0 @[920px]/runtimes:inline" />
                                </>
                              ) : (
                                <Download className="size-3.5 shrink-0" />
                              )}
                              <span className="hidden @[920px]/runtimes:inline">
                                {isUpdating ? 'Updating…' : `Update ${updateVersion}`}
                              </span>
                              {isMajor && !isUpdating && (
                                <Badge variant="warning" className="ml-0.5 hidden px-1 py-0 text-[9px] font-semibold uppercase leading-none @[920px]/runtimes:inline-flex">
                                  Major
                                </Badge>
                              )}
                            </Button>
                          )}
                          {(status.totalInstalled > 0 || hiddenUpdatesSet.has(g.id)) ? (
                            <Button
                              size="sm"
                              variant="ghost"
                              className="size-8 shrink-0 p-0 text-muted-foreground hover:text-foreground"
                              title={hiddenUpdatesSet.has(g.id) ? `Show update notices for ${g.name}` : `Hide update notices for ${g.name}`}
                              aria-label={hiddenUpdatesSet.has(g.id) ? `Show update notices for ${g.name}` : `Hide update notices for ${g.name}`}
                              onClick={() => void toggleRuntimeUpdatesHidden(g.id, !hiddenUpdatesSet.has(g.id))}
                            >
                              {hiddenUpdatesSet.has(g.id) ? <BellOff className="size-3.5 text-amber-500" /> : <Bell className="size-3.5 opacity-60" />}
                            </Button>
                          ) : (
                            <span aria-hidden className="size-8 shrink-0" />
                          )}
                          <Button
                            size="sm"
                            variant="secondary"
                            className="h-8 w-8 shrink-0 p-0 @[920px]/runtimes:w-auto @[920px]/runtimes:min-w-[90px] @[920px]/runtimes:gap-1.5 @[920px]/runtimes:px-3 @[920px]/runtimes:text-xs @[920px]/runtimes:font-normal"
                            onClick={() => openVersions(g)}
                            title={`Manage ${g.name} versions`}
                            aria-label={`Manage ${g.name}`}
                          >
                            <Settings2 className="size-3.5 shrink-0 opacity-80" />
                            <span className="hidden @[920px]/runtimes:inline">Manage</span>
                          </Button>
                        </div>
                        {showUpdate && (
                          <span
                            className={cn(
                              'whitespace-nowrap text-[11px] font-medium leading-none tabular-nums @[920px]/runtimes:hidden',
                              isMajor ? 'text-amber-600 dark:text-amber-400' : 'text-primary',
                            )}
                          >
                            {isUpdating ? 'Updating…' : `${updateVersion} available`}
                          </span>
                        )}
                      </div>
                    )
                  })()}
                </TableCell>
              </TableRow>
            )
          })}
          {(!loading || catalog.length > 0) && filteredGroups.length === 0 && (
            <TableRow className="hover:bg-transparent">
              <TableCell colSpan={4} className="py-6 text-center text-xs text-muted-foreground">
                {search.trim() && (filter === 'all' || tabGroups.length > 0)
                  ? `No runtimes match “${search.trim()}”.`
                  : filter === 'updates'
                  ? 'All runtimes are up to date. No updates available.'
                  : filter === 'installed'
                    ? 'No runtimes are currently installed.'
                    : 'No runtimes in the catalog for this platform yet.'}
              </TableCell>
            </TableRow>
          )}
        </TableBody>
      </Table>
      </ScrollableList>

      <Dialog
        open={!!managedGroup}
        onClose={() => { setManageId(null); setInstallError(null); setVersionSearch(''); setShowPrerelease(false) }}
        wide
        title={`${managedGroup?.name ?? 'Runtime'} versions`}
        description="Version lists refresh in the background and are checked again when needed. Search by version, choose one to install, or manage versions already on this computer."
      >
        {managedGroup && <div className="flex flex-col gap-4">
          <section className="rounded-lg border border-border/60 bg-background/40 p-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-[13px] font-semibold leading-none">Install a version</h3>
              <div className="flex flex-wrap items-center gap-4">
                <label className="flex items-center gap-2 text-xs text-slate-700 dark:text-slate-300 select-none">
                  <span>Show update notices</span>
                  <Switch
                    checked={!hiddenUpdatesSet.has(managedGroup.id)}
                    onChange={(show) => void toggleRuntimeUpdatesHidden(managedGroup.id, !show)}
                    label={`Show update notices for ${managedGroup.name}`}
                  />
                </label>
                <label className="flex items-center gap-1.5 cursor-pointer text-xs font-medium text-slate-700 dark:text-slate-300 select-none">
                  <input
                    type="checkbox"
                    checked={showPrerelease}
                    onChange={(e) => setShowPrerelease(e.target.checked)}
                    className="size-3.5 rounded border-border accent-primary cursor-pointer"
                  />
                  <span>Show pre-release versions</span>
                </label>
              </div>
            </div>
            <p className="mt-1.5 text-xs leading-relaxed text-muted-foreground">
              Vendor SHA-256 checksums are verified when published. {managedGroup.name} archives come directly from the vendor over HTTPS.
              {installable.length > 0 && ` (${formatAvailableVersions(installable.length)} to install)`}
            </p>
            <div className="mt-3 grid gap-2 lg:grid-cols-[minmax(0,1fr)_190px_auto]">
              <Input
                aria-label={`Search ${managedGroup.name} versions`}
                value={versionSearch}
                onChange={(e) => {
                  const query = e.target.value
                  setVersionSearch(query)
                  const firstMatch = installable.find((row) => row.version.toLowerCase().includes(query.trim().toLowerCase()))
                  if (firstMatch) setInstallChoices((prev) => ({ ...prev, [managedGroup!.id]: firstMatch.version }))
                }}
                placeholder="Search versions…"
                className="h-9 text-[13px]"
              />
              <Select
                aria-label={`Available ${managedGroup.name} versions`}
                value={selectedInstall}
                disabled={filteredOptions.length === 0 || dialogChecking}
                onChange={(e) => setInstallChoices((prev) => ({ ...prev, [managedGroup.id]: e.target.value }))}
                className="min-w-0 flex-1"
                triggerClassName="h-9 text-[13px] px-2.5"
              >
                {filteredOptions.length === 0 && dialogChecking && <option value="">Checking vendor list…</option>}
                {filteredOptions.length === 0 && !dialogChecking && unverifiedCount > 0 && <option value="">Verifying cached versions…</option>}
                {filteredOptions.length === 0 && !dialogChecking && unverifiedCount === 0 && installable.length === 0 && patchUpdateTargets.size > 0 && <option value="">Patch updates are shown below</option>}
                {filteredOptions.length === 0 && !dialogChecking && unverifiedCount === 0 && installable.length === 0 && patchUpdateTargets.size === 0 && <option value="">All catalog versions are installed</option>}
                {filteredOptions.length === 0 && !dialogChecking && versionSearch.trim() !== '' && verifiedManaged.length > 0 && <option value="">No versions match your search</option>}
                {[...optionsByMajor].map(([major, rows]) => (
                  <optgroup key={major} label={major === 'Other' ? major : `Major ${major}`}>
                    {rows.map((row) => {
                      const installed = !!row.entry?.installed
                      const isDefault = !!row.entry?.is_default
                      const isPre = isPrerelease(row.version)
                      return (
                        <option key={row.key} value={row.version} disabled={installed}>
                          {row.version}
                          {isPre ? ' · Pre-release' : ''}
                          {installed
                            ? isDefault
                              ? ' · Default'
                              : ' · Installed'
                            : progress[row.key]?.kind === 'progress'
                              ? ' · Installing'
                              : pending.has(row.key)
                                ? ' · Starting…'
                                : ''}
                        </option>
                      )
                    })}
                  </optgroup>
                ))}
              </Select>
              <div className="flex items-center gap-2">
                {isSelectedPrerelease && (
                  <Badge variant="outline" className="h-6 px-2 text-[11px] font-medium border-amber-500/40 text-amber-600 dark:text-amber-400">
                    Pre-release
                  </Badge>
                )}
                <Button
                  variant={isSelectedPrerelease ? 'secondary' : 'default'}
                  className={cn(
                    "h-9 shrink-0 px-3.5 text-[13px]",
                    isSelectedPrerelease && "border border-amber-500/40 text-amber-600 dark:text-amber-400 hover:bg-accent"
                  )}
                  disabled={!selectedInstall || !selectedInstallVisible || installingChoice || installable.length === 0 || dialogChecking}
                  onClick={async () => {
                    const row = installable.find((r) => r.version === selectedInstall)
                    if (!row?.entry) return
                    const isMajor = isMajorUpgrade(managedStatus?.highestInstalledVersion ?? null, selectedInstall)
                    if (isMajor) {
                      const ok = await confirmAction(
                        `Installing ${managedGroup.name} ${selectedInstall} is a major version upgrade.\n\nMajor upgrades may introduce breaking changes, configuration deprecations, or data format incompatibilities with existing databases and applications.\n\nAre you sure you want to proceed with installing ${managedGroup.name} ${selectedInstall}?`,
                        `Major Version Upgrade: ${managedGroup.name} ${selectedInstall}`,
                        `Install ${selectedInstall}`,
                      )
                      if (!ok) return
                    }
                    void install(row.entry)
                  }}
                >
                  {installingChoice ? <Spinner /> : <Download />}
                  {installingChoice ? 'Installing…' : isSelectedPrerelease ? 'Install pre-release' : 'Download and install'}
                </Button>
              </div>
            </div>
            {installingChoice && selectedInstallRow?.entry && selectedInstallEvent?.kind === 'progress' && (() => {
              const live = selectedInstallEvent
              const row = selectedInstallRow.entry!
              const paused = live.state === 'paused'
              const holding = paused || live.state === 'downloading'
              return (
                <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1.5">
                  <p className="text-xs text-muted-foreground">
                    {live.state}: {formatBytes(live.downloaded)}{live.total ? ` / ${formatBytes(live.total)}` : ''}
                    {paused ? ' — held; the download resumes where it stopped' : ''}
                  </p>
                  {holding && (
                    <>
                      <Button size="sm" variant="ghost" className="h-7 px-2 text-xs font-normal text-muted-foreground hover:text-foreground" onClick={() => void setPaused(row, !paused)}>
                        {paused ? <Play className="size-3.5 opacity-70" /> : <Pause className="size-3.5 opacity-70" />} {paused ? 'Resume' : 'Pause'}
                      </Button>
                      <Button size="sm" variant="ghost" className="h-7 px-2 text-xs font-normal text-muted-foreground hover:text-foreground" onClick={() => void stopInstall(row)}>
                        <Square className="size-3 opacity-70" /> Stop
                      </Button>
                    </>
                  )}
                </div>
              )
            })()}
            {dialogChecking && <p className="mt-2 text-xs text-muted-foreground">Checking the vendor’s online version list…</p>}
            {dialogRefreshFailed && (
              <p className="mt-2 text-xs text-muted-foreground">
                Last check failed —{" "}
                <button
                  className="underline underline-offset-2 hover:text-foreground"
                  onClick={() => {
                    setCatalogRefreshing(true)
                    void refreshOnlineCatalog(managedGroup.id)
                      .then((entries) => {
                        if (!entries) return
                        const newest = entries
                          .filter((entry) => !entry.installed && !isPrerelease(entry.version))
                          .sort((a, b) => compareVersionsDesc(a.version, b.version))[0] ?? entries
                            .filter((entry) => !entry.installed)
                            .sort((a, b) => compareVersionsDesc(a.version, b.version))[0]
                        if (newest) setInstallChoices((prev) => ({ ...prev, [managedGroup!.id]: newest.version }))
                      })
                      .catch((err) => setError(err as Diagnostic))
                      .finally(() => setCatalogRefreshing(false))
                  }}
                >
                  retry
                </button>
              </p>
            )}
            {installError && installError.id === managedGroup.id && (
              <p className="mt-2 text-sm text-destructive">{installError.version}: {installError.message}</p>
            )}
          </section>

          {activeDownloads.length > 0 && (
            <section>
              <div className="mb-2 flex items-center justify-between gap-3">
                <div className="flex flex-col gap-0.5">
                  <h3 className="text-[13px] font-semibold leading-none">Downloads in progress</h3>
                  <p className="text-xs text-muted-foreground">Pausing holds the transfer; stopping deletes the partial download and installs nothing.</p>
                </div>
              </div>
              <div className="overflow-hidden rounded-lg border-border/60 border">
                {activeDownloads.map(({ key, entry, live }) => {
                  const paused = live.state === 'paused'
                  return (
                    <div key={key} className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 border-b border-border/60 px-3 py-2 last:border-b-0">
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5 text-[13px] font-medium tabular-nums">
                          <span className="font-mono">{entry.version}</span>
                          {paused && <Badge variant="secondary" className="px-1.5 text-[11px] font-normal">Paused</Badge>}
                          {isPrerelease(entry.version) && (
                            <Badge variant="outline" className="px-1.5 text-[11px] font-normal border-amber-500/40 text-amber-600 dark:text-amber-400">
                              Pre-release
                            </Badge>
                          )}
                        </div>
                        <p className="mt-0.5 text-[11px] text-muted-foreground">
                          {live.state}: {formatBytes(live.downloaded)}{live.total ? ` / ${formatBytes(live.total)}` : ''}
                        </p>
                      </div>
                      <div className="flex shrink-0 items-center gap-0.5">
                        <Button size="sm" variant="ghost" className="h-7 px-2 text-xs font-normal text-muted-foreground hover:text-foreground" onClick={() => void setPaused(entry, !paused)}>
                          {paused ? <Play className="size-3.5 opacity-70" /> : <Pause className="size-3.5 opacity-70" />} {paused ? 'Resume' : 'Pause'}
                        </Button>
                        <Button size="sm" variant="ghost" className="h-7 px-2 text-xs font-normal text-muted-foreground hover:text-foreground" onClick={() => void stopInstall(entry)}>
                          <Square className="size-3 opacity-70" /> Stop
                        </Button>
                      </div>
                    </div>
                  )
                })}
              </div>
            </section>
          )}

          <section>
            <div className="mb-2 flex items-center justify-between gap-3">
              <div className="flex flex-col gap-0.5">
                <h3 className="text-[13px] font-semibold leading-none">Installed versions</h3>
                <p className="text-xs text-muted-foreground">The default is used unless a project or site pins another version.</p>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                {managedGroup.id === 'adminer' && (
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 gap-1.5 px-2.5 text-xs font-normal"
                    onClick={() => setAdminerPluginsOpen(true)}
                    title="Customize theme, startup, port, rows per page, plugins, and drivers (kept across Adminer updates)"
                  >
                    <Puzzle className="size-3.5 opacity-70" /> Customize
                  </Button>
                )}
                <Badge variant="secondary" className="shrink-0 rounded-full px-2 text-[11px] font-normal text-muted-foreground">{installedRows.length} {installedRows.length === 1 ? 'version' : 'versions'}</Badge>
              </div>
            </div>
            <div className="overflow-hidden rounded-lg border border-border/60">
              {installedRows.length === 0 ? <p className="px-3 py-4 text-center text-[13px] text-muted-foreground">No versions installed.</p> : installedRows.map((row) => {
                const isDefault = !!row.entry?.is_default
                const isPre = isPrerelease(row.version)
                return (
                  <div key={row.key} className={`flex flex-wrap items-center justify-between gap-x-3 gap-y-2 border-b border-border/60 px-3 py-2 last:border-b-0 ${isDefault ? 'bg-primary/[0.06]' : ''}`}>
                    <div className="flex min-w-0 items-center gap-2">
                      {isDefault && <span aria-hidden="true" className="h-8 w-0.5 shrink-0 rounded-full bg-primary/70" />}
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5 text-[13px] font-medium tabular-nums">
                          <span className="font-mono">{row.version}</span>
                          {isDefault ? (
                            <Badge variant="secondary" className="px-1.5 text-[11px] font-normal">Default</Badge>
                          ) : row.kind === 'managed' ? (
                            <Badge variant="outline" className="px-1.5 text-[11px] font-normal text-muted-foreground">Installed</Badge>
                          ) : null}
                          {isPre && (
                            <Badge variant="outline" className="px-1.5 text-[11px] font-normal border-amber-500/40 text-amber-600 dark:text-amber-400">
                              Pre-release
                            </Badge>
                          )}
                          {row.kind === 'custom' && <Badge variant="outline" className="px-1.5 text-[11px] font-normal text-muted-foreground">Yours</Badge>}
                          {(() => {
                            const eol = eolFor(row.version)
                            return eol ? <Badge variant={eol.variant} className="px-1.5 text-[11px] font-normal">{eol.variant === 'destructive' ? 'Ended' : 'Security fixes only'}</Badge> : null
                          })()}
                        </div>
                        {row.custom?.path
                          ? <p className="mt-0.5 truncate font-mono text-[11px] text-muted-foreground">{row.custom.path}</p>
                          : row.entry?.installed && <p className="mt-0.5 text-[11px] text-muted-foreground">Managed install</p>}
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-0.5">
                      {row.kind === 'managed' && managedPatchUpdates[row.version] && (() => {
                        const patchVer = managedPatchUpdates[row.version]
                        const patchKey = `${managedGroup.id}@${patchVer}`
                        const isPatching = progress[patchKey]?.kind === 'progress' || pending.has(patchKey)
                        return (
                          <Button
                            size="sm"
                            variant="outline"
                            disabled={isPatching}
                            className="mr-1 h-7 gap-1 border-primary/40 bg-primary/10 px-2 text-xs font-medium text-primary hover:bg-primary hover:text-primary-foreground"
                            onClick={() => startPatchReplace(managedGroup, row.version, patchVer, !!row.entry?.is_default)}
                            title={`Install ${patchVer}, migrate settings/extensions, and replace ${row.version}`}
                          >
                            {isPatching ? <Spinner className="size-3" /> : <ArrowUpCircle className="size-3.5" />}
                            {isPatching ? 'Updating…' : `Update ${patchVer}`}
                          </Button>
                        )
                      })()}
                      {managedGroup.id === 'php' && (row.entry?.installed || row.kind === 'custom') && <>
                        <Button size="sm" variant="ghost" className="h-7 px-2 text-xs font-normal text-muted-foreground hover:text-foreground" onClick={() => setExtVersion(row.version)}><Puzzle className="size-3.5 opacity-70" /> Extensions</Button>
                        <Button size="sm" variant="ghost" className="h-7 px-2 text-xs font-normal text-muted-foreground hover:text-foreground" onClick={() => setXdebugVersion(row.version)}><Bug className="size-3.5 opacity-70" /> Xdebug</Button>
                      </>}
                      {row.kind === 'managed' && row.entry && !row.entry.is_default && <Button size="sm" variant="secondary" className="h-7 px-2.5 text-xs font-normal" onClick={() => void chooseDefault(row.entry!)} title="Make this the default version for new projects and services"><Check className="size-3.5 opacity-70" /> Set default</Button>}
                      {row.kind === 'managed' && row.entry && <Button size="sm" variant="ghost" className="h-7 w-7 px-0 text-muted-foreground hover:text-foreground" onClick={() => void removeRuntime(row.entry!)} title={row.entry.is_default && managedInstalledCount > 1 ? 'Choose another default first' : 'Remove version'} disabled={row.entry.is_default && managedInstalledCount > 1}><Trash2 className="size-3.5 opacity-70" /></Button>}
                      {row.kind === 'custom' && row.custom && <Button size="sm" variant="ghost" className="h-7 w-7 px-0 text-muted-foreground hover:text-foreground" title="Remove from list" onClick={() => void removeCustomInstall(row.custom!)}><Trash2 className="size-3.5 opacity-70" /></Button>}
                    </div>
                  </div>
                )
              })}
            </div>
          </section>
          {error && <Card className="border-destructive/40 bg-destructive/5"><CardContent className="pt-4"><p className="font-medium text-destructive">{error.problem}</p><p className="mt-1 text-sm">{error.cause}</p></CardContent></Card>}
        </div>}
      </Dialog>

      <Dialog
        open={addRuntimeOpen}
        onClose={() => {
          if (!addRuntimeBusy) setAddRuntimeOpen(false)
        }}
        title="Add a runtime"
        description="Scan an existing folder of PHP installs or register a single executable."
        footer={
          <Button variant="ghost" disabled={addRuntimeBusy !== null} onClick={() => setAddRuntimeOpen(false)}>
            Close
          </Button>
        }
      >
        <div className="flex flex-col gap-4">
          <div className="flex items-center justify-between gap-4 rounded-lg border border-border/70 bg-muted/20 p-3.5">
            <div className="min-w-0">
              <p className="text-sm font-medium text-foreground">Scan a folder</p>
              <p className="mt-0.5 text-xs text-muted-foreground">
                Detects and adds every PHP version inside a folder you pick.
              </p>
            </div>
            <Button
              size="sm"
              variant="outline"
              className="h-8 shrink-0 gap-1.5 text-xs"
              disabled={addRuntimeBusy !== null}
              onClick={scanPhpFolder}
              title="Scan a folder for installed runtimes. Adds every PHP version found in the folder you pick"
            >
              {addRuntimeBusy === 'scan-picking' || addRuntimeBusy === 'scanning' ? (
                <Spinner className="size-3.5" />
              ) : (
                <FolderSearch className="size-3.5" />
              )}
              <span>
                {addRuntimeBusy === 'scan-picking'
                  ? 'Opening…'
                  : addRuntimeBusy === 'scan-dialog-open'
                    ? 'Selecting…'
                    : addRuntimeBusy === 'scanning'
                      ? 'Scanning…'
                      : 'Scan folder'}
              </span>
            </Button>
          </div>

          <div className="flex flex-col gap-3 rounded-lg border border-border/70 bg-muted/20 p-3.5">
            <div>
              <p className="text-sm font-medium text-foreground">Register a single executable</p>
              <p className="mt-0.5 text-xs text-muted-foreground">
                Point directly to an existing runtime executable on your machine.
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Select
                aria-label="Executable runtime"
                value={customId}
                disabled={addRuntimeBusy !== null}
                onChange={(e) => setCustomId(e.target.value)}
                className="w-[112px] shrink-0"
                triggerClassName="h-8 text-sm px-2.5"
              >
                {LOCATABLE.map((id) => (
                  <option key={id} value={id}>
                    {id}
                  </option>
                ))}
              </Select>
              <Input
                aria-label="Executable version"
                value={customLabel}
                disabled={addRuntimeBusy !== null}
                onChange={(e) => setCustomLabel(e.target.value)}
                placeholder="Version (e.g. 8.1.2)"
                className="h-8 min-w-36 flex-1 text-sm"
              />
              <Button
                size="sm"
                variant="secondary"
                className="h-8 shrink-0 gap-1.5 text-xs"
                disabled={addRuntimeBusy !== null}
                onClick={addCustomInstall}
              >
                {addRuntimeBusy === 'locate-picking' || addRuntimeBusy === 'locating' ? (
                  <Spinner className="size-3.5" />
                ) : (
                  <FolderSearch className="size-3.5" />
                )}
                <span>
                  {addRuntimeBusy === 'locate-picking'
                    ? 'Opening…'
                    : addRuntimeBusy === 'locate-dialog-open'
                      ? 'Selecting…'
                      : addRuntimeBusy === 'locating'
                        ? 'Adding…'
                        : 'Locate'}
                </span>
              </Button>
            </div>
          </div>

          {addRuntimeBusy && (
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              {(addRuntimeBusy === 'scan-dialog-open' || addRuntimeBusy === 'locate-dialog-open') ? (
                <FolderSearch className="size-3.5 shrink-0 opacity-70" />
              ) : (
                <Spinner className="size-3.5 shrink-0" />
              )}
              <span>
                {addRuntimeBusy === 'scan-picking'
                  ? 'Opening folder picker…'
                  : addRuntimeBusy === 'scan-dialog-open'
                    ? 'Waiting for folder selection…'
                    : addRuntimeBusy === 'scanning'
                      ? 'Scanning selected folder for PHP versions…'
                      : addRuntimeBusy === 'locate-picking'
                        ? 'Opening file picker…'
                        : addRuntimeBusy === 'locate-dialog-open'
                          ? 'Waiting for file selection…'
                          : `Adding ${customId}${customLabel ? ` ${customLabel}` : ''}…`}
              </span>
            </div>
          )}

          {error && (
            <div className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs">
              <p className="font-medium text-destructive">{error.problem}</p>
              <p className="mt-0.5 text-muted-foreground">{error.cause}</p>
            </div>
          )}
        </div>
      </Dialog>

      <PhpExtensionsDialog key={extVersion ?? ''} version={extVersion} onClose={() => setExtVersion(null)} />
      <XdebugDialog key={'x' + (xdebugVersion ?? '')} version={xdebugVersion} onClose={() => setXdebugVersion(null)} />
      <AdminerPluginsDialog
        open={adminerPluginsOpen}
        layer={managedGroup ? 'top' : 'default'}
        onClose={() => setAdminerPluginsOpen(false)}
      />
      <PatchReplaceDialog
        prompt={patchPrompt?.prompt ?? null}
        busy={patchPromptBusy}
        onCancel={() => setPatchPrompt(null)}
        onKeepOld={() => {
          if (!patchPrompt) return
          const cur = patchPrompt
          setPatchPrompt(null)
          startPatchReplace(cur.group, cur.oldVersion, cur.newVersion, cur.wasDefault, false)
        }}
        onStopAndReplace={() => {
          if (!patchPrompt) return
          const cur = patchPrompt
          setPatchPromptBusy(true)
          setPatchPrompt(null)
          startPatchReplace(cur.group, cur.oldVersion, cur.newVersion, cur.wasDefault, true)
          setPatchPromptBusy(false)
        }}
      />

      {error && !managedGroup && !addRuntimeOpen && (
        <Card className="border-destructive/40 bg-destructive/5">
          <CardHeader>
            <CardTitle className="text-destructive">{error.problem}</CardTitle>
          </CardHeader>
          <CardContent>
            <p className="text-sm">{error.cause}</p>
          </CardContent>
        </Card>
      )}
    </PageLayout>
  )
}
