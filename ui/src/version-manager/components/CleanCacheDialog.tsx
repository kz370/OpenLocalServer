import { ChevronDown, ChevronRight, Loader2, Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { usePresence } from '@/lib/hooks'
import type { CacheScanReport } from '../api'

function formatSize(bytes: number): string {
  if (bytes === 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

export function CleanCacheDialog({
  open,
  report,
  scanning,
  busy,
  onConfirm,
  onCancel,
}: {
  open: boolean
  report: CacheScanReport | null
  scanning: boolean
  busy: boolean
  onConfirm: (selectedIds: string[]) => void
  onCancel: () => void
}) {
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [expanded, setExpanded] = useState<Set<string>>(new Set())

  const toggleExpand = (id: string) => {
    setExpanded((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  useEffect(() => {
    if (report) {
      setSelected(
        new Set(report.items.filter((i) => i.default_selected && i.bytes > 0).map((i) => i.id)),
      )
    }
  }, [report])

  const { mounted, state } = usePresence(open)
  if (!mounted) return null

  const toggle = (id: string) => {
    setSelected((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const selectedBytes = (report?.items ?? [])
    .filter((i) => selected.has(i.id))
    .reduce((acc, i) => acc + i.bytes, 0)

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div
        data-state={state}
        className="modal-backdrop absolute inset-0 bg-black/65 backdrop-blur-sm"
        onClick={() => !busy && onCancel()}
      />
      <div
        data-state={state}
        role="dialog"
        aria-modal="true"
        aria-labelledby="clean-cache-title"
        style={{ backgroundColor: 'var(--dialog-surface, var(--card))' }}
        className="modal-panel relative flex max-h-[85vh] w-full max-w-2xl flex-col rounded-xl border border-border p-6 text-card-foreground shadow-2xl"
      >
        <div className="mb-1 flex items-center gap-2">
          <Trash2 className="size-4 text-destructive" />
          <h2 id="clean-cache-title" className="text-base font-semibold">
            Clean app cache
          </h2>
        </div>
        <p className="mb-4 text-xs text-muted-foreground">
          Choose which cached or unused files to delete. Active runtimes, databases, certificates,
          secrets, and your original PATH backup are never touched.
        </p>

        {scanning ? (
          <div className="flex items-center justify-center gap-2 py-12 text-sm text-muted-foreground">
            <Loader2 className="size-4 animate-spin text-primary" />
            Scanning cache folders…
          </div>
        ) : (
          <div className="min-h-0 flex-1 space-y-2.5 overflow-y-auto pr-1">
            {(report?.items ?? []).map((item) => {
              const checked = selected.has(item.id)
              const empty = item.bytes === 0 && item.files === 0
              return (
                <label
                  key={item.id}
                  style={
                    !checked && !empty
                      ? { backgroundColor: 'var(--dialog-card, var(--card))' }
                      : undefined
                  }
                  className={`flex items-start gap-3 rounded-lg border px-4 py-3 text-sm transition-colors ${
                    empty
                      ? 'cursor-not-allowed border-border/50 bg-muted/25 opacity-55'
                      : checked
                        ? 'cursor-pointer border-primary/50 bg-primary/10'
                        : 'cursor-pointer border-border hover:border-primary/30'
                  }`}
                >
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={empty || busy}
                    onChange={() => toggle(item.id)}
                    className="mt-0.5 size-4 accent-primary"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-medium text-foreground">{item.label}</span>
                      <span className="shrink-0 font-mono text-xs tabular-nums text-muted-foreground">
                        {formatSize(item.bytes)}
                      </span>
                    </div>
                    <p className="mt-0.5 text-xs text-muted-foreground">
                      {item.description}
                      {item.files > 0 ? ` (${item.files} file${item.files === 1 ? '' : 's'})` : ''}
                    </p>
                    {item.entries && item.entries.length > 0 && (
                      <div className="mt-2">
                        <button
                          type="button"
                          onClick={(e) => {
                            e.preventDefault()
                            toggleExpand(item.id)
                          }}
                          className="inline-flex items-center gap-1 text-[11px] font-medium text-primary hover:underline"
                        >
                          {expanded.has(item.id) ? (
                            <ChevronDown className="size-3" />
                          ) : (
                            <ChevronRight className="size-3" />
                          )}
                          {expanded.has(item.id) ? 'Hide files' : `Show files (${item.entries.length})`}
                        </button>
                        {expanded.has(item.id) && (
                          <ul className="mt-1.5 max-h-40 space-y-1 overflow-y-auto rounded-md border border-border/70 bg-background/60 p-2 font-mono text-[11px]">
                            {item.entries.map((entry) => (
                              <li
                                key={entry.name}
                                className="flex items-center justify-between gap-3 text-muted-foreground"
                              >
                                <span className="truncate text-foreground/90">{entry.name}</span>
                                <span className="shrink-0 tabular-nums">
                                  {formatSize(entry.bytes)}
                                </span>
                              </li>
                            ))}
                          </ul>
                        )}
                      </div>
                    )}
                  </div>
                </label>
              )
            })}
          </div>
        )}

        <div className="mt-4 flex items-center justify-between gap-3 border-t border-border/60 pt-3">
          <span className="text-xs text-muted-foreground">
            Will free:{' '}
            <span className="font-mono font-medium text-foreground">
              {formatSize(selectedBytes)}
            </span>
          </span>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" disabled={busy} onClick={onCancel}>
              Cancel
            </Button>
            <Button
              variant="destructive"
              size="sm"
              disabled={busy || scanning || selected.size === 0}
              onClick={() => onConfirm(Array.from(selected))}
            >
              {busy && <Loader2 className="size-3.5 animate-spin" />}
              {busy ? 'Cleaning…' : 'Clean selected'}
            </Button>
          </div>
        </div>
      </div>
    </div>
  )
}
