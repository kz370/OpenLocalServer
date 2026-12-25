import { open } from '@tauri-apps/plugin-dialog'
import {
  ArrowLeftRight,
  ArrowRight,
  Check,
  CircleAlert,
  FileCode2,
  FileText,
  FolderSearch,
  Globe,
  Loader2,
  RefreshCw,
  Rocket,
  Terminal,
} from 'lucide-react'
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

import { TechIcon, TechTile } from '@/components/TechIcon'
import { Button } from '@/components/ui/button'
import { Dialog } from '@/components/ui/dialog'
import { Field, FormSection, Select, Toggle } from '@/components/ui/form'
import { Input } from '@/components/ui/input'
import { Tooltip } from '@/components/ui/tooltip'
import { PhpUpgradeDialog } from '@/components/site/PhpUpgradeDialog'
import { cn } from '@/lib/utils'
import { buildSitePath, domainToFolderName, getDefaultSitesDir, getDefaultTld, slugify } from '@/lib/sites'
import { useDirtyForm, type DirtyFormScope } from '@/lib/dirtyForms'
import { type Domain, type DomainSummary, type Project, type QuickEntryView, type SiteFolderInspection, type SystemInstall, runCommand } from '@/core'

const RESERVED_APP_PORTS: Record<number, string> = {
  53: 'DNS server',
  80: 'Web server HTTP',
  443: 'Web server HTTPS',
  1025: 'Mailpit SMTP',
  3306: 'MariaDB / MySQL',
  5432: 'PostgreSQL',
  6379: 'Redis',
  8025: 'Mailpit Web UI',
  8080: 'Apache HTTP',
  8081: 'Caddy HTTP',
  8082: 'Nginx HTTP',
  8443: 'Apache HTTPS',
  8444: 'Caddy HTTPS',
  8445: 'Nginx HTTPS',
  9000: 'PHP-FPM',
  9003: 'Xdebug',
  11211: 'Memcached',
  27017: 'MongoDB',
}

function parseUpstreamTarget(target?: string | null): { host: string; port: number } | null {
  if (!target) return null
  try {
    const url = new URL(target)
    const port = Number(url.port) || (url.protocol === 'https:' ? 443 : 80)
    return { host: url.hostname, port }
  } catch {
    return null
  }
}

export type SiteServeMode = 'php' | 'node' | 'python' | 'proxy' | 'static'

function serveModeForProject(project: Project): SiteServeMode {
  const type = (project.project_type ?? '').replace(/^custom:/i, '').toLowerCase()
  if (['php', 'laravel', 'symfony', 'wordpress', 'word_press'].includes(type)) return 'php'
  if (['node', 'nodejs', 'nextjs', 'react', 'vue'].includes(type)) return 'node'
  if (['python', 'django', 'flask', 'fastapi', 'fast_api'].includes(type)) return 'python'
  return 'static'
}

function projectTypeLabel(project: Project): string {
  const type = project.project_type?.replace(/^custom:/i, '')
  if (!type || type.toLowerCase() === 'auto') return 'Auto'
  return type.replace(/[_-]+/g, ' ').replace(/\b\w/g, (letter) => letter.toUpperCase())
}

function middleTruncate(value: string, maxLength = 54): string {
  if (value.length <= maxLength) return value
  const sideLength = Math.floor((maxLength - 1) / 2)
  return `${value.slice(0, sideLength)}…${value.slice(-sideLength)}`
}

function getInitialServeMode(domain: Domain): SiteServeMode {
  if (domain.kind.type === 'php') return 'php'
  if (domain.kind.type === 'static') return 'static'
  if (domain.kind.type === 'proxy') {
    if (domain.app?.runtime === 'node') return 'node'
    if (domain.app?.runtime === 'python') return 'python'
    const exe = domain.app?.executable?.toLowerCase() || ''
    if (['node', 'npm', 'pnpm', 'yarn', 'bun'].some((k) => exe.includes(k))) return 'node'
    if (['python', 'py', 'uvicorn', 'flask', 'django', 'waitress', 'streamlit'].some((k) => exe.includes(k))) return 'python'
    return 'proxy'
  }
  return 'static'
}


function splitArgs(line: string): string[] {
  const out: string[] = []
  const re = /"([^"]*)"|'([^']*)'|(\S+)/g
  let m: RegExpExecArray | null
  while ((m = re.exec(line))) out.push(m[1] ?? m[2] ?? m[3])
  return out
}

/** The "Add site" dialog. Editing an existing site happens in the site dialog's Settings tab. */
export function DomainDialog({
  domain,
  onClose,
  onSave,
  busy,
  projects,
  onQuickApp,
  installedPhp,
  defaultParent,
  existingDomains,
  unconnectedProjectIds,
}: {
  projects: Project[]
  onQuickApp: (id: string) => void
  domain: Domain | null
  installedPhp: string[]
  defaultParent?: string
  existingDomains?: DomainSummary[]
  unconnectedProjectIds?: string[] | null
  onClose: () => void
  onSave: (d: Domain) => void
  busy: boolean
}) {
  if (!domain) return null
  return (
    <AddSiteDialogBody
      projects={projects}
      onQuickApp={onQuickApp}
      domain={domain}
      defaultParent={defaultParent}
      installedPhp={installedPhp}
      existingDomains={existingDomains}
      unconnectedProjectIds={unconnectedProjectIds}
      onClose={onClose}
      onSave={onSave}
      busy={busy}
    />
  )
}

function AddSiteDialogBody({
  projects,
  onQuickApp,
  domain,
  defaultParent,
  installedPhp,
  existingDomains,
  unconnectedProjectIds,
  onSave,
  busy,
  onClose,
}: {
  projects: Project[]
  onQuickApp?: (id: string) => void
  domain: Domain
  defaultParent?: string
  installedPhp: string[]
  existingDomains?: DomainSummary[]
  unconnectedProjectIds?: string[] | null
  onSave: (d: Domain) => void
  busy: boolean
  onClose: () => void
}) {
  const submitRef = useRef<(() => void) | null>(null)
  return (
    <Dialog
      open
      size="form"
      onClose={onClose}
      title="Add site"
      description="Changes are applied to the web server as soon as you save."
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={busy} onClick={() => submitRef.current?.()}>
            Add and apply
          </Button>
        </>
      }
    >
      <DomainSettings
        projects={projects}
        onQuickApp={onQuickApp}
        domain={domain}
        isNew
        defaultParent={defaultParent}
        installedPhp={installedPhp}
        existingDomains={existingDomains}
        unconnectedProjectIds={unconnectedProjectIds}
        onSave={onSave}
        busy={busy}
        submitRef={submitRef}
      />
    </Dialog>
  )
}

/** A site's domain, folder, type and HTTPS settings. `actions` renders the buttons under the form (used by the Settings tab); the Add site modal renders them in the dialog footer instead. */
export function DomainSettings({
  projects,
  onQuickApp,
  domain,
  isNew,
  defaultParent,
  installedPhp,
  existingDomains,
  unconnectedProjectIds,
  onSave,
  busy,
  saveBarScope,
  submitRef,
  onOpenDomainsTab,
}: {
  projects: Project[]
  onQuickApp?: (id: string) => void
  domain: Domain
  isNew: boolean
  defaultParent?: string
  installedPhp: string[]
  existingDomains?: DomainSummary[]
  unconnectedProjectIds?: string[] | null
  onSave: (d: Domain) => void | Promise<void | boolean>
  busy: boolean
  saveBarScope?: DirtyFormScope
  submitRef?: { current: (() => void) | null }
  onOpenDomainsTab?: () => void
}) {
  const [d, setD] = useState<Domain>(domain)
  const [upgradeTarget, setUpgradeTarget] = useState<string | null>(null)
  const [allDomains, setAllDomains] = useState<DomainSummary[]>(existingDomains || [])

  useEffect(() => {
    if (existingDomains) {
      setAllDomains(existingDomains)
    } else {
      runCommand({ type: 'list_domains' }).then((res) => {
        if (res.type === 'domains') setAllDomains(res.domains)
      })
    }
  }, [existingDomains])
  const [projectName, setProjectName] = useState(() => {
    if (domain.project_id) {
      const p = projects.find((x) => x.id === domain.project_id)
      return p ? p.name : ''
    }
    return ''
  })
  const [projectMode, setProjectMode] = useState<'new' | 'existing'>(() => domain.project_id ? 'existing' : 'new')
  const [projectSearch, setProjectSearch] = useState('')
  const [projectPickerOpen, setProjectPickerOpen] = useState(false)
  const projectTriggerRef = useRef<HTMLButtonElement | null>(null)
  const projectPopoverRef = useRef<HTMLDivElement | null>(null)
  const skipProjectTriggerFocusOpen = useRef(false)
  const [projectPopoverPosition, setProjectPopoverPosition] = useState<{ top: number; left: number; width: number } | null>(null)
  const availableExistingProjects = useMemo(() => projects.filter((project) => {
    if (unconnectedProjectIds != null) return unconnectedProjectIds.includes(project.id)
    const projectPath = project.path.replace(/[\\/]+$/, '').replace(/\\/g, '/').toLowerCase()
    return !allDomains.some((site) =>
      site.project_id === project.id ||
      (site.folder && site.folder.replace(/[\\/]+$/, '').replace(/\\/g, '/').toLowerCase() === projectPath),
    )
  }), [projects, allDomains, unconnectedProjectIds])
  const filteredExistingProjects = useMemo(() => {
    const query = projectSearch.trim().toLowerCase()
    if (!query) return availableExistingProjects
    return availableExistingProjects.filter((project) =>
      project.name.toLowerCase().includes(query) || project.path.toLowerCase().includes(query),
    )
  }, [availableExistingProjects, projectSearch])

  useEffect(() => {
    if (!projectPickerOpen) return
    const updatePosition = () => {
      const rect = projectTriggerRef.current?.getBoundingClientRect()
      if (rect) setProjectPopoverPosition({ top: rect.bottom + 4, left: rect.left, width: rect.width })
    }
    const closeOutside = (event: PointerEvent) => {
      const target = event.target as Node
      if (!projectTriggerRef.current?.contains(target) && !projectPopoverRef.current?.contains(target)) {
        setProjectPickerOpen(false)
      }
    }
    updatePosition()
    window.addEventListener('resize', updatePosition)
    window.addEventListener('scroll', updatePosition, true)
    document.addEventListener('pointerdown', closeOutside)
    return () => {
      window.removeEventListener('resize', updatePosition)
      window.removeEventListener('scroll', updatePosition, true)
      document.removeEventListener('pointerdown', closeOutside)
    }
  }, [projectPickerOpen])

  const [rootTouched, setRootTouched] = useState(false)
  const selectedProjectId = useRef<string | null>(null)
  const [domainTouched, setDomainTouched] = useState(false)
  /** Set once the user types a localhost prefix, so a later project-name change leaves it alone. */
  const [prefixTouched, setPrefixTouched] = useState(false)
  /** Set once the user types a project name, so a later projects-changed event leaves it alone. */
  const projectNameTouched = useRef(false)
  const [parentDir, setParentDir] = useState(defaultParent || '')
  // The configured sites directory, kept separately from `parentDir` so the folder
  // placeholder can name the real default location even when no parent was passed in
  // and the lookup has not answered yet.
  const [defaultSitesDir, setDefaultSitesDir] = useState('')
  const [serveMode, setServeMode] = useState<SiteServeMode>(() => getInitialServeMode(domain))
  const modeTouched = useRef(false)
  const [inspection, setInspection] = useState<SiteFolderInspection | null>(null)
  const [inspecting, setInspecting] = useState(false)
  const [installedNodeVersions, setInstalledNodeVersions] = useState<string[]>([])
  const [installedPythonVersions, setInstalledPythonVersions] = useState<string[]>([])
  const [systemNode, setSystemNode] = useState<SystemInstall | null>(null)
  const [systemPython, setSystemPython] = useState<SystemInstall | null>(null)
  const [nodePkgManager, setNodePkgManager] = useState<'npm' | 'pnpm' | 'yarn' | 'bun'>('npm')
  const [pythonPkgManager, setPythonPkgManager] = useState<'pip' | 'uv' | 'poetry' | 'pipenv'>('pip')
  const [nodeVersion, setNodeVersion] = useState<string>(() => {
    if (domain?.app?.runtime?.startsWith('node:')) return domain.app.runtime.slice(5)
    return ''
  })
  const [pythonInterpreter, setPythonInterpreter] = useState<string>(() => {
    if (domain?.app?.runtime?.startsWith('python:')) return `version:${domain.app.runtime.slice(7)}`
    if (domain?.app?.executable && (domain.app.executable.includes('/Scripts/') || domain.app.executable.includes('\\Scripts\\'))) {
      return `venv:${domain.app.executable}`
    }
    return 'system'
  })
  const [nodeRunOptChoice, setNodeRunOptChoice] = useState<string>('')
  const [pythonRunOptChoice, setPythonRunOptChoice] = useState<string>('')
  const [portChecking, setPortChecking] = useState(false)
  const initialAppLine = domain?.app ? [domain.app.executable, ...domain.app.args].join(' ') : ''

  const effectivePort =
    d.kind.type === 'proxy' && d.kind.upstream_port
      ? d.kind.upstream_port
      : serveMode === 'python'
        ? 8000
        : 3000

  const effectiveHost = d.kind.type === 'proxy' ? d.kind.upstream_host?.trim() || '127.0.0.1' : '127.0.0.1'
  const isLocal =
    !effectiveHost ||
    effectiveHost === '127.0.0.1' ||
    effectiveHost === 'localhost' ||
    effectiveHost === '::1'

  const portConflict = useMemo(() => {
    if (!['node', 'python', 'proxy'].includes(serveMode)) return null

    if (isLocal && effectivePort in RESERVED_APP_PORTS) {
      return `Port ${effectivePort} is reserved for ${RESERVED_APP_PORTS[effectivePort]}. Choose a different port.`
    }

    const curHost = d.hostname.trim().toLowerCase()
    for (const other of allDomains) {
      if (other.hostname.toLowerCase() === curHost) continue
      const target = parseUpstreamTarget(other.proxy_target)
      if (!target) continue
      const otherLocal =
        !target.host ||
        target.host === '127.0.0.1' ||
        target.host === 'localhost' ||
        target.host === '::1'

      if (isLocal && otherLocal && target.port === effectivePort) {
        return `Port ${effectivePort} is already assigned to site "${other.hostname}". Choose a different port.`
      }
      if (
        !isLocal &&
        !otherLocal &&
        target.host.toLowerCase() === effectiveHost.toLowerCase() &&
        target.port === effectivePort
      ) {
        return `Port ${effectivePort} on ${effectiveHost} is already assigned to site "${other.hostname}".`
      }
    }
    return null
  }, [serveMode, isLocal, effectivePort, effectiveHost, d.hostname, allDomains])
  const isInitialPython = domain?.app?.runtime?.startsWith('python') || ['python', 'py', 'uvicorn', 'flask', 'django', 'waitress', 'streamlit'].some((k) => domain?.app?.executable?.toLowerCase().includes(k))
  const [nodeAppLine, setNodeAppLine] = useState(!isInitialPython ? (initialAppLine || 'npm run dev') : 'npm run dev')
  const [pythonAppLine, setPythonAppLine] = useState(isInitialPython ? (initialAppLine || 'python main.py') : 'python main.py')
  // The plain Proxy mode's start command is really optional: it starts empty instead of
  // borrowing Node's "npm run dev" default, which attached a start command to every proxy.
  const [proxyAppLine, setProxyAppLine] = useState(getInitialServeMode(domain) === 'proxy' ? initialAppLine : '')
  const [defaultTld, setDefaultTld] = useState('local')
  const [template, setTemplate] = useState(`{project}.local`)
  const [showApps, setShowApps] = useState(false)
  const [quickAppSearch, setQuickAppSearch] = useState('')
  const [activeQuickAppIndex, setActiveQuickAppIndex] = useState(0)
  const [selectedQuickAppId, setSelectedQuickAppId] = useState<string | null>(null)
  const [quickApps, setQuickApps] = useState<QuickEntryView[]>([])
  const quickAppTriggerRef = useRef<HTMLButtonElement | null>(null)
  const quickAppPopoverRef = useRef<HTMLDivElement | null>(null)
  const [quickAppPopoverPosition, setQuickAppPopoverPosition] = useState<{ top: number; left: number; width: number } | null>(null)
  const orderedQuickApps = useMemo(() => [...quickApps].sort((a, b) => {
    const aCustom = a.name.trim().toLowerCase() === 'custom app' || a.id.toLowerCase().includes('custom')
    const bCustom = b.name.trim().toLowerCase() === 'custom app' || b.id.toLowerCase().includes('custom')
    if (aCustom !== bCustom) return aCustom ? -1 : 1
    return a.name.localeCompare(b.name)
  }), [quickApps])
  const filteredQuickApps = useMemo(() => {
    const query = quickAppSearch.trim().toLowerCase()
    if (!query) return orderedQuickApps
    return orderedQuickApps.filter((app) =>
      [app.name, app.description, app.category, app.id, app.origin ?? '', app.source]
        .some((value) => value.toLowerCase().includes(query)),
    )
  }, [orderedQuickApps, quickAppSearch])
  const [webServers, setWebServers] = useState<{ id: string; name: string; http: number; https: number; default: boolean }[]>([])
  const [err, setErr] = useState<string | null>(null)
  const siteSettingsDraft = useMemo(() => buildDomainFromForm(), [d, inspection?.detected_venv, nodeAppLine, nodeVersion, proxyAppLine, pythonAppLine, pythonInterpreter, serveMode])
  // A proxy with no start command only forwards requests, so it needs no folder.
  const proxyFolderOptional = siteSettingsDraft.kind.type === 'proxy' && !siteSettingsDraft.app
  useDirtyForm({
    scope: saveBarScope,
    formKey: `site:${domain.hostname}`,
    value: siteSettingsDraft,
    enabled: saveBarScope !== undefined,
    busy,
    error: err ? { problem: 'Could not save site settings', cause: err, fix: 'Correct the indicated value and try again.' } : null,
    onRestore: (savedDraft) => {
      setD(savedDraft)
      setServeMode(getInitialServeMode(savedDraft))
      const line = savedDraft.app ? [savedDraft.app.executable, ...savedDraft.app.args].join(' ') : ''
      setProxyAppLine(getInitialServeMode(savedDraft) === 'proxy' ? line : '')
      if (savedDraft.app?.runtime?.startsWith('python')) setPythonAppLine(line || 'python main.py')
      else setNodeAppLine(line || 'npm run dev')
      setNodeVersion(savedDraft.app?.runtime?.startsWith('node:') ? savedDraft.app.runtime.slice(5) : '')
      setPythonInterpreter(savedDraft.app?.runtime?.startsWith('python:') ? `version:${savedDraft.app.runtime.slice(7)}` : 'system')
      setErr(null)
    },
    onSave: async () => submit(),
  })

  // Re-seed the form only when the domain being edited actually changes.
  useEffect(() => {
    setD(domain)
    setProjectMode(domain.project_id ? 'existing' : 'new')
    setProjectPickerOpen(false)
    setProjectSearch('')
    setErr(null)
    setShowApps(false)
    setRootTouched(false)
    setDomainTouched(false)
    setPrefixTouched(!!domain.path_prefix)
    projectNameTouched.current = false
    setServeMode(getInitialServeMode(domain))
    modeTouched.current = false
    const line = domain?.app ? [domain.app.executable, ...domain.app.args].join(' ') : ''
    setProxyAppLine(getInitialServeMode(domain) === 'proxy' ? line : '')
    const isPy = domain?.app?.runtime?.startsWith('python') || ['python', 'py', 'uvicorn', 'flask', 'django', 'waitress', 'streamlit'].some((k) => domain?.app?.executable?.toLowerCase().includes(k))
    if (isPy) {
      setPythonAppLine(line || 'python main.py')
      if (domain?.app?.runtime?.startsWith('python:')) setPythonInterpreter(`version:${domain.app.runtime.slice(7)}`)
    } else {
      setNodeAppLine(line || 'npm run dev')
      if (domain?.app?.runtime?.startsWith('node:')) setNodeVersion(domain.app.runtime.slice(5))
    }
    if (!domain.project_id) setProjectName('')
  }, [domain])

  useEffect(() => {
    void runCommand({ type: 'list_runtime_catalog' }).then((r) => {
      if (r.type === 'runtime_catalog') {
        setInstalledNodeVersions(r.entries.filter((e) => e.id === 'node' && e.installed).map((e) => e.version))
        setInstalledPythonVersions(r.entries.filter((e) => e.id === 'python' && e.installed).map((e) => e.version))
        const pySys = r.entries.find((e) => e.id === 'python')?.system
        if (pySys) setSystemPython(pySys)
        const nodeSys = r.entries.find((e) => e.id === 'node')?.system
        if (nodeSys) setSystemNode(nodeSys)
      }
    })
  }, [])

  useEffect(() => {
    const rootPath = d.root?.trim()
    if (!rootPath || rootPath.length < 2) {
      setInspection(null)
      return
    }
    let cancelled = false
    setInspecting(true)
    const timer = setTimeout(() => {
      void runCommand({ type: 'inspect_site_folder', path: rootPath })
        .then((res) => {
          if (cancelled || res.type !== 'site_folder_inspection') return
          const info = res.inspection
          setInspection(info)
          setInspecting(false)

          if (isNew && !modeTouched.current) {
            const isPython =
              ['django', 'flask', 'fast_api', 'generic_python'].includes(info.framework) ||
              info.entry_files.some((f) => f.endsWith('.py')) ||
              !!info.detected_venv ||
              (info.available_venvs && info.available_venvs.length > 0) ||
              (info.requirements_files && info.requirements_files.length > 0)

            if (isPython) {
              setServeMode('python')
              if (info.detected_package_manager && ['pip', 'uv', 'poetry', 'pipenv'].includes(info.detected_package_manager)) {
                setPythonPkgManager(info.detected_package_manager as 'pip' | 'uv' | 'poetry' | 'pipenv')
              }
              const pyCmd = info.suggested_command && info.suggested_command.toLowerCase().includes('python')
                ? info.suggested_command
                : 'python main.py'
              setPythonAppLine(pyCmd)
              if (info.available_venvs && info.available_venvs.length > 0) {
                setPythonInterpreter(`venv:${info.available_venvs[0].python_exe}`)
              } else if (info.detected_venv) {
                setPythonInterpreter('venv')
              }
              if (info.suggested_port) {
                setD((cur) => ({
                  ...cur,
                  kind: { type: 'proxy', upstream_port: info.suggested_port, upstream_host: null, upstream_https: false },
                }))
              }
            } else if (info.framework === 'node' || info.package_scripts.length > 0) {
              setServeMode('node')
              if (info.detected_package_manager && ['npm', 'pnpm', 'yarn', 'bun'].includes(info.detected_package_manager)) {
                setNodePkgManager(info.detected_package_manager as 'npm' | 'pnpm' | 'yarn' | 'bun')
              }
              const nodeCmd = info.suggested_command && !info.suggested_command.toLowerCase().includes('python')
                ? info.suggested_command
                : (info.package_scripts.some((s) => s.name === 'dev') ? 'npm run dev' : 'npm start')
              setNodeAppLine(nodeCmd)
              if (info.suggested_port) {
                setD((cur) => ({
                  ...cur,
                  kind: { type: 'proxy', upstream_port: info.suggested_port, upstream_host: null, upstream_https: false },
                }))
              }
            } else if (['laravel', 'symfony', 'word_press', 'generic_php'].includes(info.framework)) {
              setServeMode('php')
            }
          } else {
            if (info.detected_package_manager) {
              if (['npm', 'pnpm', 'yarn', 'bun'].includes(info.detected_package_manager)) {
                setNodePkgManager(info.detected_package_manager as 'npm' | 'pnpm' | 'yarn' | 'bun')
              } else if (['pip', 'uv', 'poetry', 'pipenv'].includes(info.detected_package_manager)) {
                setPythonPkgManager(info.detected_package_manager as 'pip' | 'uv' | 'poetry' | 'pipenv')
              }
            }
            if (info.available_venvs && info.available_venvs.length > 0) {
              setPythonInterpreter(`venv:${info.available_venvs[0].python_exe}`)
            } else if (info.detected_venv) {
              setPythonInterpreter('venv')
            }
          }
        })
        .catch(() => {
          if (!cancelled) setInspecting(false)
        })
    }, 250)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [d.root, isNew])

  async function findNextFreePort(startPort: number) {
    setPortChecking(true)
    try {
      const curHost = d.hostname.trim().toLowerCase()
      for (let p = startPort; p < startPort + 100; p++) {
        // Skip reserved internal application ports (databases, web servers, etc.)
        if (isLocal && p in RESERVED_APP_PORTS) continue

        // Skip ports already assigned to another site in OpenLocalServer
        const usedByOther = allDomains.some((other) => {
          if (other.hostname.toLowerCase() === curHost) return false
          const target = parseUpstreamTarget(other.proxy_target)
          if (!target) return false
          const otherLocal =
            !target.host ||
            target.host === '127.0.0.1' ||
            target.host === 'localhost' ||
            target.host === '::1'
          return isLocal && otherLocal && target.port === p
        })
        if (usedByOther) continue

        const res = await runCommand({ type: 'check_port', port: p })
        if (res.type === 'port' && res.status.status === 'free') {
          setD((cur) => ({
            ...cur,
            kind: {
              ...(cur.kind.type === 'proxy' ? cur.kind : { type: 'proxy', upstream_host: null, upstream_https: false }),
              type: 'proxy',
              upstream_port: p,
            },
          }))
          break
        }
      }
    } finally {
      setPortChecking(false)
    }
  }

  // The project list is its own stream and changes identity on every watcher event;
  // only the name derived from it follows along, and never over a name the user is
  // still typing.
  useEffect(() => {
    if (projectNameTouched.current) return
    if (!domain.project_id) return
    const p = projects.find((x) => x.id === domain.project_id)
    setProjectName(p ? p.name : '')
  }, [domain.project_id, projects])

  useEffect(() => {
    void getDefaultTld().then((tld) => {
      setDefaultTld(tld)
      const tpl = `{project}.${tld}`
      setTemplate(tpl)
      // New sites follow the template; an existing site keeps its saved hostname, so
    // changing the default TLD in Settings never rewrites old domains on open.
    if (isNew && projectName.trim() && !domainTouched) {
        const slug = slugify(projectName.trim())
        if (slug) setD((cur) => ({ ...cur, hostname: tpl.replace('{project}', slug) }))
      }
    })
  }, [])

  useEffect(() => {
    void getDefaultSitesDir().then((p) => {
      if (!p) return
      setDefaultSitesDir(p)
      setParentDir((cur) => cur || p)
    })
  }, [])

  useEffect(() => {
    if (defaultParent) setParentDir(defaultParent)
  }, [defaultParent])

  useEffect(() => {
    // A proxy serves no files, so it never gets a made-up default folder.
    if (isNew && !rootTouched && parentDir && !d.root && serveMode !== 'proxy') {
      const slug = projectName.trim() ? slugify(projectName.trim()) : ''
      const folder = slug || (d.hostname ? domainToFolderName(d.hostname) : '')
      if (folder) setD((cur) => ({ ...cur, root: buildSitePath(parentDir, folder) }))
    }
  }, [isNew, rootTouched, projectName, d.hostname, d.root, parentDir, serveMode])

  useEffect(() => {
    if (!showApps) return
    void runCommand({ type: 'list_quick_apps' }).then((r) => r.type === 'quick_apps' && setQuickApps(r.apps))
  }, [showApps])

  useEffect(() => {
    if (!showApps) return
    const updatePosition = () => {
      const rect = quickAppTriggerRef.current?.getBoundingClientRect()
      if (rect) setQuickAppPopoverPosition({ top: rect.bottom + 4, left: rect.left, width: rect.width })
    }
    const closeOutside = (event: PointerEvent) => {
      const target = event.target as Node
      if (!quickAppTriggerRef.current?.contains(target) && !quickAppPopoverRef.current?.contains(target)) {
        setShowApps(false)
      }
    }
    updatePosition()
    window.addEventListener('resize', updatePosition)
    window.addEventListener('scroll', updatePosition, true)
    document.addEventListener('pointerdown', closeOutside)
    return () => {
      window.removeEventListener('resize', updatePosition)
      window.removeEventListener('scroll', updatePosition, true)
      document.removeEventListener('pointerdown', closeOutside)
    }
  }, [showApps])

  useEffect(() => {
    if (!showApps) return
    const activeId = filteredQuickApps[activeQuickAppIndex]?.id
    if (activeId) document.getElementById(`add-site-quick-app-${activeId}`)?.scrollIntoView({ block: 'nearest' })
  }, [activeQuickAppIndex, filteredQuickApps, showApps])

  useEffect(() => {
    void runCommand({ type: 'get_web_status' }).then((r) => {
      if (r.type !== 'web_status') return
      setWebServers(
        // The default first, so the "Default (…)" label names the right one.
        [...r.status.servers].sort((a, b) => Number(b.active) - Number(a.active)).map((s) => ({
          id: s.id,
          name: s.name,
          http: s.http_port,
          https: s.https_port,
          default: s.active,
        })),
      )
    })
  }, [])

  // The port the tunnel should point at is the one this site's own server binds.
  const pickedServer = webServers.find((s) => (d.server ?? webServers[0]?.id) === s.id)
  const httpPort = pickedServer?.http ?? 80

  const onProjectNameChange = (val: string) => {
    setProjectName(val)
    projectNameTouched.current = true
    const trimmed = val.trim()
    if (!trimmed) setDomainTouched(false)
    const slug = slugify(trimmed)

    // Auto-fill domain from template if domain hasn't been manually detached
    const newHost = !domainTouched ? (slug ? template.replace('{project}', slug) : '') : d.hostname

    // Auto-fill site folder from parentDir if root hasn't been manually touched
    let newRoot = d.root
    if (!rootTouched && serveMode !== 'proxy') {
      const folder = slug || (trimmed ? domainToFolderName(trimmed) : '')
      newRoot = folder && parentDir ? buildSitePath(parentDir, folder) : ''
    }

    // Check if there is an existing project matching this name or id
    const matched = projects.find(
      (p) => p.name.toLowerCase() === trimmed.toLowerCase() || p.id.toLowerCase() === trimmed.toLowerCase()
    )

    // Auto-fill localhost/<prefix> from the same slug, until the user types one.
    // Capped at 40 and restricted to the characters `validate_path_prefix` accepts,
    // so the autofill can never produce a prefix the backend would then refuse.
    const newPrefix = !prefixTouched
      ? (slug && slug.length <= 40 ? slug : null)
      : (d.path_prefix ?? null)

    setD((cur) => ({
      ...cur,
      hostname: newHost,
      root: newRoot,
      path_prefix: newPrefix,
      project_id: matched ? matched.id : null,
    }))

    if (matched && !rootTouched) {
      // Best-effort autofill: the form stays usable if the read fails, so the failure is
      // swallowed on purpose — but it must be swallowed here, not left to reject unhandled.
      void runCommand({ type: 'get_project_detail', id: matched.id })
        .then((detail) => {
          if (detail.type === 'project_detail') {
            let root = matched.path
            const fw = detail.detail.detection.framework
            const sub = detail.detail.detection.doc_root
            if (sub) root = `${matched.path}\\${sub}`
            let kind: Domain['kind'] | null = null
            if (fw === 'laravel' || fw === 'symfony' || fw === 'word_press' || fw === 'generic_php') kind = { type: 'php', version: null }
            else if (fw === 'node' || fw === 'fast_api' || fw === 'django' || fw === 'flask') kind = { type: 'proxy', upstream_port: 3000 }
            setD((cur) => ({
              ...cur,
              root,
              kind: kind ?? cur.kind,
            }))
          }
        })
        .catch(() => undefined)
    }
  }

  const onTemplateChange = (val: string) => {
    setTemplate(val)
    if (projectName.trim() && !domainTouched) {
      const slug = slugify(projectName.trim())
      if (slug) {
        setD((cur) => ({ ...cur, hostname: val.replace('{project}', slug) }))
      }
    }
  }

  const onExistingProjectSelect = (project: Project) => {
    const slug = slugify(project.name)
    const mode = serveModeForProject(project)
    projectNameTouched.current = true
    modeTouched.current = true
    setProjectName(project.name)
    setProjectMode('existing')
    setProjectPickerOpen(false)
    setProjectSearch('')
    setRootTouched(true)
    setDomainTouched(false)
    setPrefixTouched(false)
    setServeMode(mode)
    selectedProjectId.current = project.id
    setD((current) => ({
      ...current,
      project_id: project.id,
      root: project.path,
      hostname: slug ? template.replace('{project}', slug) : '',
      path_prefix: slug && slug.length <= 40 ? slug : null,
      kind: mode === 'php'
        ? { type: 'php', version: current.kind.type === 'php' ? current.kind.version : null }
        : mode === 'node'
          ? { type: 'proxy', upstream_port: 3000, upstream_host: null, upstream_https: false }
          : mode === 'python'
            ? { type: 'proxy', upstream_port: 8000, upstream_host: null, upstream_https: false }
            : { type: 'static' },
    }))

    // Selecting a project should use its detected web root (for example Laravel's
    // `public/`), while a later manual folder edit takes precedence.
    void runCommand({ type: 'get_project_detail', id: project.id })
      .then((detail) => {
        if (detail.type !== 'project_detail' || selectedProjectId.current !== project.id) return
        const sub = detail.detail.detection.doc_root
        if (sub) setD((current) => ({ ...current, root: `${project.path}\\${sub}` }))
      })
      .catch(() => undefined)
  }

  // "Add site" from a project arrives with the project chosen: fill in its folder, type and name.
  // The project list may still be loading, so this also runs once the project shows up in it.
  const seedProject = isNew && !domain.root ? projects.find((x) => x.id === domain.project_id) : undefined
  useEffect(() => {
    if (seedProject) onExistingProjectSelect(seedProject)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [domain, seedProject?.id])

  const set = (patch: Partial<Domain>) => setD({ ...d, ...patch })

  const onDomainChange = (val: string) => {
    setDomainTouched(true)
    if (isNew && !d.project_id && !rootTouched && serveMode !== 'proxy') {
      const folder = domainToFolderName(val)
      const newRoot = folder && parentDir ? buildSitePath(parentDir, folder) : ''
      setD((cur) => ({ ...cur, hostname: val, root: newRoot }))
    } else {
      set({ hostname: val })
    }
  }

  const onRootChange = (val: string) => {
    selectedProjectId.current = null
    setRootTouched(val.trim().length > 0)
    set({ root: val })
  }

  async function browseRoot() {
    const picked = await open({ directory: true, title: 'Document root' })
    if (picked && !Array.isArray(picked)) {
      selectedProjectId.current = null
      setRootTouched(true)
      set({ root: picked })
    }
  }

  const onSelectMode = (m: SiteServeMode) => {
    modeTouched.current = true
    setServeMode(m)
    if (m === 'php') {
      setD((cur) => ({ ...cur, kind: { type: 'php', version: cur.kind.type === 'php' ? cur.kind.version : null } }))
    } else if (m === 'node') {
      const port = d.kind.type === 'proxy' ? d.kind.upstream_port : (inspection?.suggested_port || 3000)
      setD((cur) => ({ ...cur, kind: { type: 'proxy', upstream_port: port, upstream_host: null, upstream_https: false } }))
    } else if (m === 'python') {
      const port = d.kind.type === 'proxy' ? d.kind.upstream_port : (inspection?.suggested_port || 8000)
      setD((cur) => ({ ...cur, kind: { type: 'proxy', upstream_port: port, upstream_host: null, upstream_https: false } }))
    } else if (m === 'proxy') {
      setD((cur) => ({
        ...cur,
        // A new proxy starts with no folder; the default one filled in for the other modes goes.
        root: isNew && !rootTouched && !cur.project_id ? '' : cur.root,
        kind: {
          type: 'proxy',
          upstream_port: cur.kind.type === 'proxy' ? cur.kind.upstream_port : 3000,
          upstream_host: cur.kind.type === 'proxy' ? cur.kind.upstream_host : null,
          upstream_https: cur.kind.type === 'proxy' ? cur.kind.upstream_https : false,
        },
      }))
    } else if (m === 'static') {
      setD((cur) => ({ ...cur, kind: { type: 'static' } }))
    }
  }

  const onNodeRunOptChange = (opt: string) => {
    setNodeRunOptChoice(opt)
    if (!opt || opt === 'custom') return
    if (opt.startsWith('script:')) {
      const scriptName = opt.replace('script:', '')
      if (nodePkgManager === 'npm') {
        setNodeAppLine(scriptName === 'start' ? 'npm start' : `npm run ${scriptName}`)
      } else {
        setNodeAppLine(`${nodePkgManager} ${scriptName}`)
      }
    } else if (opt === 'preset:dev') {
      setNodeAppLine(nodePkgManager === 'npm' ? 'npm run dev' : `${nodePkgManager} dev`)
    } else if (opt === 'preset:start') {
      setNodeAppLine(nodePkgManager === 'npm' ? 'npm start' : `${nodePkgManager} start`)
    } else if (opt === 'preset:server_js') {
      setNodeAppLine('node server.js')
    } else if (opt === 'preset:index_js') {
      setNodeAppLine('node index.js')
    } else if (opt === 'preset:pnpm_dev') {
      setNodePkgManager('pnpm')
      setNodeAppLine('pnpm dev')
    } else if (opt === 'preset:yarn_dev') {
      setNodePkgManager('yarn')
      setNodeAppLine('yarn dev')
    } else if (opt === 'preset:bun_dev') {
      setNodePkgManager('bun')
      setNodeAppLine('bun run dev')
    }
  }

  const onNodePkgManagerChange = (pm: 'npm' | 'pnpm' | 'yarn' | 'bun') => {
    setNodePkgManager(pm)
    setNodeAppLine((cur) => {
      if (cur.startsWith('npm run ')) return cur.replace('npm run ', `${pm} `)
      if (cur.startsWith('pnpm ')) return cur.replace('pnpm ', `${pm} `)
      if (cur.startsWith('yarn ')) return cur.replace('yarn ', `${pm} `)
      if (cur.startsWith('bun run ')) return cur.replace('bun run ', `${pm} `)
      if (cur === 'npm start') return `${pm} start`
      return cur
    })
  }

  const onPythonRunOptChange = (opt: string) => {
    setPythonRunOptChoice(opt)
    if (!opt || opt === 'custom') return
    if (opt === 'preset:main_py') {
      setPythonAppLine('python main.py')
    } else if (opt === 'preset:app_py') {
      setPythonAppLine('python app.py')
    } else if (opt === 'preset:server_py') {
      setPythonAppLine('python server.py')
    } else if (opt === 'preset:fastapi') {
      setPythonAppLine('python -m uvicorn main:app --reload')
    } else if (opt === 'preset:flask') {
      setPythonAppLine('python -m flask run')
    } else if (opt === 'preset:django') {
      setPythonAppLine('python manage.py runserver')
    } else if (opt === 'preset:streamlit') {
      setPythonAppLine('streamlit run app.py')
    }
  }

  async function submit(): Promise<boolean> {
    const out = buildDomainFromForm()
    // A proxy without a start command needs no folder. Drop a default one that was filled in
    // before the user switched to Proxy, unless they typed it or picked a project.
    const folderOptional = out.kind.type === 'proxy' && !out.app
    if (folderOptional && isNew && !rootTouched && !out.project_id) out.root = ''
    if (!out.hostname) {
      setErr('Enter a domain like shop.test or mydomain.com')
      return false
    }
    if (pathPrefixError) {
      setErr(pathPrefixError)
      return false
    }
    if (portConflict) {
      setErr(portConflict)
      return false
    }
    if (!out.root && !folderOptional) {
      setErr('Choose the site folder')
      return false
    }
    if (out.public_domain && !out.tunnel_id) {
      setErr('Choose a saved named Cloudflare tunnel for the public domain')
      return false
    }
    return (await onSave(out)) !== false
  }

  function buildDomainFromForm(): Domain {
    const out: Domain = { ...d, hostname: d.hostname.trim().toLowerCase() }
    if (serveMode === 'php') {
      out.kind = d.kind.type === 'php' ? d.kind : { type: 'php', version: null }
      out.app = null
    } else if (serveMode === 'static') {
      out.kind = { type: 'static' }
      out.app = null
    } else if (serveMode === 'node') {
      const port = d.kind.type === 'proxy' && d.kind.upstream_port ? d.kind.upstream_port : 3000
      out.kind = { type: 'proxy', upstream_port: port, upstream_host: null, upstream_https: false }
      if (nodeAppLine.trim()) {
        const [executable, ...args] = splitArgs(nodeAppLine)
        out.app = {
          executable,
          args,
          cwd: out.app?.cwd || out.root,
          runtime: nodeVersion ? `node:${nodeVersion}` : 'node',
        }
      } else {
        out.app = null
      }
    } else if (serveMode === 'python') {
      const port = d.kind.type === 'proxy' && d.kind.upstream_port ? d.kind.upstream_port : 8000
      out.kind = { type: 'proxy', upstream_port: port, upstream_host: null, upstream_https: false }
      if (pythonAppLine.trim()) {
        const [executable, ...args] = splitArgs(pythonAppLine)
        let finalExe = executable
        let runtimeField = 'python'
        if (pythonInterpreter.startsWith('version:')) {
          runtimeField = `python:${pythonInterpreter.slice(8)}`
        } else if (pythonInterpreter.startsWith('venv:') || pythonInterpreter === 'venv') {
          const venvPath = pythonInterpreter.startsWith('venv:')
            ? pythonInterpreter.slice(5)
            : inspection?.detected_venv
          if (venvPath && (executable.toLowerCase() === 'python' || executable.toLowerCase() === 'python.exe')) {
            finalExe = venvPath
          }
        }
        out.app = {
          executable: finalExe,
          args,
          cwd: out.app?.cwd || out.root,
          runtime: runtimeField,
        }
      } else {
        out.app = null
      }
    } else if (serveMode === 'proxy') {
      const port = d.kind.type === 'proxy' && d.kind.upstream_port ? d.kind.upstream_port : 3000
      const host = d.kind.type === 'proxy' ? d.kind.upstream_host : null
      const https = d.kind.type === 'proxy' ? d.kind.upstream_https : false
      out.kind = { type: 'proxy', upstream_port: port, upstream_host: host, upstream_https: https }
      if (!host && proxyAppLine.trim()) {
        const [executable, ...args] = splitArgs(proxyAppLine)
        out.app = {
          executable,
          args,
          cwd: out.app?.cwd || out.root,
          runtime: out.app?.runtime ?? null,
        }
      } else {
        out.app = null
      }
    }

    if (!out.https) out.redirect_https = false
    return out
  }
  useEffect(() => {
    if (submitRef) submitRef.current = submit
  })

  const kinds: { id: SiteServeMode; title: string; hint: string; icon: ReactNode }[] = [
    { id: 'php', title: 'PHP', hint: 'Laravel, WordPress, Symfony (FastCGI pool)', icon: <TechIcon id="php" className="size-4" /> },
    { id: 'node', title: 'Node.js', hint: 'Next.js, Vite, Express, Nest, Fastify dev server', icon: <TechIcon id="node" className="size-4" /> },
    { id: 'python', title: 'Python', hint: 'Python script (main.py), FastAPI (Uvicorn), Django, Flask', icon: <TechIcon id="python" className="size-4" /> },
    { id: 'proxy', title: 'Reverse proxy', hint: 'Forward traffic to Docker, another local port, or remote IP', icon: <ArrowLeftRight className="size-4" /> },
    { id: 'static', title: 'Static files', hint: 'Directly serve HTML, CSS, JS with zero background process', icon: <FileText className="size-4" /> },
  ]
  const host = d.hostname.trim().toLowerCase()
  const localTld = /\.(test|local|localhost|dev\.test)$/.test(host)
  // Mirrors validate_path_prefix in ols-core: the same value lands as a URL path in a
  // generated config, so it is one segment of safe characters and nothing that could
  // escape the prefix. Checked here so the reason shows next to the field, and again in
  // Rust because this one is only a convenience.
  const rawPrefix = (d.path_prefix ?? '').trim()
  const pathPrefixError =
    rawPrefix === '' || /^[a-z0-9_-]{1,40}$/.test(rawPrefix)
      ? undefined
      : rawPrefix.length > 40
        ? 'Keep it under 40 characters.'
        : rawPrefix !== rawPrefix.toLowerCase()
          ? 'Use lowercase letters, digits, "-" and "_" only.'
          : 'One path segment: no "/", spaces or punctuation.'

  return (
    <div className="flex flex-col gap-5">
      {err && (
        <p role="alert" className="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-[13px] text-destructive">
          <CircleAlert className="mt-0.5 size-4 shrink-0" /> {err}
        </p>
      )}

      {isNew && (
        <FormSection title="Source" hint="Create a new site folder or connect one of your existing projects.">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="flex min-w-0 flex-col gap-1.5">
              <div className="flex min-h-8 items-center justify-between gap-2">
                <label className="text-xs font-medium text-muted-foreground">Project</label>
                <div className="inline-flex h-8 shrink-0 rounded-md border border-border bg-muted/50 p-0.5" role="tablist" aria-label="Project source">
                <button
                  type="button"
                  role="tab"
                  aria-selected={projectMode === 'new'}
                  onClick={() => {
                    if (projectMode === 'new') return
                    setProjectMode('new')
                    setProjectPickerOpen(false)
                    setRootTouched(false)
                    setDomainTouched(false)
                    setPrefixTouched(false)
                    const slug = slugify(projectName.trim())
                    setD((current) => ({
                      ...current,
                      project_id: null,
                      root: slug && parentDir ? buildSitePath(parentDir, slug) : '',
                      hostname: slug ? template.replace('{project}', slug) : '',
                      path_prefix: slug && slug.length <= 40 ? slug : null,
                    }))
                  }}
                  className={cn('h-full rounded px-2 text-xs font-medium transition-colors', projectMode === 'new' ? 'bg-background text-foreground shadow-sm' : 'text-muted-foreground hover:text-foreground')}
                >
                  New project
                </button>
                <Tooltip content="No projects without a connected site are available." disabled={availableExistingProjects.length > 0}>
                  <span className="flex min-w-0">
                    <button
                      type="button"
                      role="tab"
                      aria-selected={projectMode === 'existing'}
                      aria-disabled={availableExistingProjects.length === 0}
                      disabled={availableExistingProjects.length === 0}
                      onClick={() => {
                        setProjectMode('existing')
                        setProjectPickerOpen(false)
                      }}
                      className={cn('h-full rounded px-2 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45', projectMode === 'existing' ? 'bg-background text-foreground shadow-sm' : 'text-muted-foreground hover:text-foreground')}
                    >
                      Existing project
                    </button>
                  </span>
                </Tooltip>
                </div>
              </div>
              {projectMode === 'new' ? (
                <Input
                  value={projectName}
                  onChange={(e) => onProjectNameChange(e.target.value)}
                  placeholder="e.g. my-app, blog, shop"
                  aria-label="New project name"
                />
              ) : (
                <div>
                  <button
                    ref={projectTriggerRef}
                    type="button"
                    aria-haspopup="listbox"
                    aria-expanded={projectPickerOpen}
                    onFocus={() => {
                      if (skipProjectTriggerFocusOpen.current) {
                        skipProjectTriggerFocusOpen.current = false
                        return
                      }
                      setProjectPickerOpen(true)
                    }}
                    onClick={() => setProjectPickerOpen(true)}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter' || event.key === 'ArrowDown') {
                        event.preventDefault()
                        setProjectPickerOpen(true)
                      } else if (event.key === 'Escape') {
                        setProjectPickerOpen(false)
                      }
                    }}
                    className="flex h-9 w-full items-center gap-2 rounded-lg border border-border/80 bg-input/60 px-3 text-left text-sm hover:border-muted-foreground/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30"
                  >
                    <span className="min-w-0 flex-1 truncate">{projects.find((project) => project.id === d.project_id)?.name ?? 'Choose a project...'}</span>
                    {d.project_id && projects.find((project) => project.id === d.project_id) && (
                      <span className="shrink-0 rounded-full border border-border px-2 py-0.5 text-[10px] text-muted-foreground">
                        {projectTypeLabel(projects.find((project) => project.id === d.project_id)!)}
                      </span>
                    )}
                    <span aria-hidden="true" className="text-muted-foreground">⌄</span>
                  </button>
                </div>
              )}
            </div>
            <Field label="Name template">
              <Select value={template} onChange={(e) => onTemplateChange(e.target.value)}>
                <option>{`{project}.${defaultTld}`}</option>
                <option>{`api.{project}.${defaultTld}`}</option>
                <option>{`admin.{project}.${defaultTld}`}</option>
              </Select>
            </Field>
          </div>
          {projectPickerOpen && projectPopoverPosition && createPortal(
            <div
              ref={projectPopoverRef}
              style={{ position: 'fixed', top: projectPopoverPosition.top, left: projectPopoverPosition.left, width: projectPopoverPosition.width }}
              className="z-[120] overflow-hidden rounded-lg border border-border bg-popover shadow-xl"
            >
              <div className="border-b border-border/70 p-1.5">
                <Input
                  autoFocus
                  value={projectSearch}
                  onChange={(event) => setProjectSearch(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Escape') {
                      event.stopPropagation()
                      setProjectPickerOpen(false)
                      skipProjectTriggerFocusOpen.current = true
                      projectTriggerRef.current?.focus()
                    }
                  }}
                  placeholder="Search name or folder…"
                  aria-label="Search existing projects"
                  className="h-8 min-h-8 rounded-md border-border/60 px-2.5 text-xs focus-visible:border-ring/60 focus-visible:ring-1 focus-visible:ring-ring/20"
                />
              </div>
              <div role="listbox" aria-label="Projects without a connected site" className="max-h-40 overflow-y-auto p-0.5">
                {filteredExistingProjects.length === 0 ? (
                  <p className="px-2.5 py-2 text-xs text-muted-foreground">No matching projects.</p>
                ) : filteredExistingProjects.map((project) => {
                  const missing = project.health?.status === 'missing' || project.health?.status === 'offline'
                  return (
                    <button
                      key={project.id}
                      type="button"
                      role="option"
                      aria-selected={d.project_id === project.id}
                      disabled={missing}
                      title={missing ? `Folder unavailable: ${project.path}` : project.path}
                      onClick={() => onExistingProjectSelect(project)}
                      className={cn('flex h-8 w-full items-center gap-2 rounded px-2 text-left hover:bg-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring/40 disabled:cursor-not-allowed disabled:opacity-40', d.project_id === project.id && 'bg-accent/70')}
                    >
                      <span className="flex min-w-0 flex-1 items-center gap-1.5">
                        <span className="truncate text-xs font-medium">{project.name}</span>
                        <span className="shrink-0 rounded-full border border-border px-1.5 py-px text-[9px] leading-3 text-muted-foreground">{projectTypeLabel(project)}</span>
                        {missing && <span className="shrink-0 text-[9px] text-muted-foreground">Missing</span>}
                      </span>
                      <span className="max-w-[48%] shrink-0 truncate text-right font-mono text-[10px] text-muted-foreground" title={project.path}>{middleTruncate(project.path, 42)}</span>
                    </button>
                  )
                })}
              </div>
            </div>,
            document.body,
          )}
          {projectMode === 'new' && onQuickApp && (
            <div className="max-w-sm">
              <button
                ref={quickAppTriggerRef}
                type="button"
                role="combobox"
                aria-haspopup="listbox"
                aria-expanded={showApps}
                aria-label="Create from a Quick App"
                onClick={() => {
                  setQuickAppSearch('')
                  setActiveQuickAppIndex(0)
                  setShowApps(true)
                }}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' || event.key === 'ArrowDown') {
                    event.preventDefault()
                    setQuickAppSearch('')
                    setActiveQuickAppIndex(0)
                    setShowApps(true)
                  } else if (event.key === 'Escape') {
                    setShowApps(false)
                  }
                }}
                className="flex h-9 w-full items-center gap-2 rounded-lg border border-border/80 bg-input/60 px-3 text-left text-sm hover:border-muted-foreground/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30"
              >
                {selectedQuickAppId ? (() => {
                  const selected = quickApps.find((app) => app.id === selectedQuickAppId)
                  return selected ? <><TechTile id={selected.category} className="size-7 rounded-md [&_svg]:size-3.5" /><span className="truncate">{selected.name}</span></> : <><Rocket className="size-4" /><span>Create from a Quick App</span></>
                })() : <><Rocket className="size-4" /><span>Create from a Quick App</span></>}
                <span aria-hidden="true" className="ml-auto text-muted-foreground">⌄</span>
              </button>
            </div>
          )}
          {showApps && quickAppPopoverPosition && createPortal(
            <div
              ref={quickAppPopoverRef}
              style={{ position: 'fixed', top: quickAppPopoverPosition.top, left: quickAppPopoverPosition.left, width: quickAppPopoverPosition.width }}
              className="z-[120] overflow-hidden rounded-lg border border-border bg-popover shadow-xl"
            >
              <div className="border-b border-border/70 p-1.5">
                <Input
                  autoFocus
                  value={quickAppSearch}
                  onChange={(event) => {
                    setQuickAppSearch(event.target.value)
                    setActiveQuickAppIndex(0)
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'ArrowDown') {
                      event.preventDefault()
                      setActiveQuickAppIndex((index) => Math.min(index + 1, Math.max(filteredQuickApps.length - 1, 0)))
                    } else if (event.key === 'ArrowUp') {
                      event.preventDefault()
                      setActiveQuickAppIndex((index) => Math.max(index - 1, 0))
                    } else if (event.key === 'Enter') {
                      event.preventDefault()
                      const app = filteredQuickApps[activeQuickAppIndex]
                      if (app) {
                        setSelectedQuickAppId(app.id)
                        setShowApps(false)
                        onQuickApp?.(app.id)
                      }
                    } else if (event.key === 'Escape') {
                      event.stopPropagation()
                      setShowApps(false)
                      quickAppTriggerRef.current?.focus()
                    }
                  }}
                  placeholder="Search Quick Apps…"
                  aria-label="Search Quick Apps by name, framework, or runtime"
                  aria-controls="add-site-quick-app-options"
                  aria-activedescendant={filteredQuickApps[activeQuickAppIndex] ? `add-site-quick-app-${filteredQuickApps[activeQuickAppIndex].id}` : undefined}
                  className="h-8 min-h-8 rounded-md border-border/60 px-2.5 text-xs focus-visible:border-ring/60 focus-visible:ring-1 focus-visible:ring-ring/20"
                />
              </div>
              <div id="add-site-quick-app-options" role="listbox" aria-label="Quick Apps" className="max-h-60 overflow-y-auto p-0.5">
                {filteredQuickApps.length === 0 ? (
                  <p className="px-2.5 py-2 text-xs text-muted-foreground">No quick apps match</p>
                ) : filteredQuickApps.map((app, index) => (
                  <button
                    key={app.id}
                    id={`add-site-quick-app-${app.id}`}
                    type="button"
                    role="option"
                    aria-selected={activeQuickAppIndex === index}
                    title={app.description}
                    onMouseEnter={() => setActiveQuickAppIndex(index)}
                    onClick={() => {
                      setSelectedQuickAppId(app.id)
                      setShowApps(false)
                      onQuickApp?.(app.id)
                    }}
                    className={cn('flex h-12 w-full items-center gap-2.5 rounded px-2.5 py-1.5 text-left hover:bg-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring/40', activeQuickAppIndex === index && 'bg-accent/70')}
                  >
                    <TechTile id={app.category} className="size-8 rounded-md [&_svg]:size-4" />
                    <span className="flex min-w-0 flex-1 flex-col justify-center gap-0.5">
                      <span className="truncate text-xs font-medium">{app.name}</span>
                      <span className="truncate text-left text-[11px] text-muted-foreground" title={app.description}>{app.description}</span>
                    </span>
                  </button>
                ))}
              </div>
            </div>,
            document.body,
          )}
        </FormSection>
      )}

      <FormSection title="Address">
        <Field
          label="Domain"
          hint={
            host
              ? localTld
                ? `Local development domain (${d.https ? 'https' : 'http'}://${host})`
                : "Real public domain! You can secure it with Let's Encrypt or custom SSL and broadcast it online."
              : 'Enter a local domain (shop.test, myapp.local) or a real public domain (example.com, api.site.org)'
          }
        >
          <Input value={d.hostname} onChange={(e) => onDomainChange(e.target.value)} placeholder="shop.test, myapp.local, api.company.dev, mysite.com…" />
        </Field>
        <Field
          label={proxyFolderOptional ? 'Project folder (optional)' : 'Site folder'}
          hint={
            isNew && projectMode === 'existing' && d.project_id
              ? 'Using the selected project folder. Browse to choose a different location.'
              : proxyFolderOptional
              ? 'A proxy serves no files from a folder. Set one only to open it in your editor or run a start command there. Leave empty if there is none.'
              : d.root
              ? isNew && d.kind.type !== 'proxy'
                ? `Will serve files from ${d.root}. The folder and welcome page will be created automatically if they don't exist.`
                : `Will serve files from ${d.root}. Edit folder name or Browse different location.`
              : parentDir
                ? `Defaults to ${parentDir}\\<domain>. Edit folder name or Browse different location.`
                : 'Folder containing index.html, index.php or public assets.'
          }
        >
          <div className="flex gap-2">
            <Input
              value={d.root}
              onChange={(e) => onRootChange(e.target.value)}
              readOnly={isNew && projectMode === 'existing' && !!d.project_id}
              placeholder={(() => {
                // The placeholder is the path this dialog would actually write: the
                // default sites directory (or the parent the caller chose) plus a sample
                // folder. It used to fall back to a hardcoded `C:\Sites\shop\public`,
                // which named a location the app never uses.
                const base = parentDir || defaultSitesDir
                return base ? buildSitePath(base, 'shop') : ''
              })()}
              className="min-w-0 flex-1"
            />
            <Button variant="secondary" onClick={browseRoot} className="shrink-0">
              <FolderSearch /> Browse
            </Button>
          </div>
        </Field>
        <Field
          label="Also serve at localhost/…"
          hint={
            d.path_prefix
              ? `In addition to ${d.hostname || 'its domain'}, this site answers at http://localhost:${httpPort}/${d.path_prefix}/ — the same app, same PHP, same proxy target.`
              : 'Optional. One path segment, like "shop" for http://localhost/shop/. Fills from the project name until you type one. Leave empty for domain-only.'
          }
          error={pathPrefixError}
        >
          <div className="flex items-center gap-2">
            <span className="shrink-0 font-mono text-xs text-muted-foreground">localhost/{httpPort}/</span>
            <Input
              value={d.path_prefix ?? ''}
              onChange={(e) => {
                setPrefixTouched(true)
                set({ path_prefix: e.target.value })
              }}
              placeholder="shop"
              className="min-w-0 flex-1 font-mono"
            />
          </div>
        </Field>
        <Field
          label="Web server"
          hint={
            pickedServer
              ? pickedServer.default
                ? `Served by the default server, ${pickedServer.name}, on HTTP ${pickedServer.http} / HTTPS ${pickedServer.https}.`
                : `Pinned to ${pickedServer.name} on HTTP ${pickedServer.http} / HTTPS ${pickedServer.https}. This site is only rendered on that one server.`
              : 'The site is served by the default web server.'
          }
        >
          <div className="grid gap-2 sm:grid-cols-4" role="radiogroup" aria-label="Web server for this site">
            {webServers.map((s) => {
              // The default server's tile means "no override"; the rest pin this site.
              const isDefaultChoice = s.default
              const active = isDefaultChoice ? d.server === null || d.server === undefined : d.server === s.id
              return (
                <button
                  key={s.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => set({ server: isDefaultChoice ? null : s.id })}
                  className={`relative flex items-center gap-2 rounded-xl border p-2.5 text-left transition-all ${
                    active ? 'border-primary bg-primary/5 ring-1 ring-primary' : 'border-border hover:border-foreground/20 hover:bg-accent/50'
                  }`}
                >
                  <TechTile id={s.id} className="size-7 rounded-md [&_svg]:size-4" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[13px] font-medium">{isDefaultChoice ? 'Default' : s.name}</span>
                    <span className="block truncate text-xs text-muted-foreground">
                      {isDefaultChoice ? s.name : `${s.http} / ${s.https}`}
                    </span>
                  </span>
                  {active && (
                    <span className="flex size-4 shrink-0 items-center justify-center rounded-full bg-primary text-primary-foreground">
                      <Check className="size-2.5" />
                    </span>
                  )}
                </button>
              )
            })}
          </div>
        </Field>
        {!isNew && (
          <Field label="Created by" hint="OS user account that created this site.">
            <Input value={d.created_by || 'Unknown'} readOnly disabled className="max-w-xs" />
          </Field>
        )}
      </FormSection>



      <FormSection title="Serves">
        <div className="flex flex-col gap-2.5">
          <div className="flex p-1 bg-muted/60 rounded-xl border border-border/80 gap-1 select-none" role="tablist" aria-label="What the site serves">
            {kinds.map((k) => {
              const active = serveMode === k.id
              return (
                <button
                  key={k.id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => onSelectMode(k.id)}
                  className={cn(
                    'flex-1 flex items-center justify-center gap-2 py-2 px-3 rounded-lg text-xs font-medium transition-all cursor-pointer',
                    active
                      ? 'bg-background text-foreground shadow-sm border border-border/70 ring-1 ring-primary/20 font-semibold'
                      : 'text-muted-foreground hover:text-foreground hover:bg-background/40',
                  )}
                >
                  <span className="shrink-0 flex items-center justify-center [&_svg]:size-4">{k.icon}</span>
                  <span>{k.title}</span>
                </button>
              )
            })}
          </div>

          <div className="flex items-center justify-between px-3.5 py-2 rounded-lg bg-accent/25 border border-border/60 text-xs">
            <div className="flex items-center gap-2 text-muted-foreground">
              <span className="font-semibold text-foreground">{kinds.find((k) => k.id === serveMode)?.title}:</span>
              <span>{kinds.find((k) => k.id === serveMode)?.hint}</span>
            </div>
            {inspection?.framework && inspection.framework !== 'unknown' && (
              <span className="inline-flex items-center gap-1 rounded bg-emerald-500/10 px-2 py-0.5 text-[11px] font-medium text-emerald-400 border border-emerald-500/20">
                Detected: {inspection.framework.replace(/_/g, ' ')}
              </span>
            )}
          </div>
        </div>

        {inspecting && (
          <div className="flex items-center gap-2 rounded-md border border-border/60 bg-muted/30 px-3 py-1.5 text-xs text-muted-foreground">
            <Loader2 className="size-3.5 animate-spin text-primary" />
            <span>Inspecting project files and startup scripts…</span>
          </div>
        )}

        {serveMode === 'php' && (
          <Field label="PHP version" hint="“Project default” follows the project's own resolved version">
            <Select value={d.kind.type === 'php' ? (d.kind.version ?? '') : ''} onChange={(e) => set({ kind: { type: 'php', version: e.target.value || null } })}>
              <option value="">Project default / newest</option>
              {phpOptions(installedPhp, d.kind.type === 'php' ? d.kind.version : null).map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </Select>
            {!isNew && domain.kind.type === 'php' && d.kind.type === 'php' && d.kind.version && d.kind.version !== domain.kind.version && (domain.kind.version === null || phpNewer(d.kind.version, domain.kind.version)) && (
              <p className="mt-1.5 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                Check this site with PHP {d.kind.version} first?
                <Button type="button" size="sm" variant="secondary" className="h-6 cursor-pointer px-2 text-xs" onClick={() => setUpgradeTarget(d.kind.type === 'php' ? d.kind.version : null)}>
                  Check
                </Button>
              </p>
            )}
            {upgradeTarget && (
              <PhpUpgradeDialog
                hostname={domain.hostname}
                from={domain.kind.type === 'php' ? domain.kind.version : null}
                target={upgradeTarget}
                onClose={() => setUpgradeTarget(null)}
                onSwitched={() => {
                  setUpgradeTarget(null)
                  set({ kind: { type: 'php', version: upgradeTarget } })
                }}
              />
            )}
          </Field>
        )}

        {serveMode === 'node' && (
          <div className="flex flex-col gap-3 rounded-lg border border-border/80 bg-accent/10 p-3.5">
            <div className="grid gap-3 sm:grid-cols-2">
              <Field
                label="Run opt (Startup Mode)"
                hint={
                  inspection?.package_scripts?.length
                    ? `Found ${inspection.package_scripts.length} script(s) in package.json.`
                    : 'Choose a startup mode or pick [Custom Command].'
                }
              >
                <Select value={nodeRunOptChoice} onChange={(e) => onNodeRunOptChange(e.target.value)}>
                  <option value="">-- Choose startup script / preset --</option>
                  {inspection?.package_scripts && inspection.package_scripts.length > 0 && (
                    <optgroup label="Scripts in package.json">
                      {inspection.package_scripts.map((s) => (
                        <option key={s.name} value={`script:${s.name}`}>
                          {s.name} {s.description ? `[${s.description}]` : ''}
                        </option>
                      ))}
                    </optgroup>
                  )}
                  <optgroup label="Common Presets">
                    <option value="preset:dev">npm run dev (Next.js / Vite / Nuxt)</option>
                    <option value="preset:start">npm start (Production)</option>
                    <option value="preset:server_js">node server.js</option>
                    <option value="preset:index_js">node index.js</option>
                    <option value="preset:pnpm_dev">pnpm dev</option>
                    <option value="preset:yarn_dev">yarn dev</option>
                    <option value="preset:bun_dev">bun run dev</option>
                  </optgroup>
                  <option value="custom">[Custom Command]</option>
                </Select>
              </Field>

              <Field label="Package Manager" hint="Please select the package manager for this project">
                <Select value={nodePkgManager} onChange={(e) => onNodePkgManagerChange(e.target.value as any)}>
                  <option value="npm">npm</option>
                  <option value="pnpm">pnpm</option>
                  <option value="yarn">yarn</option>
                  <option value="bun">bun</option>
                </Select>
              </Field>
            </div>

            <Field label="Start command" hint="OLS supervises this process and passes PORT. Example: npm run dev">
              <div className="flex items-center gap-2">
                <Terminal className="size-4 shrink-0 text-muted-foreground" />
                <Input
                  value={nodeAppLine}
                  onChange={(e) => {
                    setNodeAppLine(e.target.value)
                    setNodeRunOptChoice('custom')
                  }}
                  placeholder="npm run dev"
                  className="font-mono text-xs"
                />
              </div>
            </Field>

            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="Port of the project" hint="OLS web server reverse-proxies domain traffic to this port">
                <div className="flex gap-2">
                  <Input
                    type="number"
                    value={d.kind.type === 'proxy' ? d.kind.upstream_port : 3000}
                    onChange={(e) =>
                      set({
                        kind: {
                          type: 'proxy',
                          upstream_port: Number(e.target.value) || 3000,
                          upstream_host: null,
                          upstream_https: false,
                        },
                      })
                    }
                    className="font-mono"
                  />
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    disabled={portChecking}
                    onClick={() => findNextFreePort(d.kind.type === 'proxy' ? d.kind.upstream_port : 3000)}
                    className="shrink-0 gap-1 text-xs"
                  >
                    <RefreshCw className={cn('size-3', portChecking && 'animate-spin')} />
                    Find free
                  </Button>
                </div>
                {portConflict && (
                  <p className="mt-1.5 flex items-center gap-1.5 text-xs font-medium text-destructive">
                    <CircleAlert className="size-3.5 shrink-0" />
                    {portConflict}
                  </p>
                )}
              </Field>

              <Field
                label="Node Version"
                hint={
                  nodeVersion
                    ? `Using OLS managed Node.js v${nodeVersion}.`
                    : systemNode?.version
                      ? `Using system Node.js (${systemNode.version}) from PATH (${systemNode.path}).`
                      : 'Choose the Node runtime version'
                }
              >
                <Select
                  value={nodeVersion}
                  onChange={(e) => setNodeVersion(e.target.value)}
                >
                  <option value="">
                    System Node.js ({systemNode?.version ? `PATH - Node.js ${systemNode.version.replace(/^v/i, '')}` : 'PATH'})
                  </option>
                  {installedNodeVersions.map((v) => (
                    <option key={v} value={v}>
                      Node.js v{v} (OLS installed)
                    </option>
                  ))}
                </Select>
              </Field>
            </div>

            <Toggle
              checked={d.enabled}
              onChange={(v) => set({ enabled: v })}
              label="Follow the system to start the service"
              hint="Supervise and automatically start this Node.js server with OpenLocalServer."
            />
          </div>
        )}

        {serveMode === 'python' && (
          <div className="flex flex-col gap-3 rounded-lg border border-border/80 bg-accent/10 p-3.5">
            {inspection?.requirements_files && inspection.requirements_files.length > 0 && (
              <div className="flex items-center gap-1.5 rounded-md border border-border/60 bg-background/60 px-2.5 py-1.5 text-xs text-muted-foreground">
                <FileText className="size-3.5 shrink-0 text-primary" />
                <span>Detected dependency manifest:</span>
                <span className="font-mono font-medium text-foreground">{inspection.requirements_files.join(', ')}</span>
              </div>
            )}

            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="Run opt (Startup Mode)" hint="Select standard Python script or framework">
                <Select value={pythonRunOptChoice} onChange={(e) => onPythonRunOptChange(e.target.value)}>
                  <option value="">-- Choose startup command --</option>
                  <optgroup label="Standard Python Scripts">
                    <option value="preset:main_py">python main.py</option>
                    <option value="preset:app_py">python app.py</option>
                    <option value="preset:server_py">python server.py</option>
                  </optgroup>
                  <optgroup label="Frameworks (FastAPI, Flask, Django)">
                    <option value="preset:fastapi">FastAPI: python -m uvicorn main:app --reload</option>
                    <option value="preset:django">Django: python manage.py runserver</option>
                    <option value="preset:flask">Flask: python -m flask run</option>
                    <option value="preset:streamlit">Streamlit: streamlit run app.py</option>
                  </optgroup>
                  <option value="custom">[Custom Command]</option>
                </Select>
              </Field>

              <Field label="Package Manager" hint="Virtual environment / dependency tool">
                <Select value={pythonPkgManager} onChange={(e) => setPythonPkgManager(e.target.value as any)}>
                  <option value="pip">pip (requirements.txt)</option>
                  <option value="uv">uv</option>
                  <option value="poetry">poetry</option>
                  <option value="pipenv">pipenv</option>
                </Select>
              </Field>
            </div>

            <Field label="Start command" hint="OLS supervises this process and passes PORT. Example: python main.py">
              <div className="flex items-center gap-2">
                <Terminal className="size-4 shrink-0 text-muted-foreground" />
                <Input
                  value={pythonAppLine}
                  onChange={(e) => {
                    setPythonAppLine(e.target.value)
                    setPythonRunOptChoice('custom')
                  }}
                  placeholder="python main.py"
                  className="font-mono text-xs"
                />
              </div>
            </Field>

            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="Port of the project" hint="OLS web server reverse-proxies domain traffic to this port">
                <div className="flex gap-2">
                  <Input
                    type="number"
                    value={d.kind.type === 'proxy' ? d.kind.upstream_port : 8000}
                    onChange={(e) =>
                      set({
                        kind: {
                          type: 'proxy',
                          upstream_port: Number(e.target.value) || 8000,
                          upstream_host: null,
                          upstream_https: false,
                        },
                      })
                    }
                    className="font-mono"
                  />
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    disabled={portChecking}
                    onClick={() => findNextFreePort(d.kind.type === 'proxy' ? d.kind.upstream_port : 8000)}
                    className="shrink-0 gap-1 text-xs"
                  >
                    <RefreshCw className={cn('size-3', portChecking && 'animate-spin')} />
                    Find free
                  </Button>
                </div>
                {portConflict && (
                  <p className="mt-1.5 flex items-center gap-1.5 text-xs font-medium text-destructive">
                    <CircleAlert className="size-3.5 shrink-0" />
                    {portConflict}
                  </p>
                )}
              </Field>

              <Field
                label="Python Interpreter / Environment"
                hint={
                  pythonInterpreter.startsWith('venv:') || pythonInterpreter === 'venv'
                    ? 'Using selected virtualenv. Its Scripts directory will be set first on PATH and VIRTUAL_ENV is set.'
                    : pythonInterpreter.startsWith('version:')
                      ? `Using OLS managed Python v${pythonInterpreter.slice(8)}.`
                      : systemPython?.version
                        ? `Using system Python (${systemPython.version.replace(/^Python\s*/i, '')}) from PATH (${systemPython.path}).`
                        : 'Using system Python from PATH.'
                }
              >
                <Select value={pythonInterpreter} onChange={(e) => setPythonInterpreter(e.target.value)}>
                  {inspection?.available_venvs && inspection.available_venvs.length > 0 && (
                    <optgroup label="Detected Virtual Environments">
                      {inspection.available_venvs.map((v) => (
                        <option key={v.path} value={`venv:${v.python_exe}`}>
                          {v.name} ({v.version ? `Python ${v.version}` : 'venv'}) - {v.path}
                        </option>
                      ))}
                    </optgroup>
                  )}
                  <optgroup label="System / Global Python">
                    <option value="system">
                      System Python ({systemPython?.version ? `PATH - Python ${systemPython.version.replace(/^Python\s*/i, '')}` : 'PATH'})
                    </option>
                  </optgroup>
                  {installedPythonVersions.length > 0 && (
                    <optgroup label="OLS Managed Runtimes">
                      {installedPythonVersions.map((v) => (
                        <option key={v} value={`version:${v}`}>
                          Python v{v} (OLS installed)
                        </option>
                      ))}
                    </optgroup>
                  )}
                </Select>
              </Field>
            </div>

            <Toggle
              checked={d.enabled}
              onChange={(v) => set({ enabled: v })}
              label="Follow the system to start the service"
              hint="Supervise and automatically start this Python server with OpenLocalServer."
            />
          </div>
        )}

        {serveMode === 'proxy' && (
          <>
            <div className="grid gap-3 sm:grid-cols-[minmax(0,1fr)_auto]">
              <Field label="Forward to" hint="Blank = this computer. Or a Docker host, another PC's IP, a hostname.">
                <Input
                  value={d.kind.type === 'proxy' ? (d.kind.upstream_host ?? '') : ''}
                  onChange={(e) =>
                    set({
                      kind: {
                        type: 'proxy',
                        upstream_port: d.kind.type === 'proxy' ? d.kind.upstream_port : 3000,
                        upstream_host: e.target.value.trim() || null,
                        upstream_https: d.kind.type === 'proxy' ? d.kind.upstream_https : false,
                      },
                    })
                  }
                  placeholder="127.0.0.1"
                />
              </Field>
              <Field label="Port">
                <div className="flex gap-2">
                  <Input
                    type="number"
                    value={d.kind.type === 'proxy' ? d.kind.upstream_port : 3000}
                    onChange={(e) =>
                      set({
                        kind: {
                          type: 'proxy',
                          upstream_port: Number(e.target.value) || 3000,
                          upstream_host: d.kind.type === 'proxy' ? d.kind.upstream_host : null,
                          upstream_https: d.kind.type === 'proxy' ? d.kind.upstream_https : false,
                        },
                      })
                    }
                    className="font-mono w-28"
                  />
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    disabled={portChecking}
                    onClick={() => findNextFreePort(d.kind.type === 'proxy' ? d.kind.upstream_port : 3000)}
                    className="shrink-0 gap-1 text-xs"
                  >
                    <RefreshCw className={cn('size-3', portChecking && 'animate-spin')} />
                    Find free
                  </Button>
                </div>
                {portConflict && (
                  <p className="mt-1.5 flex items-center gap-1.5 text-xs font-medium text-destructive">
                    <CircleAlert className="size-3.5 shrink-0" />
                    {portConflict}
                  </p>
                )}
              </Field>
            </div>
            <Toggle
              checked={d.kind.type === 'proxy' ? !!d.kind.upstream_https : false}
              onChange={(v) =>
                set({
                  kind: {
                    type: 'proxy',
                    upstream_port: d.kind.type === 'proxy' ? d.kind.upstream_port : 3000,
                    upstream_host: d.kind.type === 'proxy' ? d.kind.upstream_host : null,
                    upstream_https: v,
                  },
                })
              }
              label="The target only speaks HTTPS"
              hint="Self-signed certificates on the target are accepted."
            />
            {!(d.kind.type === 'proxy' && d.kind.upstream_host) && (
              <Field label="Start command (optional)" hint="OLS supervises it and passes PORT. Example: npm run dev">
                <Input value={proxyAppLine} onChange={(e) => setProxyAppLine(e.target.value)} placeholder="npm run dev" />
              </Field>
            )}
          </>
        )}

        {serveMode === 'static' && (
          <p className="rounded-md border border-border/60 bg-muted/20 p-3 text-xs text-muted-foreground">
            Serves static HTML, CSS, JavaScript, and asset files directly from the site folder with zero background process overhead.
          </p>
        )}
      </FormSection>

      <FormSection title="HTTPS & TLS" hint="Configure local HTTPS encryption for this site.">
        <div className="grid gap-2.5 sm:grid-cols-3">
          <div className="rounded-lg border border-border p-3">
            <Toggle checked={d.https} onChange={(v) => set({ https: v, redirect_https: v ? d.redirect_https : false })} label="HTTPS" hint="Encrypt connections with SSL/TLS." />
          </div>
          <div className="rounded-lg border border-border p-3">
            <Toggle checked={d.redirect_https} disabled={!d.https} onChange={(v) => set({ redirect_https: v })} label="Redirect to HTTPS" hint="Turn off for projects that need plain HTTP." />
          </div>
          <div className="rounded-lg border border-border p-3">
            <Toggle checked={d.wildcard} onChange={(v) => set({ wildcard: v })} label="Wildcard" hint={`Answers *.${host || 'domain'}; needs a one-time Windows DNS rule.`} />
          </div>
        </div>

        <div className="rounded-lg border border-border p-3">
          <Toggle
            checked={!!d.live_reload}
            disabled={serveMode === 'node' || serveMode === 'python' || serveMode === 'proxy'}
            onChange={(v) => set({ live_reload: v })}
            label="Live reload"
            hint={
              serveMode === 'php' || serveMode === 'static'
                ? 'Watches project files and reloads open browser tabs (hot-swaps CSS without full reload).'
                : 'Use your framework dev server (Vite/Next/Uvicorn) HMR for proxy apps.'
            }
          />
        </div>

        <div
          className={cn(
            'mt-3 flex items-center justify-between rounded-lg border border-border/70 bg-accent/20 px-3.5 py-2.5 text-xs transition-colors',
            onOpenDomainsTab && 'hover:border-primary/50 hover:bg-accent/30 cursor-pointer'
          )}
          onClick={onOpenDomainsTab}
        >
          <div className="flex items-center gap-2 text-muted-foreground">
            <Globe className="size-4 text-sky-400 shrink-0" />
            <span>Need extra domain aliases, Dynamic DNS (Cloudflare, GoDaddy, Namecheap), Let's Encrypt, or Custom SSL files?</span>
          </div>
          {onOpenDomainsTab ? (
            <Button
              type="button"
              variant="secondary"
              size="sm"
              onClick={(e) => {
                e.stopPropagation()
                onOpenDomainsTab()
              }}
              className="h-7 shrink-0 gap-1.5 px-2.5 text-xs font-medium cursor-pointer"
            >
              <span>See Domains & DNS tab</span>
              <ArrowRight className="size-3 text-muted-foreground" />
            </Button>
          ) : (
            <span className="font-medium text-foreground shrink-0 ml-3">See Domains & DNS tab</span>
          )}
        </div>
      </FormSection>

      {!isNew && (
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <FileCode2 className="size-3.5" /> Config ownership: <b>{d.ownership}</b>. Change it on the Web server config tab.
        </p>
      )}
    </div>
  )
}

/**
 * One "PHP 8.3" choice per minor version (the server picks the newest 8.3.x), plus each
 * exact version when several share a minor, so a specific build can be pinned.
 */
/** Is PHP version `a` newer than `b`? Compares dotted numbers. */
function phpNewer(a: string, b: string): boolean {
  const pa = a.split('.').map((p) => parseInt(p, 10) || 0)
  const pb = b.split('.').map((p) => parseInt(p, 10) || 0)
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) > (pb[i] ?? 0)
  return false
}

function phpOptions(installed: string[], current: string | null): { value: string; label: string }[] {
  const key = (v: string) => v.split('.').map((p) => parseInt(p, 10) || 0)
  const desc = (a: string, b: string) => {
    const [ka, kb] = [key(a), key(b)]
    for (let i = 0; i < Math.max(ka.length, kb.length); i++) if ((kb[i] ?? 0) !== (ka[i] ?? 0)) return (kb[i] ?? 0) - (ka[i] ?? 0)
    return 0
  }
  const byMinor = new Map<string, string[]>()
  for (const v of [...installed].sort(desc)) {
    const minor = v.split('.').slice(0, 2).join('.')
    byMinor.set(minor, [...(byMinor.get(minor) ?? []), v])
  }
  const options: { value: string; label: string }[] = []
  for (const [minor, versions] of byMinor) {
    options.push({ value: minor, label: versions.length > 1 ? `PHP ${minor} (newest: ${versions[0]})` : `PHP ${minor} (${versions[0]})` })
    if (versions.length > 1) for (const v of versions) options.push({ value: v, label: `  PHP ${v} exactly` })
  }
  // A saved version that's no longer installed still shows, instead of silently blanking.
  if (current && !options.some((o) => o.value === current)) options.push({ value: current, label: `PHP ${current} (not installed)` })
  return options
}
