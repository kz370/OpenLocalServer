import { Pause, Play, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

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

function formatEta(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return ''
  if (seconds < 60) return `about ${Math.max(1, Math.round(seconds))} s left`
  const mins = Math.floor(seconds / 60)
  const secs = Math.round(seconds % 60)
  return secs > 0 ? `about ${mins} m ${secs} s left` : `about ${mins} m left`
}

export function InstallProgress({
  version,
  targetVersion,
  install,
  onPauseToggle,
  onCancel,
}: {
  version: string
  targetVersion?: string | null
  install: ActiveInstall
  onPauseToggle: () => void
  onCancel: () => void
}) {
  const startRef = useRef<{ time: number; bytes: number } | null>(null)
  const [speedBps, setSpeedBps] = useState<number>(0)

  useEffect(() => {
    if (install.state !== 'downloading') {
      setSpeedBps(0)
      return
    }
    if (!startRef.current) {
      startRef.current = { time: Date.now(), bytes: install.downloaded }
      return
    }
    const elapsedSec = (Date.now() - startRef.current.time) / 1000
    const deltaBytes = install.downloaded - startRef.current.bytes
    if (elapsedSec > 0.4 && deltaBytes > 0) {
      setSpeedBps(deltaBytes / elapsedSec)
    }
  }, [install.downloaded, install.state])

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

  const eta =
    speedBps > 0 && install.total && install.total > install.downloaded
      ? formatEta((install.total - install.downloaded) / speedBps)
      : ''

  return (
    <div className="flex w-full flex-col gap-3 rounded-xl border border-border/80 bg-card px-5 py-4 shadow-xs">
      {/* Top row: version + badge | % + pause/cancel */}
      <div className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 items-center gap-2.5">
          <span className="font-mono text-base font-semibold tracking-tight text-foreground">
            {version}
            {targetVersion ? (
              <span className="ml-2 text-xs font-normal text-primary">→ {targetVersion}</span>
            ) : null}
          </span>
          <span
            className={`inline-flex items-center rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
              isPaused
                ? 'bg-warning/15 text-warning'
                : 'bg-primary/15 text-primary'
            }`}
          >
            {label}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-3">
          {pct !== null && (
            <span className="font-mono text-base font-semibold tabular-nums text-foreground">
              {pct}%
            </span>
          )}
          <div className="flex items-center gap-1.5">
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
              variant="outline"
              className="h-8 w-8 rounded-lg border-border/80 p-0 text-destructive hover:border-destructive/50 hover:bg-destructive/10 hover:text-destructive"
              onClick={onCancel}
              title="Cancel install"
              aria-label="Cancel install"
            >
              <X className="size-3.5" />
            </Button>
          </div>
        </div>
      </div>

      {/* Progress bar */}
      <div className="h-1.5 w-full overflow-hidden rounded-full bg-muted">
        <div
          className={`h-full rounded-full transition-all duration-300 ${
            isPaused ? 'bg-warning' : 'bg-primary'
          }`}
          style={{ width: pct !== null ? `${pct}%` : '40%' }}
        />
      </div>

      {/* Bottom row: downloaded of total | speed + ETA */}
      <div className="flex items-center justify-between gap-2 text-xs text-muted-foreground tabular-nums">
        <span>
          {formatMb(install.downloaded)}
          {install.total ? ` of ${formatMb(install.total)}` : ''}
        </span>
        <span>
          {speedBps > 0 && install.state === 'downloading'
            ? `${formatMb(speedBps)}/s${eta ? `, ${eta}` : ''}`
            : isPaused
              ? 'Paused'
              : ''}
        </span>
      </div>
    </div>
  )
}
