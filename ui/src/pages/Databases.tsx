import { open, save } from '@tauri-apps/plugin-dialog'
import { readTextFile, writeTextFile } from '@tauri-apps/plugin-fs'
import {
  AlertCircle,
  Archive,
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FileUp,
  FolderOpen,
  FolderSearch,
  GripVertical,
  Import,
  Info,
  KeyRound,
  PanelLeft,
  PanelTop,
  Pencil,
  Play,
  Plus,
  Puzzle,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  Upload,
  Wrench,
  X,
} from 'lucide-react'
import { Fragment, useEffect, useRef, useState } from 'react'

import { PageLayout } from '@/components/PageLayout'
import { Spinner } from '@/components/Spinner'
import { ErrorCard } from '@/components/ErrorCard'
import { AdminerPluginsDialog } from '@/components/AdminerPluginsDialog'
import { MigrateDialog } from '@/components/MigrateDialog'
import { ServicePortDialog } from '@/components/ServicePortDialog'
import { StopIcon } from '@/components/StopIcon'
import { ServiceMark, TechIcon } from '@/components/TechIcon'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog } from '@/components/ui/dialog'
import { Field, Select, Tabs } from '@/components/ui/form'
import { Input } from '@/components/ui/input'
import { ToolArgsEditor } from '@/components/ToolArgsEditor'
import { FloatingMenu, type MenuAnchor, type MenuItem } from '@/components/ui/menu'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  type AdminerStatus,
  type ConnectionInfo,
  type DbBackup,
  type DbTool,
  type Diagnostic,
  type DbUser,
  type ToolArgs,
  type ExternalTool,
  type Project,
  type ServiceStatus,
  type SqliteInfo,
  runCommand,
} from '@/core'
import { formatBytes, useAction, usePoll } from '@/lib/hooks'
import { createPersistentCache } from '@/lib/cache'
import { DEFAULT_SERVICE_PORTS, getServiceLifecycleState, useServiceStatuses } from '@/lib/serviceStatus'
import { waitForService } from '@/lib/wait'
import { confirmAction, confirmThen } from '@/lib/confirm'
import { onOpenDatabasesTab, takePendingDatabasesTab } from '@/lib/nav'
import { notify } from '@/lib/notify'
import { cn } from '@/lib/utils'
import presetsCatalog from '@/data/presets.json'
import {
  argsAreEmpty,
  argsSections,
  cleanArgs,
  exportToolsJson,
  slugify,
  summarizeArgs,
  validateImportJson,
  type ToolDefinition,
} from '@/lib/externalTools'

type Tab = 'mariadb' | 'mysql' | 'postgres' | 'mongodb' | 'redis' | 'memcached' | 'sqlite' | 'tools'
type HideableTab = Exclude<Tab, 'tools'>
type TabLayout = 'sidebar' | 'tabs'

const HIDDEN_TABS_KEY = 'ui.databases.hidden_tabs'
const TAB_ORDER_KEY = 'ui.databases.tab_order'
const TAB_LAYOUT_KEY = 'ui.databases.tab_layout'
const DEFAULT_TAB_ORDER: HideableTab[] = ['mariadb', 'mysql', 'postgres', 'mongodb', 'redis', 'memcached', 'sqlite']
const ALL_DATABASE_TABS: { id: Tab; label: string }[] = [
  { id: 'mariadb', label: 'MariaDB' },
  { id: 'mysql', label: 'MySQL' },
  { id: 'postgres', label: 'PostgreSQL' },
  { id: 'mongodb', label: 'MongoDB' },
  { id: 'redis', label: 'Redis' },
  { id: 'memcached', label: 'Memcached' },
  { id: 'sqlite', label: 'SQLite' },
  { id: 'tools', label: 'External tools' },
]
const HIDEABLE_TAB_IDS = new Set<HideableTab>(DEFAULT_TAB_ORDER)

function sanitizeHiddenTabs(raw: unknown): HideableTab[] {
  if (!Array.isArray(raw)) return []
  return raw.filter((v): v is HideableTab => typeof v === 'string' && HIDEABLE_TAB_IDS.has(v as HideableTab))
}

function sanitizeTabOrder(raw: unknown): HideableTab[] {
  const seen = new Set<HideableTab>()
  const out: HideableTab[] = []
  if (Array.isArray(raw)) {
    for (const v of raw) {
      if (typeof v === 'string' && HIDEABLE_TAB_IDS.has(v as HideableTab) && !seen.has(v as HideableTab)) {
        seen.add(v as HideableTab)
        out.push(v as HideableTab)
      }
    }
  }
  for (const id of DEFAULT_TAB_ORDER) {
    if (!seen.has(id)) out.push(id)
  }
  return out
}

type DatabaseToolProps = {
  dbTools: DbTool[]
  externalTools: ExternalTool[]
  defaultTools: Record<string, string>
  setDefaultTool: (engine: string, id: string) => Promise<void>
  adminerStatus: AdminerStatus | null
  refreshAdminer: () => Promise<void>
  confirmOpenDb: boolean
  setConfirmOpenDb: (enabled: boolean) => Promise<void>
}

/** §31–39, §102: SQL databases and users, MongoDB connection info, SQLite files, and external tools. */
const dbServicesCache = createPersistentCache<ServiceStatus[]>('databases_services', [])
// Never trust persisted `running: true` across app restarts/dev reloads; wait for the first live `list_services` check.
let dbServicesVerified = false
const dbToolsCache = createPersistentCache<DbTool[]>('databases_tools', [])
const externalToolsCache = createPersistentCache<ExternalTool[]>('databases_external_tools', [])
const defaultToolsCache = createPersistentCache<Record<string, string>>('databases_default_tools', {})
const sqlDbsCache = createPersistentCache<Record<string, string[]>>('databases_sql_dbs', {})
const sqlUsersCache = createPersistentCache<Record<string, DbUser[]>>('databases_sql_users', {})
const sqlBackupsCache = createPersistentCache<Record<string, DbBackup[]>>('databases_sql_backups', {})
const hiddenTabsCache = createPersistentCache<HideableTab[]>('databases_hidden_tabs', [])
const tabOrderCache = createPersistentCache<HideableTab[]>('databases_tab_order', DEFAULT_TAB_ORDER)
const tabLayoutCache = createPersistentCache<TabLayout>('databases_tab_layout', 'sidebar')
const confirmOpenDbCache = createPersistentCache<boolean>('settings_confirm_open_db', true)
const OPEN_WITH_CONFIRM_KEY = 'database.open_with.confirmation.enabled'

export function DatabasesPage({ onOpenLogs }: { onOpenLogs?: (source?: string | null) => void } = {}) {
  const [tab, setTab] = useState<Tab>('mariadb')
  const [hiddenTabs, setHiddenTabs] = useState<HideableTab[]>(hiddenTabsCache.get)
  const [tabOrder, setTabOrder] = useState<HideableTab[]>(() => sanitizeTabOrder(tabOrderCache.get()))
  const [tabLayout, setTabLayout] = useState<TabLayout>(() => (tabLayoutCache.get() === 'tabs' ? 'tabs' : 'sidebar'))
  const [dragState, setDragState] = useState<{
    id: HideableTab
    startIndex: number
    targetIndex: number
    deltaY: number
    pitch: number
  } | null>(null)
  const [tabMenuOpen, setTabMenuOpen] = useState(false)
  const tabRowRefs = useRef(new Map<HideableTab, HTMLDivElement>())
  const tabOrderRef = useRef<HideableTab[]>(tabOrder)
  tabOrderRef.current = tabOrder
  const suppressTabClickRef = useRef(false)
  const [migrating, setMigrating] = useState(false)
  const [services, setServices] = useState<ServiceStatus[]>(() =>
    dbServicesVerified ? dbServicesCache.get() : dbServicesCache.get().map((s) => ({ ...s, running: false })),
  )
  const [dbTools, setDbTools] = useState<DbTool[]>(dbToolsCache.get)
  const [externalTools, setExternalTools] = useState<ExternalTool[]>(externalToolsCache.get)
  const [defaultTools, setDefaultTools] = useState<Record<string, string>>(defaultToolsCache.get)
  const [adminerStatus, setAdminerStatus] = useState<AdminerStatus | null>(null)
  const [confirmOpenDb, setConfirmOpenDbState] = useState<boolean>(confirmOpenDbCache.get)
  const { error, setError } = useAction()

  useEffect(() => {
    const pendingTab = takePendingDatabasesTab()
    if (pendingTab && (pendingTab === 'tools' || HIDEABLE_TAB_IDS.has(pendingTab as HideableTab))) {
      setTab(pendingTab as Tab)
    }
    return onOpenDatabasesTab((tabId) => {
      if (tabId === 'tools' || HIDEABLE_TAB_IDS.has(tabId as HideableTab)) {
        setTab(tabId as Tab)
      }
    })
  }, [])

  async function refreshAdminer() {
    const r = await runCommand({ type: 'adminer_status' })
    if (r.type === 'adminer_status') setAdminerStatus(r.status)
  }

  useEffect(() => {
    void refreshAdminer().catch(() => {})
    Promise.all([
      runCommand({ type: 'list_db_tools' }),
      runCommand({ type: 'list_external_tools' }),
      runCommand({ type: 'get_setting', key: HIDDEN_TABS_KEY }),
      runCommand({ type: 'get_setting', key: TAB_ORDER_KEY }),
      runCommand({ type: 'get_setting', key: TAB_LAYOUT_KEY }),
      runCommand({ type: 'get_setting', key: OPEN_WITH_CONFIRM_KEY }),
      ...['mariadb', 'mysql', 'postgres', 'mongodb', 'redis', 'sqlite'].map((engine) => runCommand({ type: 'get_setting', key: `database.default_tool.${engine}` })),
    ]).then(([detected, external, hiddenSetting, orderSetting, layoutSetting, confirmOpenSetting, ...settings]) => {
      if (hiddenSetting.type === 'setting') {
        const parsedHidden = sanitizeHiddenTabs(hiddenSetting.value)
        setHiddenTabs(parsedHidden)
        hiddenTabsCache.set(parsedHidden)
      }
      if (orderSetting.type === 'setting') {
        const parsedOrder = sanitizeTabOrder(orderSetting.value)
        setTabOrder(parsedOrder)
        tabOrderCache.set(parsedOrder)
      }
      if (layoutSetting.type === 'setting') {
        const nextLayout: TabLayout = layoutSetting.value === 'tabs' ? 'tabs' : 'sidebar'
        setTabLayout(nextLayout)
        tabLayoutCache.set(nextLayout)
      }
      if (confirmOpenSetting.type === 'setting') {
        const nextConfirm = confirmOpenSetting.value !== false
        setConfirmOpenDbState(nextConfirm)
        confirmOpenDbCache.set(nextConfirm)
      }
      if (detected.type === 'db_tools') {
        setDbTools(detected.tools)
        dbToolsCache.set(detected.tools)
      }
      if (external.type === 'external_tools') {
        setExternalTools(external.tools)
        externalToolsCache.set(external.tools)
      }
      const defaults: Record<string, string> = {}
      const configured = new Set<string>()
      settings.forEach((setting, index) => {
        const engine = ['mariadb', 'mysql', 'postgres', 'mongodb', 'redis', 'sqlite'][index]
        if (setting.type === 'setting' && typeof setting.value === 'string') {
          defaults[engine] = setting.value
          configured.add(engine)
        }
      })
      const builtinTools = detected.type === 'db_tools' ? detected.tools : []
      const registeredTools = external.type === 'external_tools' ? external.tools : []
      for (const [engine, preferred] of Object.entries({ mariadb: 'heidisql', mysql: 'heidisql', postgres: 'heidisql', mongodb: 'nosqlbooster', redis: 'tinyrdm', sqlite: 'dbbrowser' })) {
        if (configured.has(engine)) continue
        const available = builtinTools.some((tool) => tool.id === preferred && tool.found_path) || registeredTools.some((tool) => tool.id === preferred && tool.engines.includes(engine))
        if (available) defaults[engine] = preferred
        else if (engine === 'postgres' && builtinTools.some((tool) => tool.id === 'pgadmin' && tool.found_path)) defaults[engine] = 'pgadmin'
        else if (engine === 'sqlite' && (builtinTools.some((tool) => tool.id === 'heidisql' && tool.found_path) || registeredTools.some((tool) => tool.id === 'heidisql' && tool.engines.includes(engine)))) defaults[engine] = 'heidisql'
        else defaults[engine] = registeredTools.find((tool) => tool.engines.includes(engine))?.id ?? ''
      }
      setDefaultTools(defaults)
      defaultToolsCache.set(defaults)
    }).catch((e) => setError(e as Diagnostic))
  }, [])

  async function setDefaultTool(engine: string, id: string) {
    const prev = defaultTools
    const next = { ...prev, [engine]: id }
    setDefaultTools(next)
    defaultToolsCache.set(next)
    try {
      await runCommand({ type: 'set_setting', key: `database.default_tool.${engine}`, value: id })
    } catch (e) {
      setDefaultTools(prev)
      defaultToolsCache.set(prev)
      setError(e as Diagnostic)
    }
  }

  async function setConfirmOpenDb(enabled: boolean) {
    const prev = confirmOpenDb
    setConfirmOpenDbState(enabled)
    confirmOpenDbCache.set(enabled)
    try {
      await runCommand({ type: 'set_setting', key: OPEN_WITH_CONFIRM_KEY, value: enabled })
    } catch (e) {
      setConfirmOpenDbState(prev)
      confirmOpenDbCache.set(prev)
      setError(e as Diagnostic)
    }
  }

  const refreshServices = async () => {
    const r = await runCommand({ type: 'list_services' })
    if (r.type === 'services') {
      dbServicesVerified = true
      setServices(r.services)
      dbServicesCache.set(r.services)
    }
  }

  usePoll(refreshServices, 4000)

  const hiddenTabSet = new Set<Tab>(hiddenTabs)
  const orderedHideableTabs = tabOrder
    .map((id) => ALL_DATABASE_TABS.find((t) => t.id === id))
    .filter((t): t is { id: HideableTab; label: string } => Boolean(t))
  const toolsTab = ALL_DATABASE_TABS.find((t) => t.id === 'tools')!
  const visibleTabs = [...orderedHideableTabs.filter((t) => !hiddenTabSet.has(t.id)), toolsTab].map((t) => ({
    ...t,
    icon: <TechIcon id={t.id} />,
  }))
  const isDefaultOrder = tabOrder.every((id, idx) => DEFAULT_TAB_ORDER[idx] === id)

  useEffect(() => {
    if (hiddenTabSet.has(tab) && visibleTabs.length > 0) {
      setTab(visibleTabs[0].id)
    }
  }, [tab, hiddenTabs])

  async function updateHiddenTabs(next: HideableTab[]) {
    const previous = hiddenTabs
    const clean = sanitizeHiddenTabs(next)
    setHiddenTabs(clean)
    hiddenTabsCache.set(clean)
    try {
      await runCommand({ type: 'set_setting', key: HIDDEN_TABS_KEY, value: clean })
    } catch (e) {
      setHiddenTabs(previous)
      hiddenTabsCache.set(previous)
      setError(e as Diagnostic)
    }
  }

  async function updateTabOrder(next: HideableTab[]) {
    const previous = tabOrder
    const clean = sanitizeTabOrder(next)
    setTabOrder(clean)
    tabOrderCache.set(clean)
    try {
      await runCommand({ type: 'set_setting', key: TAB_ORDER_KEY, value: clean })
    } catch (e) {
      setTabOrder(previous)
      tabOrderCache.set(previous)
      setError(e as Diagnostic)
    }
  }

  async function updateTabLayout(next: TabLayout) {
    const previous = tabLayout
    setTabLayout(next)
    tabLayoutCache.set(next)
    try {
      await runCommand({ type: 'set_setting', key: TAB_LAYOUT_KEY, value: next })
    } catch (e) {
      setTabLayout(previous)
      tabLayoutCache.set(previous)
      setError(e as Diagnostic)
    }
  }

  function moveTab(id: HideableTab, delta: -1 | 1) {
    const idx = tabOrder.indexOf(id)
    const target = idx + delta
    if (idx < 0 || target < 0 || target >= tabOrder.length) return
    const next = [...tabOrder]
    ;[next[idx], next[target]] = [next[target], next[idx]]
    void updateTabOrder(next)
  }

  function startTabDrag(sourceId: HideableTab, startY: number) {
    const initialOrder = tabOrderRef.current
    const startIndex = initialOrder.indexOf(sourceId)
    if (startIndex < 0) return

    const firstEl = tabRowRefs.current.get(initialOrder[0])
    const secondEl = initialOrder.length > 1 ? tabRowRefs.current.get(initialOrder[1]) : undefined
    const pitch =
      firstEl && secondEl
        ? Math.max(1, secondEl.getBoundingClientRect().top - firstEl.getBoundingClientRect().top)
        : (firstEl?.getBoundingClientRect().height ?? 40) + 6

    const minDelta = -startIndex * pitch
    const maxDelta = (initialOrder.length - 1 - startIndex) * pitch
    let active = false
    let latestTargetIndex = startIndex

    const onPointerMove = (moveEvent: PointerEvent) => {
      const rawDelta = moveEvent.clientY - startY
      if (!active && Math.abs(rawDelta) < 5) return
      if (!active) {
        active = true
        suppressTabClickRef.current = true
      }
      const deltaY = Math.max(minDelta, Math.min(maxDelta, rawDelta))
      const targetIndex = Math.max(
        0,
        Math.min(initialOrder.length - 1, Math.round(startIndex + deltaY / pitch)),
      )
      latestTargetIndex = targetIndex
      setDragState({ id: sourceId, startIndex, targetIndex, deltaY, pitch })
    }

    const onPointerUp = () => {
      window.removeEventListener('pointermove', onPointerMove)
      window.removeEventListener('pointerup', onPointerUp)
      window.removeEventListener('pointercancel', onPointerUp)
      setDragState(null)
      if (active) {
        window.setTimeout(() => {
          suppressTabClickRef.current = false
        }, 0)
        if (latestTargetIndex !== startIndex) {
          const next = [...initialOrder]
          const [moved] = next.splice(startIndex, 1)
          next.splice(latestTargetIndex, 0, moved)
          void updateTabOrder(next)
        }
      }
    }

    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', onPointerUp)
    window.addEventListener('pointercancel', onPointerUp)
  }

  function toggleTabVisibility(id: HideableTab, visible: boolean) {
    const next = visible ? hiddenTabs.filter((t) => t !== id) : hiddenTabs.includes(id) ? hiddenTabs : [...hiddenTabs, id]
    void updateHiddenTabs(next)
  }

  const runningSqlService = services.find((s) => s.running && (s.id === 'mariadb' || s.id === 'mysql' || s.id === 'postgres'))
  const adminerHeaderEngine =
    tab === 'mariadb' || tab === 'mysql' || tab === 'postgres' || tab === 'mongodb' || tab === 'redis' || tab === 'sqlite'
      ? tab
      : runningSqlService?.id ?? 'sqlite'
  const adminerHeaderRunning =
    tab === 'sqlite' || tab === 'tools'
      ? true
      : tab === 'memcached'
        ? Boolean(runningSqlService)
        : Boolean(services.find((s) => s.id === tab)?.running)
  const adminerHeaderName = ALL_DATABASE_TABS.find((t) => t.id === adminerHeaderEngine)?.label ?? adminerHeaderEngine

  const contentScrollRef = useRef<HTMLDivElement>(null)
  useEffect(() => {
    contentScrollRef.current?.scrollTo({ top: 0 })
  }, [tab])

  const activeTabBody = (
    <div className="flex flex-col gap-6 pb-2">
      {(tab === 'mariadb' || tab === 'mysql' || tab === 'postgres') && <SqlEngine key={tab} engine={tab} service={services.find((s) => s.id === tab)} onRefreshServices={refreshServices} onOpenLogs={onOpenLogs} dbTools={dbTools} externalTools={externalTools} defaultTools={defaultTools} setDefaultTool={setDefaultTool} adminerStatus={adminerStatus} refreshAdminer={refreshAdminer} confirmOpenDb={confirmOpenDb} setConfirmOpenDb={setConfirmOpenDb} />}
      {tab === 'mongodb' && <Mongo service={services.find((s) => s.id === 'mongodb')} onRefreshServices={refreshServices} onOpenLogs={onOpenLogs} dbTools={dbTools} externalTools={externalTools} defaultTools={defaultTools} setDefaultTool={setDefaultTool} adminerStatus={adminerStatus} refreshAdminer={refreshAdminer} confirmOpenDb={confirmOpenDb} setConfirmOpenDb={setConfirmOpenDb} />}
      {tab === 'redis' && <Redis service={services.find((s) => s.id === 'redis')} onRefreshServices={refreshServices} onOpenLogs={onOpenLogs} dbTools={dbTools} externalTools={externalTools} defaultTools={defaultTools} setDefaultTool={setDefaultTool} adminerStatus={adminerStatus} refreshAdminer={refreshAdminer} confirmOpenDb={confirmOpenDb} setConfirmOpenDb={setConfirmOpenDb} />}
      {tab === 'memcached' && <Memcached service={services.find((s) => s.id === 'memcached')} onRefreshServices={refreshServices} onOpenLogs={onOpenLogs} />}
      {tab === 'sqlite' && <Sqlite dbTools={dbTools} externalTools={externalTools} defaultTools={defaultTools} setDefaultTool={setDefaultTool} adminerStatus={adminerStatus} refreshAdminer={refreshAdminer} confirmOpenDb={confirmOpenDb} setConfirmOpenDb={setConfirmOpenDb} />}
      {tab === 'tools' && (
        <Tools
          dbTools={dbTools}
          externalTools={externalTools}
          adminerStatus={adminerStatus}
          adminerEngine={adminerHeaderEngine}
          refreshAdminer={refreshAdminer}
          onToolsUpdated={(tools) => {
            setExternalTools(tools)
            externalToolsCache.set(tools)
          }}
        />
      )}
    </div>
  )

  return (
    <>
      <PageLayout
        mode="fill"
        resetKey={tab}
        header={
          <div className="flex items-start justify-between gap-4">
            <div>
              <h1 className="text-2xl font-semibold tracking-tight">Databases</h1>
              <p className="text-sm text-muted-foreground">Create databases and users, see connection details, and open them in your own tool.</p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              <AdminerButton
                engine={adminerHeaderEngine}
                serviceRunning={adminerHeaderRunning}
                serviceName={adminerHeaderName}
                adminerStatus={adminerStatus}
                refreshAdminer={refreshAdminer}
              />
              <Button variant="secondary" onClick={() => setMigrating(true)}>
                <Import /> Import databases
              </Button>
            </div>
          </div>
        }
        toolbar={
          tabLayout === 'tabs' ? (
            <div className="flex items-end justify-between gap-2 shadow-[inset_0_-1px_0_var(--border)]">
              <Tabs
                tabs={visibleTabs}
                value={tab}
                onChange={setTab}
              />
              <div className="flex shrink-0 items-center pb-1.5">
                <Button
                  size="sm"
                  variant="ghost"
                  className="h-7 gap-1.5 px-2 text-xs text-muted-foreground hover:text-foreground"
                  title="Tab settings: layout, order, and visibility"
                  onClick={() => setTabMenuOpen(true)}
                >
                  <SlidersHorizontal className="size-3.5" />
                  <span>Tabs</span>
                  {hiddenTabs.length > 0 && (
                    <Badge variant="secondary" className="px-1.5 py-0 text-[10px] tabular-nums">
                      {ALL_DATABASE_TABS.length - 1 - hiddenTabs.length}/{ALL_DATABASE_TABS.length - 1}
                    </Badge>
                  )}
                </Button>
              </div>
            </div>
          ) : undefined
        }
      >
        <div className="flex min-h-0 flex-1 flex-row gap-5">
          {tabLayout === 'sidebar' && (
            <nav
              key="db-nav"
              className="flex min-h-0 w-48 shrink-0 flex-col justify-between gap-3 border-r border-border/60 pr-3"
              aria-label="Database engines"
            >
              <div className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto overscroll-contain ols-scroll-thin pr-1">
                {visibleTabs.map((t) => {
                  const isActive = tab === t.id
                  const svc = t.id === 'sqlite' || t.id === 'tools' ? undefined : services.find((s) => s.id === t.id)
                  return (
                    <Fragment key={t.id}>
                      {t.id === 'tools' && <div className="my-1.5 h-px bg-border/60" />}
                      <button
                        type="button"
                        aria-current={isActive ? 'page' : undefined}
                        onClick={() => setTab(t.id)}
                        className={cn(
                          'group relative flex w-full cursor-pointer items-center gap-2.5 rounded-xl px-3 py-2 text-left text-sm font-medium transition-all duration-150',
                          isActive
                            ? 'border border-primary/70 bg-gradient-to-r from-primary/15 via-primary/5 to-transparent text-foreground font-semibold shadow-xs dark:border-primary/80 dark:from-primary/20 dark:via-primary/5 dark:to-transparent dark:text-white dark:shadow-[0_0_15px_var(--ring)]'
                            : 'border border-transparent text-muted-foreground hover:bg-accent/40 hover:text-foreground',
                        )}
                      >
                        {isActive && (
                          <span className="absolute left-0 top-2 bottom-2 w-1 rounded-r-full bg-primary shadow-[0_0_8px_var(--primary)]" />
                        )}
                        <span className="inline-flex size-4.5 shrink-0 items-center justify-center transition-transform duration-150 group-hover:scale-105 [&>svg]:size-4.5">
                          {t.icon}
                        </span>
                        <span className="min-w-0 flex-1 truncate">{t.label}</span>
                        {svc && (
                          <span
                            className={cn(
                              'size-2 shrink-0 rounded-full',
                              svc.running
                                ? svc.healthy === false
                                  ? 'bg-amber-500'
                                  : 'bg-emerald-500'
                                : 'bg-muted-foreground/35',
                            )}
                            title={svc.running ? (svc.healthy === false ? 'Unhealthy' : 'Running') : 'Stopped'}
                          />
                        )}
                      </button>
                    </Fragment>
                  )
                })}
              </div>
              <div className="flex shrink-0 items-center border-t border-border/60 pt-2">
                <Button
                  size="sm"
                  variant="ghost"
                  className="h-8 min-w-0 flex-1 justify-between gap-2 px-2.5 text-xs text-muted-foreground hover:text-foreground"
                  title="Tab settings: layout, order, and visibility"
                  onClick={() => setTabMenuOpen(true)}
                >
                  <span className="inline-flex min-w-0 items-center gap-2">
                    <SlidersHorizontal className="size-3.5 shrink-0" />
                    <span className="truncate">Manage tabs</span>
                  </span>
                  {hiddenTabs.length > 0 && (
                    <Badge variant="secondary" className="shrink-0 px-1.5 py-0 text-[10px] tabular-nums">
                      {ALL_DATABASE_TABS.length - 1 - hiddenTabs.length}/{ALL_DATABASE_TABS.length - 1}
                    </Badge>
                  )}
                </Button>
              </div>
            </nav>
          )}

          <div
            key="db-content"
            ref={contentScrollRef}
            className="@container/db-content min-h-0 min-w-0 flex-1 overflow-y-auto overflow-x-hidden overscroll-contain ols-scroll pr-2.5"
          >
            {activeTabBody}
          </div>
        </div>
      </PageLayout>

      <Dialog
        open={tabMenuOpen}
        onClose={() => {
          setDragState(null)
          setTabMenuOpen(false)
        }}
        title="Manage database tabs"
        description="Choose layout, drag or use arrows to reorder, or hide unused databases. External tools stays last."
        footer={
          <>
            {!isDefaultOrder && (
              <Button variant="ghost" onClick={() => void updateTabOrder(DEFAULT_TAB_ORDER)}>
                Reset order
              </Button>
            )}
            {hiddenTabs.length > 0 && (
              <Button variant="ghost" onClick={() => void updateHiddenTabs([])}>
                Show all
              </Button>
            )}
            <Button onClick={() => setTabMenuOpen(false)}>Done</Button>
          </>
        }
      >
        <div className="mb-2 flex items-center justify-between gap-2 rounded-lg border border-border/70 bg-muted/20 px-3 py-1.5">
          <span className="text-xs font-medium text-muted-foreground">Navigation layout</span>
          <div className="inline-flex rounded-md border border-border bg-background/70 p-0.5">
            <button
              type="button"
              onClick={() => void updateTabLayout('sidebar')}
              className={cn(
                'inline-flex cursor-pointer items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors',
                tabLayout === 'sidebar' ? 'bg-primary text-primary-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground',
              )}
            >
              <PanelLeft className="size-3.5" /> Sidebar
            </button>
            <button
              type="button"
              onClick={() => void updateTabLayout('tabs')}
              className={cn(
                'inline-flex cursor-pointer items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors',
                tabLayout === 'tabs' ? 'bg-primary text-primary-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground',
              )}
            >
              <PanelTop className="size-3.5" /> Top tabs
            </button>
          </div>
        </div>
        <div className={cn('flex flex-col gap-1', dragState && 'select-none')}>
          {orderedHideableTabs.map((t, index) => {
            const visible = !hiddenTabSet.has(t.id)
            const isDragging = dragState?.id === t.id
            let shiftY = 0
            if (dragState && !isDragging) {
              if (dragState.startIndex < dragState.targetIndex && index > dragState.startIndex && index <= dragState.targetIndex) {
                shiftY = -dragState.pitch
              } else if (dragState.startIndex > dragState.targetIndex && index >= dragState.targetIndex && index < dragState.startIndex) {
                shiftY = dragState.pitch
              }
            }
            const dragStyle = isDragging
              ? { transform: `translate3d(0, ${dragState.deltaY}px, 0) scale(1.015)` }
              : dragState
                ? { transform: `translate3d(0, ${shiftY}px, 0)`, transition: 'transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1)' }
                : undefined
            return (
              <div
                key={t.id}
                ref={(el) => {
                  if (el) tabRowRefs.current.set(t.id, el)
                  else tabRowRefs.current.delete(t.id)
                }}
                style={dragStyle}
                onPointerDown={(e) => {
                  if (e.button !== 0) return
                  const target = e.target as HTMLElement | null
                  if (target?.closest('[data-no-drag="true"]')) return
                  startTabDrag(t.id, e.clientY)
                }}
                className={cn(
                  'flex w-full items-center justify-between gap-2 rounded-lg border px-2.5 py-1 text-sm',
                  isDragging
                    ? 'relative z-10 border-primary bg-card shadow-lg ring-1 ring-primary/40'
                    : 'border-border/70 bg-card/60 transition-colors',
                )}
              >
                <span
                  className="flex shrink-0 cursor-grab touch-none items-center text-muted-foreground/70 active:cursor-grabbing"
                  title="Drag to reorder"
                >
                  <GripVertical className="size-4" />
                </span>
                <button
                  type="button"
                  aria-pressed={visible}
                  title={visible ? `Hide ${t.label} tab` : `Show ${t.label} tab`}
                  onClick={() => {
                    if (suppressTabClickRef.current) return
                    toggleTabVisibility(t.id, !visible)
                  }}
                  className="flex min-w-0 flex-1 cursor-pointer items-center justify-between gap-3 rounded-md px-1 py-0.5 text-left transition-colors hover:bg-accent/50"
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <TechIcon id={t.id} className="size-4 shrink-0" />
                    <span className={visible ? 'font-medium text-foreground' : 'text-muted-foreground line-through'}>
                      {t.label}
                    </span>
                  </span>
                  <span className="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground">
                    <span>{visible ? 'Shown' : 'Hidden'}</span>
                    {visible ? (
                      <Eye className="size-4 text-primary" />
                    ) : (
                      <EyeOff className="size-4 text-muted-foreground" />
                    )}
                  </span>
                </button>
                <div data-no-drag="true" className="flex shrink-0 items-center gap-0.5 border-l border-border/60 pl-1.5">
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="size-7 p-0 text-muted-foreground hover:text-foreground"
                    disabled={index === 0}
                    aria-label={`Move ${t.label} up`}
                    title="Move up"
                    onClick={() => moveTab(t.id, -1)}
                  >
                    <ArrowUp className="size-3.5" />
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="size-7 p-0 text-muted-foreground hover:text-foreground"
                    disabled={index === orderedHideableTabs.length - 1}
                    aria-label={`Move ${t.label} down`}
                    title="Move down"
                    onClick={() => moveTab(t.id, 1)}
                  >
                    <ArrowDown className="size-3.5" />
                  </Button>
                </div>
              </div>
            )
          })}
        </div>
      </Dialog>
      <MigrateDialog open={migrating} onClose={() => setMigrating(false)} />
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
    </>
  )
}

const DEFAULT_DB_USERNAMES: Record<string, string> = {
  mariadb: 'root',
  mysql: 'root',
  postgres: 'postgres',
  mongodb: '',
  redis: '',
  memcached: '',
}
const CREDENTIAL_ENGINES = new Set(['mariadb', 'mysql', 'postgres', 'mongodb', 'redis'])

function ServiceCredentialsDialog({
  open,
  engine,
  name,
  port,
  onClose,
}: {
  open: boolean
  engine: string
  name: string
  port: number | null
  onClose: () => void
}) {
  const defaultUser = DEFAULT_DB_USERNAMES[engine] ?? ''
  const [savedUsername, setSavedUsername] = useState(defaultUser)
  const [savedPassword, setSavedPassword] = useState('')
  const [draftUsername, setDraftUsername] = useState(defaultUser)
  const [draftPassword, setDraftPassword] = useState('')
  const [editingField, setEditingField] = useState<'username' | 'password' | null>(null)
  const [showPassword, setShowPassword] = useState(false)
  const [loading, setLoading] = useState(false)
  const [saving, setSaving] = useState(false)
  const [copiedField, setCopiedField] = useState<'host' | 'port' | 'user' | 'password' | null>(null)
  const [err, setErr] = useState<string | null>(null)

  useEffect(() => {
    if (!open) {
      setSavedPassword('')
      setDraftPassword('')
      setEditingField(null)
      setShowPassword(false)
      setErr(null)
      setCopiedField(null)
      return
    }
    let alive = true
    setLoading(true)
    setEditingField(null)
    setShowPassword(false)
    setErr(null)
    void (async () => {
      try {
        const userRes = await runCommand({ type: 'get_setting', key: `database.credentials.${engine}.username` })
        const u =
          userRes.type === 'setting' && typeof userRes.value === 'string' && userRes.value.trim()
            ? userRes.value.trim()
            : defaultUser
        let pw = ''
        if (u) {
          const userPwRes = await runCommand({ type: 'get_secret', key: `db.${engine}.${u}` })
          if (userPwRes.type === 'secret' && userPwRes.value) pw = userPwRes.value
        }
        if (!pw) {
          const fallbackRes = await runCommand({ type: 'get_secret', key: `db.${engine}.password` })
          if (fallbackRes.type === 'secret' && fallbackRes.value) pw = fallbackRes.value
        }
        if (!alive) return
        setSavedUsername(u)
        setSavedPassword(pw)
        setDraftUsername(u)
        setDraftPassword(pw)
      } catch (e) {
        if (!alive) return
        const d = e as Diagnostic
        setErr([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
      } finally {
        if (alive) setLoading(false)
      }
    })()
    return () => {
      alive = false
    }
  }, [open, engine, defaultUser])

  async function copyValue(field: 'host' | 'port' | 'user' | 'password', value: string) {
    if (!value) return
    try {
      await navigator.clipboard.writeText(value)
      setCopiedField(field)
      window.setTimeout(() => setCopiedField(null), 1500)
      notify.success(`Copied ${name} ${field}.`)
    } catch {
      notify.error(`Could not copy ${field}.`)
    }
  }

  function startEdit(field: 'username' | 'password') {
    setErr(null)
    if (field === 'username') setDraftUsername(savedUsername)
    else setDraftPassword(savedPassword)
    setShowPassword(false)
    setEditingField(field)
  }

  function cancelEdit() {
    setDraftUsername(savedUsername)
    setDraftPassword(savedPassword)
    setShowPassword(false)
    setErr(null)
    setEditingField(null)
  }

  async function saveField(field: 'username' | 'password') {
    setSaving(true)
    setErr(null)
    try {
      const nextRawUser = field === 'username' ? draftUsername.trim() : savedUsername.trim()
      const resolvedUser = nextRawUser || defaultUser
      const nextPw = field === 'password' ? draftPassword : savedPassword
      if (field === 'username') {
        await runCommand({
          type: 'set_setting',
          key: `database.credentials.${engine}.username`,
          value: nextRawUser,
        })
      }
      const secretKey = resolvedUser ? `db.${engine}.${resolvedUser}` : `db.${engine}.password`
      if (field === 'password' || (field === 'username' && resolvedUser !== savedUsername)) {
        if (nextPw) {
          await runCommand({ type: 'set_secret', key: secretKey, value: nextPw })
          if (resolvedUser) {
            await runCommand({ type: 'delete_secret', key: `db.${engine}.password` })
          }
        } else {
          await runCommand({ type: 'delete_secret', key: secretKey })
          if (resolvedUser) {
            await runCommand({ type: 'delete_secret', key: `db.${engine}.password` })
          }
        }
      }
      setSavedUsername(resolvedUser)
      setSavedPassword(nextPw)
      setDraftUsername(resolvedUser)
      setDraftPassword(nextPw)
      setShowPassword(false)
      setEditingField(null)
      notify.success(`Saved ${name} ${field}.`)
    } catch (e) {
      const d = e as Diagnostic
      setErr([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    } finally {
      setSaving(false)
    }
  }

  return (
    <Dialog
      open={open}
      size="compact"
      onClose={() => {
        if (!saving) onClose()
      }}
      title={`${name} credentials`}
      description="Stored in Windows Credential Manager and used to sign in to Adminer automatically."
      footer={
        <Button variant="ghost" disabled={saving} onClick={onClose}>
          Close
        </Button>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-lg border border-border/60 bg-muted/30 px-3 py-2 text-xs">
          <span className="inline-flex items-center gap-1.5">
            <span className="text-muted-foreground">Host</span>
            <code className="font-mono text-foreground">127.0.0.1</code>
            <button
              type="button"
              onClick={() => void copyValue('host', '127.0.0.1')}
              aria-label="Copy host"
              title="Copy host"
              className="cursor-pointer text-muted-foreground hover:text-foreground"
            >
              {copiedField === 'host' ? <Check className="size-3 text-emerald-500" /> : <Copy className="size-3" />}
            </button>
          </span>
          {port !== null && (
            <span className="inline-flex items-center gap-1.5">
              <span className="text-muted-foreground">Port</span>
              <code className="font-mono text-foreground">{port}</code>
              <button
                type="button"
                onClick={() => void copyValue('port', String(port))}
                aria-label="Copy port"
                title="Copy port"
                className="cursor-pointer text-muted-foreground hover:text-foreground"
              >
                {copiedField === 'port' ? <Check className="size-3 text-emerald-500" /> : <Copy className="size-3" />}
              </button>
            </span>
          )}
        </div>

        <div className="overflow-hidden rounded-lg border border-border/60 bg-muted/20 text-xs">
          {/* Username row */}
          <div
            className={cn(
              'grid grid-cols-[68px_minmax(0,1fr)_auto] items-center gap-3 px-3 py-2.5 transition-colors',
              editingField === 'username' && 'bg-primary/10',
            )}
          >
            <span className="text-muted-foreground">Username</span>
            {editingField === 'username' ? (
              <Input
                value={draftUsername}
                disabled={saving}
                autoFocus
                placeholder={defaultUser || '(empty)'}
                autoComplete="off"
                className="h-7 border-primary/50 bg-background/70 px-2 font-mono text-xs"
                onChange={(e) => setDraftUsername(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault()
                    void saveField('username')
                  } else if (e.key === 'Escape') {
                    e.stopPropagation()
                    cancelEdit()
                  }
                }}
              />
            ) : (
              <code className={cn('truncate font-mono', savedUsername ? 'text-foreground' : 'text-muted-foreground')}>
                {loading ? 'Loading…' : savedUsername || '(empty)'}
              </code>
            )}
            <div className="flex shrink-0 items-center gap-1">
              {!loading && editingField === 'username' ? (
                <>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => void saveField('username')}
                    aria-label="Save username"
                    title="Save username"
                    className="cursor-pointer rounded p-1 text-primary hover:bg-primary/20 disabled:opacity-50"
                  >
                    {saving ? <Spinner className="size-3.5" /> : <Check className="size-3.5" />}
                  </button>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={cancelEdit}
                    aria-label="Cancel username edit"
                    title="Cancel"
                    className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
                  >
                    <X className="size-3.5" />
                  </button>
                </>
              ) : !loading ? (
                <>
                  {savedUsername && (
                    <button
                      type="button"
                      onClick={() => void copyValue('user', savedUsername)}
                      aria-label="Copy username"
                      title="Copy username"
                      className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      {copiedField === 'user' ? <Check className="size-3.5 text-emerald-500" /> : <Copy className="size-3.5" />}
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => startEdit('username')}
                    aria-label="Edit username"
                    title="Edit username"
                    className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
                  >
                    <Pencil className="size-3.5" />
                  </button>
                </>
              ) : null}
            </div>
          </div>

          <div className="h-px bg-border/50" />

          {/* Password row */}
          <div
            className={cn(
              'grid grid-cols-[68px_minmax(0,1fr)_auto] items-center gap-3 px-3 py-2.5 transition-colors',
              editingField === 'password' && 'bg-primary/10',
            )}
          >
            <span className="text-muted-foreground">Password</span>
            {editingField === 'password' ? (
              <Input
                type={showPassword ? 'text' : 'password'}
                value={draftPassword}
                disabled={saving}
                autoFocus
                placeholder="(empty)"
                autoComplete="new-password"
                className="h-7 border-primary/50 bg-background/70 px-2 font-mono text-xs"
                onChange={(e) => setDraftPassword(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault()
                    void saveField('password')
                  } else if (e.key === 'Escape') {
                    e.stopPropagation()
                    cancelEdit()
                  }
                }}
              />
            ) : (
              <code className={cn('truncate font-mono', savedPassword ? 'text-foreground' : 'text-muted-foreground')}>
                {loading ? 'Loading…' : savedPassword ? (showPassword ? savedPassword : '••••••••') : '(empty)'}
              </code>
            )}
            <div className="flex shrink-0 items-center gap-1">
              {!loading && editingField === 'password' ? (
                <>
                  <button
                    type="button"
                    onClick={() => setShowPassword((v) => !v)}
                    aria-label={showPassword ? 'Hide password' : 'Show password'}
                    title={showPassword ? 'Hide password' : 'Show password'}
                    className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                  >
                    {showPassword ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
                  </button>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => void saveField('password')}
                    aria-label="Save password"
                    title="Save password"
                    className="cursor-pointer rounded p-1 text-primary hover:bg-primary/20 disabled:opacity-50"
                  >
                    {saving ? <Spinner className="size-3.5" /> : <Check className="size-3.5" />}
                  </button>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={cancelEdit}
                    aria-label="Cancel password edit"
                    title="Cancel"
                    className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
                  >
                    <X className="size-3.5" />
                  </button>
                </>
              ) : !loading ? (
                <>
                  {savedPassword && (
                    <>
                      <button
                        type="button"
                        onClick={() => void copyValue('password', savedPassword)}
                        aria-label="Copy password"
                        title="Copy password"
                        className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                      >
                        {copiedField === 'password' ? <Check className="size-3.5 text-emerald-500" /> : <Copy className="size-3.5" />}
                      </button>
                      <button
                        type="button"
                        onClick={() => setShowPassword((v) => !v)}
                        aria-label={showPassword ? 'Hide password' : 'Show password'}
                        title={showPassword ? 'Hide password' : 'Show password'}
                        className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
                      >
                        {showPassword ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
                      </button>
                    </>
                  )}
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => startEdit('password')}
                    aria-label="Edit password"
                    title="Edit password"
                    className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
                  >
                    <Pencil className="size-3.5" />
                  </button>
                </>
              ) : null}
            </div>
          </div>
        </div>

        <p className="text-[11px] text-muted-foreground">
          Loaded only while this dialog is open. Passwords stay in the OS keyring — never in plain files, logs, or Adminer URLs.
        </p>
        {err && (
          <p className="whitespace-pre-line break-words [overflow-wrap:anywhere] rounded-md border border-destructive/40 bg-destructive/5 px-2.5 py-2 font-mono text-[11px] leading-relaxed text-destructive">
            {err}
          </p>
        )}
      </div>
    </Dialog>
  )
}

function ServiceBanner({
  service,
  name,
  onRefreshServices,
  onOpenLogs,
  connectionUri,
  buildNote,
  toolProps,
}: {
  service?: ServiceStatus
  name: string
  onRefreshServices: () => Promise<void>
  onOpenLogs?: (source?: string | null) => void
  connectionUri?: string | null
  buildNote?: string | null
  toolProps?: DatabaseToolProps
}) {
  const { error, setError, run } = useAction()
  const [editingPort, setEditingPort] = useState(false)
  const [editingCreds, setEditingCreds] = useState(false)
  const [copiedUri, setCopiedUri] = useState(false)
  const [showBuildInfo, setShowBuildInfo] = useState(false)
  const serviceId = service?.id ?? null
  const supportsCreds = serviceId !== null && CREDENTIAL_ENGINES.has(serviceId)
  const serviceStatuses = useServiceStatuses()
  if (!service) return null
  const state = getServiceLifecycleState(service, serviceStatuses)
  const isStarting = state === 'starting' || state === 'restarting'
  const isStopping = state === 'stopping'
  const isPending = isStarting || isStopping
  const isRunning = state === 'running' || (isStopping && service.running)
  const configurablePort = service.id in DEFAULT_SERVICE_PORTS
  const shownConnection = connectionUri || service.connection

  async function copyConnection() {
    if (!shownConnection) return
    try {
      await navigator.clipboard.writeText(shownConnection)
      setCopiedUri(true)
      window.setTimeout(() => setCopiedUri(false), 1500)
      notify.success(`Copied ${name} connection string.`)
    } catch {
      notify.info(shownConnection)
    }
  }

  return (
    <>
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      <ServicePortDialog service={editingPort ? service : null} onClose={() => setEditingPort(false)} onSaved={onRefreshServices} />
      {supportsCreds && (
        <ServiceCredentialsDialog
          open={editingCreds}
          engine={service.id}
          name={name}
          port={service.original_port ?? service.port ?? null}
          onClose={() => setEditingCreds(false)}
        />
      )}
      <Card>
        <CardContent className="flex flex-col gap-3.5 pt-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex min-w-0 flex-wrap items-center gap-2.5 text-sm">
              <ServiceMark
                id={service.id}
                state={
                  !service.installed
                    ? 'missing'
                    : isStarting
                      ? 'starting'
                      : isStopping
                        ? 'stopping'
                        : state === 'error'
                          ? 'unhealthy'
                          : isRunning
                            ? service.healthy === false
                              ? 'unhealthy'
                              : 'running'
                            : 'stopped'
                }
              />
              <span className="font-semibold">{name}</span>
              {!service.installed ? (
                <Badge variant="outline" className="shrink-0 whitespace-nowrap">not installed (Runtimes page)</Badge>
              ) : isStarting ? (
                <Badge variant="secondary" className="shrink-0 whitespace-nowrap">{state === 'restarting' ? 'Restarting…' : 'Starting…'}</Badge>
              ) : isStopping ? (
                <Badge variant="secondary" className="shrink-0 whitespace-nowrap">Stopping…</Badge>
              ) : isRunning ? (
                <Badge variant="success" className="shrink-0 whitespace-nowrap">● Running on port {service.port}</Badge>
              ) : state === 'error' ? (
                <Badge variant="destructive" className="shrink-0 whitespace-nowrap">Error</Badge>
              ) : (
                <Badge variant="secondary" className="shrink-0 whitespace-nowrap">Stopped</Badge>
              )}
              {service.installed && configurablePort && service.port !== null && (
                <Button
                  size="sm"
                  variant="outline"
                  className="h-7 shrink-0 gap-1.5 px-2.5 text-xs text-muted-foreground hover:text-foreground"
                  title={`Change ${name} port`}
                  aria-label={`Change ${name} port`}
                  onClick={() => setEditingPort(true)}
                >
                  <span className="font-mono">Port {service.original_port ?? service.port}</span>
                  <Pencil className="size-3" />
                </Button>
              )}
            </div>
            <div className="flex shrink-0 flex-wrap items-center gap-2">
              {service.installed && toolProps && (
                <OpenDatabaseButton
                  engine={service.id}
                  variant="split"
                  serviceRunning={isRunning}
                  serviceName={name}
                  {...toolProps}
                />
              )}
              {service.installed && (
                <Button
                  size="sm"
                  variant={isRunning ? 'outline' : 'default'}
                  className={cn(
                    'h-8 gap-1.5 px-3.5 text-xs font-medium shrink-0',
                    isRunning && 'border-amber-500/40 text-amber-600 dark:text-amber-400 hover:bg-amber-500/10 hover:text-amber-500',
                  )}
                  disabled={isPending}
                  onClick={async () => {
                    if (isRunning && !(await confirmAction(`Stop ${service.name}? Anything connected to it will be disconnected.`))) return
                    await run('svc', async () => {
                      await runCommand({ type: isRunning ? 'stop_service' : 'start_service', id: service.id })
                      await waitForService(service.id, isRunning ? 'stopped' : 'running')
                    })
                  }}
                >
                  {isPending ? <Spinner className="size-3.5" /> : isRunning ? <StopIcon className="size-3.5" /> : <Play className="size-3.5" />}
                  <span>{isPending ? (isStarting ? 'Starting…' : 'Stopping…') : isRunning ? 'Stop' : 'Start'}</span>
                </Button>
              )}
            </div>
          </div>

          {shownConnection && (
            <div className="flex items-center justify-between gap-2 rounded-lg border border-border/60 bg-muted/40 px-3.5 py-2">
              <code className="min-w-0 flex-1 truncate font-mono text-xs text-foreground/90" title={shownConnection}>
                {shownConnection}
              </code>
              <div className="flex shrink-0 items-center gap-1.5">
                {supportsCreds && (
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-8 gap-1.5 px-2.5 text-xs text-muted-foreground hover:text-foreground"
                    title={`View or edit ${name} credentials`}
                    onClick={() => setEditingCreds(true)}
                  >
                    <KeyRound className="size-3.5" />
                    <span>Credentials</span>
                  </Button>
                )}
                <Button
                  size="sm"
                  variant="outline"
                  className="size-8 shrink-0 p-0 text-muted-foreground hover:text-foreground"
                  title="Copy connection string"
                  aria-label="Copy connection string"
                  onClick={() => void copyConnection()}
                >
                  {copiedUri ? <Check className="size-3.5 text-emerald-500" /> : <Copy className="size-3.5" />}
                </Button>
              </div>
            </div>
          )}

          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
            <span className="inline-flex items-center gap-1.5">
              <span
                className={cn(
                  'size-2 rounded-full shrink-0',
                  isRunning
                    ? service.healthy !== false
                      ? 'bg-emerald-500'
                      : 'bg-amber-500'
                    : 'bg-muted-foreground/40',
                )}
              />
              <span>
                Health: {isRunning ? (service.healthy !== false ? 'answering' : 'not answering') : 'stopped'}
              </span>
            </span>
            {onOpenLogs && (
              <button
                type="button"
                onClick={() => onOpenLogs(service.log_source || `service:${service.id}`)}
                className="cursor-pointer font-medium text-sky-500 hover:text-sky-400 hover:underline"
              >
                View logs
              </button>
            )}
            {buildNote && (
              <button
                type="button"
                onClick={() => setShowBuildInfo((v) => !v)}
                aria-expanded={showBuildInfo}
                className="inline-flex cursor-pointer items-center gap-1 text-muted-foreground hover:text-foreground"
              >
                <Info className="size-3.5" />
                <span>About this build</span>
              </button>
            )}
          </div>

          {buildNote && showBuildInfo && (
            <p className="rounded-md border border-border/50 bg-muted/25 px-3 py-2 text-xs text-muted-foreground">
              {buildNote}
            </p>
          )}
        </CardContent>
      </Card>
    </>
  )
}

function toolChoices(engine: string, dbTools: DbTool[], externalTools: ExternalTool[]) {
  const serves = (engines: string[]) => engines.length === 0 || engines.includes(engine)
  const map = new Map<
    string,
    { id: string; name: string; found_path: string; engines: string[]; available: boolean; launchMode: 'args' | 'clipboard' }
  >()

  // Registered external tools
  for (const tool of externalTools) {
    if (serves(tool.engines)) {
      map.set(tool.id, {
        id: tool.id,
        name: tool.name,
        found_path: tool.executable,
        engines: tool.engines,
        available: tool.available !== false && Boolean(tool.executable),
        launchMode: tool.launchMode ?? 'args',
      })
    }
  }

  // Built-in detected tools (if not already registered)
  for (const tool of dbTools) {
    if (serves(tool.engines) && !map.has(tool.id)) {
      map.set(tool.id, {
        id: tool.id,
        name: tool.name,
        found_path: tool.found_path ?? '',
        engines: tool.engines,
        available: Boolean(tool.found_path),
        launchMode: ['nosqlbooster', 'tinyrdm', 'pgadmin'].includes(tool.id) ? 'clipboard' : 'args',
      })
    }
  }

  if (['mariadb', 'mysql', 'postgres', 'sqlite', 'redis', 'mongodb'].includes(engine)) {
    map.set('adminer', {
      id: 'adminer',
      name: 'Adminer (Web UI)',
      found_path: 'adminer.php',
      engines: ['mariadb', 'mysql', 'postgres', 'sqlite', 'redis', 'mongodb'],
      available: true,
      launchMode: 'args',
    })
  }

  return Array.from(map.values())
}

const ADMINER_REQUIRED_DRIVERS: Record<string, { id: string; name: string; filename: string }> = {
  redis: { id: 'redis', name: 'Redis Driver', filename: 'redis.php' },
  mongodb: { id: 'mongo', name: 'MongoDB Driver', filename: 'mongo.php' },
  mongo: { id: 'mongo', name: 'MongoDB Driver', filename: 'mongo.php' },
}

type MissingAdminerDriver = {
  id: string
  name: string
  filename: string
  installed: boolean
  note: string | null
}

async function checkMissingAdminerDriver(engine: string): Promise<MissingAdminerDriver | null> {
  const req = ADMINER_REQUIRED_DRIVERS[engine.toLowerCase()]
  if (!req) return null
  const res = await runCommand({ type: 'list_adminer_plugins' })
  if (res.type !== 'adminer_plugins') return null
  const entry = res.report.plugins.find((p) => p.id === req.id)
  if (entry?.installed && entry.enabled) return null
  return {
    id: req.id,
    name: req.name,
    filename: req.filename,
    installed: Boolean(entry?.installed),
    note: entry?.note ?? null,
  }
}

function AdminerDriverPromptDialog({
  missing,
  onClose,
  onInstalled,
}: {
  missing: MissingAdminerDriver | null
  onClose: () => void
  onInstalled: () => void
}) {
  const [installing, setInstalling] = useState(false)
  const [err, setErr] = useState<string | null>(null)

  useEffect(() => {
    if (missing) setErr(null)
  }, [missing])

  async function installOrEnable() {
    if (!missing || installing) return
    setInstalling(true)
    setErr(null)
    try {
      if (missing.installed) {
        await runCommand({ type: 'set_adminer_plugin_enabled', id: missing.id, enabled: true })
        notify.success(`${missing.name} enabled for Adminer.`)
      } else {
        await runCommand({ type: 'install_adminer_plugin', id: missing.id })
        notify.success(`${missing.name} installed and enabled for Adminer.`)
      }
      onClose()
      onInstalled()
    } catch (e) {
      const d = e as Diagnostic
      setErr([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    } finally {
      setInstalling(false)
    }
  }

  return (
    <Dialog
      open={missing !== null}
      size="compact"
      layer="confirm"
      onClose={() => {
        if (!installing) onClose()
      }}
      title={missing ? `${missing.name} required` : 'Driver plugin required'}
      description={
        missing
          ? missing.installed
            ? `${missing.filename} is installed but disabled.`
            : `Adminer needs ${missing.filename} to connect to this database.`
          : undefined
      }
      footer={
        <>
          <Button variant="ghost" disabled={installing} onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={installing} onClick={() => void installOrEnable()} className="gap-1.5">
            {installing ? <Spinner className="size-3.5" /> : <Download className="size-3.5" />}
            <span>
              {installing
                ? missing?.installed
                  ? 'Enabling…'
                  : 'Installing…'
                : missing?.installed
                  ? 'Enable plugin'
                  : 'Install plugin'}
            </span>
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-2.5 text-sm">
        <p className="text-muted-foreground">
          {missing?.installed
            ? `Enable ${missing.name} now and open Adminer right away.`
            : `Install and enable ${missing?.name ?? 'the driver plugin'} now (SHA-256 verified) and open Adminer right away.`}
        </p>
        {missing?.note && (
          <p className="rounded-md border border-amber-500/30 bg-amber-500/10 px-2.5 py-2 text-xs text-amber-700 dark:text-amber-300">
            {missing.note}
          </p>
        )}
        {err && (
          <p className="whitespace-pre-line break-words [overflow-wrap:anywhere] rounded-md border border-destructive/40 bg-destructive/5 px-2.5 py-2 font-mono text-[11px] leading-relaxed text-destructive">
            {err}
          </p>
        )}
      </div>
    </Dialog>
  )
}

function AdminerButton({
  engine,
  database = null,
  path = null,
  serviceRunning = true,
  serviceName,
  adminerStatus,
  refreshAdminer,
}: {
  engine: string
  database?: string | null
  path?: string | null
  serviceRunning?: boolean
  serviceName?: string
  adminerStatus: AdminerStatus | null
  refreshAdminer: () => Promise<void>
}) {
  const { busy, error, setError, run } = useAction()
  const [missingDriver, setMissingDriver] = useState<MissingAdminerDriver | null>(null)
  const label = adminerStatus?.installed ? 'Adminer' : 'Get Adminer'
  const engineLabel = serviceName ?? engine
  const title = !serviceRunning
    ? `Start ${engineLabel} first before opening it in Adminer`
    : !adminerStatus?.php_available
      ? 'Install PHP from the Runtimes page to run Adminer'
      : adminerStatus?.installed
        ? `Open ${database ?? engineLabel} in Adminer (Web UI)`
        : `Download Adminer ${adminerStatus?.available_version ?? ''} and open in browser`

  function openNow() {
    void run('adminer', async () => {
      await runCommand({ type: 'open_adminer', engine, database, path })
      await refreshAdminer()
    })
  }

  return (
    <>
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      <AdminerDriverPromptDialog
        missing={missingDriver}
        onClose={() => setMissingDriver(null)}
        onInstalled={openNow}
      />
      <Button
        size="sm"
        variant="outline"
        className="h-8 gap-1.5 px-2.5 text-xs shrink-0"
        title={title}
        disabled={busy !== null || !serviceRunning}
        onClick={() =>
          run('adminer', async () => {
            const missing = await checkMissingAdminerDriver(engine)
            if (missing) {
              setMissingDriver(missing)
              return
            }
            await runCommand({ type: 'open_adminer', engine, database, path })
            await refreshAdminer()
          })
        }
      >
        {busy === 'adminer' ? <Spinner /> : adminerStatus?.installed ? <ExternalLink className="size-3.5" /> : <Download className="size-3.5" />}
        {busy === 'adminer' ? (adminerStatus?.installed ? 'Opening…' : 'Downloading…') : label}
      </Button>
    </>
  )
}

function OpenDatabaseButton({
  engine,
  database = null,
  path = null,
  dbTools,
  externalTools,
  defaultTools,
  setDefaultTool,
  adminerStatus,
  confirmOpenDb,
  setConfirmOpenDb,
  serviceRunning = true,
  serviceName,
  showToolSelect = true,
  variant = 'inline',
}: DatabaseToolProps & {
  engine: string
  database?: string | null
  path?: string | null
  serviceRunning?: boolean
  serviceName?: string
  showToolSelect?: boolean
  variant?: 'inline' | 'split'
}) {
  const { busy, error, setError, run } = useAction()
  const [confirmDialogOpen, setConfirmDialogOpen] = useState(false)
  const [missingDriver, setMissingDriver] = useState<MissingAdminerDriver | null>(null)
  const [checkingDriver, setCheckingDriver] = useState(false)
  const [dontAskAgain, setDontAskAgain] = useState(false)
  const [menuAnchor, setMenuAnchor] = useState<MenuAnchor | null>(null)
  const splitRef = useRef<HTMLDivElement>(null)
  const choices = toolChoices(engine, dbTools, externalTools)
  const visibleChoices = choices.filter((tool) => tool.available)
  const selectedTool = defaultTools[engine] ?? ''
  const selectedChoice = choices.find((tool) => tool.id === selectedTool)
  const toolName = selectedChoice?.name ?? 'tool'
  const isAvailable = selectedChoice ? selectedChoice.available : true
  const targetLabel = database ?? path ?? serviceName ?? engine
  const splitButtonLabel = selectedTool === 'adminer'
    ? adminerStatus?.installed
      ? 'Open in Adminer'
      : 'Get Adminer'
    : selectedChoice
      ? `Open in ${selectedChoice.name}`
      : 'Open with tool'

  async function launchTool() {
    await run('open', async () => {
      if (selectedChoice && !selectedChoice.available) {
        const diag: Diagnostic = {
          problem: `Executable not found for ${selectedChoice.name}.`,
          cause: selectedChoice.found_path ? `The file "${selectedChoice.found_path}" does not exist on disk.` : 'No executable path has been chosen.',
          fix: 'Open the External tools tab and click "Fix path" to locate the executable.',
        }
        setError(diag)
        notify.error(diag.problem, { details: diag.fix ?? undefined })
        return
      }

      const isClipboard = selectedChoice?.launchMode === 'clipboard'
        || (engine === 'mongodb' && (selectedTool === 'nosqlbooster' || !selectedChoice?.found_path))
        || (engine === 'redis' && (selectedTool === 'tinyrdm' || !selectedChoice?.found_path))
      if (isClipboard) {
        const connection = await runCommand({ type: 'get_connection_info', engine, database, path })
        if (connection.type === 'connection') {
          try {
            await navigator.clipboard.writeText(connection.info.uri)
            const sanitized = connection.info.uri.replace(/:[^:@/]+@/, ':***@')
            notify.success(`Connection URI copied to clipboard (${sanitized}). Paste it into ${toolName}.`)
          } catch {
            notify.info(`Opened ${toolName}. Connect using ${connection.info.uri.replace(/:[^:@/]+@/, ':***@')}`)
          }
        }
      }
      await runCommand({ type: 'open_database', engine, database, path, tool_id: selectedTool || null })
    })
  }

  async function requestOpen() {
    if (!serviceRunning || busy !== null || checkingDriver || !isAvailable) return
    if (selectedTool === 'adminer' && ADMINER_REQUIRED_DRIVERS[engine.toLowerCase()]) {
      setCheckingDriver(true)
      try {
        const missing = await checkMissingAdminerDriver(engine)
        if (missing) {
          setMissingDriver(missing)
          return
        }
      } catch (e) {
        setError(e as Diagnostic)
        return
      } finally {
        setCheckingDriver(false)
      }
    }
    if (!confirmOpenDb) {
      void launchTool()
      return
    }
    setDontAskAgain(false)
    setConfirmDialogOpen(true)
  }

  const launchTitle = !serviceRunning
    ? `Start ${serviceName ?? engine} first before opening it`
    : !isAvailable
      ? `${toolName} executable not found. Fix path under External tools.`
      : `Open ${targetLabel} with ${toolName}`

  const menuItems: MenuItem[] = [
    {
      label: 'Automatic tool',
      icon: <Sparkles className="size-3.5 text-muted-foreground" />,
      checked: selectedTool === '',
      onSelect: () => {
        void setDefaultTool(engine, '').catch((e) => setError(e as Diagnostic))
      },
    },
    ...visibleChoices.map((tool): MenuItem => ({
      label: tool.name,
      icon: <TechIcon id={tool.id} className="size-3.5 shrink-0" />,
      checked: selectedTool === tool.id,
      onSelect: () => {
        void setDefaultTool(engine, tool.id).catch((e) => setError(e as Diagnostic))
      },
    })),
  ]

  return (
    <>
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      <AdminerDriverPromptDialog
        missing={missingDriver}
        onClose={() => setMissingDriver(null)}
        onInstalled={() => void launchTool()}
      />
      {variant === 'split' ? (
        <>
          <div
            ref={splitRef}
            className="inline-flex h-8 min-w-48 shrink-0 items-stretch overflow-hidden rounded-md border border-border bg-secondary text-secondary-foreground shadow-xs"
          >
            <button
              type="button"
              disabled={busy !== null || checkingDriver || !isAvailable || !serviceRunning}
              title={launchTitle}
              onClick={() => void requestOpen()}
              className="inline-flex flex-1 cursor-pointer items-center justify-center gap-1.5 px-3 text-xs font-medium transition-colors hover:bg-accent hover:text-accent-foreground disabled:cursor-not-allowed disabled:opacity-50"
            >
              {busy === 'open' || checkingDriver ? (
                <Spinner className="size-3.5" />
              ) : selectedChoice ? (
                <TechIcon id={selectedChoice.id} className="size-3.5 shrink-0" />
              ) : (
                <Sparkles className="size-3.5 shrink-0 text-muted-foreground" />
              )}
              <span>{busy === 'open' ? 'Opening…' : splitButtonLabel}</span>
            </button>
            <span aria-hidden className="w-px bg-border" />
            <button
              type="button"
              aria-label={`Choose tool for ${serviceName ?? engine}`}
              title="Choose database tool"
              onClick={() => {
                if (menuAnchor) {
                  setMenuAnchor(null)
                  return
                }
                const rect = splitRef.current?.getBoundingClientRect()
                if (rect) setMenuAnchor({ type: 'button', rect, element: splitRef.current })
              }}
              className="inline-flex w-8 cursor-pointer items-center justify-center transition-colors hover:bg-accent hover:text-accent-foreground"
            >
              <ChevronDown className="size-3.5 opacity-80" />
            </button>
          </div>
          {menuAnchor && (
            <FloatingMenu
              items={menuItems}
              anchor={menuAnchor}
              placement="bottom-end"
              matchAnchorWidth
              onClose={() => setMenuAnchor(null)}
            />
          )}
        </>
      ) : (
        <span className="inline-flex shrink-0 items-center gap-2">
          {showToolSelect && (
            <span className="inline-flex items-center gap-2">
              <span className="text-xs text-muted-foreground whitespace-nowrap">Open with</span>
              <Select
                aria-label={`Open ${engine} databases with`}
                title={`Open ${engine} databases with`}
                className="w-44 sm:w-48 shrink-0"
                triggerClassName="h-8 rounded-md px-2.5 text-xs"
                value={selectedTool}
                onChange={(event) => { void setDefaultTool(engine, event.target.value).catch((e) => setError(e as Diagnostic)) }}
              >
                <option value="">Automatic tool</option>
                {visibleChoices.map((tool) => (
                  <option
                    key={tool.id}
                    value={tool.id}
                  >
                    {tool.name}
                  </option>
                ))}
              </Select>
            </span>
          )}
          <Button
            size="sm"
            variant="secondary"
            className="size-8 shrink-0 p-0"
            aria-label={`Open ${targetLabel} with ${toolName}`}
            title={launchTitle}
            disabled={busy !== null || checkingDriver || !isAvailable || !serviceRunning}
            onClick={() => void requestOpen()}
          >
            {busy === 'open' || checkingDriver ? <Spinner /> : <ExternalLink className="size-3.5" />}
          </Button>
        </span>
      )}
      <Dialog
        open={confirmDialogOpen}
        layer="confirm"
        onClose={() => setConfirmDialogOpen(false)}
        title={`Open with ${toolName}`}
        description={`Open ${targetLabel} using ${toolName}?`}
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirmDialogOpen(false)}>
              Cancel
            </Button>
            <Button
              onClick={() => {
                setConfirmDialogOpen(false)
                if (dontAskAgain) {
                  void setConfirmOpenDb(false).catch(() => undefined)
                }
                void launchTool()
              }}
            >
              Open
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3 text-sm">
          <p className="text-muted-foreground">
            {selectedTool === 'adminer'
              ? 'This will launch Adminer in your default browser on a local loopback server.'
              : `This will open ${toolName} for ${targetLabel}.`}
          </p>
          <label className="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground select-none">
            <Checkbox checked={dontAskAgain} onChange={setDontAskAgain} />
            <span>Always open directly without asking (can be changed later in Settings → General → Confirmations)</span>
          </label>
        </div>
      </Dialog>
    </>
  )
}

function ConnectionDetails({ engine, database, path = null }: { engine: string; database: string | null; path?: string | null }) {
  const [info, setInfo] = useState<ConnectionInfo | null>(null)
  const [copied, setCopied] = useState<'uri' | null>(null)
  const { error, setError } = useAction()
  useEffect(() => {
    runCommand({ type: 'get_connection_info', engine, database, path })
      .then((r) => {
        if (r.type === 'connection') setInfo(r.info)
      })
      .catch((e) => setError(e as Diagnostic))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [engine, database, path])

  if (error) {
    return <p className="min-h-36 px-3 py-2 text-xs text-destructive">{error.problem}{error.cause ? ` — ${error.cause}` : ''}{error.fix ? ` ${error.fix}` : ''}</p>
  }
  if (!info) {
    return (
      <div className="min-h-36 space-y-2 bg-muted/40 px-3 py-2" role="status" aria-label="Reading connection details…">
        <p className="text-xs text-muted-foreground">Reading connection details…</p>
        {Array.from({ length: 6 }, (_, index) => (
          <div key={index} className="flex items-center gap-2">
            <span className="h-3 w-16 animate-pulse rounded bg-muted" />
            <span className="h-3 w-2/3 animate-pulse rounded bg-muted" />
          </div>
        ))}
      </div>
    )
  }
  const fields = [
    ['Engine', info.engine],
    ['Host', info.host],
    ['Port', info.port === null ? '—' : String(info.port)],
    ['User', info.user ?? '—'],
    ['Database', info.database ?? '—'],
    ['File', info.path],
  ].filter(([, value]) => value !== null && value !== '') as [string, string][]
  return (
    <div className="min-h-36 space-y-1.5 bg-muted/40 px-3 py-2 text-xs">
      <p className="font-medium text-foreground">Connection details</p>
      <dl className="grid grid-cols-[4.5rem_1fr] gap-x-2 gap-y-0.5">
        {fields.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-muted-foreground">{label}</dt>
            <dd className="font-mono break-all">{value}</dd>
          </div>
        ))}
      </dl>
      <div className="flex items-center gap-2">
        <code className="min-w-0 flex-1 font-mono break-all">{info.uri}</code>
        <Button
          size="sm"
          variant="ghost"
          className="h-6 shrink-0 px-1.5 text-xs"
          title="Copy the connection URI"
          onClick={() => {
            void navigator.clipboard
              .writeText(info.uri)
              .then(() => setCopied('uri'))
              .catch(() => setCopied(null))
          }}
        >
          {copied === 'uri' ? 'Copied' : 'Copy URI'}
        </Button>
      </div>
    </div>
  )
}

const ENGINE_NAMES = { mariadb: 'MariaDB', mysql: 'MySQL', postgres: 'PostgreSQL' } as const

function SqlEngine({ engine, service, onRefreshServices, onOpenLogs, ...toolProps }: { engine: 'mariadb' | 'mysql' | 'postgres'; service?: ServiceStatus; onRefreshServices: () => Promise<void>; onOpenLogs?: (source?: string | null) => void } & DatabaseToolProps) {
  const [dbs, setDbs] = useState<string[]>(() => sqlDbsCache.get()[engine] ?? [])
  const [users, setUsers] = useState<DbUser[]>(() => sqlUsersCache.get()[engine] ?? [])
  const [newDb, setNewDb] = useState('')
  const [newDbCreds, setNewDbCreds] = useState<'root' | 'custom'>('root')
  const [dbUser, setDbUser] = useState({ user: '', password: '' })
  const [user, setUser] = useState({ user: '', password: '', database: '' })
  const [openDb, setOpenDb] = useState<string | null>(null)
  const [dbFilter, setDbFilter] = useState('')
  const [backups, setBackups] = useState<DbBackup[]>(() => sqlBackupsCache.get()[engine] ?? [])
  const [busyDb, setBusyDb] = useState<string | null>(null)
  const [busyBackup, setBusyBackup] = useState<string | null>(null)
  const { busy, error, setError, run } = useAction()
  const running = !!service?.running

  async function refresh() {
    if (!running) return
    const [d, u] = await Promise.all([runCommand({ type: 'list_databases', engine }), runCommand({ type: 'list_db_users', engine })])
    if (d.type === 'names') {
      setDbs(d.names)
      sqlDbsCache.set((all) => ({ ...all, [engine]: d.names }))
    }
    if (u.type === 'db_users') {
      setUsers(u.users)
      sqlUsersCache.set((all) => ({ ...all, [engine]: u.users }))
    }
    const b = await runCommand({ type: 'list_db_backups', engine, database: null })
    if (b.type === 'db_backups') {
      setBackups(b.backups)
      sqlBackupsCache.set((all) => ({ ...all, [engine]: b.backups }))
    }
  }
  useEffect(() => {
    if (!running) {
      setError(null)
      return
    }
    let cancelled = false
    refresh().catch((e) => {
      if (cancelled) return
      const d = e as Diagnostic | undefined
      const msg = `${d?.problem ?? ''} ${d?.cause ?? ''}`.toLowerCase()
      if (
        msg.includes('10061')
        || msg.includes('cannot connect to')
        || msg.includes('connection refused')
        || msg.includes("can't connect to server")
        || msg.includes('could not connect to server')
      ) {
        void onRefreshServices()
        return
      }
      setError(e)
    })
    return () => {
      cancelled = true
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running])

  usePoll(async () => {
    if (running) await refresh().catch(() => undefined)
  }, 4000)

  return (
    <div className="flex flex-col gap-4">
      <ServiceBanner
        service={service}
        name={ENGINE_NAMES[engine]}
        onRefreshServices={onRefreshServices}
        onOpenLogs={onOpenLogs}
        toolProps={toolProps}
      />
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      {running && (
        <div className="grid items-start gap-4 @3xl/db-content:grid-cols-2">
          <Card>
            <CardHeader className="flex-row flex-wrap items-center justify-between gap-2 space-y-0 pb-5">
              <CardTitle className="text-sm">Databases</CardTitle>
              <OpenDatabaseButton
                engine={engine}
                variant="split"
                serviceRunning={running}
                serviceName={ENGINE_NAMES[engine]}
                {...toolProps}
              />
            </CardHeader>
            <CardContent className="flex flex-col gap-3">
              <div className="flex gap-2">
                <Input value={newDb} onChange={(e) => setNewDb(e.target.value)} placeholder="new_database" />
                <Button
                  disabled={!newDb || busy !== null || (newDbCreds === 'custom' && (!dbUser.user || !dbUser.password))}
                  onClick={() =>
                    run('db', async () => {
                      const dbName = newDb.trim()
                      if (dbName) {
                        setDbs((prev) => {
                          const next = prev.includes(dbName) ? prev : [...prev, dbName]
                          sqlDbsCache.set((all) => ({ ...all, [engine]: next }))
                          return next
                        })
                      }
                      await runCommand({
                        type: 'create_database',
                        engine,
                        name: newDb,
                        user: newDbCreds === 'custom' ? dbUser.user : null,
                        password: newDbCreds === 'custom' ? dbUser.password : null,
                      })
                      setNewDb('')
                      setDbUser({ user: '', password: '' })
                      notify.success(
                        newDbCreds === 'custom'
                          ? `Database "${newDb}" and user "${dbUser.user}" created. The password is in the Windows credential store.`
                          : `Database "${newDb}" created (or already existed), owned by the ${engine === 'postgres' ? 'postgres' : 'root'} account.`,
                      )
                      await refresh()
                    })
                  }
                >
                  <Plus /> Create
                </Button>
              </div>
              <div className="flex flex-col gap-2">
                <Select
                  aria-label="Who owns the new database"
                  title="Who owns the new database"
                  className="h-8 w-full text-xs"
                  value={newDbCreds}
                  onChange={(e) => setNewDbCreds(e.target.value as 'root' | 'custom')}
                >
                  <option value="root">Sign in as {engine === 'postgres' ? 'postgres' : 'root'} (no password)</option>
                  <option value="custom">Create a user with a password I choose</option>
                </Select>
                {newDbCreds === 'custom' && (
                  <div className="flex flex-wrap gap-2">
                    <Input
                      aria-label="New database user name"
                      className="w-40"
                      value={dbUser.user}
                      onChange={(e) => setDbUser({ ...dbUser, user: e.target.value })}
                      placeholder="app_user"
                    />
                    <Input
                      aria-label="Password for the new user"
                      type="password"
                      autoComplete="new-password"
                      className="w-48"
                      value={dbUser.password}
                      onChange={(e) => setDbUser({ ...dbUser, password: e.target.value })}
                      placeholder="password"
                    />
                    <span className="self-center text-xs text-muted-foreground">
                      Owns the new database only. Kept in the Windows credential store, never on disk.
                    </span>
                  </div>
                )}
              </div>
              {dbs.length > 0 && (() => {
                const q = dbFilter.trim().toLowerCase()
                const filteredDbs = q ? dbs.filter((d) => d.toLowerCase().includes(q)) : dbs
                return (
                  <>
                    <div className="relative flex items-center">
                      <Search className="pointer-events-none absolute left-2.5 size-3.5 text-muted-foreground" aria-hidden />
                      <Input
                        type="search"
                        value={dbFilter}
                        onChange={(e) => setDbFilter(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === 'Escape' && dbFilter) {
                            e.preventDefault()
                            setDbFilter('')
                          }
                        }}
                        placeholder={`Filter ${dbs.length} databases…`}
                        aria-label="Filter databases"
                        className={cn('h-8 pl-8 text-xs', q ? 'pr-20' : 'pr-3')}
                      />
                      {q && (
                        <div className="absolute right-2 flex items-center gap-1.5">
                          <span className="text-[11px] font-medium tabular-nums text-muted-foreground">
                            {filteredDbs.length}/{dbs.length}
                          </span>
                          <button
                            type="button"
                            onClick={() => setDbFilter('')}
                            aria-label="Clear database filter"
                            className="flex size-4 cursor-pointer items-center justify-center rounded text-muted-foreground hover:text-foreground"
                          >
                            <X className="size-3" />
                          </button>
                        </div>
                      )}
                    </div>
                    {filteredDbs.length > 0 ? (
                      <div className="divide-y divide-border overflow-hidden rounded-lg border border-border">
                        {filteredDbs.map((d) => (
                          <Fragment key={d}>
                            <div className="flex items-center justify-between gap-2 px-3 py-1.5 min-w-0">
                              <span className="truncate text-sm font-medium min-w-0 flex-1">{d}</span>
                              <span className="flex shrink-0 items-center gap-1.5">
                                <Button size="sm" variant="outline" className="h-8 px-2.5 text-xs" title="Back up this database" disabled={busy !== null} onClick={() => { setBusyDb(d); void run('backup', async () => { const r = await runCommand({ type: 'backup_database', engine, database: d }); if (r.type === 'text') notify.success(`Backup saved to ${r.text}`); await refresh() }).finally(() => setBusyDb(null)) }}>
                                  {busyDb === d ? <Spinner /> : <Archive className="size-3.5" />} Back up
                                </Button>
                                <Button
                                  size="sm"
                                  variant={openDb === d ? 'secondary' : 'outline'}
                                  className="size-8 shrink-0 p-0"
                                  aria-label={`Connection details for ${d}`}
                                  aria-expanded={openDb === d}
                                  title="Show connection details (host, port, user, URI)"
                                  onClick={() => setOpenDb(openDb === d ? null : d)}
                                >
                                  <Info className="size-3.5" />
                                </Button>
                                <OpenDatabaseButton engine={engine} database={d} {...toolProps} showToolSelect={false} />
                              </span>
                            </div>
                            {openDb === d && <ConnectionDetails engine={engine} database={d} />}
                          </Fragment>
                        ))}
                      </div>
                    ) : (
                      <p className="rounded-lg border border-dashed border-border px-3 py-4 text-center text-xs text-muted-foreground">
                        No databases match &ldquo;{dbFilter.trim()}&rdquo;.
                      </p>
                    )}
                  </>
                )
              })()}
              {dbs.length === 0 && <p className="text-sm text-muted-foreground">No databases yet.</p>}
            </CardContent>
          </Card>
          <Card className="@3xl/db-content:order-last @3xl/db-content:col-span-2">
            <CardHeader className="pb-2">
              <CardTitle className="text-sm">Backups</CardTitle>
              <CardDescription>SQL dumps kept by OLS. Restoring first saves the current database as a new backup, so it can be undone.</CardDescription>
            </CardHeader>
            <CardContent className="flex flex-col gap-2">
              {backups.length > 0 && (
                <Table>
                  <TableHeader>
                    <TableRow className="hover:bg-transparent">
                      <TableHead>Database</TableHead>
                      <TableHead>Created</TableHead>
                      <TableHead>Size</TableHead>
                      <TableHead className="text-right">Actions</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {backups.map((b) => (
                      <TableRow key={b.file}>
                        <TableCell className="py-1.5 font-medium">{b.database}</TableCell>
                        <TableCell className="py-1.5 text-muted-foreground">{new Date(b.created * 1000).toLocaleString()}</TableCell>
                        <TableCell className="py-1.5 text-muted-foreground">{formatBytes(b.size)}</TableCell>
                        <TableCell className="py-1.5 text-right">
                          <span className="inline-flex flex-wrap justify-end gap-1">
                            <Button
                              size="sm"
                              variant="secondary"
                              disabled={busy !== null}
                              onClick={async () => {
                                if (!(await confirmAction(`Restore "${b.database}" from this backup? The tables in it are replaced. The current data is backed up first.`))) return
                                setBusyBackup(b.file)
                                void run('restore', async () => {
                                  const r = await runCommand({ type: 'restore_database', engine, database: b.database, file: b.file })
                                  notify.success(r.type === 'text' && r.text ? `Restored. The previous data is saved at ${r.text}` : 'Restored.')
                                  await refresh()
                                }).finally(() => setBusyBackup(null))
                              }}
                            >
                              {busyBackup === b.file ? <Spinner /> : <RotateCcw className="size-3.5" />} Restore
                            </Button>
                            <Button
                              size="sm"
                              variant="ghost"
                              title="Delete this backup"
                              disabled={busy !== null}
                              onClick={() =>
                                confirmThen('Delete this backup file?', () =>
                                  run('delete', async () => {
                                    setBackups((prev) => {
                                      const next = prev.filter((x) => x.file !== b.file)
                                      sqlBackupsCache.set((all) => ({ ...all, [engine]: next }))
                                      return next
                                    })
                                    await runCommand({ type: 'delete_db_backup', engine, file: b.file })
                                    await refresh()
                                  }),
                                )
                              }
                            >
                              <Trash2 className="size-3.5" />
                            </Button>
                          </span>
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              )}
              {backups.length === 0 && <p className="text-sm text-muted-foreground">No backups yet. Use “Back up” next to a database.</p>}
            </CardContent>
          </Card>
          <Card className="@container">
            <CardHeader className="pb-2">
              <CardTitle className="text-sm">Users</CardTitle>
              <CardDescription>Passwords are kept in the Windows credential store, never on disk.</CardDescription>
            </CardHeader>
            <CardContent className="flex flex-col gap-3">
              <div className="grid grid-cols-1 gap-2 @lg:grid-cols-3">
                <Field label="User">
                  <Input value={user.user} onChange={(e) => setUser({ ...user, user: e.target.value })} placeholder="user" />
                </Field>
                <Field label="Password">
                  <Input type="password" value={user.password} onChange={(e) => setUser({ ...user, password: e.target.value })} placeholder="password" />
                </Field>
                <Field label="Database">
                  <Input value={user.database} onChange={(e) => setUser({ ...user, database: e.target.value })} placeholder="database" />
                </Field>
              </div>
              <div>
                <Button
                  size="sm"
                  className="w-full @lg:w-auto"
                  disabled={!user.user || !user.password || !user.database || busy !== null}
                  onClick={() =>
                    run('user', async () => {
                      const newUser = user.user.trim()
                      if (newUser) {
                        setUsers((prev) => {
                          const next = [...prev, { user: newUser, host: '%', databases: [user.database] }]
                          sqlUsersCache.set((all) => ({ ...all, [engine]: next }))
                          return next
                        })
                      }
                      await runCommand({ type: 'create_db_user', engine, ...user })
                      setUser({ user: '', password: '', database: '' })
                      await refresh()
                    })
                  }
                >
                  Create user with full access to that database
                </Button>
              </div>
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>User</TableHead>
                    <TableHead>Host</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {users.map((u) => (
                    <TableRow key={`${u.user}@${u.host}`}>
                      <TableCell>{u.user}</TableCell>
                      <TableCell className="text-muted-foreground">{u.host}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </CardContent>
          </Card>
        </div>
      )}
    </div>
  )
}

function Mongo({ service, onRefreshServices, onOpenLogs, ...toolProps }: { service?: ServiceStatus; onRefreshServices: () => Promise<void>; onOpenLogs?: (source?: string | null) => void } & DatabaseToolProps) {
  const [info, setInfo] = useState<ConnectionInfo | null>(null)
  useEffect(() => {
    runCommand({ type: 'get_connection_info', engine: 'mongodb', database: null, path: null })
      .then((r) => r.type === 'connection' && setInfo(r.info))
      .catch(() => undefined)
  }, [service?.port])
  return (
    <div className="flex flex-col gap-4">
      <ServiceBanner
        service={service}
        name="MongoDB"
        onRefreshServices={onRefreshServices}
        onOpenLogs={onOpenLogs}
        connectionUri={info?.uri}
        buildNote="Local MongoDB server managed from the Runtimes page, listening on 127.0.0.1 only."
        toolProps={toolProps}
      />
    </div>
  )
}

function Redis({ service, onRefreshServices, onOpenLogs, ...toolProps }: { service?: ServiceStatus; onRefreshServices: () => Promise<void>; onOpenLogs?: (source?: string | null) => void } & DatabaseToolProps) {
  const [info, setInfo] = useState<ConnectionInfo | null>(null)
  const { error, setError } = useAction()
  useEffect(() => {
    runCommand({ type: 'get_connection_info', engine: 'redis', database: null, path: null })
      .then((r) => r.type === 'connection' && setInfo(r.info))
      .catch((e) => setError(e))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [service?.port])
  return (
    <div className="flex flex-col gap-4">
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      <ServiceBanner
        service={service}
        name="Redis"
        onRefreshServices={onRefreshServices}
        onOpenLogs={onOpenLogs}
        connectionUri={info?.uri}
        buildNote="Runs the Windows build of Redis from the Runtimes page (the community redis-windows project). It listens on 127.0.0.1 only."
        toolProps={toolProps}
      />
    </div>
  )
}

/** A key/value cache: no GUI tool ships for it, so the panel is status + connection only. */
function Memcached({ service, onRefreshServices, onOpenLogs }: { service?: ServiceStatus; onRefreshServices: () => Promise<void>; onOpenLogs?: (source?: string | null) => void }) {
  const [info, setInfo] = useState<ConnectionInfo | null>(null)
  const { error, setError } = useAction()
  useEffect(() => {
    runCommand({ type: 'get_connection_info', engine: 'memcached', database: null, path: null })
      .then((r) => r.type === 'connection' && setInfo(r.info))
      .catch((e) => setError(e))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [service?.port])
  return (
    <div className="flex flex-col gap-4">
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      <ServiceBanner
        service={service}
        name="Memcached"
        onRefreshServices={onRefreshServices}
        onOpenLogs={onOpenLogs}
        connectionUri={info?.uri}
        buildNote="Runs the Windows build of Memcached from the Runtimes page (the community native port). It listens on 127.0.0.1 only and keeps everything in RAM, so its memory cap lives in Settings → Resources."
      />
    </div>
  )
}

function Sqlite(toolProps: DatabaseToolProps) {
  const [dbs, setDbs] = useState<SqliteInfo[]>([])
  const [projects, setProjects] = useState<Project[]>([])
  const [projectId, setProjectId] = useState('')
  const [msg, setMsg] = useState<string | null>(null)
  const { busy, error, setError, run } = useAction()

  async function refresh() {
    const r = await runCommand({ type: 'list_sqlite' })
    if (r.type === 'sqlite_list') setDbs(r.databases)
  }
  useEffect(() => {
    void refresh()
    runCommand({ type: 'list_projects' }).then((r) => r.type === 'projects' && setProjects(r.projects))
  }, [])

  return (
    <div className="flex flex-col gap-4">
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />
      {msg && <p className="rounded-lg border border-border bg-muted/40 p-3 text-sm">{msg}</p>}
      <Card>
        <CardHeader className="flex-row flex-wrap items-center justify-between gap-2 space-y-0 pb-5">
          <CardTitle className="text-sm">SQLite databases</CardTitle>
          <div className="flex flex-wrap items-center gap-2 min-w-0">
            <AdminerButton engine="sqlite" adminerStatus={toolProps.adminerStatus} refreshAdminer={toolProps.refreshAdminer} />
            <Select value={projectId} onChange={(e) => setProjectId(e.target.value)} className="w-44 min-w-0">
              <option value="">— project —</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>{p.name}</option>
              ))}
            </Select>
            <Button size="sm" variant="secondary" disabled={!projectId || busy !== null} onClick={() => run('detect', async () => { const r = await runCommand({ type: 'detect_sqlite', project_id: projectId }); if (r.type === 'sqlite_list') setMsg(`Found ${r.databases.length} database file(s) in the project.`); await refresh() })}>
              Detect in project
            </Button>
            <Button size="sm" variant="secondary" onClick={() => run('add', async () => { const p = await open({ filters: [{ name: 'SQLite', extensions: ['sqlite', 'sqlite3', 'db'] }] }); if (p && !Array.isArray(p)) { await runCommand({ type: 'associate_sqlite', path: p, project_id: projectId || null }); await refresh() } })}>
              <FolderSearch /> Add existing
            </Button>
            <Button size="sm" onClick={() => run('create', async () => { const p = await save({ title: 'New SQLite database', defaultPath: 'database.sqlite' }); if (p) { await runCommand({ type: 'create_sqlite', path: p, project_id: projectId || null }); await refresh() } })}>
              <Plus /> Create
            </Button>
          </div>
        </CardHeader>
        <CardContent className="flex flex-col gap-2">
          {dbs.map((d) => (
            <div key={d.path} className="flex flex-col gap-2.5 @4xl/db-content:flex-row @4xl/db-content:items-center @4xl/db-content:justify-between rounded-lg border border-border px-3 py-2.5 min-w-0">
              <div className="min-w-0 w-full @4xl/db-content:w-auto @4xl/db-content:flex-1">
                <div className="flex flex-wrap items-center gap-2 text-sm font-medium">
                  <span className="truncate">{d.name}</span>
                  {!d.exists && <Badge variant="destructive" className="shrink-0">missing</Badge>}
                  {d.project_id && <span className="text-xs text-muted-foreground">{projects.find((p) => p.id === d.project_id)?.name}</span>}
                </div>
                <div className="truncate font-mono text-xs text-muted-foreground">{d.path} · {formatBytes(d.size_bytes)} · {d.backups.length} backup(s)</div>
              </div>
              <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                <Button size="sm" variant="outline" className="h-8 px-2.5 text-xs" onClick={() => run('check', async () => { const r = await runCommand({ type: 'check_sqlite', path: d.path }); if (r.type === 'integrity') setMsg(r.result.ok ? `${d.name}: integrity check passed.` : `${d.name}: ${r.result.detail}`) })}>Integrity</Button>
                <Button size="sm" variant="outline" className="h-8 px-2.5 text-xs" onClick={() => run('backup', async () => { const r = await runCommand({ type: 'backup_sqlite', path: d.path }); if (r.type === 'text') setMsg(`Backed up to ${r.text}`); await refresh() })}>Backup</Button>
                <Button size="sm" variant="outline" className="h-8 px-2.5 text-xs" disabled={d.backups.length === 0} onClick={() => run('restore', async () => { if (!(await confirmAction('Restore the newest backup? The current file is backed up first.'))) return; const r = await runCommand({ type: 'restore_sqlite', path: d.path, backup: d.backups[0] }); if (r.type === 'text') setMsg(`Restored. Previous file saved as ${r.text || '(none)'}`); await refresh() })}>Restore</Button>
                <span aria-hidden className="mx-0.5 hidden h-4 w-px bg-border sm:inline-block" />
                <OpenDatabaseButton engine="sqlite" path={d.path} variant="split" {...toolProps} />
                <Button size="sm" variant="ghost" className="size-8 shrink-0 p-0 text-muted-foreground hover:text-destructive" title="Forget (the file stays on disk)" onClick={() => confirmThen(`Forget ${d.name}? The file stays on disk.`, () => run('forget', async () => { await runCommand({ type: 'forget_sqlite', path: d.path }); await refresh() }))}>
                  <Trash2 className="size-3.5" />
                </Button>
              </div>
            </div>
          ))}
          {dbs.length === 0 && <p className="text-sm text-muted-foreground">No SQLite databases registered yet.</p>}
        </CardContent>
      </Card>
    </div>
  )
}

/** Every engine a registered tool may claim — mirrors `KNOWN_ENGINES` in `dbtools.rs`. */
const TOOL_ENGINES = [
  { id: 'mariadb', label: 'MariaDB' },
  { id: 'mysql', label: 'MySQL' },
  { id: 'postgres', label: 'PostgreSQL' },
  { id: 'mongodb', label: 'MongoDB' },
  { id: 'redis', label: 'Redis' },
  { id: 'memcached', label: 'Memcached' },
  { id: 'sqlite', label: 'SQLite' },
] as const

interface ToolsProps {
  dbTools: DbTool[]
  externalTools: ExternalTool[]
  adminerStatus: AdminerStatus | null
  adminerEngine: string
  refreshAdminer: () => Promise<void>
  onToolsUpdated: (tools: ExternalTool[]) => void
}

function Tools({ dbTools, externalTools, adminerStatus, adminerEngine, refreshAdminer, onToolsUpdated }: ToolsProps) {
  const [adminerPluginsOpen, setAdminerPluginsOpen] = useState(false)
  const [tools, setTools] = useState<ExternalTool[]>(externalTools)
  const [presetSearch, setPresetSearch] = useState('')
  const [editorOpen, setEditorOpen] = useState(false)
  const [editingId, setEditingId] = useState<string | null>(null)
  const [draft, setDraft] = useState({
    id: '',
    name: '',
    engines: [] as string[],
    launchMode: 'args' as 'args' | 'clipboard',
    executable: '',
    args: ['{uri}'] as ToolArgs,
    isCustomId: false,
  })

  // Import modal state
  const [importOpen, setImportOpen] = useState(false)
  const [importDragActive, setImportDragActive] = useState(false)
  const [importError, setImportError] = useState<Diagnostic | null>(null)
  const [importPending, setImportPending] = useState<ToolDefinition[] | null>(null)
  const [duplicateActions, setDuplicateActions] = useState<Record<string, 'skip' | 'overwrite' | 'rename'>>({})

  const { busy, error, setError, run } = useAction()

  useEffect(() => {
    runCommand({ type: 'list_external_tools' }).then((r) => {
      if (r.type === 'external_tools') {
        setTools(r.tools)
        onToolsUpdated(r.tools)
      }
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  function resetDraft() {
    setEditingId(null)
    setDraft({
      id: '',
      name: '',
      engines: [],
      launchMode: 'args',
      executable: '',
      args: ['{uri}'],
      isCustomId: false,
    })
  }

  function closeEditor() {
    resetDraft()
    setEditorOpen(false)
  }

  function openNewEditor() {
    resetDraft()
    setEditorOpen(true)
  }

  function openEditEditor(t: ExternalTool) {
    setEditingId(t.id)
    setDraft({
      id: t.id,
      name: t.name,
      engines: [...t.engines],
      launchMode: t.launchMode ?? 'args',
      args: t.args,
      executable: t.executable,
      isCustomId: true,
    })
    setEditorOpen(true)
  }

  function handleNameChange(name: string) {
    if (!draft.isCustomId && !editingId) {
      setDraft((curr) => ({
        ...curr,
        name,
        id: slugify(name),
      }))
    } else {
      setDraft((curr) => ({ ...curr, name }))
    }
  }

  function handleIdChange(id: string) {
    setDraft((curr) => ({
      ...curr,
      id: id.toLowerCase().replace(/\s+/g, '-'),
      isCustomId: true,
    }))
  }

  function applyPreset(p: ToolDefinition) {
    const existing = tools.find((t) => t.id === p.id)
    const detected = dbTools.find((d) => d.id === p.id)?.found_path ?? ''

    setEditingId(existing ? existing.id : null)
    setDraft({
      id: p.id,
      name: p.name,
      engines: [...p.engines],
      launchMode: p.launchMode,
      args: argsAreEmpty(p.args) && p.launchMode === 'args' ? ['{uri}'] : p.args,
      executable: existing?.executable || detected,
      isCustomId: true,
    })
    setEditorOpen(true)
  }

  async function handleBrowseExe() {
    const picked = await open({
      title: 'Select program executable',
      multiple: false,
      directory: false,
      filters: [{ name: 'Executable', extensions: ['exe'] }],
    })
    if (picked && !Array.isArray(picked)) {
      setDraft((curr) => ({ ...curr, executable: picked }))
    }
  }


  async function handleSave() {
    if (!draft.id.trim() || !draft.name.trim()) return

    await run('save', async () => {
      const tool: ExternalTool = {
        id: draft.id.trim().toLowerCase(),
        name: draft.name.trim(),
        engines: draft.engines,
        launchMode: draft.launchMode,
        executable: draft.executable.trim(),
        args:
          draft.launchMode === 'clipboard' ? [] : cleanArgs(draft.args, argsSections(draft.engines)),
      }

      const res = await runCommand({ type: 'save_external_tool', tool })
      if (res.type === 'external_tools') {
        setTools(res.tools)
        onToolsUpdated(res.tools)
        notify.success(`Tool "${tool.name}" saved.`)
        closeEditor()
      }
    })
  }

  async function fixPath(tool: ExternalTool) {
    const picked = await open({
      title: `Locate executable for ${tool.name}`,
      multiple: false,
      directory: false,
      filters: [{ name: 'Executable', extensions: ['exe'] }],
    })
    if (!picked || Array.isArray(picked)) return

    await run(`fix:${tool.id}`, async () => {
      const updated: ExternalTool = {
        ...tool,
        executable: picked,
      }
      const res = await runCommand({ type: 'save_external_tool', tool: updated })
      if (res.type === 'external_tools') {
        setTools(res.tools)
        onToolsUpdated(res.tools)
        notify.success(`Path updated for "${tool.name}".`)
        if (editingId === tool.id) {
          setDraft((curr) => ({ ...curr, executable: picked }))
        }
      }
    })
  }

  async function handleExport() {
    const dest = await save({
      title: 'Export external tools',
      defaultPath: 'external_tools.json',
      filters: [{ name: 'JSON', extensions: ['json'] }],
    })
    if (!dest) return

    await run('export', async () => {
      const json = exportToolsJson(tools)
      try {
        await writeTextFile(dest, json)
      } catch {
        // Web fallback if running without full Tauri FS
        const blob = new Blob([json], { type: 'application/json' })
        const url = URL.createObjectURL(blob)
        const a = document.createElement('a')
        a.href = url
        a.download = 'external_tools.json'
        a.click()
        URL.revokeObjectURL(url)
      }
      notify.success(`Exported ${tools.length} tool(s) to ${dest}.`)
    })
  }

  async function processImportContent(content: string) {
    setImportError(null)
    const result = validateImportJson(content)
    if (!result.ok) {
      setImportError({
        problem: result.problem,
        cause: result.cause,
        fix: result.fix,
      })
      setImportPending(null)
      return
    }

    setImportPending(result.tools)
    const actions: Record<string, 'skip' | 'overwrite' | 'rename'> = {}
    for (const t of result.tools) {
      if (tools.some((existing) => existing.id === t.id)) {
        actions[t.id] = 'skip'
      }
    }
    setDuplicateActions(actions)
  }

  async function handlePickImportFile() {
    const picked = await open({
      title: 'Import external tools',
      multiple: false,
      directory: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    })
    if (!picked || Array.isArray(picked)) return

    try {
      const content = await readTextFile(picked)
      await processImportContent(content)
    } catch (err) {
      setImportError({
        problem: 'Could not read import file.',
        cause: err instanceof Error ? err.message : String(err),
        fix: 'Check that the file exists and is accessible.',
      })
    }
  }

  async function handleConfirmImport() {
    if (!importPending) return

    await run('import', async () => {
      let addedCount = 0
      let overwrittenCount = 0
      let skippedCount = 0
      let latestList = tools

      for (const t of importPending) {
        const isDuplicate = latestList.some((existing) => existing.id === t.id)
        let finalId = t.id

        if (isDuplicate) {
          const action = duplicateActions[t.id] ?? 'skip'
          if (action === 'skip') {
            skippedCount++
            continue
          }
          if (action === 'rename') {
            let counter = 1
            while (latestList.some((existing) => existing.id === finalId)) {
              finalId = `${t.id}-${counter++}`
            }
          }
        }

        const newTool: ExternalTool = {
          id: finalId,
          name: t.name,
          engines: t.engines,
          launchMode: t.launchMode,
          args: t.args,
          executable: '', // Starts unavailable until user browses executable
        }

        const res = await runCommand({ type: 'save_external_tool', tool: newTool })
        if (res.type === 'external_tools') {
          latestList = res.tools
          if (isDuplicate && duplicateActions[t.id] === 'overwrite') {
            overwrittenCount++
          } else {
            addedCount++
          }
        }
      }

      setTools(latestList)
      onToolsUpdated(latestList)
      setImportOpen(false)
      setImportPending(null)
      notify.success(`Import finished: ${addedCount} added, ${overwrittenCount} overwritten, ${skippedCount} skipped.`)
    })
  }

  const presets = (presetsCatalog as { tools: ToolDefinition[] }).tools ?? []
  const filteredPresets = presets.filter(
    (p) =>
      p.name.toLowerCase().includes(presetSearch.toLowerCase()) ||
      p.id.toLowerCase().includes(presetSearch.toLowerCase()) ||
      p.engines.some((e) => e.toLowerCase().includes(presetSearch.toLowerCase())),
  )

  const availableCount = tools.filter((t) => t.executable && t.available !== false).length
  const needPathCount = tools.length - availableCount

  return (
    <div className="flex flex-col gap-5">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-semibold tracking-tight">External tools</h2>
          <p className="text-sm text-muted-foreground">
            Desktop clients used by “Open in …” (HeidiSQL, DBeaver, pgAdmin, …). Add one, point it at its .exe, done.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" disabled={busy !== null} onClick={openNewEditor}>
            <Plus className="size-4" /> Add tool
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={busy !== null}
            onClick={() => {
              setImportOpen(true)
              setImportError(null)
              setImportPending(null)
            }}
          >
            <Import className="size-4" /> Import
          </Button>
          <Button size="sm" variant="outline" disabled={busy !== null || tools.length === 0} onClick={handleExport}>
            <Download className="size-4" /> Export
          </Button>
        </div>
      </div>

      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />

      {/* Built-in web client (Adminer): one slim row */}
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card/60 px-3.5 py-3">
        <div className="flex min-w-0 flex-1 items-center gap-3">
          <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-muted">
            <TechIcon id="adminer" className="size-5" />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold">Adminer</span>
              <Badge variant="secondary" className="text-[10px]">Built-in web UI</Badge>
              {adminerStatus?.installed ? (
                <Badge variant="success">Installed {adminerStatus.version ?? ''}</Badge>
              ) : (
                <Badge variant="outline">
                  On-demand{adminerStatus?.available_version ? ` · ${adminerStatus.available_version}` : ''}
                </Badge>
              )}
              {!adminerStatus?.php_available && <Badge variant="warning">Requires PHP</Badge>}
            </div>
            <p className="truncate text-xs text-muted-foreground">
              Opens any engine in your browser, served locally over loopback PHP. Downloaded once on first use.
            </p>
          </div>
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            className="h-8 gap-1.5 px-2.5 text-xs"
            onClick={() => setAdminerPluginsOpen(true)}
            title="Customize Adminer theme, startup, port, rows per page, plugins, and drivers"
          >
            <Puzzle className="size-3.5 opacity-70" /> Customize
          </Button>
          <AdminerButton engine={adminerEngine} adminerStatus={adminerStatus} refreshAdminer={refreshAdminer} />
        </div>
      </div>
      <AdminerPluginsDialog open={adminerPluginsOpen} onClose={() => setAdminerPluginsOpen(false)} />

      {/* Your tools */}
      <section className="flex flex-col gap-2">
        <div className="flex items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">
            Your tools <span className="font-normal text-muted-foreground">({tools.length})</span>
          </h3>
          {needPathCount > 0 && (
            <Badge variant="warning" className="gap-1">
              <AlertCircle className="size-3" /> {needPathCount} need{needPathCount === 1 ? 's' : ''} a path
            </Badge>
          )}
        </div>

        {tools.length === 0 ? (
          <div className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-border px-4 py-8 text-center">
            <Wrench className="size-6 text-muted-foreground" />
            <div>
              <p className="text-sm font-medium">No tools yet</p>
              <p className="text-xs text-muted-foreground">Pick one from “Quick add” below, or register your own.</p>
            </div>
            <Button size="sm" onClick={openNewEditor}>
              <Plus className="size-4" /> Add tool
            </Button>
          </div>
        ) : (
          <div className="divide-y divide-border overflow-hidden rounded-xl border border-border bg-card/40">
            {tools.map((t) => {
              const isUnavailable = !t.executable || t.available === false
              return (
                <div
                  key={t.id}
                  className="flex min-w-0 flex-col gap-2.5 px-3.5 py-3 @2xl/db-content:flex-row @2xl/db-content:items-center"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-3">
                    <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-muted">
                      <TechIcon id={t.id} className="size-5" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                        <span className="text-sm font-medium text-foreground">{t.name}</span>
                        {isUnavailable ? (
                          <Badge variant="destructive" className="gap-1 text-[10px]">
                            <AlertCircle className="size-3" /> Path missing
                          </Badge>
                        ) : (
                          <Badge variant="success" className="text-[10px]">Ready</Badge>
                        )}
                        <Badge variant="outline" className="text-[10px] capitalize">
                          {t.launchMode === 'clipboard' ? 'Clipboard' : 'CLI args'}
                        </Badge>
                      </div>
                      <div
                        className="truncate font-mono text-[11px] text-muted-foreground"
                        title={t.executable || undefined}
                      >
                        {t.executable ? t.executable : 'No executable chosen yet'}
                      </div>
                      <div className="mt-1 flex flex-wrap items-center gap-1">
                        {t.engines.length === 0 ? (
                          <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">every engine</span>
                        ) : (
                          t.engines.map((e) => (
                            <span
                              key={e}
                              className="inline-flex items-center gap-1 rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground"
                            >
                              <TechIcon id={e} className="size-2.5" /> {e}
                            </span>
                          ))
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="flex shrink-0 flex-wrap items-center gap-1 @2xl/db-content:justify-end">
                    {isUnavailable ? (
                      <Button
                        size="sm"
                        variant="outline"
                        className="h-8 border-destructive/40 px-2.5 text-xs text-destructive hover:bg-destructive/10"
                        onClick={() => fixPath(t)}
                        title="Locate the executable file on disk"
                      >
                        <FolderSearch className="size-3.5" /> Fix path
                      </Button>
                    ) : (
                      <>
                        <Button
                          size="sm"
                          variant="secondary"
                          className="h-8 px-2.5 text-xs"
                          disabled={busy !== null}
                          onClick={() =>
                            run(`open:${t.id}`, async () => {
                              await runCommand({ type: 'open_db_tool', id: t.id })
                            })
                          }
                          title={`Open ${t.name}`}
                        >
                          <ExternalLink className="size-3.5" /> Open
                        </Button>
                        <Button
                          size="sm"
                          variant="ghost"
                          className="size-8 p-0 text-muted-foreground hover:text-foreground"
                          disabled={busy !== null}
                          aria-label={`Test launch ${t.name}`}
                          title="Test launch with sample connection arguments"
                          onClick={() =>
                            run(`test:${t.id}`, async () => {
                              if (t.launchMode === 'clipboard') {
                                try {
                                  await navigator.clipboard.writeText('mysql://root@127.0.0.1:3306/test_db')
                                } catch {
                                  // ignore
                                }
                              }
                              const res = await runCommand({ type: 'test_external_tool', id: t.id })
                              if (res.type === 'text') {
                                notify.success(res.text)
                              }
                            })
                          }
                        >
                          <Play className="size-3.5" />
                        </Button>
                        <Button
                          size="sm"
                          variant="ghost"
                          className="size-8 p-0 text-muted-foreground hover:text-foreground"
                          disabled={busy !== null}
                          aria-label={`Reveal ${t.name} folder`}
                          title="Reveal program folder in Explorer"
                          onClick={() =>
                            run(`folder:${t.id}`, async () => {
                              const folder = t.executable.replace(/[\\/][^\\/]*$/, '')
                              await runCommand({ type: 'open_path', path: folder })
                            })
                          }
                        >
                          <FolderOpen className="size-3.5" />
                        </Button>
                      </>
                    )}
                    <Button
                      size="sm"
                      variant="ghost"
                      className="size-8 p-0 text-muted-foreground hover:text-foreground"
                      aria-label={`Edit ${t.name}`}
                      title="Edit tool"
                      onClick={() => openEditEditor(t)}
                    >
                      <Pencil className="size-3.5" />
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      className="size-8 p-0 text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
                      aria-label={`Remove ${t.name}`}
                      title={`Remove ${t.name}`}
                      onClick={() =>
                        confirmThen(`Remove ${t.name} from external tools? The program is not uninstalled.`, () =>
                          run('rm', async () => {
                            const r = await runCommand({ type: 'remove_external_tool', id: t.id })
                            if (r.type === 'external_tools') {
                              setTools(r.tools)
                              onToolsUpdated(r.tools)
                              if (editingId === t.id) closeEditor()
                            }
                          }),
                        )
                      }
                    >
                      <Trash2 className="size-3.5" />
                    </Button>
                  </div>
                </div>
              )
            })}
          </div>
        )}
      </section>

      {/* Quick add presets */}
      <section className="flex flex-col gap-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="flex items-center gap-2 text-sm font-semibold">
            <Sparkles className="size-4 text-primary" /> Quick add
            <span className="font-normal text-muted-foreground">({presets.length} presets)</span>
          </h3>
          <Input
            value={presetSearch}
            onChange={(e) => setPresetSearch(e.target.value)}
            placeholder="Filter presets…"
            className="h-8 w-44 text-xs"
          />
        </div>
        <div className="grid grid-cols-1 gap-2 @xl/db-content:grid-cols-2 @4xl/db-content:grid-cols-3">
          {filteredPresets.map((p) => {
            const isAdded = tools.some((t) => t.id === p.id)
            const detectedPath = dbTools.find((d) => d.id === p.id)?.found_path
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => applyPreset(p)}
                title={detectedPath ? `Detected: ${detectedPath}` : `Add ${p.name}`}
                className="flex min-w-0 cursor-pointer items-center gap-2.5 rounded-lg border border-border bg-card/40 px-3 py-2 text-left transition-colors hover:border-primary/50 hover:bg-accent/30"
              >
                <TechIcon id={p.id} className="size-5 shrink-0" />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm font-medium">{p.name}</span>
                  <span className="block truncate text-[11px] text-muted-foreground">{p.engines.join(', ')}</span>
                </span>
                {isAdded ? (
                  <Badge variant="secondary" className="shrink-0 gap-1 text-[10px] text-emerald-600 dark:text-emerald-400">
                    <Check className="size-3" /> Added
                  </Badge>
                ) : detectedPath ? (
                  <Badge variant="outline" className="shrink-0 gap-1 text-[10px] text-emerald-600 dark:text-emerald-400">
                    <span className="size-1.5 rounded-full bg-emerald-500" /> Found
                  </Badge>
                ) : (
                  <Plus className="size-4 shrink-0 text-muted-foreground" />
                )}
              </button>
            )
          })}
          {filteredPresets.length === 0 && (
            <p className="col-span-full p-4 text-center text-xs text-muted-foreground">No presets matched your search.</p>
          )}
        </div>
      </section>

      {/* Add / edit dialog */}
      <Dialog
        open={editorOpen}
        onClose={closeEditor}
        title={editingId ? `Edit ${draft.name || 'tool'}` : 'Add a database tool'}
        description={
          editingId
            ? 'Update how this tool is launched or change its executable.'
            : 'Choose how the program is launched and where its .exe lives.'
        }
        size="form"
        footer={
          <>
            <Button variant="ghost" onClick={closeEditor}>
              Cancel
            </Button>
            <Button disabled={busy !== null || !draft.id.trim() || !draft.name.trim()} onClick={handleSave}>
              {busy === 'save' && <Spinner />}
              {editingId ? 'Save changes' : 'Add tool'}
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-4">
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="Name" hint="Shown in menus and buttons">
              <Input value={draft.name} onChange={(e) => handleNameChange(e.target.value)} placeholder="e.g. DBeaver" />
            </Field>
            <Field label="ID" hint="Unique lowercase slug">
              <Input
                value={draft.id}
                onChange={(e) => handleIdChange(e.target.value)}
                placeholder="e.g. dbeaver"
                disabled={Boolean(editingId)}
              />
            </Field>
          </div>

          <Field label="Program executable (.exe)" hint="The file must exist on disk.">
            <div className="flex gap-2">
              <Input
                value={draft.executable}
                onChange={(e) => setDraft((curr) => ({ ...curr, executable: e.target.value }))}
                placeholder="C:\Program Files\…"
                className="font-mono text-xs"
              />
              <Button variant="secondary" onClick={handleBrowseExe} className="shrink-0">
                <FolderSearch className="size-4" /> Browse
              </Button>
            </div>
          </Field>

          <Field label="Opens these engines" hint="None ticked offers it everywhere.">
            <div className="flex flex-wrap gap-2 pt-1">
              {TOOL_ENGINES.map((e) => {
                const on = draft.engines.includes(e.id)
                return (
                  <label
                    key={e.id}
                    className={`inline-flex cursor-pointer select-none items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs transition-colors ${
                      on ? 'border-primary bg-primary/10 text-foreground' : 'border-border text-muted-foreground hover:bg-accent/40'
                    }`}
                  >
                    <Checkbox
                      checked={on}
                      onChange={(next) =>
                        setDraft((curr) => ({
                          ...curr,
                          engines: next ? [...curr.engines, e.id] : curr.engines.filter((x) => x !== e.id),
                        }))
                      }
                      label={e.label}
                    />
                    <TechIcon id={e.id} className="size-3.5" />
                    <span>{e.label}</span>
                  </label>
                )
              })}
            </div>
          </Field>

          <Field label="Launch mode" hint="How connection details reach the program">
            <div className="grid grid-cols-1 gap-2 pt-1 sm:grid-cols-2">
              {(
                [
                  { id: 'args', title: 'CLI arguments', text: 'Pass arguments directly to the program on startup.' },
                  { id: 'clipboard', title: 'Clipboard', text: 'Open the tool and copy the URI (safest for GUI tools).' },
                ] as const
              ).map((m) => (
                <label
                  key={m.id}
                  className={`flex cursor-pointer flex-col rounded-lg border p-2.5 text-xs transition ${
                    draft.launchMode === m.id
                      ? 'border-primary bg-primary/5 ring-1 ring-primary'
                      : 'border-border bg-card hover:bg-muted/30'
                  }`}
                >
                  <input
                    type="radio"
                    name="launchMode"
                    value={m.id}
                    checked={draft.launchMode === m.id}
                    onChange={() => setDraft((curr) => ({ ...curr, launchMode: m.id }))}
                    className="sr-only"
                  />
                  <span className="font-medium">{m.title}</span>
                  <span className="mt-1 text-[11px] text-muted-foreground">{m.text}</span>
                </label>
              ))}
            </div>
          </Field>

          {draft.launchMode === 'args' && (
            <div className="flex flex-col gap-2">
              <ToolArgsEditor
                engines={draft.engines}
                value={draft.args}
                onChange={(args) => setDraft((curr) => ({ ...curr, args }))}
              />
              <div className="rounded-lg border border-amber-500/20 bg-amber-500/10 p-2 text-[11px] text-amber-700 dark:text-amber-300">
                <strong>Security note:</strong> passwords in <code>{'{uri}'}</code> may be visible to other local
                processes via the OS process list. Prefer <em>Clipboard</em> if your tool can paste a connection URI.
              </div>
            </div>
          )}
        </div>
      </Dialog>

      {/* Import Modal Dialog */}
      <Dialog
        open={importOpen}
        onClose={() => {
          setImportOpen(false)
          setImportPending(null)
          setImportError(null)
        }}
        title="Import External Tools"
        description="Load external tools from a shared or backed up JSON file."
        size="form"
        footer={
          <div className="flex items-center justify-between w-full">
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setImportOpen(false)
                setImportPending(null)
                setImportError(null)
              }}
            >
              Cancel
            </Button>
            {importPending && importPending.length > 0 && (
              <Button size="sm" onClick={handleConfirmImport} disabled={busy !== null}>
                {busy === 'import' && <Spinner />}
                Confirm Import ({importPending.length} tools)
              </Button>
            )}
          </div>
        }
      >
        <div className="flex flex-col gap-4 text-xs">
          <ErrorCard error={importError} onDismiss={() => setImportError(null)} overlay />

          {/* File Dropzone */}
          <div
            onDragOver={(e) => {
              e.preventDefault()
              setImportDragActive(true)
            }}
            onDragLeave={() => setImportDragActive(false)}
            onDrop={async (e) => {
              e.preventDefault()
              setImportDragActive(false)
              if (e.dataTransfer.files.length > 0) {
                const file = e.dataTransfer.files[0]
                const text = await file.text()
                await processImportContent(text)
              }
            }}
            className={`flex flex-col items-center justify-center rounded-lg border-2 border-dashed p-6 text-center transition ${
              importDragActive ? 'border-primary bg-primary/5' : 'border-border bg-muted/20'
            }`}
          >
            <Upload className="size-8 text-muted-foreground mb-2" />
            <p className="font-medium text-foreground">Drag and drop tools JSON file here</p>
            <p className="text-muted-foreground text-[11px] mt-0.5">or choose a file from your computer</p>
            <div className="mt-3">
              <Button size="sm" variant="secondary" onClick={handlePickImportFile}>
                <FileUp className="size-3.5" /> Pick JSON file
              </Button>
            </div>
          </div>

          {/* Import Preview Table */}
          {importPending && (
            <div className="flex flex-col gap-3 pt-2">
              <div className="flex flex-wrap items-center justify-between gap-2 border-b pb-2">
                <span className="font-semibold text-sm">
                  Preview: {importPending.length} tool(s) found in file
                </span>
                {/* Bulk Resolution Controls */}
                <div className="flex items-center gap-1.5 text-[11px]">
                  <span className="text-muted-foreground">For duplicates:</span>
                  <button
                    type="button"
                    onClick={() => {
                      const next = { ...duplicateActions }
                      for (const k of Object.keys(next)) next[k] = 'skip'
                      setDuplicateActions(next)
                    }}
                    className="rounded bg-muted px-2 py-0.5 hover:bg-muted/80"
                  >
                    Skip all
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const next = { ...duplicateActions }
                      for (const k of Object.keys(next)) next[k] = 'overwrite'
                      setDuplicateActions(next)
                    }}
                    className="rounded bg-muted px-2 py-0.5 hover:bg-muted/80"
                  >
                    Overwrite all
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const next = { ...duplicateActions }
                      for (const k of Object.keys(next)) next[k] = 'rename'
                      setDuplicateActions(next)
                    }}
                    className="rounded bg-muted px-2 py-0.5 hover:bg-muted/80"
                  >
                    Rename all
                  </button>
                </div>
              </div>

              <div className="flex flex-col gap-2 max-h-60 overflow-y-auto pr-1">
                {importPending.map((t) => {
                  const isDuplicate = tools.some((existing) => existing.id === t.id)
                  const action = duplicateActions[t.id] ?? 'skip'

                  return (
                    <div
                      key={t.id}
                      className="flex items-center justify-between gap-3 rounded-lg border border-border p-2.5 bg-card"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <TechIcon id={t.id} className="size-4 shrink-0" />
                          <span className="font-medium">{t.name}</span>
                          <Badge variant="outline" className="font-mono text-[10px]">
                            {t.id}
                          </Badge>
                          <Badge variant="outline" className="text-[10px]">
                            {t.launchMode}
                          </Badge>
                          {isDuplicate && (
                            <Badge variant="secondary" className="text-[10px] text-amber-600 dark:text-amber-400">
                              Duplicate ID
                            </Badge>
                          )}
                        </div>
                        <div className="mt-1 flex flex-wrap gap-1 text-[11px] text-muted-foreground">
                          <span>Engines: {t.engines.length ? t.engines.join(', ') : 'every engine'}</span>
                          {!argsAreEmpty(t.args) && <span className="font-mono">· args: {summarizeArgs(t.args)}</span>}
                        </div>
                      </div>

                      {/* Duplicate Action Selector */}
                      {isDuplicate && (
                        <div className="flex items-center gap-1 shrink-0">
                          <select
                            value={action}
                            onChange={(e) =>
                              setDuplicateActions((curr) => ({
                                ...curr,
                                [t.id]: e.target.value as 'skip' | 'overwrite' | 'rename',
                              }))
                            }
                            className="h-7 rounded border border-border bg-background px-2 text-xs"
                          >
                            <option value="skip">Skip</option>
                            <option value="overwrite">Overwrite</option>
                            <option value="rename">Rename ({t.id}-1)</option>
                          </select>
                        </div>
                      )}
                    </div>
                  )
                })}
              </div>

              <p className="text-[11px] text-muted-foreground italic">
                * Note: Imported tools contain no local paths. They will be registered in the "Unavailable" state until you
                click "Fix path" to locate their executable.
              </p>
            </div>
          )}
        </div>
      </Dialog>
    </div>
  )
}
