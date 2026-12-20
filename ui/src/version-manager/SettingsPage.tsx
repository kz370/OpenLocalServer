import { FolderOpen, Loader2, Minimize2, ShieldAlert, Sparkles, Trash2 } from 'lucide-react'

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
  autoDeleteOldPatches,
  onToggleAutoDeleteOldPatches,
  closeToTray,
  onToggleCloseToTray,
  onOpenSystemPriority,
  onOpenFolder,
}: {
  status: PathStatus | null
  mcpWrite: boolean
  busy: boolean
  onToggleMcpWrite: (enabled: boolean) => void
  autoUpdate: boolean
  onToggleAutoUpdate: (enabled: boolean) => void
  autoDeleteOldPatches: boolean
  onToggleAutoDeleteOldPatches: (enabled: boolean) => void
  closeToTray: boolean
  onToggleCloseToTray: (enabled: boolean) => void
  onOpenSystemPriority: () => void
  onOpenFolder: () => void
}) {
  const realShadows = status?.shadowed.filter((s) => !s.alias_stub) ?? []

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
            <Trash2 className="mt-0.5 size-4 shrink-0 text-primary" />
            <div>
              <h2 className="text-sm font-medium text-foreground">Auto-delete old patches</h2>
              <p className="mt-0.5 text-xs text-muted-foreground">
                When enabled, older unused patches (and patches marked Pending removal) are
                migrated and deleted automatically once no process, alias, or default uses them.
              </p>
            </div>
          </div>
          <Switch
            checked={autoDeleteOldPatches}
            disabled={busy}
            label="Auto-delete old patches"
            onChange={onToggleAutoDeleteOldPatches}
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
