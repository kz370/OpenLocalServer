import { Suspense, lazy, useCallback, useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'

import { runCommand } from '@/core'

import { CommandPalette } from '@/components/CommandPalette'
import { ConfirmHost } from '@/components/ConfirmHost'
import { ErrorBoundary } from '@/components/ErrorBoundary'
import { NotificationHost } from '@/components/NotificationHost'
import { OverlayHosts } from '@/components/OverlayHosts'
import { TooltipProvider } from '@/components/ui/tooltip'
import { DoctorDialog } from '@/components/DoctorDialog'
import { GlobalAuroraBackground } from '@/components/layout/GlobalAuroraBackground'
import { type Page, Sidebar } from '@/components/layout/Sidebar'
import { Titlebar } from '@/components/layout/Titlebar'
import { ExitingOverlay } from '@/components/layout/ExitingOverlay'
import { useWindowState } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { onUiNavigate, openStartAllInfo } from '@/lib/nav'
import { initDiagnosticsNotificationMonitor } from '@/lib/diagnosticsNotify'
import { initializeServiceStatusTracking } from '@/lib/serviceStatus'
import { DirtySaveBar } from '@/components/DirtySaveBar'
import { installDirtyFormGuards, useDirtyFormCount, warnBeforeLeavingUnsavedChanges } from '@/lib/dirtyForms'
import { CommandsPage } from '@/pages/Commands'
import { DashboardPage } from '@/pages/Dashboard'
import { DatabasesPage } from '@/pages/Databases'
import { WebServerPage } from '@/pages/WebServer'
import { LogsPage } from '@/pages/Logs'
import { ProcessesPage } from '@/pages/Processes'
import { TasksPage } from '@/pages/Tasks'
import { PluginsPage } from '@/pages/Plugins'
import { ProfilesPage } from '@/pages/Profiles'
import { ProjectsPage } from '@/pages/Projects'
import { SitesPage } from '@/pages/Sites'
import { QuickAppsPage } from '@/pages/QuickApps'
import { RuntimesPage } from '@/pages/Runtimes'
import { ServicesPage } from '@/pages/Services'
import { SettingsPage } from '@/pages/Settings'
import { TunnelsPage } from '@/pages/Tunnels'

// §166: loaded only when the Docker page is first opened, so it adds nothing to startup.
const DockerPage = lazy(() => import('@/pages/Docker'))

const VALID_PAGES: readonly Page[] = [
  'dashboard',
  'projects',
  'sites',
  'docker',
  'quickapps',
  'commands',
  'webserver',
  'config',
  'tunnels',
  'profiles',
  'plugins',
  'databases',
  'services',
  'runtimes',
  'logs',
  'processes',
  'tasks',
  'settings',
] as const

function parseHashPage(): Page | null {
  if (typeof window === 'undefined') return null
  const hash = window.location.hash.replace(/^#[/]?/, '').trim()
  if (VALID_PAGES.includes(hash as Page)) {
    return hash as Page
  }
  return null
}

function getStoredPage(): Page | null {
  if (typeof window === 'undefined') return null
  try {
    const stored = sessionStorage.getItem('ols:active-page')
    if (stored && VALID_PAGES.includes(stored as Page)) {
      return stored as Page
    }
  } catch {
    // ignore
  }
  return null
}

function getInitialPage(): Page {
  return parseHashPage() || getStoredPage() || 'dashboard'
}

export default function App() {
  const { isWindowed } = useWindowState()
  useEffect(() => installDirtyFormGuards(), [])
  const dirtyFormCount = useDirtyFormCount('app')
  const initialPage = getInitialPage()
  const [page, setPage] = useState<Page>(initialPage === 'config' ? 'webserver' : initialPage)
  const [webServerTab, setWebServerTab] = useState<'server' | 'config' | 'certs'>(() => {
    if (initialPage === 'config') return 'config'
    try {
      const stored = sessionStorage.getItem('ols:webserver-tab')
      if (stored === 'server' || stored === 'config' || stored === 'certs') return stored
    } catch {
      // ignore
    }
    return 'server'
  })
  const [logSource, setLogSource] = useState<string | null>(() => {
    try {
      return sessionStorage.getItem('ols:log-source')
    } catch {
      // ignore
    }
    return null
  })
  const [doctor, setDoctor] = useState(false)
  const [trayQuickApp, setTrayQuickApp] = useState<{ id: string; name: string } | null>(null)
  const openDoctor = useCallback(() => setDoctor(true), [])
  const clearTrayQuickApp = useCallback(() => setTrayQuickApp(null), [])

  useEffect(() => {
    initDiagnosticsNotificationMonitor()
    initializeServiceStatusTracking()
  }, [])

  useEffect(() => {
    const reconcileSites = () => {
      if (document.visibilityState !== 'visible') return
      void Promise.all([
        runCommand({ type: 'list_domains' }),
        runCommand({ type: 'list_projects' }),
      ]).catch(() => undefined)
    }
    window.addEventListener('focus', reconcileSites)
    document.addEventListener('visibilitychange', reconcileSites)
    return () => {
      window.removeEventListener('focus', reconcileSites)
      document.removeEventListener('visibilitychange', reconcileSites)
    }
  }, [])

  const changePage = useCallback((target: Page) => {
    setPage(target)
    try {
      sessionStorage.setItem('ols:active-page', target)
      window.history.replaceState(null, '', `#/${target}`)
    } catch {
      // ignore
    }
  }, [])

  const navigate = useCallback(
    async (target: Page) => {
      const targetPage = target === 'config' ? 'webserver' : target
      const alreadySelected = page === targetPage &&
        (target === 'config' ? webServerTab === 'config' : target === 'webserver' ? webServerTab === 'server' : true)
      if (alreadySelected) return
      if (!(await warnBeforeLeavingUnsavedChanges())) return
      if (target === 'config') {
        setWebServerTab('config')
        try {
          sessionStorage.setItem('ols:webserver-tab', 'config')
        } catch {
          // ignore
        }
        changePage('webserver')
        return
      }
      if (target === 'webserver') {
        setWebServerTab('server')
        try {
          sessionStorage.setItem('ols:webserver-tab', 'server')
        } catch {
          // ignore
        }
      }
      changePage(target)
    },
    [changePage, page, webServerTab],
  )

  /** Logs opened for one service: switch page and preselect that service's source. */
  const openLogs = useCallback(
    async (source?: string | null) => {
      if (page === 'logs' && (!source || source === logSource)) return
      if (!(await warnBeforeLeavingUnsavedChanges())) return
      if (source) {
        setLogSource(source)
        try {
          sessionStorage.setItem('ols:log-source', source)
        } catch {
          // ignore
        }
      }
      changePage('logs')
    },
    [changePage, logSource, page],
  )

  // Ensure initial hash reflects active page
  useEffect(() => {
    if (!window.location.hash) {
      window.history.replaceState(null, '', `#/${page}`)
    }
  }, [page])

  // Sync hash changes (e.g. back/forward navigation)
  useEffect(() => {
    const onHashChange = () => {
      const target = parseHashPage()
      if (target && target !== page) {
        navigate(target)
      }
    }
    window.addEventListener('hashchange', onHashChange)
    return () => window.removeEventListener('hashchange', onHashChange)
  }, [navigate, page])

  // Ensure current state is saved before any refresh/unload
  useEffect(() => {
    const saveState = () => {
      try {
        sessionStorage.setItem('ols:active-page', page)
        if (page === 'webserver') {
          sessionStorage.setItem('ols:webserver-tab', webServerTab)
        }
        if (logSource) {
          sessionStorage.setItem('ols:log-source', logSource)
        }
      } catch {
        // ignore
      }
    }
    window.addEventListener('beforeunload', saveState)
    return () => window.removeEventListener('beforeunload', saveState)
  }, [page, webServerTab, logSource])

  // F5 key listener: stays on current page by persisting state and reloading
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'F5') {
        e.preventDefault()
        try {
          sessionStorage.setItem('ols:active-page', page)
          if (page === 'webserver') {
            sessionStorage.setItem('ols:webserver-tab', webServerTab)
          }
          if (logSource) {
            sessionStorage.setItem('ols:log-source', logSource)
          }
        } catch {
          // ignore
        }
        window.location.reload()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [page, webServerTab, logSource])

  useEffect(() => {
    let unlisten: (() => void) | undefined
    void listen<string>('ols:navigate', (event) => {
      const quickApp = event.payload.startsWith('quick-app:') ? event.payload.slice('quick-app:'.length) : ''
      const separator = quickApp.indexOf(':')
      const quickAppId = separator < 0 ? quickApp : quickApp.slice(0, separator)
      const quickAppName = separator < 0 ? '' : quickApp.slice(separator + 1)
      if (quickAppId) {
        setTrayQuickApp({ id: quickAppId, name: quickAppName })
        navigate('quickapps')
        return
      }
      if (event.payload === 'diagnostics') {
        setDoctor(true)
        return
      }
      if (event.payload === 'dashboard:start-all-info') {
        navigate('dashboard')
        openStartAllInfo()
        return
      }
      if (event.payload === 'settings:editors') {
        const section = 'editors'
        try { sessionStorage.setItem('ols:settings-section', section) } catch {}
        navigate('settings')
        window.dispatchEvent(new CustomEvent<string>('ols:open-settings-section', { detail: section }))
        return
      }
      const route = event.payload === 'quick-apps' ? 'quickapps' : event.payload === 'terminal' ? 'processes' : event.payload
      if (VALID_PAGES.includes(route as Page)) {
        navigate(route as Page)
      }
    }).then((cleanup) => {
      unlisten = cleanup
    })
    return () => unlisten?.()
  }, [navigate])

  useEffect(() => {
    return onUiNavigate((target) => {
      const route = target === 'quick-apps' ? 'quickapps' : target === 'terminal' ? 'processes' : target
      if (VALID_PAGES.includes(route as Page)) {
        void navigate(route as Page)
      }
    })
  }, [navigate])

  useEffect(() => {
    let unlisten: (() => void) | undefined
    void listen<string>('ols:add-project', (event) => {
      const path = event.payload
      if (path) {
        navigate('projects')
        window.dispatchEvent(new CustomEvent('ols:trigger-add-project', { detail: path }))
      }
    }).then((cleanup) => {
      unlisten = cleanup
    })
    return () => unlisten?.()
  }, [navigate])

  useEffect(() => {
    return onUiNavigate((target) => {
      const route = target === 'quick-apps' ? 'quickapps' : target === 'terminal' ? 'processes' : target
      if (VALID_PAGES.includes(route as Page)) {
        void navigate(route as Page)
      }
    })
  }, [navigate])

  useEffect(() => {
    runCommand({ type: 'take_pending_add_project' })
      .then((res) => {
        if (res.type === 'pending_add_project' && res.path) {
          navigate('projects')
          window.dispatchEvent(new CustomEvent('ols:trigger-add-project', { detail: res.path }))
        }
      })
      .catch(() => undefined)
  }, [navigate])

  return (
    <div
      className={cn(
        'relative isolate flex h-screen w-screen flex-col overflow-hidden text-foreground',
        isWindowed ? 'rounded-xl' : 'rounded-none',
      )}
    >
      <TooltipProvider>
        <GlobalAuroraBackground />
        <Titlebar onNavigateLogs={openLogs} />
        <ExitingOverlay />
        <div className="relative z-10 flex min-h-0 flex-1">
          <Sidebar page={page} onNavigate={navigate} />
          <ConfirmHost />
          <CommandPalette onNavigate={navigate} onDoctor={openDoctor} />
          <DoctorDialog open={doctor} onClose={() => setDoctor(false)} />
          <main data-dirty-bar={dirtyFormCount > 0 ? '' : undefined} className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden p-6">
            {/* A page that crashes leaves the sidebar usable; another page starts clean. */}
            <ErrorBoundary key={page}>
              {page === 'dashboard' && <DashboardPage onNavigate={navigate} onOpenLogs={openLogs} />}
                {page === 'projects' && <ProjectsPage onNavigate={navigate} />}
                {page === 'sites' && <SitesPage onNavigate={navigate} />}
                {page === 'docker' && (
                  <Suspense fallback={null}>
                    <DockerPage />
                  </Suspense>
                )}
                {page === 'quickapps' && (
                  <QuickAppsPage
                    onNavigate={navigate}
                    openAppId={trayQuickApp?.id}
                    openAppName={trayQuickApp?.name}
                    onOpenAppHandled={clearTrayQuickApp}
                  />
                )}
                {page === 'commands' && <CommandsPage />}
                {page === 'webserver' && (
                  <WebServerPage
                    initialTab={webServerTab}
                    onTabChange={(tab) => {
                      setWebServerTab(tab)
                      try {
                        sessionStorage.setItem('ols:webserver-tab', tab)
                      } catch {
                        // ignore
                      }
                    }}
                  />
                )}
                {page === 'tunnels' && <TunnelsPage />}
                {page === 'databases' && <DatabasesPage onOpenLogs={openLogs} />}
                {page === 'services' && <ServicesPage onOpenLogs={openLogs} />}
                {page === 'runtimes' && <RuntimesPage />}
                {page === 'profiles' && <ProfilesPage />}
                {page === 'plugins' && <PluginsPage />}
                {page === 'logs' && (
                  <LogsPage
                    initialSource={logSource}
                    onSourceChange={(src) => {
                      setLogSource(src)
                      try {
                        sessionStorage.setItem('ols:log-source', src)
                      } catch {
                        // ignore
                      }
                    }}
                  />
                )}
                {page === 'processes' && <ProcessesPage />}
                {page === 'tasks' && <TasksPage />}
                {page === 'settings' && <SettingsPage />}
            </ErrorBoundary>
          </main>
          <DirtySaveBar scope="app" />
        </div>
        <OverlayHosts toasts={<NotificationHost onNavigateLogs={openLogs} />} />
      </TooltipProvider>
    </div>
  )
}
