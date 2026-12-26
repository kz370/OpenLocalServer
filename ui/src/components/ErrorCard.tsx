import { ArrowRight, Download } from 'lucide-react'
import { useState } from 'react'
import { createPortal } from 'react-dom'

import { type Diagnostic, runCommand } from '@/core'

import { Spinner } from '@/components/Spinner'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { navigateToPage, openAdminerPlugins, openDatabasesTab, openRuntimeManage, openSettingsSection } from '@/lib/nav'
import { notify } from '@/lib/notify'
import { CORNER_ERRORS_ID, useOverlayHost } from '@/lib/overlayHost'

interface ErrorShortcut {
  label: string
  run: () => void
}

function detectAdminerDriver(error: Diagnostic): { id: string; name: string; filename: string } | null {
  const text = [error.problem, error.cause, error.fix ?? ''].join(' ')
  if (!/adminer/i.test(text)) return null
  if (/\bredis\.php\b|redis driver/i.test(text)) {
    return { id: 'redis', name: 'Redis Driver', filename: 'redis.php' }
  }
  if (/\bmongo\.php\b|mongodb driver/i.test(text)) {
    return { id: 'mongo', name: 'MongoDB Driver', filename: 'mongo.php' }
  }
  return null
}

function detectShortcuts(error: Diagnostic): ErrorShortcut[] {
  const text = [error.problem, error.cause, error.fix ?? ''].join(' ')
  const fix = error.fix ?? ''
  const shortcuts: ErrorShortcut[] = []
  const seen = new Set<string>()
  const add = (label: string, run: () => void) => {
    if (seen.has(label)) return
    seen.add(label)
    shortcuts.push({ label, run })
  }

  if (/adminer/i.test(text) && /plugins?\s*&\s*drivers|driver plugin|\.php\b/i.test(text)) {
    add('Open Adminer Plugins & Drivers', () => openAdminerPlugins())
  }
  if (/\bPHP\b/i.test(text) && /\bRuntimes\b/i.test(fix) && !seen.has('Open Adminer Plugins & Drivers')) {
    add('Install PHP in Runtimes', () => openRuntimeManage('php'))
  } else if (/\bcloudflared\b/i.test(text) && /\b(Runtimes|Tunnels)\b/i.test(fix)) {
    add('Install cloudflared', () => openRuntimeManage('cloudflared'))
  } else if (/\bruntimes\b/i.test(fix) && !seen.has('Open Adminer Plugins & Drivers')) {
    add('Open Runtimes', () => navigateToPage('runtimes'))
  }
  if (/\bexternal tools\b/i.test(fix)) {
    add('Open External tools', () => openDatabasesTab('tools'))
  } else if (/\bdatabases\b/i.test(fix)) {
    add('Open Databases', () => navigateToPage('databases'))
  }
  if (/\bservices\b/i.test(fix)) {
    add('Open Services', () => navigateToPage('services'))
  }
  if (/\bsettings\b/i.test(fix)) {
    add('Open Settings', () => {
      const lower = fix.toLowerCase()
      if (lower.includes('mcp')) openSettingsSection('mcp')
      else if (lower.includes('editor')) openSettingsSection('editors')
      else if (lower.includes('site') || lower.includes('domain')) openSettingsSection('sites')
      else if (lower.includes('general') || lower.includes('confirmation') || lower.includes('resource') || lower.includes('port')) openSettingsSection('general')
      navigateToPage('settings')
    })
  }
  if (/\btunnels?\b/i.test(fix)) {
    add('Open Tunnels', () => navigateToPage('tunnels'))
  }
  if (/\blogs?\b/i.test(fix)) {
    add('Open Logs', () => navigateToPage('logs'))
  }
  if (/\bweb\s*server\b/i.test(fix)) {
    add('Open Web Server', () => navigateToPage('webserver'))
  }
  if (/\bsites\s*(page|list)\b/i.test(fix)) {
    add('Open Sites', () => navigateToPage('sites'))
  }

  return shortcuts
}

/**
 * §112 / §115: every failure is shown as Problem / Cause / Fix.
 *
 * `overlay` cards are portaled into the bottom-right corner stack (see `OverlayHosts`), above
 * the toasts; several overlay cards stack upward on their own. `overlayOffset` is kept for
 * callers but no longer needed: the stack orders them.
 */
export function ErrorCard({ error, onDismiss, overlay = false }: { error: Diagnostic | null; onDismiss?: () => void; overlay?: boolean; overlayOffset?: number }) {
  const host = useOverlayHost(CORNER_ERRORS_ID)
  const [installingDriver, setInstallingDriver] = useState(false)
  if (!error) return null
  const driver = detectAdminerDriver(error)
  const shortcuts = detectShortcuts(error)

  async function installDriver() {
    if (!driver || installingDriver) return
    setInstallingDriver(true)
    try {
      const listRes = await runCommand({ type: 'list_adminer_plugins' })
      const entry = listRes.type === 'adminer_plugins' ? listRes.report.plugins.find((p) => p.id === driver.id) : undefined
      if (entry?.installed && !entry.enabled) {
        await runCommand({ type: 'set_adminer_plugin_enabled', id: driver.id, enabled: true })
        notify.success(`${driver.name} enabled for Adminer.`)
      } else {
        await runCommand({ type: 'install_adminer_plugin', id: driver.id })
        notify.success(`${driver.name} installed and enabled for Adminer.`)
      }
      onDismiss?.()
    } catch (err) {
      const d = err as Diagnostic
      notify.error(d.problem || `Could not install ${driver.name}.`, { details: d.cause || d.fix || undefined })
    } finally {
      setInstallingDriver(false)
    }
  }

  const card = (
    <Card className={overlay ? 'pointer-events-auto max-h-[45vh] w-full overflow-auto border-destructive/40 bg-destructive/5 shadow-xl' : 'border-destructive/40 bg-destructive/5'}>
      <CardHeader className="flex-row items-start justify-between space-y-0">
        <CardTitle className="text-destructive">{error.problem}</CardTitle>
        {onDismiss && (
          <button onClick={onDismiss} className="cursor-pointer text-xs text-muted-foreground hover:text-foreground">
            Dismiss
          </button>
        )}
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        <pre className="whitespace-pre-wrap font-sans text-sm">{error.cause}</pre>
        {error.fix && <p className="text-sm text-success">{error.fix}</p>}
        {(driver || shortcuts.length > 0) && (
          <div className="flex flex-wrap items-center gap-2 pt-0.5">
            {driver && (
              <Button
                size="sm"
                className="h-7 gap-1.5 px-2.5 text-xs"
                disabled={installingDriver}
                onClick={() => void installDriver()}
              >
                {installingDriver ? <Spinner className="size-3" /> : <Download className="size-3" />}
                <span>{installingDriver ? 'Installing…' : `Install & enable ${driver.name}`}</span>
              </Button>
            )}
            {shortcuts.map((s) => (
              <Button
                key={s.label}
                size="sm"
                variant="outline"
                className="h-7 gap-1.5 px-2.5 text-xs"
                disabled={installingDriver}
                onClick={() => {
                  s.run()
                  onDismiss?.()
                }}
              >
                <span>{s.label}</span>
                <ArrowRight className="size-3" />
              </Button>
            ))}
          </div>
        )}
      </CardContent>
    </Card>
  )
  if (!overlay) return card
  if (!host) return null
  // No corner stack mounted (tests, early boot): place it in the window corner directly.
  if (host === document.body) {
    return createPortal(
      <div className="pointer-events-none fixed bottom-4 right-4 z-[9999] w-[min(30rem,calc(100vw-2rem))]">{card}</div>,
      host,
    )
  }
  return createPortal(card, host)
}
