import { Loader2, Pause, Play, X } from 'lucide-react'

import { Button } from '@/components/ui/button'
import type { InstallState } from '../api'

export interface ActiveInstall {
  state: InstallState
  downloaded: number
  total?: number | null
}

function formatMb(bytes: number): string {
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`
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
    <div className="flex flex-1 items-center justify-between gap-4">
      <div className="flex items-center gap-2">
        <span
          className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
            isPaused
              ? 'bg-warning/15 text-warning'
              : 'bg-primary/15 text-primary'
          }`}
        >
          {!isPaused && <Loader2 className="size-3 animate-spin" />}
          {label}
        </span>
        <span className="font-mono text-[11px] tabular-nums text-muted-foreground">
          {formatMb(install.downloaded)}
          {install.total ? ` / ${formatMb(install.total)}` : ''}
        </span>
      </div>

      <div className="flex shrink-0 items-center gap-3">
        <div className="flex items-center gap-2">
          <div className="h-1.5 w-36 overflow-hidden rounded-full bg-muted sm:w-44">
            <div
              className={`h-full rounded-full transition-all duration-300 ${
                isPaused ? 'bg-warning' : 'bg-primary'
              }`}
              style={{ width: pct !== null ? `${pct}%` : '40%' }}
            />
          </div>
          <span className="w-9 text-right font-mono text-xs font-medium tabular-nums text-foreground">
            {pct !== null ? `${pct}%` : '…'}
          </span>
        </div>

        <div className="flex items-center gap-1.5">
          {canPause && (
            <Button
              size="sm"
              variant="outline"
              className="h-7 w-7 rounded-md p-0"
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
            className="h-7 w-7 rounded-md border-destructive/40 p-0 text-destructive hover:bg-destructive/15 hover:text-destructive"
            onClick={onCancel}
            title="Cancel install"
            aria-label="Cancel install"
          >
            <X className="size-3.5" />
          </Button>
        </div>
      </div>
    </div>
  )
}
