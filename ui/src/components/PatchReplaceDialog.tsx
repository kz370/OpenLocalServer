import { AlertTriangle, Loader2, Square, X } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { usePresence } from '@/lib/hooks'

export interface PatchReplacePrompt {
  toolLabel: string
  oldVersion: string
  newVersion: string
  running: { pid: number; name: string; exe: string }[]
  sites: string[]
  /** True when replacing an already-installed older patch via "Clean old patches". */
  cleanupOnly?: boolean
}

/**
 * Shared confirmation dialog used by both the main app Runtimes page and
 * OLS Version Manager when an older patch still has live processes running.
 *
 * Offers three explicit choices:
 * - "Update, keep old for now" (default, safest)
 * - "Stop services and replace" (explicit confirmation, lists what stops)
 * - "Cancel"
 */
export function PatchReplaceDialog({
  prompt,
  busy = false,
  onKeepOld,
  onStopAndReplace,
  onCancel,
}: {
  prompt: PatchReplacePrompt | null
  busy?: boolean
  onKeepOld: () => void
  onStopAndReplace: () => void
  onCancel: () => void
}) {
  const { mounted, state } = usePresence(prompt !== null)
  if (!mounted || !prompt) return null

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
        aria-labelledby="patch-replace-title"
        className="modal-panel relative w-full max-w-lg rounded-xl border border-border bg-card p-5 text-card-foreground shadow-2xl"
      >
        <div className="mb-3 flex items-start justify-between gap-2">
          <div className="flex items-center gap-2">
            <AlertTriangle className="size-5 shrink-0 text-warning" />
            <h2 id="patch-replace-title" className="text-base font-semibold">
              {prompt.toolLabel} {prompt.oldVersion} is still running
            </h2>
          </div>
          <button
            type="button"
            disabled={busy}
            onClick={onCancel}
            aria-label="Cancel"
            className="cursor-pointer rounded p-1 text-muted-foreground hover:bg-muted hover:text-foreground disabled:opacity-40"
          >
            <X className="size-4" />
          </button>
        </div>

        <p className="mb-3 text-sm leading-relaxed text-muted-foreground">
          {prompt.cleanupOnly
            ? `Cannot delete ${prompt.toolLabel} ${prompt.oldVersion} while processes are still using it.`
            : `Installing ${prompt.toolLabel} ${prompt.newVersion} can move your settings and aliases now, then keep ${prompt.oldVersion} marked "Pending removal" until it stops.`}
        </p>

        <div className="mb-4 overflow-hidden rounded-lg border border-border bg-muted/30">
          {prompt.sites.length > 0 && (
            <div className="border-b border-border/50 px-3 py-2">
              <p className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground">
                Sites using {prompt.toolLabel} {prompt.oldVersion}
              </p>
              <div className="flex flex-wrap gap-1.5">
                {prompt.sites.map((site) => (
                  <span
                    key={site}
                    className="rounded border border-border/70 bg-background/60 px-2 py-0.5 font-mono text-[11px] text-foreground"
                  >
                    {site}
                  </span>
                ))}
              </div>
            </div>
          )}
          <div className="max-h-40 overflow-y-auto px-3 py-2">
            <p className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground">
              Processes that will stop ({prompt.running.length})
            </p>
            <ul className="space-y-1 text-xs">
              {prompt.running.map((p) => (
                <li key={p.pid} className="flex items-center justify-between gap-2 font-mono">
                  <span className="truncate text-foreground">{p.name}</span>
                  <span className="shrink-0 text-[11px] text-muted-foreground">PID {p.pid}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={onStopAndReplace}
            disabled={busy}
            className="gap-1.5 border-destructive/40 text-destructive hover:bg-destructive/10 hover:text-destructive"
          >
            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Square className="size-3" />}
            Stop services and replace
          </Button>
          <Button size="sm" onClick={onKeepOld} disabled={busy}>
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {prompt.cleanupOnly ? 'Keep for now' : 'Update, keep old for now'}
          </Button>
        </div>
      </div>
    </div>
  )
}
