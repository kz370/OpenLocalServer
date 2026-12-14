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
    <div className="flex w-full flex-wrap items-center gap-x-3 gap-y-1.5 px-3 py-2 text-xs transition-colors sm:flex-nowrap">
      {/* Version column — fixed w-36 to match VersionRow and keep bars aligned */}
      <div className="flex w-36 shrink-0 items-center gap-1 overflow-hidden whitespace-nowrap">
        <span className="truncate font-mono text-[13px] font-semibold tracking-tight text-foreground">
          {version}
        </span>
        {targetVersion ? (
          <span className="shrink-0 font-mono text-[11px] font-normal text-primary">
            → {targetVersion}
          </span>
        ) : null}
      </div>

      {/* Progress bar — identical width across rows because all sibling columns are fixed */}
      <div className="h-1.5 min-w-20 flex-1 overflow-hidden rounded-full bg-muted">
        <div
          className={`h-full rounded-full transition-all duration-300 ${isPaused ? 'bg-warning' : 'bg-primary'
            }`}
          style={{ width: pct !== null ? `${pct}%` : '40%' }}
        />
      </div>

      {/* Fixed-width status columns for vertical alignment across rows */}
      <div className="flex shrink-0 items-center gap-3 text-[11px] text-muted-foreground tabular-nums">
        <span
          className={`inline-flex w-22 shrink-0 items-center justify-center rounded-full px-2 py-0.5 text-[10px] font-medium leading-none ${isPaused ? 'bg-warning/15 text-warning' : 'bg-primary/15 text-primary'
            }`}
        >
          {label}
        </span>
        <span className="w-10 shrink-0 text-right font-mono font-semibold text-foreground">
          {pct !== null ? `${pct}%` : '—'}
        </span>
        <span className="hidden w-32 shrink-0 text-right whitespace-nowrap md:inline-block">
          {formatMb(install.downloaded)}
          {install.total ? ` / ${formatMb(install.total)}` : ''}
        </span>
        <span className="hidden w-20 shrink-0 text-right whitespace-nowrap lg:inline-block">
          {speedBps > 0 && install.state === 'downloading' ? `${formatMb(speedBps)}/s` : ''}
        </span>
        <span className="hidden w-28 shrink-0 truncate text-right whitespace-nowrap lg:inline-block">
          {speedBps > 0 && install.state === 'downloading' ? eta : ''}
        </span>
      </div>

      {/* Actions — fixed w-[60px] so Cancel stays aligned even when Pause is hidden */}
      <div className="flex w-[60px] shrink-0 items-center justify-end gap-1">
        {canPause && (
          <Button
            size="sm"
            variant="outline"
            className="h-7 w-7 rounded-md p-0"
            onClick={onPauseToggle}
            title={isPaused ? 'Resume download' : 'Pause download'}
            aria-label={isPaused ? 'Resume download' : 'Pause download'}
          >
            {isPaused ? <Play className="size-3" /> : <Pause className="size-3" />}
          </Button>
        )}
        <Button
          size="sm"
          variant="outline"
          className="h-7 w-7 rounded-md border-border/80 p-0 text-destructive hover:border-destructive/50 hover:bg-destructive/10 hover:text-destructive"
          onClick={onCancel}
          title="Cancel install"
          aria-label="Cancel install"
        >
          <X className="size-3" />
        </Button>
      </div>
    </div>
  )
}
