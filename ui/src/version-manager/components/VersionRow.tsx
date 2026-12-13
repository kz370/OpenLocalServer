import { ArrowUpCircle, Check, Copy, Plus, Trash2, Wrench, X } from 'lucide-react'
import { useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import type { AliasStatus, VmTool } from '../api'

export function VersionRow({
  tool,
  version,
  isDefault,
  aliases,
  updateVersion,
  busy,
  onSetDefault,
  onUpdate,
  onAddAlias,
  onEditAlias,
  onRemoveAlias,
  onRemoveVersion,
}: {
  tool: VmTool
  version: string
  isDefault: boolean
  aliases: AliasStatus[]
  updateVersion?: string | null
  busy: boolean
  onSetDefault: () => void
  onUpdate?: () => void
  onAddAlias: () => void
  onEditAlias: (alias: AliasStatus) => void
  onRemoveAlias: (name: string) => void
  onRemoveVersion: () => void
}) {
  const [copied, setCopied] = useState<string | null>(null)
  const fallbackCmd = isDefault ? tool : `olsc run ${tool}@${version} -- ${tool}`

  const copyName = (name: string) => {
    void navigator.clipboard.writeText(name).then(() => {
      setCopied(name)
      setTimeout(() => setCopied((prev) => (prev === name ? null : prev)), 1500)
    })
  }

  return (
    <div
      className={cn(
        'flex flex-wrap items-center justify-between gap-3 rounded-xl border px-4 py-3 transition-colors',
        isDefault
          ? 'border-primary/40 bg-primary/5 shadow-xs'
          : 'border-border/80 bg-card/80 hover:border-border hover:bg-card',
      )}
    >
      <div className="flex min-w-0 flex-wrap items-center gap-2.5">
        <span className="min-w-24 shrink-0 font-mono text-sm font-semibold tracking-tight text-foreground">
          {version}
        </span>

        {isDefault && (
          <Badge variant="success" className="gap-1 px-2 py-0.5 text-[11px]">
            <Check className="size-3" />
            Default
          </Badge>
        )}

        {aliases.length === 0 && (
          <div
            className="inline-flex items-center gap-2 rounded-full border border-dashed border-border/80 bg-muted/40 px-2.5 py-1 text-[11px] text-muted-foreground"
            title={
              isDefault
                ? `Default command on PATH: ${fallbackCmd}`
                : `No alias set — run this version with: ${fallbackCmd}`
            }
          >
            <span className="font-mono">{fallbackCmd}</span>
            <button
              type="button"
              onClick={() => copyName(fallbackCmd)}
              aria-label={`Copy ${fallbackCmd}`}
              title={`Copy ${fallbackCmd}`}
              className="rounded p-0.5 text-primary/80 transition-colors hover:bg-primary/15 hover:text-primary"
            >
              {copied === fallbackCmd ? (
                <Check className="size-3 text-success" />
              ) : (
                <Copy className="size-3" />
              )}
            </button>
          </div>
        )}

        {aliases.map((a) => (
          <div
            key={a.name}
            className={cn(
              'inline-flex items-center gap-2 rounded-full border px-2.5 py-1 text-xs',
              a.broken
                ? 'border-destructive/50 bg-destructive/10 text-destructive'
                : 'border-border bg-muted/60 text-foreground',
            )}
            title={a.warning ?? (a.broken ? 'Target folder is missing' : `Command alias: ${a.name}`)}
          >
            <button
              type="button"
              className="font-mono font-medium hover:underline"
              onClick={() => onEditAlias(a)}
              aria-label={`Edit command name ${a.name}`}
            >
              {a.name}
            </button>
            <span className="flex items-center gap-1.5 border-l border-border/70 pl-1.5">
              <button
                type="button"
                onClick={() => copyName(a.name)}
                aria-label={`Copy ${a.name}`}
                title={`Copy ${a.name}`}
                className="rounded p-0.5 text-primary/80 transition-colors hover:bg-primary/15 hover:text-primary"
              >
                {copied === a.name ? (
                  <Check className="size-3 text-success" />
                ) : (
                  <Copy className="size-3" />
                )}
              </button>
              {a.broken && (
                <button
                  type="button"
                  onClick={() => onEditAlias(a)}
                  aria-label={`Repair ${a.name}`}
                  title="Repair alias"
                  className="rounded p-0.5 text-warning transition-colors hover:bg-warning/15"
                >
                  <Wrench className="size-3" />
                </button>
              )}
              <button
                type="button"
                onClick={() => onRemoveAlias(a.name)}
                aria-label={`Remove alias ${a.name}`}
                title="Remove command name"
                className="rounded p-0.5 text-destructive/80 transition-colors hover:bg-destructive/15 hover:text-destructive"
              >
                <X className="size-3" />
              </button>
            </span>
          </div>
        ))}
      </div>

      <div className="flex items-center gap-1.5">
        {updateVersion && onUpdate && (
          <Button
            size="sm"
            variant="outline"
            onClick={onUpdate}
            disabled={busy}
            className="h-8 gap-1.5 rounded-lg border-primary/40 bg-primary/10 text-xs font-medium text-primary hover:bg-primary hover:text-primary-foreground"
            title={`Download ${updateVersion}, move default/aliases over, and remove ${version}`}
          >
            <ArrowUpCircle className="size-3.5" />
            Update to {updateVersion}
          </Button>
        )}
        {!isDefault && (
          <Button
            size="sm"
            variant="outline"
            onClick={onSetDefault}
            disabled={busy}
            className="h-8 rounded-lg text-xs font-medium hover:border-primary hover:bg-primary hover:text-primary-foreground"
            title="Set as the default version used by plain php / node / python commands."
          >
            Set as default
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          onClick={onAddAlias}
          disabled={busy}
          className="h-8 rounded-lg px-2.5 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
          title="Add a custom command name (e.g. php83, node18, py311)"
        >
          <Plus className="size-3.5" />
          Alias
        </Button>
        <Button
          size="sm"
          variant="ghost"
          onClick={onRemoveVersion}
          disabled={busy || isDefault}
          className="h-8 w-8 rounded-lg p-0 text-destructive/80 hover:bg-destructive/15 hover:text-destructive disabled:text-muted-foreground disabled:opacity-35"
          title={
            isDefault
              ? 'Set another version as default before removing this one.'
              : `Remove ${version}`
          }
          aria-label={`Remove ${version}`}
        >
          <Trash2 className="size-3.5" />
        </Button>
      </div>
    </div>
  )
}
