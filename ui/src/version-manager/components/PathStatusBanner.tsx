import { AlertTriangle, CheckCircle2, ShieldAlert } from 'lucide-react'

import { Button } from '@/components/ui/button'
import type { PathStatus, VmTool } from '../api'

export function PathStatusBanner({
  tool,
  status,
  onTakePriority,
  onRepair,
  onClearSystemPhprc,
  busy,
}: {
  tool: VmTool
  status: PathStatus
  onTakePriority: () => void
  onRepair: () => void
  onClearSystemPhprc?: () => void
  busy: boolean
}) {
  const realShadows = status.shadowed.filter((s) => s.tool === tool && !s.alias_stub)
  const hasStub = status.shadowed.some((s) => s.tool === tool && s.alias_stub)

  if (!status.path_ok) {
    return (
      <div className="flex items-center justify-between gap-3 rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-3 text-sm">
        <div className="flex items-start gap-2.5">
          <ShieldAlert className="mt-0.5 size-4 shrink-0 text-destructive" />
          <div>
            <p className="font-medium text-foreground">OLS PATH entries are missing</p>
            <p className="text-xs text-muted-foreground">
              Set a default version or click Repair to add OLS back to your user PATH.
            </p>
          </div>
        </div>
        <Button size="sm" variant="outline" onClick={onRepair} disabled={busy}>
          Repair
        </Button>
      </div>
    )
  }

  if (tool === 'php' && status.phprc_warning) {
    return (
      <div className="flex items-center justify-between gap-3 rounded-lg border border-warning/40 bg-warning/10 px-4 py-3 text-sm">
        <div className="flex items-start gap-2.5">
          <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
          <div>
            <p className="font-medium text-foreground">Global PHPRC is overriding PHP</p>
            <p className="text-xs text-muted-foreground">{status.phprc_warning}</p>
          </div>
        </div>
        {onClearSystemPhprc && (
          <Button size="sm" variant="outline" onClick={onClearSystemPhprc} disabled={busy}>
            Fix (Admin)…
          </Button>
        )}
      </div>
    )
  }

  if (realShadows.length > 0 && !status.system_priority) {
    return (
      <div className="flex items-center justify-between gap-3 rounded-lg border border-warning/40 bg-warning/10 px-4 py-3 text-sm">
        <div className="flex items-start gap-2.5">
          <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
          <div>
            <p className="font-medium text-foreground">
              System {tool} may take priority over OLS
            </p>
            <p className="text-xs text-muted-foreground">
              Found on system PATH: {realShadows.map((s) => s.dir).join(', ')}
            </p>
          </div>
        </div>
        <Button size="sm" variant="outline" onClick={onTakePriority} disabled={busy}>
          Take priority…
        </Button>
      </div>
    )
  }

  return (
    <div className="flex items-center justify-between gap-3 rounded-lg border border-success/30 bg-success/10 px-4 py-3 text-sm">
      <div className="flex items-start gap-2.5">
        <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-success" />
        <div>
          <p className="font-medium text-foreground">
            Managed on your Windows PATH
            {status.system_priority ? ' (system priority enabled)' : ''}
          </p>
          {hasStub && (
            <p className="text-xs text-muted-foreground">
              Note: WindowsApp execution alias stub for Python is present.
            </p>
          )}
        </div>
      </div>
    </div>
  )
}
