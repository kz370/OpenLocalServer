import { Loader2, Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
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

  useEffect(() => {
    if (report) {
      setSelected(
        new Set(report.items.filter((i) => i.default_selected && i.bytes > 0).map((i) => i.id)),
      )
    }
  }, [report])

  if (!open) return null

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
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="clean-cache-title"
        className="w-full max-w-lg rounded-xl border border-border bg-card p-5 text-card-foreground shadow-xl"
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
          <div className="flex items-center justify-center gap-2 py-8 text-sm text-muted-foreground">
            <Loader2 className="size-4 animate-spin text-primary" />
            Scanning cache folders…
          </div>
        ) : (
          <div className="max-h-72 space-y-2 overflow-y-auto pr-1">
            {(report?.items ?? []).map((item) => {
              const checked = selected.has(item.id)
              const empty = item.bytes === 0 && item.files === 0
              return (
                <label
                  key={item.id}
                  className={`flex items-start gap-3 rounded-lg border px-3 py-2.5 text-sm transition-colors ${
                    empty
                      ? 'cursor-not-allowed border-border/50 bg-muted/20 opacity-55'
                      : checked
                        ? 'cursor-pointer border-primary/40 bg-primary/5'
                        : 'cursor-pointer border-border/80 bg-card/80 hover:border-border'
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
