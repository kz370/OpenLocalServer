import { FolderOpen, Loader2, Minimize2, Plus, ShieldAlert, Sparkles, Terminal, Trash2 } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import type { PathStatus } from './api'

export function SettingsPage({
  status,
  mcpWrite,
  busy,
  onToggleMcpWrite,
  autoUpdate,
  onToggleAutoUpdate,
  closeToTray,
  onToggleCloseToTray,
  cacheReport,
  cacheScanning,
  onOpenSystemPriority,
  onRevertAllPath,
  onRepairPath,
  onOpenCleanCache,
  onOpenFolder,
}: {
  status: PathStatus | null
  mcpWrite: boolean
  busy: boolean
  onToggleMcpWrite: (enabled: boolean) => void
  autoUpdate: boolean
  onToggleAutoUpdate: (enabled: boolean) => void
  closeToTray: boolean
  onToggleCloseToTray: (enabled: boolean) => void
  cacheReport: { total_bytes: number } | null
  cacheScanning: boolean
  onOpenSystemPriority: () => void
  onRevertAllPath: () => void
  onRepairPath: () => void
  onOpenCleanCache: () => void
  onOpenFolder: () => void
}) {
  const realShadows = status?.shadowed.filter((s) => !s.alias_stub) ?? []
  const nothingToClean = cacheReport !== null && cacheReport.total_bytes === 0

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="shrink-0 border-b border-border/60 px-6 py-4 backdrop-blur-md">
        <h1 className="text-xl font-semibold tracking-tight text-foreground">Settings</h1>
        <p className="text-sm text-muted-foreground">
          Configure AI tool permissions, system PATH priority, and managed files.
        </p>
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6">

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex items-start justify-between gap-4">
          <div className="flex items-start gap-3">
            <Sparkles className="mt-0.5 size-4 shrink-0 text-primary" />
            <div>
              <h2 className="text-sm font-medium text-foreground">
                Allow AI tools (MCP) to change versions
              </h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                When turned off, MCP clients can still list installed versions, defaults, and
                aliases, but cannot install, switch, remove, or edit aliases.
              </p>
            </div>
          </div>
          <Switch
            checked={mcpWrite}
            disabled={busy}
            label="Allow AI tools (MCP) to change versions"
            onChange={onToggleMcpWrite}
          />
        </div>
      </section>

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex items-start justify-between gap-4">
          <div className="flex items-start gap-3">
            <Loader2 className="mt-0.5 size-4 shrink-0 text-primary" />
            <div>
              <h2 className="text-sm font-medium text-foreground">
                Auto-update patch versions
              </h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                When enabled, automatically download newer patch releases for installed Python,
                Node.js, and PHP lines, migrate defaults/aliases, and remove old patches. Off by
                default.
              </p>
            </div>
          </div>
          <Switch
            checked={autoUpdate}
            disabled={busy}
            label="Auto-update patch versions"
            onChange={onToggleAutoUpdate}
          />
        </div>
      </section>

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex items-start justify-between gap-4">
          <div className="flex items-start gap-3">
            <Minimize2 className="mt-0.5 size-4 shrink-0 text-primary" />
            <div>
              <h2 className="text-sm font-medium text-foreground">Close to system tray</h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                When enabled, closing this window minimizes it to the Windows notification tray
                instead of exiting. Off by default.
              </p>
            </div>
          </div>
          <Switch
            checked={closeToTray}
            disabled={busy}
            label="Close to system tray"
            onChange={onToggleCloseToTray}
          />
        </div>
      </section>

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-3">
            <ShieldAlert className="mt-0.5 size-4 shrink-0 text-warning" />
            <div>
              <h2 className="text-sm font-medium text-foreground">System PATH priority</h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                {status?.system_priority
                  ? 'Enabled: OLS entries are placed first on the system PATH.'
                  : realShadows.length > 0
                    ? `System installs found that may shadow OLS: ${realShadows.map((s) => s.dir).join(', ')}`
                    : 'Not needed right now — no conflicting system installs were detected.'}
              </p>
            </div>
          </div>
          <Button size="sm" variant="outline" disabled={busy} onClick={onOpenSystemPriority}>
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {status?.system_priority ? 'Revert system PATH…' : 'Take priority…'}
          </Button>
        </div>
      </section>

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-3">
            <Terminal className="mt-0.5 size-4 shrink-0 text-primary" />
            <div>
              <h2 className="text-sm font-medium text-foreground">Windows PATH</h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                {status?.path_ok
                  ? 'OLS is registered on your Windows PATH. Removing clears both User and System entries (requires Admin/UAC). Installed runtimes are kept.'
                  : 'OLS is not currently on your Windows PATH. Click Add to PATH to restore it.'}
              </p>
            </div>
          </div>
          {status?.path_ok ? (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={onRevertAllPath}
              className="gap-1.5 border-destructive/40 text-destructive hover:bg-destructive/10 hover:text-destructive"
            >
              <Trash2 className="size-3.5" />
              Remove from PATH…
            </Button>
          ) : (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={onRepairPath}
              className="gap-1.5"
            >
              <Plus className="size-3.5" />
              Add to PATH
            </Button>
          )}
        </div>
      </section>

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-3">
            <Trash2 className="mt-0.5 size-4 shrink-0 text-destructive" />
            <div>
              <h2 className="text-sm font-medium text-foreground">App cache &amp; unused files</h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                Inspect and remove cached runtime downloads, unused Composer archives, old logs,
                and leftover temp files.
              </p>
            </div>
          </div>
          <Button
            size="sm"
            variant="outline"
            disabled={busy || cacheScanning || nothingToClean}
            title={nothingToClean ? 'Nothing to clean right now.' : 'Inspect and clean cached files'}
            onClick={onOpenCleanCache}
          >
            <Trash2 className="size-3.5 text-destructive" />
            {nothingToClean ? 'Nothing to clean' : 'Clean cache…'}
          </Button>
        </div>
      </section>

      <section className="rounded-lg border border-border bg-card p-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-3">
            <FolderOpen className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
            <div>
              <h2 className="text-sm font-medium text-foreground">Managed PATH folder</h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                Contains junctions, alias shims, Composer shims, backups, and state.json.
              </p>
            </div>
          </div>
          <Button size="sm" variant="outline" onClick={onOpenFolder}>
            <FolderOpen className="size-3.5" />
            Open folder
          </Button>
        </div>
      </section>
      </div>
    </div>
  )
}
