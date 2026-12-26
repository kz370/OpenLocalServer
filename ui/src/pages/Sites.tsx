import { open } from '@tauri-apps/plugin-dialog'
import { Activity, Check, ChevronDown, CircleOff, Code2, Copy, Download, ExternalLink, EyeOff, FolderOpen, FolderPlus, FolderSearch, FolderX, Globe, HardDrive, KeyRound, List, ListX, MoreHorizontal, Play, Plus, RefreshCw, Search, Settings2, SquareTerminal, Trash2, UserRound, Wrench, X, Zap } from 'lucide-react'
import { useEffect, useState, Fragment } from 'react'

import { ErrorCard } from '@/components/ErrorCard'
import type { Page } from '@/components/layout/Sidebar'
import { GitCloneButton, ImportEnvironmentButton } from '@/components/project/ProjectImports'
import { DomainDialog } from '@/components/site/DomainDialog'
import { newDomain } from '@/lib/newDomain'
import { SiteExportDialog, SiteImportButton } from '@/components/site/SiteBundle'
import { toolbarGroupClass, toolbarItemClass, toolbarLabelClass } from '@/components/site/toolbarStyles'
import { SiteDialog, type SiteTarget } from '@/components/site/SiteDialog'
import { PhoneShareDialog } from '@/components/site/PhoneCertDialog'
import { SiteLogoDialog, type SiteLogoTarget } from '@/components/site/SiteLogoDialog'
import { SiteLogo } from '@/components/SiteLogo'
import { DriftDialog } from '@/components/site/WebApply'
import { PageLayout } from '@/components/PageLayout'
import { RootFolderControls, RootGroupRow } from '@/components/RootFolderControls'
import { ScrollableList } from '@/components/ScrollableList'
import { PhoneShareIcon } from '@/components/PhoneShareIcon'
import { Spinner } from '@/components/Spinner'
import { StopIcon } from '@/components/StopIcon'
import { TechIcon } from '@/components/TechIcon'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/form'
import { OverflowTabs } from '@/components/ui/OverflowTabs'
import { Input } from '@/components/ui/input'
import { FloatingMenu, type MenuAnchor, type MenuItem } from '@/components/ui/menu'
import { Pagination } from '@/components/ui/pagination'
import { MiddleTruncate } from '@/components/ui/MiddleTruncate'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow, TableSpanCell } from '@/components/ui/table'
import { DockerizeDialog } from '@/components/docker/DockerizeDialog'
import { useDockerizeMenu } from '@/lib/dockerizeMenu'
import { DockerIcon } from '@/components/layout/SidebarIcons'
import { type Domain, type DomainSummary, type EditorInfo, type HealthProgress, type HealthReport, type HealthStep, type Project, type WpProject, runCommand } from '@/core'
import { confirmAction } from '@/lib/confirm'
import { PROXY_ROOT, compareByRoot, rootFolderOf, rootKeyOf, sortsByRoot, useListView } from '@/lib/rootFolder'
import { notify } from '@/lib/notify'
import { cn } from '@/lib/utils'
import { onOpenAddSiteForProject, onOpenProject, onOpenSitesFilter, openSettingsSection, takePendingAddSiteProject, takePendingProject, takePendingSitesFilter } from '@/lib/nav'
import { useTheme } from '@/lib/theme'
import { useWeb } from '@/lib/web'
import { waitForWebStopped } from '@/lib/wait'
import { Wizard } from '@/pages/QuickApps'

/** Last path segment, used to spot a project name that just repeats the folder name. */
function folderBase(path: string) {
  return path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? ''
}

/** One row of the table: a site, or a registered project that has no site yet. */
interface Row {
  key: string
  site: DomainSummary | null
  project: Project | null
  extraDomains: DomainSummary[]
}

type Group = DomainSummary['group'] | 'none'
type SiteFilter = 'enabled' | 'disabled' | 'missing' | 'shared' | 'all' | Group

/** Normalize path for cross-platform folder matching. */
function normPath(p: string | null | undefined): string {
  if (!p) return ''
  return p.trim().replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
}

/** Website types in display order; a type with no sites is not listed. */
const GROUPS: { id: Group; label: string; icon: string }[] = [
  { id: 'php', label: 'PHP', icon: 'php' },
  { id: 'nodejs', label: 'Node.js', icon: 'node' },
  { id: 'python', label: 'Python', icon: 'python' },
  { id: 'static', label: 'Static HTML', icon: 'static' },
  { id: 'proxy', label: 'Reverse proxy', icon: 'proxy' },
  { id: 'none', label: 'No domain', icon: 'none' },
]

const HEALTH_CHECK_STEPS = ['DNS', 'TCP', 'TLS', 'Certificate', 'Trust', 'HTTP']
type HealthStepState = 'running' | HealthStep

const groupOf = (r: Row): Group => r.site?.group ?? 'none'

/** Compact status: coloured dot + short label; full meaning shows on hover. */
/** The `localhost/<prefix>` URL for a site that asked for one (§55). The port is the one
 * its own server binds, so a site pinned to a non-default server is reachable there. */
function localhostUrl(site: DomainSummary): string {
  return `http://localhost:${site.http_port ?? 80}/${site.path_prefix}/`
}

function StatusDot({ site, running }: { site: DomainSummary | null; running: boolean }) {  const [label, color, text] = !site
    ? ['Project only: no domain yet', 'border border-muted-foreground/60 bg-transparent', 'No domain']
    : !site.enabled
      ? ['Disabled', 'bg-warning', 'Disabled']
      : running
        ? ['Running', 'bg-emerald-500 shadow-[0_0_0_3px] shadow-emerald-500/20', site.https ? 'HTTPS' : 'HTTP']
        : ['Stopped: the web server is not running', 'bg-muted-foreground/50', site.https ? 'HTTPS' : 'HTTP']
  return (
    <span className="inline-flex items-center gap-1.5 whitespace-nowrap text-xs text-muted-foreground" title={label} aria-label={label} role="img">
      <span className={`size-2.5 shrink-0 rounded-full ${color}`} />
      {text}
    </span>
  )
}

function PageProgress({ label }: { label: string }) {
  return (
    <div className="absolute inset-x-0 top-0 z-10" role="status" aria-label={label}>
      <div className="h-0.5 overflow-hidden rounded-t-xl bg-muted">
        <div className="h-full w-1/3 animate-[ols-indeterminate_1.4s_ease-in-out_infinite] bg-primary" />
      </div>
      <span className="absolute left-3 top-1 rounded-b bg-card px-2 py-1 text-xs text-muted-foreground shadow-sm">{label}</span>
    </div>
  )
}

function HealthProgressRow({ name, state }: { name: string; state: HealthStepState | undefined }) {
  if (!state) {
    return (
      <div className="flex items-center gap-2 text-sm text-muted-foreground">
        <span className="size-4 shrink-0 text-center" aria-hidden="true">·</span>
        <span className="font-medium text-foreground">{name}</span>
        <span>Waiting…</span>
      </div>
    )
  }
  if (state === 'running') {
    return (
      <div className="flex items-center gap-2 text-sm text-muted-foreground">
        <Spinner className="size-4 shrink-0 text-primary" />
        <span className="font-medium text-foreground">{name}</span>
        <span>Checking…</span>
      </div>
    )
  }
  return (
    <div className="flex items-start gap-2 text-sm">
      <span className={state.skipped ? 'text-muted-foreground' : state.ok ? 'text-success' : 'text-destructive'}>{state.skipped ? '–' : state.ok ? '✓' : '✗'}</span>
      <div>
        <span className="font-medium">{state.name}</span>
        <div className="text-xs text-muted-foreground">{state.detail}</div>
      </div>
    </div>
  )
}

let cachedWpProjects: WpProject[] = []

export function SitesPage({ onNavigate }: { onNavigate: (p: Page) => void }) {
  const web = useWeb()
  const dockerizeMenu = useDockerizeMenu()
  const [dockerizeFor, setDockerizeFor] = useState<string | null>(null)
  // The WordPress sign-in screen lives outside this window, so it is told which colourway
  // the app is showing rather than left to guess from the browser.
  const { resolvedTheme } = useTheme()
  const { projects, domains, status, busy, error, setError, run, apply, applyTracked, refresh, refreshProjects, installedPhp, removing, applying, sitesLoaded } = web
  const defaultServer = status?.default_server
  const serverIsRunning = busy === 'stop' || (busy !== 'apply' && !!status?.running)

  const [target, setTarget] = useState<SiteTarget | null>(null)
  const [shareFor, setShareFor] = useState<string | null>(null)
  const [logoTarget, setLogoTarget] = useState<SiteLogoTarget | null>(null)
  const [adding, setAdding] = useState<Domain | null>(null)
  const [wizardId, setWizardId] = useState<string | null>(null)
  const [health, setHealth] = useState<HealthReport | null>(null)
  const [healthOpen, setHealthOpen] = useState(false)
  const [healthChecking, setHealthChecking] = useState(false)
  const [healthHostname, setHealthHostname] = useState('')
  const [healthStepStates, setHealthStepStates] = useState<Record<string, HealthStepState>>({})
  const [dupOf, setDupOf] = useState<string | null>(null)
  const [dupName, setDupName] = useState('')
  const [query, setQuery] = useState('')
  // Sort by name or root folder, and optional headings per root folder (remembered).
  const [view, setView] = useListView('ols:sites-view')
  const [filter, setFilter] = useState<SiteFilter>(() => (takePendingSitesFilter() as SiteFilter) || 'enabled')
  const [copiedUrl, setCopiedUrl] = useState<string | null>(null)
  const [activeMenu, setActiveMenu] = useState<{ key: string; anchor: MenuAnchor } | null>(null)
  // Bulk selection. Only site rows are picked — a project with no domain yet has nothing
  // to enable, pin to a web server or delete, so it gets no checkbox.
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const [page, setPage] = useState(1)
  const [perPage, setPerPage] = useState(25)
  // The bulk bar's drop-down menus (Power / Share / Web server / More).
  const [bulkMenu, setBulkMenu] = useState<{ kind: 'power' | 'share' | 'server' | 'more'; anchor: MenuAnchor } | null>(null)
  /** Which sites the export dialog is open for: one row, or the whole selection. */
  const [exportFor, setExportFor] = useState<string[] | null>(null)
  // WordPress projects, straight from the folders on disk: this is what decides which rows
  // get a "WP Admin" action. Re-read when the project list changes, so a folder added or
  // deleted elsewhere gains or loses the action without a reload.
  const [wpProjects, setWpProjects] = useState<WpProject[]>(cachedWpProjects)
  const [unconnectedProjectIds, setUnconnectedProjectIds] = useState<string[] | null>(null)
  const [editors, setEditors] = useState<EditorInfo[]>([])
  const [excludedFolder, setExcludedFolder] = useState('ols_excluded_sites')

  useEffect(() => {
    void runCommand({ type: 'list_editors' }).then((r) => {
      if (r.type === 'editors') setEditors(r.editors)
    }).catch(() => setEditors([]))
  }, [])

  useEffect(() => {
    void runCommand({ type: 'get_setting', key: 'projects.ignored_folders' }).then((r) => {
      if (r.type !== 'setting' || !Array.isArray(r.value)) return
      const reserved = r.value.find((value): value is string => typeof value === 'string' && /excluded_sites/i.test(value))
      if (reserved) setExcludedFolder(reserved)
    }).catch(() => undefined)
  }, [])

  useEffect(() => {
    void runCommand({ type: 'list_projects' }).then((result) => {
      if (result.type === 'projects') setUnconnectedProjectIds(result.unconnected_project_ids ?? null)
    }).catch(() => setUnconnectedProjectIds(null))
  }, [projects])

  const refreshWpProjects = async () => {
    const r = await runCommand({ type: 'list_wp_projects' })
    if (r.type === 'wp_projects') {
      setWpProjects(r.projects)
      cachedWpProjects = r.projects
    }
  }

  useEffect(() => {
    void refreshWpProjects().catch(() => undefined)
  }, [projects])

  // The command palette and search open a project or a site (and a section) from anywhere.
  useEffect(() => {
    const show = (p: { id: string; tab?: SiteTarget['tab']; site?: string }) => setTarget({ hostname: p.site ?? null, projectId: p.id || null, tab: p.tab })
    const pending = takePendingProject()
    if (pending) show(pending)
    return onOpenProject(show)
  }, [])

  useEffect(() => {
    return onOpenSitesFilter((f) => setFilter(f as SiteFilter))
  }, [])

  useEffect(() => {
    const openAddSite = (projectId: string) => {
      setAdding({ ...newDomain(), project_id: projectId })
    }
    const pending = takePendingAddSiteProject()
    if (pending) openAddSite(pending)
    return onOpenAddSiteForProject(openAddSite)
  }, [])

  // A project opened by id shows its first site when it has one.
  const shownTarget: SiteTarget | null =
    target && !target.hostname && target.projectId
      ? {
          ...target,
          hostname:
            domains
              .filter((d) => {
                const isProxy = d.kind === 'proxy' || d.group === 'proxy'
                if (isProxy) return false
                return (
                  d.project_id === target.projectId ||
                  (normPath(d.folder) !== '' &&
                    normPath(d.folder) ===
                      normPath(projects.find((p) => p.id === target.projectId)?.path))
                )
              })
              .sort((a, b) => a.hostname.localeCompare(b.hostname))[0]?.hostname ?? null,
        }
      : target

  const activeDomains = domains.filter((d) => d.hostname !== 'openlocalserver.test')

  // Group domains by project or matching folder so a physical project folder only ever has ONE row in the table.
  // Reverse proxy sites proxy to independent ports/hosts and are never grouped by folder.
  interface DomainBucket {
    project: Project | null
    domains: DomainSummary[]
  }
  const buckets: DomainBucket[] = []
  const claimedDomains = new Set<string>()

  // 1. First pass: group real-file projects (by project_id or project folder path).
  // Reverse proxy sites are not physical folder projects and must never be grouped into a project folder.
  for (const p of projects) {
    const np = normPath(p.path)
    const matching = activeDomains.filter((d) => {
      if (claimedDomains.has(d.hostname)) return false
      const isProxy = d.kind === 'proxy' || d.group === 'proxy'
      if (isProxy) return false
      const matched = (d.project_id && d.project_id === p.id) || (np !== '' && normPath(d.folder) === np)
      return Boolean(matched)
    })
    if (p.standalone && matching.length === 0) {
      continue
    }
    for (const d of matching) claimedDomains.add(d.hostname)
    buckets.push({ project: p, domains: matching })
  }

  // 2. Second pass: remaining domains that don't belong to a registered project.
  // Group them by folder ONLY for normal real-file projects (same folder on disk, multiple domains).
  // Reverse proxy sites proxy to different ports/hosts and must each have their own independent row.
  const folderBucketMap = new Map<string, DomainBucket>()
  for (const d of activeDomains) {
    if (claimedDomains.has(d.hostname)) continue
    claimedDomains.add(d.hostname)
    const isProxy = d.kind === 'proxy' || d.group === 'proxy'
    const df = normPath(d.folder)
    if (!isProxy && df !== '') {
      const existing = folderBucketMap.get(df)
      if (existing) {
        existing.domains.push(d)
        continue
      }
      const b: DomainBucket = { project: null, domains: [d] }
      folderBucketMap.set(df, b)
      buckets.push(b)
    } else {
      buckets.push({ project: null, domains: [d] })
    }
  }

  /** The folder a row's site or project lives in (a reverse proxy has none of its own). */
  const rowFolder = (r: Row): string => {
    const isProxy = r.site?.kind === 'proxy' || r.site?.group === 'proxy'
    return isProxy ? (r.project?.path ?? '') : (r.site?.folder ?? r.project?.path ?? '')
  }
  /** Group key: proxies get their own group, everything else its parent folder. */
  const rowRootKey = (r: Row): string => (r.site?.kind === 'proxy' || r.site?.group === 'proxy' ? PROXY_ROOT : rootKeyOf(rowFolder(r)))
  const byRoot = sortsByRoot(view)

  // 3. Convert buckets into Rows: primary domain first (preferring enabled), extra domains grouped.
  const rows: Row[] = buckets
    .map((b) => {
      const sortedDomains = [...b.domains].sort((d1, d2) => {
        if (d1.enabled !== d2.enabled) return d1.enabled ? -1 : 1
        return d1.hostname.localeCompare(d2.hostname)
      })
      const site = sortedDomains[0] ?? null
      const extraDomains = sortedDomains.slice(1)
      const key = site ? `site:${site.hostname}` : `project:${b.project!.id}`
      return { key, site, project: b.project, extraDomains }
    })
    .sort((a, b) => {
      const nameA = a.site?.hostname ?? a.project?.name ?? ''
      const nameB = b.site?.hostname ?? b.project?.name ?? ''
      return byRoot ? compareByRoot(rowRootKey(a), rowRootKey(b), nameA, nameB) : nameA.localeCompare(nameB)
    })

  const isRowMissingFolder = (r: Row) => Boolean(r.project?.health && r.project.health.status !== 'healthy')
  const isRowEnabled = (r: Row) => !isRowMissingFolder(r) && ((r.site?.enabled ?? false) || r.extraDomains.some((e) => e.enabled))
  // §178: shared with phones on the same Wi-Fi (its own domain or one of its extra domains).
  const isRowShared = (r: Row) => !!r.site?.lan || r.extraDomains.some((e) => !!e.lan)
  const isRowDisabled = (r: Row) => !isRowMissingFolder(r) && (!!r.site && !r.site.enabled) && (!r.extraDomains.length || r.extraDomains.every((e) => !e.enabled))

  const matchesQuery = (r: Row, term: string) => {
    if (!term) return true
    const extraHosts = r.extraDomains.map((e) => e.hostname).join(' ')
    const aliases = [r.site?.aliases ?? [], ...r.extraDomains.flatMap((e) => e.aliases ?? [])].flat().join(' ')
    const text = `${r.site?.hostname ?? ''} ${extraHosts} ${aliases} ${r.project?.name ?? ''} ${r.site?.proxy_target ?? ''} ${r.site?.folder ?? r.project?.path ?? ''}`.toLowerCase()
    return text.includes(term)
  }
  const q = query.trim().toLowerCase()
  const matches = rows.filter((r) => matchesQuery(r, q))
  const groupsPresent = GROUPS.filter((g) => rows.some((r) => !isRowMissingFolder(r) && groupOf(r) === g.id))
  const activeFilter =
    filter === 'enabled' || filter === 'disabled' || filter === 'missing' || filter === 'shared' || filter === 'all' || groupsPresent.some((g) => g.id === filter)
      ? filter
      : 'all'
  const matchesFilter = (r: Row, selected: SiteFilter) => {
    if (selected === 'missing') return isRowMissingFolder(r)
    if (selected === 'shared') return isRowShared(r)
    if (selected === 'enabled') return isRowEnabled(r)
    if (selected === 'disabled') return isRowDisabled(r)
    if (selected === 'all') return true
    return !isRowMissingFolder(r) && groupOf(r) === selected
  }
  const visible = matches.filter((r) => matchesFilter(r, activeFilter))
  const sharedCount = rows.filter(isRowShared).length
  const onSearch = (value: string) => {
    setQuery(value)
    // A search covers every filter: if the open tab has no hit, show all matching rows.
    const term = value.trim().toLowerCase()
    if (term && activeFilter !== 'all' && !rows.some((r) => matchesQuery(r, term) && matchesFilter(r, activeFilter))) setFilter('all')
  }

  // ---- bulk selection and paging -------------------------------------------------
  // Every row is picked, site or not: a folder that has no domain yet is exactly the row
  // a bulk edit is wanted on, and a checkbox that only appears once the site exists would
  // be useless for it. A batch that needs a site creates the automatic one first.
  const visibleKeys = visible.map((r) => r.key)
  /** How many listed rows share each root folder, for the group headings. */
  const rootCounts = new Map<string, number>()
  for (const r of visible) {
    const key = rowRootKey(r)
    rootCounts.set(key, (rootCounts.get(key) ?? 0) + 1)
  }
  // A row the search or a delete removed must not stay picked: the next batch would name a
  // site that is not there, and the backend would report it as skipped for no visible
  // reason. The selection is therefore derived from the rows on screen rather than read off
  // the state, so it can never outlive the rows it was made on. A key left behind in the
  // state is inert: it is in no count, no button and no batch.
  const pickedKeys = [...picked].filter((k) => visibleKeys.includes(k)).sort()
  const pickedRows = pickedKeys.map((k) => rows.find((r) => r.key === k)).filter((r): r is Row => !!r)

  const pages = Math.max(1, Math.ceil(visible.length / perPage))
  // Filtering, a delete or a smaller page size can leave the reader past the last page,
  // which would draw an empty table with no explanation. The page is clamped on read, not
  // corrected in an effect, so the table is right on the very first frame after the change.
  const currentPage = Math.min(page, pages)
  const pageRows = visible.slice((currentPage - 1) * perPage, currentPage * perPage)
  const pagePicked = pageRows.filter((r) => picked.has(r.key)).length
  const allOnPagePicked = pageRows.length > 0 && pagePicked === pageRows.length
  /** The header checkbox covers the page, not the whole filtered list, so offer the rest. */
  const restCount = visibleKeys.length - pagePicked

  const toggle = (key: string, on: boolean) =>
    setPicked((current) => {
      const next = new Set(current)
      if (on) next.add(key)
      else next.delete(key)
      return next
    })

  const pickedCount = pickedKeys.length
  /** All hostnames associated with picked rows (including extra domains for the project). */
  const pickedHostnames = pickedRows.flatMap((r) => [r.site?.hostname, ...r.extraDomains.map((e) => e.hostname)]).filter((h): h is string => !!h)
  /** Rows that have no site yet: the only ones "Add auto domain" can do anything to. */
  const noDomainCount = pickedRows.filter((r) => !r.site).length
  // Enable and Disable are each hidden when they would change nothing: a disabled button
  // beside an enabled twin is a hint, an enabled button that does nothing is a lie. A row
  // with no site counts as off, because the batch is about to give it one.
  const enabledCount = pickedRows.filter(isRowEnabled).length
  const allEnabled = pickedCount > 0 && enabledCount === pickedCount
  const noneEnabled = enabledCount === 0
  const busyBulk = busy === 'bulk'
  /** The web servers a bulk pin can move sites to, default first so its tile names the
   *  right one — the same ordering the per-site dialog uses. */
  const serverChoices = [...(status?.servers ?? [])].sort((a, b) => Number(b.active) - Number(a.active))

  /**
   * The hostnames a bulk action works on. A project with no domain yet gets its automatic
   * one first — the same `<folder>.<tld>` the folder watcher creates for a folder dropped
   * into a projects folder or added from the Explorer's right-click menu — so waiting for
   * the watcher is never required. A folder the watcher also refuses (nothing to serve in
   * it) comes back in `noSite` and is reported, never silently dropped.
   */
  async function resolveSites(): Promise<{ hostnames: string[]; noSite: string[] }> {
    if (pickedRows.every((r) => r.site)) {
      return { hostnames: pickedRows.flatMap((r) => [r.site!.hostname, ...r.extraDomains.map((e) => e.hostname)]), noSite: [] }
    }
    await runCommand({ type: 'sync_auto_domains' })
    const res = await runCommand({ type: 'list_domains' })
    const known = res.type === 'domains' ? res.domains : []
    const hostnames: string[] = []
    const noSite: string[] = []
    for (const r of pickedRows) {
      const rowHosts = [r.site?.hostname, ...r.extraDomains.map((e) => e.hostname)].filter((h): h is string => !!h)
      if (rowHosts.length > 0) {
        hostnames.push(...rowHosts)
      } else {
        const np = normPath(r.project?.path)
        const match = known
          .filter((d) => d.project_id === r.project?.id || (d.kind !== 'proxy' && d.group !== 'proxy' && np !== '' && normPath(d.folder) === np))
          .map((d) => d.hostname)
        if (match.length > 0) hostnames.push(...match)
        else noSite.push(r.project?.name ?? r.key)
      }
    }
    // Those rows are site rows now, so the selection follows them onto their new keys
    // instead of vanishing when the project-only row they were made on disappears.
    setPicked(new Set(hostnames.map((h) => `site:${h}`)))
    return { hostnames, noSite }
  }

  /** One batch, one message: how many changed, and every site the backend or the folder
   *  itself refused, so a partial edit is reported instead of looking complete. */
  function reportBulk(label: string, changed: number, skipped: string[]) {
    if (skipped.length === 0) {
      notify.success(`${label}: ${changed} site${changed === 1 ? '' : 's'} updated.`)
    } else if (changed === 0) {
      notify.warning(`No sites changed. ${skipped.join('; ')}`, {
        details: skipped.join('\n'),
      })
    } else {
      notify.batch({
        operation: 'sites',
        total: changed + skipped.length,
        succeeded: changed,
        failed: skipped.length,
        failedItems: skipped,
      })
    }
  }



  // New projects default to <install>/sites (or quickapps.projects_dir override).
  // User can change folder name or location in each creation dialog.
  const [projectsParent, setProjectsParent] = useState('')
  useEffect(() => {
    let alive = true
    async function loadDefault() {
      try {
        const override = await runCommand({ type: 'get_setting', key: 'quickapps.projects_dir' })
        const custom = override.type === 'setting' && typeof override.value === 'string' ? override.value.trim() : ''
        if (custom) {
          if (alive) setProjectsParent(custom)
          return
        }
        const sites = await runCommand({ type: 'get_setting', key: 'paths.sites_dir' })
        if (sites.type === 'setting' && typeof sites.value === 'string' && alive) setProjectsParent(sites.value)
      } catch {
        // Keep fallback below when backend unreachable.
      }
    }
    void loadDefault()
    return () => {
      alive = false
    }
  }, [])
  const effectiveParent = projectsParent || projects[0]?.path.replace(/[\\/][^\\/]+$/, '') || ''
  async function adopt(p: Project) {
    await refreshProjects()
    setTarget({ hostname: null, projectId: p.id, tab: 'environment' })
  }

  async function addFolder() {
    const picked = await open({ directory: true, title: 'Select a project folder' })
    if (!picked || Array.isArray(picked)) return
    await run('register', async () => {
      const res = await runCommand({ type: 'register_project', path: picked })
      if (res.type === 'project') {
        await refreshProjects()
        // Laragon-style: a folder in the projects folder gets its <name>.test site right away.
        await runCommand({ type: 'sync_auto_domains' }).catch(() => undefined)
        await refresh()
        setTarget({ hostname: null, projectId: res.project.id })
      }
    })
  }

  async function scanFolder() {
    const picked = await open({ directory: true, title: 'Select a folder containing multiple projects' })
    if (!picked || Array.isArray(picked)) return
    await run('scan', async () => {
      const res = await runCommand({ type: 'scan_and_register_projects', path: picked })
      if (res.type === 'projects') {
        await refreshProjects()
        if (res.projects.length === 0) {
          notify.info('No project folders found in there.')
        } else {
          notify.success(`Found and registered ${res.projects.length} project${res.projects.length > 1 ? 's' : ''}.`)
        }
      }
    })
  }


  async function saveNew(d: Domain) {
    await runCommand({ type: 'add_domain', domain: d })
    setAdding(null)
    await Promise.all([refresh(), refreshProjects()])
    // Applied in the background (see SiteDialog `save`); the report notification follows.
    void applyTracked().catch(() => undefined)
  }

  /**
   * Gives one project its automatic site: the same `<folder>.<tld>` the folder watcher
   * creates for a folder dropped into a projects folder, so the row turns from "no domain
   * yet" into a real site without waiting for the watcher. A folder with nothing to serve
   * is refused with the reason, not left looking like a click that did nothing.
   */
  async function addAutoDomain(p: Project) {
    await run(`auto-domain:${p.id}`, async () => {
      const res = await runCommand({ type: 'sync_auto_domains' })
      await refresh()
      const created = res.type === 'count' ? res.count : 0
      const now = domains.find((d) => d.project_id === p.id)
      if (now) {
        setTarget({ hostname: now.hostname, projectId: p.id })
        return
      }
      notify.warning(
        created > 0
          ? `No site for ${p.name}: the other folders were added, but this one has no index.html or project file to serve.`
          : `No site for ${p.name}: its folder has no index.html or project file to serve. Add one, or create the site by hand.`,
      )
    })
  }

  /**
   * The same `<folder>.<tld>` for every selected project that has no site yet, in one
   * batch. `sync_auto_domains` walks the roots itself, so one call covers all of them —
   * and it is the very call the folder watcher makes, so this only front-runs it rather
   * than duplicating it. Rows that already have a site are left alone: their name is the
   * user's, not the folder's.
   */
  async function bulkAutoDomain() {
    const waiting = pickedRows.filter((r) => !r.site)
    if (waiting.length === 0) return
    await run('bulk', async () => {
      await runCommand({ type: 'sync_auto_domains' })
      const res = await runCommand({ type: 'list_domains' })
      const known = res.type === 'domains' ? res.domains : []
      const hostnames: string[] = []
      const skipped: string[] = []
      for (const r of waiting) {
        const np = normPath(r.project?.path)
        const host = known.find(
          (d) => d.project_id === r.project?.id || (d.kind !== 'proxy' && d.group !== 'proxy' && np !== '' && normPath(d.folder) === np),
        )?.hostname
        if (host) hostnames.push(host)
        else skipped.push(`${r.project?.name ?? r.key} has no index.html or project file to serve`)
      }
      // The rows that just gained a site are site rows now; the selection follows them.
      setPicked(new Set([...pickedKeys.filter((k) => !k.startsWith('project:')), ...hostnames.map((h) => `site:${h}`)]))
      reportBulk('Added an automatic domain to', hostnames.length, skipped)
      if (hostnames.length > 0) await web.refresh()
    })
  }

  async function bulkEnable(enabled: boolean) {
    if (pickedCount === 0) return
    await run('bulk', async () => {
      const { hostnames, noSite } = await resolveSites()
      if (hostnames.length === 0) {
        notify.warning(`Nothing to ${enabled ? 'enable' : 'disable'}: ${noSite.join(', ')} ${noSite.length === 1 ? 'has' : 'have'} no site to serve. Add an index.html or a project file to the folder first.`)
        return
      }
      const out = await web.setDomainsEnabled(hostnames, enabled)
      reportBulk(enabled ? 'Enabled' : 'Disabled', out.changed, [...out.skipped, ...noSite.map((n) => `${n} has no site to serve`)])
      setPicked(new Set())
    })
  }

  // §178: the selected sites that can be shared / are shared right now.
  const pickedSites = pickedRows.flatMap((r) => [r.site, ...r.extraDomains].filter((d): d is DomainSummary => !!d))
  const shareableSites = pickedSites.filter((d) => !d.lan && !shareBlocked(d))
  const sharedSites = pickedSites.filter((d) => d.lan)

  // One site off: the row's green phone button. Asks first, like every sharing change.
  async function stopSharing(d: DomainSummary) {
    if (!(await confirmAction(`Stop sharing ${d.hostname}? Phones on your Wi-Fi can no longer open it.`, 'Stop sharing', 'Stop sharing'))) return
    await run(`lan:${d.hostname}`, async () => {
      await runCommand({ type: 'set_site_lan', hostname: d.hostname, on: false })
      await refresh()
      notify.success(`${d.hostname} is no longer shared on your network.`)
    })
  }

  // One site on: the row's grey phone button and the right-click item. Asks first, shares
  // right away (no switch to flip), then opens the sharing window with the QR codes.
  async function shareNow(d: DomainSummary) {
    const blocked = shareBlocked(d)
    if (blocked) {
      notify.warning(blocked)
      return
    }
    if (!(await confirmAction(`Share ${d.hostname} on your network? Any device on the same Wi-Fi can open it while sharing is on. OLS shows the QR code for your phone next.`, 'Share on my network', 'Share', 'amber'))) return
    notify.info(`Sharing ${d.hostname} on your network… this can take a few seconds.`)
    await run(`lan:${d.hostname}`, async () => {
      await runCommand({ type: 'set_site_lan', hostname: d.hostname, on: true })
      await refresh()
      setShareFor(d.hostname)
    })
  }

  async function bulkShare(on: boolean) {
    const list = on ? shareableSites : sharedSites
    if (list.length === 0) return
    const names = list.length === 1 ? list[0].hostname : `${list.length} sites`
    const ok = on
      ? await confirmAction(`Share ${names} on your network? Any device on the same Wi-Fi can open ${list.length === 1 ? 'it' : 'them'} while sharing is on.`, 'Share on my network', 'Share', 'amber')
      : await confirmAction(`Stop sharing ${names}? Phones on your Wi-Fi can no longer open ${list.length === 1 ? 'it' : 'them'}.`, 'Stop sharing', 'Stop sharing')
    if (!ok) return
    notify.info(`${on ? 'Sharing' : 'Stopping sharing for'} ${names}… this can take a few seconds.`)
    await run('bulk', async () => {
      const failed: string[] = []
      let done = 0
      for (const d of list) {
        try {
          await runCommand({ type: 'set_site_lan', hostname: d.hostname, on })
          done += 1
        } catch (e) {
          failed.push(`${d.hostname}: ${e instanceof Error ? e.message : String(e)}`)
        }
      }
      await refresh()
      reportBulk(on ? 'Shared on your network' : 'Stopped sharing', done, failed)
    })
  }

  async function movePickedToServer(choice: string) {
    if (pickedCount === 0 || !choice) return
    // The default server is not a pin: `null` clears the override and puts the sites back
    // on whatever the default is today.
    const toDefault = choice === 'default'
    const target = serverChoices.find((s) => s.id === choice)
    const label = toDefault ? `the default (${target?.name ?? defaultServer})` : target?.name ?? choice
    await run('bulk', async () => {
      const { hostnames, noSite } = await resolveSites()
      if (hostnames.length === 0) {
        notify.warning(`Nothing to move: ${noSite.join(', ')} ${noSite.length === 1 ? 'has' : 'have'} no site to serve.`)
        return
      }
      const out = await web.setDomainsServer(hostnames, toDefault ? null : choice)
      reportBulk(`Moved to ${label}`, out.changed, [...out.skipped, ...noSite.map((n) => `${n} has no site to serve`)])
      setPicked(new Set())
    })
  }

  async function bulkHideExclude() {
    if (pickedCount === 0) return
    const names = pickedCount <= 3 ? pickedRows.map((r) => r.site?.hostname ?? r.project?.name).join(', ') : `these ${pickedCount} rows`
    const ok = await confirmAction(
      `Each site's certificate is revoked and its config file is removed. Projects behind a site leave the list. Project folders on disk are never touched, and stay hidden until cleared in Settings > Hide/Exclude.`,
      `Hide/Exclude ${names}?`,
      'Hide/Exclude',
    )
    if (!ok) return
    await run('bulk', async () => {
      const hostnames = pickedRows.flatMap((r) => [r.site?.hostname, ...r.extraDomains.map((e) => e.hostname)]).filter((h): h is string => !!h)
      const projectIds = pickedRows.filter((r) => !r.site).map((r) => r.project!.id)
      const skipped: string[] = []
      let changed = 0
      if (hostnames.length > 0) {
        const out = await web.hideSites(hostnames)
        changed += out.changed
        skipped.push(...out.skipped)
      }
      for (const id of projectIds) {
        try {
          await web.hideProjectFromList(id)
          changed += 1
        } catch (e) {
          skipped.push(`${projects.find((p) => p.id === id)?.name ?? id} could not be hidden: ${e instanceof Error ? e.message : String(e)}`)
        }
      }
      reportBulk('Hidden/Excluded', changed, skipped)
      setPicked(new Set())
    })
  }

  async function bulkDelete() {
    if (pickedCount === 0) return
    const names = pickedCount <= 3 ? pickedRows.map((r) => r.site?.hostname ?? r.project?.name).join(', ') : `these ${pickedCount} rows`
    const ok = await confirmAction(
      `Selected sites and projects will be moved into an "ols_excluded_sites" folder in the same directory instead of permanently deleting them. Certificates are revoked and web configs are removed.`,
      `Delete ${names}?`,
      'Delete',
    )
    if (!ok) return
    await run('bulk', async () => {
      const hostnames = pickedRows.flatMap((r) => [r.site?.hostname, ...r.extraDomains.map((e) => e.hostname)]).filter((h): h is string => !!h)
      const projectIds = pickedRows.filter((r) => !r.site).map((r) => r.project!.id)
      const skipped: string[] = []
      let changed = 0
      if (hostnames.length > 0) {
        const out = await web.deleteSites(hostnames)
        changed += out.changed
        skipped.push(...out.skipped)
      }
      for (const id of projectIds) {
        try {
          await web.deleteProject(id)
          changed += 1
        } catch (e) {
          skipped.push(`${projects.find((p) => p.id === id)?.name ?? id} could not be deleted: ${e instanceof Error ? e.message : String(e)}`)
        }
      }
      reportBulk('Deleted', changed, skipped)
      setPicked(new Set())
    })
  }

  async function handleRelocateProject(projectId: string) {
    const selected = await open({
      directory: true,
      multiple: false,
      title: 'Locate project folder',
    })
    if (!selected || typeof selected !== 'string') return
    await run(`relocate:${projectId}`, async () => {
      await web.relocateProject(projectId, selected)
    })
  }

  // §178: the dedicated sharing window (QR codes, HTTPS, certificate). Turning sharing on or
  // off, with its confirmation, happens inside it. A site that is off, or whose web server is
  // stopped, cannot be shared; a shared one can always be opened to stop it.
  function shareBlocked(d: DomainSummary): string | null {
    return d.lan ? null : !d.enabled ? 'Turn the site on first: a disabled site is not served.' : !status?.running ? 'Start the web server first.' : null
  }

  // The bulk bar's menus. Entries that would change nothing are left out instead of greyed
  // out, so every line in a menu does something for the current selection.
  function bulkMenuItems(kind: 'power' | 'share' | 'server' | 'more'): MenuItem[] {
    const items: MenuItem[] = []
    if (kind === 'power') {
      if (!allEnabled) items.push({ label: 'Enable', icon: <Play />, hint: 'Turn every selected site on', onSelect: () => void bulkEnable(true) })
      if (!noneEnabled) items.push({ label: 'Disable', icon: <StopIcon />, hint: 'Turn every selected site off', onSelect: () => void bulkEnable(false) })
    } else if (kind === 'share') {
      if (shareableSites.length > 0) items.push({ label: `Share on my network (${shareableSites.length})`, icon: <PhoneShareIcon />, hint: 'Phones on the same Wi-Fi can open them', onSelect: () => void bulkShare(true) })
      if (sharedSites.length > 0) items.push({ label: `Stop sharing (${sharedSites.length})`, icon: <PhoneShareIcon />, onSelect: () => void bulkShare(false) })
      if (items.length === 0) items.push({ label: 'Nothing to share', icon: <PhoneShareIcon />, hint: 'The selected sites are off, or their web server is stopped', disabled: true })
    } else if (kind === 'server') {
      items.push({ label: `Use default server (${serverChoices.find((x) => x.active)?.name ?? defaultServer})`, icon: <HardDrive />, hint: 'Put the selected sites on whatever the default web server is', onSelect: () => void movePickedToServer('default') })
      for (const sv of serverChoices.filter((x) => !x.active)) items.push({ label: `Move to ${sv.name}`, icon: <HardDrive />, onSelect: () => void movePickedToServer(sv.id) })
    } else {
      if (noDomainCount > 0) items.push({ label: 'Add auto domain', icon: <Globe />, hint: `Give ${noDomainCount} project${noDomainCount === 1 ? '' : 's'} its <folder>.<tld> site`, onSelect: () => void bulkAutoDomain() })
      if (pickedHostnames.length > 0) items.push({ label: 'Export…', icon: <Download />, hint: 'Into one bundle', onSelect: () => setExportFor(pickedHostnames) })
      items.push({ label: 'Hide / Exclude', icon: <EyeOff />, hint: 'Without touching project files', onSelect: () => void bulkHideExclude() })
      items.push({ label: 'Delete…', icon: <Trash2 />, danger: true, separatorAbove: true, hint: 'Into an ols_excluded_sites folder', onSelect: () => void bulkDelete() })
    }
    return items
  }

  function menuFor(r: Row): MenuItem[] {
    const { site: d, project: p } = r
    const items: MenuItem[] = []
    const isProxy = d?.kind === 'proxy' || d?.group === 'proxy'
    const folder = isProxy ? (p?.path ?? null) : (d?.folder ?? p?.path)
    const isHealthy = !p?.health || p.health.status === 'healthy'

    if (p && !isHealthy) {
      items.push({
        label: 'Locate project folder…',
        icon: <FolderSearch />,
        hint: `Re-point ${p.name} to its new folder location`,
        onSelect: () => void handleRelocateProject(p.id),
      })
    }

    if (folder) items.push({ label: 'Open project folder', icon: <FolderOpen />, hint: isHealthy ? folder : 'Project folder is not accessible', disabled: !isHealthy, onSelect: () => void run('open', () => runCommand({ type: 'open_path', path: folder })) })
    if (folder) {
      const visibleEditors = editors.filter((e) => e.path && !e.hidden)
      const openEditor = (id: string) => void run('code', () => runCommand({ type: 'open_with', app: id, path: folder }))
      const addEditor = () => { openSettingsSection('editors'); onNavigate('settings') }
      items.push({
        label: 'Open with editor', icon: <Code2 />, hint: isHealthy ? folder : 'Project folder is not accessible', disabled: !isHealthy,
        ...(visibleEditors.length > 1 ? { submenu: visibleEditors.map((ed) => ({ label: ed.name, icon: <Code2 />, onSelect: () => openEditor(ed.id) })) } : {}),
        onSelect: visibleEditors.length === 1 ? () => openEditor(visibleEditors[0].id) : visibleEditors.length === 0 ? addEditor : undefined,
      })
    }
    if (p) items.push({ label: 'Terminal', icon: <SquareTerminal />, disabled: !isHealthy, onSelect: () => setTarget({ hostname: d?.hostname ?? null, projectId: p.id, tab: 'terminal' }) })
    if (p && dockerizeMenu) items.push({ label: 'Dockerize…', icon: <DockerIcon />, disabled: !isHealthy, hint: isHealthy ? 'Make a Dockerfile and compose file for this project' : 'Project folder is not accessible', onSelect: () => setDockerizeFor(p.id) })
    // WordPress gets a passwordless admin entry. The backend answers with a link that works
    // once, from this machine, for a few minutes; no password is read, asked for or stored.
    const wp = p ? wpProjects.find((w) => w.project_id === p.id) : undefined
    if (wp && p) {
      const projectId = p.id
      items.push({
        label: 'Repair WordPress core files',
        icon: <Wrench />,
        hint: 'Restore missing core files; can identify the release without version.php. The first download needs internet; cached versions work offline.',
        disabled: busy === `wp-core:${projectId}`,
        onSelect: () => void run(`wp-core:${projectId}`, async () => {
          const progress = notify.progress('Repairing WordPress core', 'Checking installed files against WordPress.org…')
          try {
            const result = await runCommand({ type: 'wp_core_repair', project_id: projectId })
            if (result.type !== 'wp_core_repair') {
              progress.dismiss()
              return
            }
            await Promise.all([refresh(), refreshWpProjects()])
            progress.success(result.result.restored > 0
              ? `Restored ${result.result.restored} missing WordPress core file${result.result.restored === 1 ? '' : 's'} (version ${result.result.version}).`
              : `WordPress ${result.result.version} core files are present.`)
          } catch (error) {
            progress.error('WordPress core repair failed.', { details: error instanceof Error ? error.message : String(error) })
            throw error
          }
        }),
      })
      items.push({
        label: 'WP Admin',
        icon: <KeyRound />,
        hint: wp.url ? `One-time sign-in on ${wp.url.replace(/\/$/, '')} — no password needed` : 'This project has no domain yet',
        disabled: !wp.url || busy === `wp:${projectId}`,
        onSelect: () =>
          void run(`wp:${projectId}`, async () => {
            const signin = await runCommand({ type: 'wp_sign_in', project_id: projectId, hostname: d?.hostname ?? undefined, theme: resolvedTheme })
            if (signin.type !== 'wp_sign_in') return
            await runCommand({ type: 'open_url', url: signin.url })
            await refreshWpProjects().catch(() => undefined)
          }),
      })
      if (wp.pending_until)
        items.push({
          label: 'Cancel pending WP sign-in',
          icon: <X />,
          hint: 'Deletes the temporary link before it is used',
          disabled: busy === `wp-revoke:${projectId}`,
          onSelect: () =>
            void run(`wp-revoke:${projectId}`, async () => {
              await runCommand({ type: 'wp_sign_in_revoke', project_id: projectId })
              await refreshWpProjects().catch(() => undefined)
            }),
        })
    }
    if (d) {
      items.push({
        label: 'Health check',
        icon: <Activity />,
        hint: 'DNS → TCP → TLS → certificate → trust → HTTP',
        onSelect: () => {
          setHealth(null)
          setHealthHostname(d.hostname)
          setHealthStepStates({ DNS: 'running' })
          setHealthChecking(true)
          setHealthOpen(true)
          void run('health', async () => {
            const r = await runCommand({ type: 'health_check', hostname: d.hostname }, (progress: HealthProgress) => {
              setHealthStepStates((current) => ({ ...current, [progress.name]: progress.step ?? 'running' }))
            })
            if (r.type === 'health') setHealth(r.report)
          }).finally(() => setHealthChecking(false))
        },
      })
      if (d.has_app) items.push({ label: 'Restart app process', icon: <RefreshCw />, onSelect: () => void run('restart', () => runCommand({ type: 'restart_site_app', hostname: d.hostname })) })
      // §178: opens the sharing window.
      items.push({
        label: d.lan ? 'Sharing on my network…' : 'Share this site on my network…',
        icon: <PhoneShareIcon />,
        hint: shareBlocked(d) ?? (d.lan ? 'QR codes, or stop sharing' : 'Open it on a phone on the same Wi-Fi (QR code)'),
        disabled: !!shareBlocked(d),
        onSelect: () => void (d.lan ? setShareFor(d.hostname) : shareNow(d)),
      })
      items.push({
        label: 'Export to bundle…',
        icon: <Download />,
        hint: 'Its settings, .env files, database and files — pick what goes in',
        onSelect: () => setExportFor([d.hostname, ...r.extraDomains.map((e) => e.hostname)]),
      })
      items.push(
        'separator',
        {
          label: d.enabled ? 'Disable' : 'Enable',
          icon: d.enabled ? <StopIcon /> : <Play />,
          disabled: busy === `toggle:${d.hostname}`,
          onSelect: () =>
            void run(`toggle:${d.hostname}`, async () => {
              const previousState = d.enabled
              await runCommand({ type: 'set_domain_enabled', hostname: d.hostname, enabled: !previousState })
              await Promise.all([apply(), refresh()])
              notify.info(
                previousState ? `Disabled ${d.hostname}` : `Enabled ${d.hostname}`,
                {
                  action: {
                    label: 'Undo',
                    isUndo: true,
                    onClick: async () => {
                      await runCommand({ type: 'set_domain_enabled', hostname: d.hostname, enabled: previousState })
                      await Promise.all([apply(), refresh()])
                    },
                  },
                },
              )
            }),
        },
        {
          label: 'Duplicate',
          icon: <Copy />,
          onSelect: () => {
            setDupOf(d.hostname)
            setDupName(`copy.${d.hostname}`)
          },
        },
      )
    } else if (p) {
      items.push(
        {
          label: 'Add auto domain',
          icon: <Globe />,
          hint: 'The same <folder>.<tld> the folder watcher would create',
          disabled: busy === `auto-domain:${p.id}`,
          onSelect: () => void addAutoDomain(p),
        },
        { label: 'Add a domain', icon: <Plus />, onSelect: () => setTarget({ hostname: null, projectId: p.id, tab: 'settings' }) },
      )
    }
    items.push('separator')
    if (d) {
      const allHosts = [d.hostname, ...r.extraDomains.map((e) => e.hostname)]
      const key = d.hostname
      items.push({
          label: 'Hide',
          icon: <EyeOff />,
          disabled: allHosts.some((h) => removing.has(h)) || busy === `hide:${key}`,
          onSelect: async () => {
            const last = p ? ` ${p.name} leaves the list with it.` : ''
            const hostLabel = allHosts.length > 1 ? `${d.hostname} (+${r.extraDomains.length} extra domains)` : d.hostname
            const ok = await confirmAction(
            `Stops serving the site and keeps its folder and database record. Restore it from Settings > Hidden sites.${last}`,
              `Hide ${hostLabel}?`,
              'Hide',
            )
            if (!ok) return
            await run(`hide:${key}`, () => web.hideSites(allHosts))
          },
        })
      items.push({
        label: 'Remove from list',
        icon: <ListX />,
        hint: 'Removes the site entry but keeps its project. Add it again from Projects.',
        disabled: removing.has(key) || busy === `remove:${key}`,
        onSelect: async () => {
          const ok = await confirmAction(
            `This site will stop being served and removed from OLS. Its project stays in the Projects list and its folder stays on disk.`,
            `Remove the site for ${p?.name ?? d.hostname}?`,
            'Remove from list',
          )
          if (!ok) return
          await run(`remove:${key}`, () => web.removeSiteFromList(key))
        },
      })
      // A proxy only forwards traffic and manages no files, so it gets no Safe delete.
      if (!isProxy) items.push({
        label: 'Safe delete',
        description: 'Moves its folder to the excluded folder',
        icon: <Trash2 />,
        tone: 'amber',
        hint: 'Moves its folder to the excluded folder',
        separatorAbove: true,
        disabled: allHosts.some((h) => removing.has(h)) || busy === `delete:${key}`,
        onSelect: async () => {
          const hostLabel = allHosts.length > 1 ? `${d.hostname} (+${r.extraDomains.length} extra domains)` : d.hostname
          const ok = await confirmAction(
            `${p?.name ?? d.hostname}\nFolder: ${folder ?? 'Unknown'}\nDestination: ${folder ? `${folder.replace(/[\\/][^\\/]+$/, '')}\\${excludedFolder}\\${folder.split(/[\\/]/).pop()}` : excludedFolder} (adds -1, -2, etc. if that folder name already exists)\nMove the folder and remove the site from OpenLocalServer. Restore it by moving it back from the excluded folder, then add it again from Projects.`,
            `Safe delete ${hostLabel}?`,
            'Safe delete',
            'amber',
          )
          if (!ok) return
          await run(`delete:${key}`, async () => {
            const result = await web.deleteSites(allHosts)
            if (result.changed > 0) notify.success(`${d.hostname} moved to excluded. Undo`, {
              action: {
                label: 'Undo',
                isUndo: true,
                onClick: async () => {
                  await web.restoreDeletedSite(d.hostname)
                  notify.success(`${d.hostname} restored`)
                },
              },
            })
          })
        },
      })
    } else if (p) {
      items.push({
        label: 'Hide',
        icon: <EyeOff />,
        hint: 'Stops serving this site. Restore it from Settings > Hidden sites.',
        disabled: removing.has(p.id) || busy === `hide:${p.id}`,
        onSelect: async () => {
          const ok = await confirmAction(
            `"${p.name}" leaves the list, but its folder on disk is not touched. It stays hidden until cleared in Settings > Hide/Exclude.`,
            `Hide/Exclude ${p.name}?`,
            'Hide',
          )
          if (!ok) return
          await run(`hide:${p.id}`, () => web.hideProjectFromList(p.id))
        },
      })
      items.push({
        label: 'Remove project only',
        icon: <X />,
        disabled: removing.has(p.id) || busy === `remove:${p.id}`,
        onSelect: async () => {
          const ok = await confirmAction(
            `Remove "${p.name}" from OpenLocalServer? Its project entry leaves the list, but its folder and files stay on disk.`,
            `Remove project ${p.name}?`,
            'Remove project only',
          )
          if (!ok) return
          await run(`remove:${p.id}`, () => web.hideProjectFromList(p.id))
        },
      })
      items.push({
        label: 'Delete project',
        icon: <Trash2 />,
        danger: true,
        disabled: removing.has(p.id) || busy === `delete:${p.id}`,
        onSelect: async () => {
          const ok = await confirmAction(
            `Moves "${p.name}" into an "ols_excluded_sites" folder in the same directory instead of permanently deleting it.`,
            `Delete ${p.name}?`,
            'Delete project',
          )
          if (!ok) return
          await run(`delete:${p.id}`, () => web.deleteProject(p.id))
        },
      })
    }
    return items
  }

  return (
    <PageLayout
      mode="list"
      header={
      <div className="mb-1">
        <div className="flex items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <h1 className="text-2xl font-semibold tracking-tight">Sites</h1>
            <button
              type="button"
              className={`flex h-7 cursor-pointer items-center gap-1.5 rounded-md border px-2 text-xs ${sharedCount > 0 ? 'border-emerald-500/40 text-emerald-500 hover:bg-emerald-500/10' : 'border-border text-muted-foreground hover:bg-accent'}`}
              title={sharedCount > 0 ? 'Sites phones on your Wi-Fi can open. Click to list them.' : 'No site is shared on your network'}
              onClick={() => setFilter('shared')}
            >
              <PhoneShareIcon className="size-3.5" /> {sharedCount} shared on network
            </button>
          </div>
          <div className="flex h-8 w-[232px] shrink-0 items-stretch rounded-md border border-border bg-transparent">
            <div className="flex min-w-0 flex-1 items-center gap-2 px-2.5 text-xs">
              {busy === 'apply' || busy === 'stop' ? (
                <Spinner className="size-3.5 shrink-0" />
              ) : (
                <span className={`size-2 shrink-0 rounded-full ${status?.running ? 'bg-success' : 'bg-muted-foreground/50'}`} />
              )}
              <span className="truncate text-muted-foreground">
                {busy === 'apply' ? 'Starting…' : busy === 'stop' ? 'Stopping…' : status?.running ? 'Web server running' : 'Web server stopped'}
              </span>
            </div>
            <Button
              size="sm"
              variant="ghost"
              className={`h-full w-[78px] shrink-0 rounded-l-none border-l border-border px-2 ${serverIsRunning ? 'text-destructive hover:bg-accent hover:text-destructive' : 'text-success hover:bg-accent hover:text-success'}`}
              disabled={status === null || busy !== null}
              onClick={() => {
                if (busy !== null || status === null) return
                if (status.running) {
                  void run('stop', async () => {
                    await runCommand({ type: 'stop_web' })
                    await waitForWebStopped()
                    await refresh()
                  })
                } else {
                  void run('apply', async () => {
                    // An explicit Start must mark the server as wanted; apply alone never
                    // starts a server whose desired state is stopped.
                    const cfg = await runCommand({ type: 'get_web_config' })
                    if (cfg.type === 'web_config') await runCommand({ type: 'start_service', id: cfg.config.default_server })
                    await apply()
                  })
                }
              }}
            >
              {serverIsRunning ? <StopIcon /> : <Play />}
              {serverIsRunning ? 'Stop' : 'Start'}
            </Button>
          </div>
        </div>
        <p className="mt-3 text-sm text-muted-foreground">Every site and the project behind it. Open a site's settings for its domain, web config, environment, terminal, Git and more.</p>
      </div>
      }
      toolbar={
      <div className="@container">
      <div className="flex min-h-8 flex-wrap items-center gap-x-2 gap-y-2">
        <Button size="sm" className="h-8 px-3 text-[13px]" onClick={() => setAdding(newDomain())}>
          <Plus /> Add site
        </Button>
        <div className={toolbarGroupClass} role="group" aria-label="Add projects">
          <Button size="sm" variant="ghost" className={toolbarItemClass.group} onClick={addFolder} aria-label="Add a folder" title="Add a folder: pick one project folder">
            <FolderPlus /> <span className={toolbarLabelClass}>Add a folder</span>
          </Button>
          <Button size="sm" variant="ghost" className={toolbarItemClass.group} onClick={scanFolder} aria-label="Scan a folder" title="Scan a folder: pick a workspace folder holding several projects side by side">
            <FolderSearch /> <span className={toolbarLabelClass}>Scan a folder</span>
          </Button>
          <GitCloneButton toolbar="group" defaultParent={effectiveParent} onDone={adopt} />
        </div>
        <div className="h-5 w-px shrink-0 bg-border" role="separator" aria-orientation="vertical" />
        <div className="flex shrink-0 flex-nowrap items-center gap-0.5" role="group" aria-label="Import">
          <ImportEnvironmentButton toolbar="ghost" defaultParent={effectiveParent} onDone={adopt} />
          <SiteImportButton toolbar="ghost" onWatch={() => onNavigate('tasks')} />
        </div>
      </div>
      </div>
      }
    >
      <ErrorCard error={error} onDismiss={() => setError(null)} overlay />

      <ScrollableList
        resetKey={`${query}|${activeFilter}`}
        overlay={(removing.size > 0 || applying) && <PageProgress label={applying ? 'Updating site configuration and hosts file…' : 'Updating the site list…'} />}
        toolbar={
          <div className="flex flex-col gap-2 border-b border-border px-4 pb-2 pt-3">
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative min-w-56 flex-1 sm:max-w-sm">
                <Search className="pointer-events-none absolute left-3 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <Input className="h-8 pl-9" value={query} onChange={(e) => onSearch(e.target.value)} placeholder="Search sites by domain, project or folder" />
              </div>
              <div className="ml-auto">
                <RootFolderControls view={view} onChange={setView} />
              </div>
            </div>
            <OverflowTabs
              tabs={[
                { id: 'enabled', label: 'Enabled', badge: matches.filter(isRowEnabled).length, icon: <Check className="size-3.5 text-emerald-500" /> },
                { id: 'disabled', label: 'Disabled', badge: matches.filter(isRowDisabled).length, icon: <CircleOff className="size-3.5 text-rose-500" /> },
                { id: 'missing', label: 'Folder not found', badge: matches.filter(isRowMissingFolder).length, icon: <FolderX className="size-3.5 text-destructive" /> },
                // Counter of sites phones can open; the tab only shows while one is shared.
                ...(sharedCount > 0 || activeFilter === 'shared'
                  ? [{ id: 'shared' as SiteFilter, label: 'On your network', badge: sharedCount, icon: <PhoneShareIcon className="size-3.5 text-emerald-500" /> }]
                  : []),
                ...groupsPresent.map((g) => ({
                  id: g.id as SiteFilter,
                  label: g.label,
                  badge: matches.filter((r) => !isRowMissingFolder(r) && groupOf(r) === g.id).length,
                  icon: <TechIcon id={g.icon} className="size-3.5" />,
                })),
                { id: 'all', label: 'All', badge: matches.length, icon: <List className="size-3.5 text-sky-500" /> },
              ]}
              value={activeFilter}
              onChange={setFilter}
            />
          </div>
        }
        footer={
          <>
            {pickedCount > 0 && (
              <div className="flex flex-wrap items-center gap-2 border-t border-border bg-[var(--dialog-surface)] px-4 py-2">
                <span className="whitespace-nowrap text-sm font-medium">{pickedCount} selected</span>
                <Button size="sm" variant="ghost" className="h-8" disabled={busyBulk} onClick={() => setPicked(new Set())} title="Clear the selection">
                  <X className="size-4" /> Clear
                </Button>
                {restCount > 0 && (
                  <button className="cursor-pointer whitespace-nowrap text-xs text-muted-foreground underline hover:text-foreground" onClick={() => setPicked(new Set(visibleKeys))}>
                    Select all {visibleKeys.length} matching {visibleKeys.length === 1 ? 'row' : 'rows'}
                  </button>
                )}
                <div className="ml-auto flex flex-wrap items-center gap-2">
                  {([
                    { kind: 'power', label: 'Power', icon: <Play className="size-4" /> },
                    { kind: 'share', label: 'Share', icon: <PhoneShareIcon className="size-4" /> },
                    { kind: 'server', label: 'Web server', icon: <HardDrive className="size-4" /> },
                    { kind: 'more', label: 'More', icon: <MoreHorizontal className="size-4" /> },
                  ] as const).map((b) => {
                    // A group with a single usable action is that action's own button: a
                    // drop-down that hides one item behind a click is just an extra click.
                    const entries = bulkMenuItems(b.kind)
                    const usable = entries.filter((it): it is Exclude<MenuItem, 'separator'> => it !== 'separator' && !it.disabled)
                    if (usable.length === 0 && b.kind === 'share') {
                      const why = entries.find((it): it is Exclude<MenuItem, 'separator'> => it !== 'separator')?.hint
                      return (
                        <Button key={b.kind} size="sm" variant="outline" className="h-8" disabled title={why}>
                          {b.icon} Share
                        </Button>
                      )
                    }
                    if (usable.length === 1) {
                      const only = usable[0]
                      return (
                        <Button
                          key={b.kind}
                          size="sm"
                          variant="outline"
                          className={`h-8 ${only.danger ? 'text-destructive hover:bg-destructive/10' : ''}`}
                          disabled={busyBulk}
                          title={only.hint}
                          onClick={() => only.onSelect?.()}
                        >
                          {only.icon ?? b.icon} {only.label}
                        </Button>
                      )
                    }
                    return (
                      <Button
                        key={b.kind}
                        size="sm"
                        variant="outline"
                        className={`h-8 ${bulkMenu?.kind === b.kind ? 'bg-accent' : ''}`}
                        disabled={busyBulk}
                        aria-haspopup="menu"
                        onClick={(e) => {
                          const el = e.currentTarget
                          setBulkMenu(bulkMenu?.kind === b.kind ? null : { kind: b.kind, anchor: { type: 'button', rect: el.getBoundingClientRect(), element: el } })
                        }}
                      >
                        {b.icon} {b.label}
                        {b.kind === 'share' && sharedSites.length > 0 ? <span className="rounded-full bg-emerald-500/15 px-1.5 text-[11px] text-emerald-500">{sharedSites.length}</span> : null}
                        {b.kind !== 'more' && <ChevronDown className="size-3.5 opacity-60" />}
                      </Button>
                    )
                  })}
                </div>
              </div>
            )}
            {visible.length > 0 && (
              <Pagination
                label="sites"
                total={visible.length}
                page={page}
                perPage={perPage}
                onPage={setPage}
                // A new page size always starts at the top: page 7 of 25 rows per page has no
                // page 7, and stopping on a page past the end reads as an empty table.
                onPerPage={(size) => {
                  setPerPage(size)
                  setPage(1)
                }}
                className="border-t border-border"
              />
            )}
          </>
        }
      >
          <Table className="table-fixed" wrapperClassName={cn('overflow-visible rounded-none border-x-0 border-b-0 bg-transparent transition-opacity', (removing.size > 0 || applying) && 'opacity-90')}>
            <TableHeader sticky>
              <TableRow>
                <TableHead className="w-10">
                  <Checkbox
                    checked={allOnPagePicked}
                    onChange={(on) => pageRows.forEach((r) => toggle(r.key, on))}
                    disabled={pageRows.length === 0}
                    label={allOnPagePicked ? 'Clear the selection on this page' : 'Select every row on this page'}
                  />
                </TableHead>
                <TableHead>Domain</TableHead>
                <TableHead className="hidden w-48 whitespace-nowrap @3xl:table-cell">Status</TableHead>
                <TableHead className="w-28 whitespace-nowrap text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {pageRows.map((r, rowIndex) => {
                const { site: d, project: p } = r
                const openSettings = () => setTarget({ hostname: d?.hostname ?? null, projectId: p?.id ?? null })
                const isProxy = d?.kind === 'proxy' || d?.group === 'proxy'
                const folder = isProxy ? (p?.path ?? '') : (d?.folder ?? p?.path ?? '')
                const proxyTarget = d?.proxy_target
                // A row mid-removal dims and says so, so deleting never looks like a click
                // that did nothing.
                const pending = [d?.hostname, ...r.extraDomains.map((e) => e.hostname), p?.id].filter(Boolean).some((k) => removing.has(k!))
                const isMenuOpen = activeMenu?.key === r.key
                const rootKey = rowRootKey(r)
                const startsGroup = view.group && (rowIndex === 0 || rowRootKey(pageRows[rowIndex - 1]) !== rootKey)
                return (
                  <Fragment key={r.key}>
                  {startsGroup && <RootGroupRow root={rootKey === PROXY_ROOT ? PROXY_ROOT : rootFolderOf(rowFolder(r))}count={rootCounts.get(rootKey) ?? 1} colSpan={4} />}
                  <TableRow
                    aria-busy={pending}
                    data-state={isMenuOpen ? 'selected' : undefined}
                    className={[
                      'h-[88px]',
                      pending ? 'opacity-50 transition-opacity' : '',
                      isMenuOpen ? 'bg-primary/10 hover:bg-primary/15 shadow-[inset_3px_0_0_0_var(--primary)]' : '',
                    ]
                      .filter(Boolean)
                      .join(' ') || undefined}
                    onContextMenu={(e) => {
                      if (pending) return
                      e.preventDefault()
                      setActiveMenu({
                        key: r.key,
                        anchor: { type: 'cursor', x: e.clientX, y: e.clientY },
                      })
                    }}
                  >
                    <TableCell>
                      {/* A project with no domain yet is pickable too: the batch gives it
                          its automatic `<folder>.<tld>` first, so a folder dropped into a
                          projects folder can be turned on or moved in the same click. */}
                      <Checkbox
                        checked={picked.has(r.key)}
                        onChange={(on) => toggle(r.key, on)}
                        disabled={pending}
                        label={`Select ${d?.hostname ?? p?.name}`}
                      />
                    </TableCell>
                    <TableCell className="min-w-0">
                      {/* The two icon buttons sit in their own column, centred against
                          the name *and* the sub-line below it. */}
                      <div className="flex min-w-0 items-center">
                        {/* Site logo / icon button: positioned between the checkbox column and vertical divider */}
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation()
                            setTarget({ hostname: d?.hostname ?? null, projectId: p?.id ?? null, tab: 'icon' })
                          }}
                          className="group flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-md transition-all hover:scale-105 active:scale-95 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
                          title="Change site logo / icon in site settings"
                          aria-label={`Change logo for ${d?.hostname ?? p?.name}`}
                        >
                          <SiteLogo
                            icon={d?.icon}
                            iconImage={d?.icon_image ?? p?.icon_image}
                            hostname={d?.hostname ?? p?.name}
                            projectType={d?.project_type ?? p?.project_type}
                            className={d?.icon_image ?? p?.icon_image ? 'size-8' : 'size-6'}
                          />
                        </button>

                        {/* Vertical divider between the logo and the site name/info */}
                        <div className="mx-3.5 h-8 w-px bg-border/80 shrink-0" aria-hidden="true" />

                        {/* The name and sub-line block */}
                        <div className="min-w-0 flex-1">
                          <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                            <button
                              className={`max-w-full cursor-pointer truncate text-left font-medium leading-6 hover:underline ${isMenuOpen ? 'text-primary' : ''}`}
                              onClick={openSettings}
                              title={d?.hostname ?? p?.name}
                            >
                              {d?.hostname ?? p?.name}
                            </button>
                            {p?.health?.status === 'missing' && (
                              <span
                                className="inline-flex items-center gap-1 rounded-md border border-destructive/40 bg-destructive/10 px-2 py-0.5 text-xs font-medium text-destructive"
                                title={`Folder missing${p.health.since ? ` since ${new Date(p.health.since * 1000).toLocaleString()}` : ''}: ${p.path}`}
                              >
                                <FolderX className="size-3" />
                                <span>Folder missing</span>
                              </span>
                            )}
                            {p?.health?.status === 'offline' && (
                              <span
                                className="inline-flex items-center gap-1 rounded-md border border-amber-500/40 bg-amber-500/10 px-2 py-0.5 text-xs font-medium text-amber-600 dark:text-amber-400"
                                title={`Drive offline${p.health.since ? ` since ${new Date(p.health.since * 1000).toLocaleString()}` : ''}: ${p.path}`}
                              >
                                <HardDrive className="size-3" />
                                <span>Drive offline</span>
                              </span>
                            )}
                            {p?.health && p.health.status !== 'healthy' && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation()
                                  void handleRelocateProject(p.id)
                                }}
                                className="inline-flex cursor-pointer items-center gap-1 rounded border border-border/80 bg-background px-1.5 py-0.5 text-[11px] font-medium text-foreground hover:bg-accent transition-colors"
                                title="Point this project to its new directory location"
                              >
                                <FolderSearch className="size-3" />
                                <span>Locate</span>
                              </button>
                            )}
                            {r.extraDomains.map((extra) => (
                              <button
                                key={extra.hostname}
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation()
                                  setTarget({ hostname: extra.hostname, projectId: p?.id ?? null })
                                }}
                                className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-border/70 bg-muted/60 px-2 py-0.5 text-xs font-mono font-medium text-foreground/80 hover:bg-accent hover:text-accent-foreground transition-all"
                                title={`Extra domain: ${extra.hostname} (${extra.enabled ? (status?.running ? 'Running' : 'Stopped') : 'Disabled'}) — Click to configure`}
                              >
                                <span className={`size-1.5 shrink-0 rounded-full ${!extra.enabled ? 'bg-warning' : status?.running ? 'bg-emerald-500' : 'bg-muted-foreground/50'}`} />
                                <span>{extra.hostname}</span>
                              </button>
                            ))}
                          </div>
                          <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
                            {d ? (
                              <>
                                <TechIcon id={GROUPS.find((g) => g.id === d.group)?.icon ?? 'static'} className="size-3.5 shrink-0" />
                                <span className="shrink-0">
                                  {d.kind}
                                  {d.has_app && ' + app'}
                                </span>
                                {defaultServer && d.server !== defaultServer && (
                                  <span className="flex shrink-0 items-center gap-1" title={`Served by ${d.server}, not the default (${defaultServer})`}>
                                    <TechIcon id={d.server} className="size-3.5" />
                                    {d.server}
                                  </span>
                                )}
                                {d && p && p.name !== d.hostname && (
                                  <span
                                    className={cn('min-w-0 truncate', !isProxy && p.name === folderBase(folder) && 'hidden @3xl:inline')}
                                    title={p.name}
                                  >
                                    {p.name}
                                  </span>
                                )}
                                {isProxy ? (
                                  proxyTarget ? (
                                    <MiddleTruncate className="text-xs text-muted-foreground/80" prefix="→ " text={proxyTarget} title={`Proxy upstream: ${proxyTarget}`} />
                                  ) : (
                                    <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground/80" title="Reverse proxy">proxy</span>
                                  )
                                ) : (
                                  <MiddleTruncate text={folder} />
                                )}
                              </>
                            ) : (
                              <>
                                <TechIcon id="none" className="size-3.5 shrink-0 text-muted-foreground/75" />
                                <MiddleTruncate prefix="no domain yet · " text={folder} />
                              </>
                            )}
                          </div>
                          <div className="mt-1.5 flex h-4 min-w-0 items-center gap-2 overflow-hidden">
                            {/* Status column is hidden below @3xl: its info lives here as compact chips. */}
                            <span className="flex shrink-0 items-center gap-1.5 @3xl:hidden">
                              <StatusDot site={d} running={!!status?.running} />
                              {d?.ssl_provider && (
                                <span className="text-[10px] font-medium text-emerald-500" title={d.ssl_provider === 'lets_encrypt' ? "Secured with Let's Encrypt" : 'Custom SSL Certificate'}>
                                  SSL
                                </span>
                              )}
                              {d?.broadcast_url && (
                                <span title={`Broadcasting online: ${d.broadcast_url}`} aria-label="Online">
                                  <Globe className="size-3 text-sky-400" />
                                </span>
                              )}
                              {d?.lan && (
                                <span title="Shared on your network (Open on my phone)" aria-label="Shared on your network">
                                  <PhoneShareIcon className="size-3 text-emerald-500" />
                                </span>
                              )}
                              {d?.ddns_provider && (
                                <span title={`Dynamic DNS active via ${d.ddns_provider}${d.ddns_last_ip ? ` (IP: ${d.ddns_last_ip})` : ''}`} aria-label="DDNS">
                                  <Zap className="size-3 text-amber-500" />
                                </span>
                              )}
                              {(d?.aliases ?? []).length > 0 && (
                                <span className="text-[10px] text-muted-foreground" title={`Aliases: ${d?.aliases?.join(', ')}`}>
                                  +{d?.aliases?.length}a
                                </span>
                              )}
                              {d?.public_domain && (
                                <span className="text-[10px] text-warning" title={`Public through Cloudflare: ${d.public_domain}`}>
                                  Public
                                </span>
                              )}
                              {d?.path_prefix && (
                                <span className="font-mono text-[10px] text-muted-foreground" title={`Also served at ${localhostUrl(d)}`}>
                                  /{d.path_prefix}
                                </span>
                              )}
                            </span>
                            <span className={cn(
                              'shrink-0',
                              'inline-flex h-4 items-center gap-1 rounded px-1.5 text-[10px] leading-none',
                              p?.auto_discovered === true
                                ? 'bg-sky-500/10 text-sky-700 dark:text-sky-300'
                                : 'bg-violet-500/10 text-violet-700 dark:text-violet-300',
                            )}>
                              {p?.auto_discovered === true ? <FolderSearch className="size-2.5" /> : <UserRound className="size-2.5" />}
                              {p?.auto_discovered === true ? 'Auto-discovered' : 'Added manually'}
                            </span>
                          </div>
                        </div>
                        {d && (
                          <>
                            <Button
                              size="sm"
                              variant="ghost"
                              className="size-7 shrink-0 cursor-pointer self-center px-0"
                              title={!d.enabled ? 'The site is disabled' : !status?.running ? 'Start the web server first' : `Open ${d.hostname}`}
                              aria-label={`Open ${d.hostname}`}
                              disabled={!d.enabled || !status?.running}
                              onClick={() => run('open', () => runCommand({ type: 'open_url', url: d.url }))}
                            >
                              <ExternalLink className="size-3.5" />
                            </Button>
                            {d.path_prefix && (
                              <Button
                                size="sm"
                                variant="ghost"
                                className="size-7 shrink-0 cursor-pointer self-center px-0"
                                title={
                                  !d.enabled
                                    ? 'The site is disabled'
                                    : !status?.running
                                      ? 'Start the web server first'
                                      : `Open localhost/${d.path_prefix}/`
                                }
                                aria-label={`Open localhost/${d.path_prefix}`}
                                disabled={!d.enabled || !status?.running}
                                onClick={() =>
                                  run('open-path', () =>
                                    runCommand({ type: 'open_url', url: localhostUrl(d) }),
                                  )
                                }
                              >
                                <Globe className="size-3.5" />
                              </Button>
                            )}
                            <Button
                              size="sm"
                              variant="ghost"
                              className="size-7 shrink-0 cursor-pointer self-center px-0"
                              title={copiedUrl === d.url ? 'Copied' : 'Copy domain'}
                              aria-label={copiedUrl === d.url ? 'Domain copied' : `Copy ${d.hostname}`}
                              onClick={async () => {
                                await navigator.clipboard.writeText(d.hostname)
                                setCopiedUrl(d.url)
                                window.setTimeout(() => setCopiedUrl((current) => (current === d.url ? null : d.url)), 1500)
                              }}
                            >
                              {copiedUrl === d.url ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
                            </Button>
                          </>
                        )}
                      </div>
                    </TableCell>
                    <TableCell className="hidden h-[88px] whitespace-nowrap py-1.5 @3xl:table-cell">
                      <div className="flex max-h-[72px] flex-col items-start gap-1 overflow-y-auto overflow-x-hidden">
                      <StatusDot site={d} running={!!status?.running} />
                      {d?.ssl_provider === 'lets_encrypt' && (
                        <div className="mt-0.5 text-[11px] font-medium text-emerald-500" title="Secured with Let's Encrypt">
                          Let's Encrypt
                        </div>
                      )}
                      {d?.ssl_provider === 'custom' && (
                        <div className="mt-0.5 text-[11px] font-medium text-indigo-400" title="Custom SSL Certificate">
                          Custom SSL
                        </div>
                      )}
                      {d?.broadcast_url && /^https?:\/\//i.test(d.broadcast_url) && (
                        <a
                          href={d.broadcast_url}
                          target="_blank"
                          rel="noreferrer"
                          onClick={(e) => {
                            e.preventDefault()
                            void runCommand({ type: 'open_url', url: d.broadcast_url! })
                          }}
                          className="mt-0.5 inline-flex items-center gap-1 text-[11px] text-sky-400 hover:underline"
                          title={`Broadcasting online: ${d.broadcast_url}`}
                        >
                          <Globe className="size-3" /> Online
                        </a>
                      )}
                      {d?.lan && (
                        <button
                          type="button"
                          className="mt-0.5 flex cursor-pointer items-center gap-1 text-[11px] font-medium text-emerald-500 hover:underline"
                          title="Shared on your network. Open the QR code and settings."
                          onClick={() => setShareFor(d.hostname)}
                        >
                          <PhoneShareIcon className="size-3" /> On your network
                        </button>
                      )}
                      {d?.ddns_provider && (
                        <div
                          className="mt-0.5 inline-flex items-center gap-1 text-[11px] text-amber-500 dark:text-amber-400 font-medium"
                          title={`Dynamic DNS active via ${d.ddns_provider}${d.ddns_last_ip ? ` (IP: ${d.ddns_last_ip})` : ''}`}
                        >
                          <Zap className="size-3" /> DDNS ({d.ddns_provider})
                        </div>
                      )}
                      {r.extraDomains.length > 0 && (
                        <div
                          className="mt-0.5 inline-flex items-center gap-1 text-[11px] font-medium text-primary/80"
                          title={`Additional domains for this project folder: ${r.extraDomains.map((e) => e.hostname).join(', ')}`}
                        >
                          <Globe className="size-3" />
                          +{r.extraDomains.length} extra domain{r.extraDomains.length === 1 ? '' : 's'}
                        </div>
                      )}
                      {(d?.aliases ?? []).length > 0 && (
                        <div
                          className="mt-0.5 text-[11px] text-muted-foreground"
                          title={`Aliases: ${d?.aliases?.join(', ')}`}
                        >
                          +{d?.aliases?.length} alias{d?.aliases?.length === 1 ? '' : 'es'}
                        </div>
                      )}
                      {d?.public_domain && (
                        <div className="mt-0.5 text-[11px] text-warning" title={`Public through Cloudflare: ${d.public_domain}`}>
                          Public
                        </div>
                      )}
                      {d?.live_reload && (
                        <div className="mt-0.5 inline-flex items-center gap-1 text-[11px] font-medium text-emerald-500" title="Live reload active on file changes">
                          <RefreshCw className="size-3" /> Live reload
                        </div>
                      )}
                      {d?.path_prefix && (
                        <div className="mt-0.5 font-mono text-[11px] text-muted-foreground" title={`Also served at ${localhostUrl(d)}`}>
                          /{d.path_prefix}
                        </div>
                      )}
                      </div>
                    </TableCell>
                    <TableCell className="w-28 whitespace-nowrap">
                      <div className="flex items-center justify-end gap-1">
                        {d && (
                          <Button
                            size="sm"
                            variant="ghost"
                            className={`h-8 w-8 px-0 ${d.lan ? 'cursor-pointer text-emerald-500 hover:text-emerald-600' : 'cursor-pointer text-muted-foreground/60 hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40'}`}
                            disabled={!!shareBlocked(d) || busy === `lan:${d.hostname}`}
                            onClick={() => void (d.lan ? stopSharing(d) : shareNow(d))}
                            title={d.lan ? 'Shared on your network: click to stop sharing' : (shareBlocked(d) ?? 'Share on my network (asks first, then shows the QR code)')}
                            aria-label={d.lan ? `Stop sharing ${d.hostname}` : `Share ${d.hostname} on your network`}
                            aria-pressed={d.lan ?? false}
                          >
                            {busy === `lan:${d.hostname}` ? <Spinner /> : <PhoneShareIcon className="size-3.5" />}
                          </Button>
                        )}
                        <Button size="sm" variant="ghost" className="h-8 w-8 cursor-pointer px-0" onClick={openSettings} title="Settings" aria-label={`Settings for ${d?.hostname ?? p?.name}`}>
                          <Settings2 className="size-3.5" />
                        </Button>
                        {pending ? (
                          <span className="flex h-8 w-8 items-center justify-center" title="Removing…" role="status">
                            <Spinner />
                          </span>
                        ) : (
                          <Button
                            size="sm"
                            variant="ghost"
                            className={`h-8 w-8 shrink-0 cursor-pointer px-0 ${isMenuOpen ? 'bg-accent text-accent-foreground' : ''}`}
                            title={`More actions for ${d?.hostname ?? p?.name}`}
                            aria-label={`More actions for ${d?.hostname ?? p?.name}`}
                            aria-haspopup="menu"
                            aria-expanded={isMenuOpen}
                            onClick={(e) => {
                              e.stopPropagation()
                              if (isMenuOpen && activeMenu.anchor.type === 'button') {
                                setActiveMenu(null)
                              } else {
                                setActiveMenu({
                                  key: r.key,
                                  anchor: {
                                    type: 'button',
                                    rect: e.currentTarget.getBoundingClientRect(),
                                    element: e.currentTarget,
                                  },
                                })
                              }
                            }}
                          >
                            <MoreHorizontal className="size-4" />
                          </Button>
                        )}
                      </div>
                    </TableCell>
                  </TableRow>
                  </Fragment>
                )
              })}
              {visible.length === 0 && (
                <TableRow>
                  <TableSpanCell colSpan={4} className="text-center text-sm text-muted-foreground">
                    {rows.length === 0 && !sitesLoaded
                      ? (
                        <span className="inline-flex items-center gap-2 py-6" role="status">
                          <Spinner className="size-4" /> Loading sites…
                        </span>
                      )
                      : rows.length === 0
                      ? 'No sites yet. Add one, add a project folder, or create one from Quick Apps.'
                      : q
                        ? `No site matches "${query.trim()}".`
                        : activeFilter === 'missing'
                          ? 'No sites with missing project folders.'
                          : activeFilter === 'shared'
                          ? 'No site is shared on your network.'
                          : 'No sites of this type.'}
                  </TableSpanCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
          {bulkMenu && (
            <FloatingMenu anchor={bulkMenu.anchor} placement="top" onClose={() => setBulkMenu(null)} items={bulkMenuItems(bulkMenu.kind)} />
          )}
          {activeMenu && (() => {
            const row = rows.find((r) => r.key === activeMenu.key)
            if (!row) return null
            const title = row.site?.hostname ?? row.project?.name ?? ''
            return (
              <FloatingMenu
                header={
                  activeMenu.anchor.type === 'cursor' && title ? (
                    <>
                      <SiteLogo
                        icon={row.site?.icon}
                        iconImage={row.site?.icon_image ?? row.project?.icon_image}
                        hostname={title}
                        projectType={row.site?.project_type ?? row.project?.project_type}
                        className="size-3.5 shrink-0"
                      />
                      <span className="truncate" title={title}>
                        {title}
                      </span>
                    </>
                  ) : undefined
                }
                items={menuFor(row)}
                anchor={activeMenu.anchor}
                onClose={() => setActiveMenu(null)}
              />
            )
          })()}
      </ScrollableList>

      <PhoneShareDialog hostname={shareFor} onClose={() => setShareFor(null)} onChanged={() => void refresh()} />
      {shownTarget && <SiteDialog key={`${shownTarget.hostname}:${shownTarget.projectId}`} target={shownTarget} web={web} onClose={() => setTarget(null)} onSaved={(hostname) => setTarget((t) => (t ? { ...t, hostname, tab: 'settings' } : t))} />}

      <DomainDialog
        projects={projects}
        domain={adding}
        existingDomains={web.domains}
        unconnectedProjectIds={unconnectedProjectIds}
        defaultParent={effectiveParent}
        installedPhp={installedPhp}
        onQuickApp={(id) => {
          setAdding(null)
          setWizardId(id)
        }}
        onClose={() => setAdding(null)}
        onSave={(d) => run('save', () => saveNew(d))}
        busy={busy !== null}
      />

      {wizardId && (
        <Wizard
          id={wizardId}
          onClose={() => {
            setWizardId(null)
            void refresh()
            void refreshProjects()
          }}
          onNavigate={onNavigate}
        />
      )}

      <DriftDialog web={web} />

      {/* One dialog for both entry points: a row's "Export to bundle…" and the bulk bar's
          Export. Rendered once, because two copies would each own their own state. */}
      <SiteExportDialog
        isOpen={exportFor !== null}
        hostnames={exportFor ?? []}
        onClose={() => setExportFor(null)}
        onWatch={() => {
          setExportFor(null)
          onNavigate('tasks')
        }}
      />

      <Dialog
        open={healthOpen}
        onClose={() => setHealthOpen(false)}
        title={`Health: ${health?.hostname ?? healthHostname}`}
        description={healthChecking ? 'Checking DNS, TCP, TLS, certificate trust, and HTTP…' : health?.ok ? 'Every link in the chain works.' : health ? 'Something in the chain is broken. The first failing step is the one to fix.' : 'The health check did not return a report. See the page error for details.'}
      >
        {healthChecking ? (
          <div className="flex flex-col gap-3" aria-live="polite">
            {HEALTH_CHECK_STEPS.map((step) => (
              <HealthProgressRow key={step} name={step} state={healthStepStates[step]} />
            ))}
          </div>
        ) : (
          <div className="flex flex-col gap-2">
            {health?.steps.map((s) => (
              <div key={s.name} className="flex items-start gap-2 text-sm">
                <span className={s.skipped ? 'text-muted-foreground' : s.ok ? 'text-success' : 'text-destructive'}>{s.skipped ? '–' : s.ok ? '✓' : '✗'}</span>
                <div>
                  <span className="font-medium">{s.name}</span>
                  <div className="text-xs text-muted-foreground">{s.detail}</div>
                </div>
              </div>
            ))}
            {!health && <p className="text-sm text-muted-foreground">No health check result is available.</p>}
          </div>
        )}
      </Dialog>

      <Dialog
        open={dupOf !== null}
        onClose={() => setDupOf(null)}
        title={`Duplicate ${dupOf ?? ''}`}
        description="The copy gets the same settings, but its own hostname (and no app process)."
        footer={
          <>
            <Button variant="ghost" onClick={() => setDupOf(null)}>
              Cancel
            </Button>
            <Button
              disabled={busy !== null}
              onClick={() =>
                run('dup', async () => {
                  await runCommand({ type: 'duplicate_domain', hostname: dupOf!, new_hostname: dupName })
                  setDupOf(null)
                  await refresh()
                  void applyTracked().catch(() => undefined)
                })
              }
            >
              Duplicate
            </Button>
          </>
        }
      >
        <Field label="New domain">
          <Input value={dupName} onChange={(e) => setDupName(e.target.value)} />
        </Field>
      </Dialog>

      <DockerizeDialog open={dockerizeFor != null} projectId={dockerizeFor} onClose={() => setDockerizeFor(null)} />

      <SiteLogoDialog
        target={logoTarget}
        onClose={() => setLogoTarget(null)}
        onUpdated={async () => {
          await Promise.all([refresh(), refreshProjects()])
        }}
      />
    </PageLayout>
  )
}
