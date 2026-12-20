import { Loader2, ShieldAlert } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { usePresence } from '@/lib/hooks'
import type { Shadow } from '../api'

export function SystemPriorityDialog({
  open,
  systemPriority,
  shadowed,
  busy,
  onConfirm,
  onCancel,
}: {
  open: boolean
  systemPriority: boolean
  shadowed: Shadow[]
  busy: boolean
  onConfirm: () => void
  onCancel: () => void
}) {
  const { mounted, state } = usePresence(open)
  if (!mounted) return null
  const real = shadowed
    .filter((s) => !s.alias_stub)
    .filter((item, idx, arr) => {
      const key = `${item.tool.toLowerCase()}|${item.dir.trim().replace(/[\\/]+$/, '').toLowerCase()}`
      return (
        arr.findIndex(
          (other) =>
            `${other.tool.toLowerCase()}|${other.dir.trim().replace(/[\\/]+$/, '').toLowerCase()}` ===
            key,
        ) === idx
      )
    })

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
        aria-labelledby="sys-prio-title"
        className="modal-panel relative w-full max-w-lg rounded-xl border border-border bg-card p-5 text-card-foreground shadow-2xl"
      >
        <div className="mb-3 flex items-center gap-2">
          <ShieldAlert className="size-5 shrink-0 text-warning" />
          <h2 id="sys-prio-title" className="text-base font-semibold">
            {systemPriority
              ? 'Remove system PATH priority?'
              : 'Take priority system-wide?'}
          </h2>
        </div>

        <p className="mb-3 text-sm leading-relaxed text-muted-foreground">
          {systemPriority
            ? 'Windows will ask for administrator permission (UAC) to remove OLS entries from the system PATH. Your per-user PATH will still work.'
            : 'Because Windows places system PATH before user PATH, the folders below can shadow OLS versions. Windows will ask for administrator permission (UAC) to put OLS first on the system PATH.'}
        </p>

        {!systemPriority && real.length > 0 && (
          <div className="mb-4 overflow-hidden rounded-lg border border-border bg-muted/30">
            <ul className="max-h-56 divide-y divide-border/50 overflow-y-auto overflow-x-hidden">
              {real.map((s) => (
                <li
                  key={`${s.tool}-${s.dir}`}
                  className="flex items-start gap-2.5 px-3 py-2 text-xs"
                >
                  <span className="mt-0.5 w-14 shrink-0 rounded border border-border/70 bg-background/60 px-1.5 py-0.5 text-center font-sans text-[10px] font-semibold uppercase tracking-wide text-muted-foreground">
                    {s.tool}
                  </span>
                  <span className="min-w-0 flex-1 break-all font-mono leading-relaxed text-foreground/90">
                    {s.dir}
                  </span>
                </li>
              ))}
            </ul>
          </div>
        )}

        <div className="flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
          <Button size="sm" onClick={onConfirm} disabled={busy}>
            {busy && <Loader2 className="size-3.5 animate-spin" />}
            {busy
              ? systemPriority
                ? 'Removing…'
                : 'Updating…'
              : systemPriority
                ? 'Revert system PATH'
                : 'Continue with Admin (UAC)'}
          </Button>
        </div>
      </div>
    </div>
  )
}
