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
          ? 'Verifying SHA-256'
          : install.state === 'extracting'
            ? 'Extracting'
            : install.state

  return (
    <div className="flex flex-1 items-center gap-3">
      <div className="min-w-0 flex-1">
        <div className="mb-1 flex items-center justify-between text-xs text-muted-foreground">
          <span>{label}</span>
          <span>
            {formatBytes(install.downloaded)}
            {install.total ? ` / ${formatBytes(install.total)} (${pct}%)` : ''}
          </span>
        </div>
        <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
          <div
            className="h-full rounded-full bg-primary transition-all"
            style={{ width: pct !== null ? `${pct}%` : '40%' }}
          />
        </div>
      </div>

      {canPause && (
        <Button
          size="sm"
          variant="outline"
          onClick={onPauseToggle}
          title={isPaused ? 'Resume download' : 'Pause download'}
          aria-label={isPaused ? 'Resume download' : 'Pause download'}
        >
          {isPaused ? <Play className="size-3.5" /> : <Pause className="size-3.5" />}
        </Button>
      )}
      <Button
        size="sm"
        variant="outline"
        onClick={onCancel}
        title="Cancel install"
        aria-label="Cancel install"
      >
        <X className="size-3.5" />
      </Button>
    </div>
  )
}
