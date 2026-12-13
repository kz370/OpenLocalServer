import { Pause, Play, X } from 'lucide-react'

import { Button } from '@/components/ui/button'
import type { InstallState } from '../api'

export interface ActiveInstall {
  state: InstallState
  downloaded: number
  total?: number | null
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

export function InstallProgress({
  install,
  onPauseToggle,
  onCancel,
}: {
  install: ActiveInstall
  onPauseToggle: () => void
  onCancel: () => void
}) {
  const pct =
    install.total && install.total > 0
      ? Math.min(100, Math.round((install.downloaded / install.total) * 100))
      : null
  const isPaused = install.state === 'paused'
  const canPause = install.state === 'downloading' || isPaused

  const label =
    install.state === 'downloading'
      ? 'Downloading'
      : install.state === 'paused'
        ? 'Paused'
        : install.state === 'verifying'
          ? 'Verifying'
          : install.state === 'extracting'
            ? 'Extracting'
            : install.state

  return (
    <div className="flex min-w-0 flex-1 items-center gap-3">
      <div className="min-w-0 flex-1 space-y-1.5">
        <div className="flex items-center justify-between gap-2 text-xs">
          <span
            className={`font-medium ${
              isPaused ? 'text-warning' : 'text-foreground/85'
            }`}
          >
            {label}
          </span>
          <span className="font-mono text-[11px] tabular-nums text-muted-foreground">
            {formatBytes(install.downloaded)}
            {install.total ? ` / ${formatBytes(install.total)} · ${pct}%` : ''}
          </span>
        </div>
        <div className="h-2 w-full overflow-hidden rounded-full bg-muted">
          <div
            className={`h-full rounded-full transition-all duration-300 ${
              isPaused ? 'bg-warning' : 'bg-primary'
            }`}
            style={{ width: pct !== null ? `${pct}%` : '40%' }}
          />
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        {canPause && (
          <Button
            size="sm"
            variant="outline"
            className="h-8 w-8 rounded-lg p-0"
            onClick={onPauseToggle}
            title={isPaused ? 'Resume download' : 'Pause download'}
            aria-label={isPaused ? 'Resume download' : 'Pause download'}
          >
            {isPaused ? <Play className="size-3.5" /> : <Pause className="size-3.5" />}
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          className="h-8 w-8 rounded-lg p-0 text-destructive/80 hover:bg-destructive/15 hover:text-destructive"
          onClick={onCancel}
          title="Cancel install"
          aria-label="Cancel install"
        >
          <X className="size-3.5" />
        </Button>
      </div>
    </div>
  )
}
