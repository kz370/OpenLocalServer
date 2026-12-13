import { ArrowUpCircle, Check, Copy, Plus, Trash2, Wrench, X } from 'lucide-react'
import { useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import type { AliasStatus, VmTool } from '../api'

function shortVersion(tool: VmTool, version: string): string {
  const parts = version.replace(/^v/, '').split('.')
  if (tool === 'node') return parts[0] || version
  return parts.length >= 2 ? `${parts[0]}.${parts[1]}` : version
}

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
  const fallbackCmd = isDefault ? tool : `olsc ${tool}@${shortVersion(tool, version)}`

  const copyName = (name: string) => {
    void navigator.clipboard.writeText(name).then(() => {
      setCopied(name)
      setTimeout(() => setCopied((prev) => (prev === name ? null : prev)), 1500)
    })
  }

  return (
    <div
      className={cn(
        'flex flex-wrap items-center gap-x-3 gap-y-1.5 px-3 py-2 text-xs transition-colors sm:flex-nowrap',
        isDefault ? 'bg-primary/8 hover:bg-primary/12' : 'hover:bg-muted/40',
      )}
    >
      <div className="flex w-36 shrink-0 items-center gap-2">
        <span className="font-mono text-[13px] font-semibold tracking-tight text-foreground">
          {version}
        </span>

        {isDefault && (
          <Badge variant="success" className="gap-1 px-1.5 py-0 text-[10px]">
            <Check className="size-2.5" />
            Default
          </Badge>
        )}
      </div>

      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
        {aliases.length === 0 && (
          <div
            className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-dashed border-border/70 bg-muted/30 px-2 py-0.5 text-[11px] text-muted-foreground"
            title={
              isDefault
                ? `Default command on PATH: ${fallbackCmd}`
                : `No alias set — run this version with: ${fallbackCmd}`
            }
          >
            <span className="truncate font-mono">{fallbackCmd}</span>
            <button
              type="button"
              onClick={() => copyName(fallbackCmd)}
              aria-label={`Copy ${fallbackCmd}`}
              title={`Copy ${fallbackCmd}`}
              className="shrink-0 rounded p-0.5 text-primary/80 transition-colors hover:bg-primary/15 hover:text-primary"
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
              'inline-flex items-center gap-1.5 rounded-md border px-2 py-0.5 text-[11px]',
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
            <span className="flex items-center gap-1 border-l border-border/70 pl-1">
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

      <div className="flex shrink-0 items-center justify-end gap-1">
        {updateVersion && onUpdate && (
          <Button
            size="sm"
            variant="outline"
            onClick={onUpdate}
            disabled={busy}
            className="h-7 gap-1 rounded-md border-primary/40 bg-primary/10 px-2 text-[11px] font-medium text-primary hover:bg-primary hover:text-primary-foreground"
            title={`Download ${updateVersion}, move default/aliases over, and remove ${version}`}
          >
            <ArrowUpCircle className="size-3" />
            Update {updateVersion}
          </Button>
        )}
        {!isDefault && (
          <Button
            size="sm"
            variant="outline"
            onClick={onSetDefault}
            disabled={busy}
            className="h-7 rounded-md px-2.5 text-[11px] font-medium hover:border-primary hover:bg-primary hover:text-primary-foreground"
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
          className="h-7 gap-1 rounded-md px-2 text-[11px] text-muted-foreground hover:bg-accent hover:text-foreground"
          title="Add a custom command name (e.g. php83, node18, py311)"
        >
          <Plus className="size-3" />
          Alias
        </Button>
        <Button
          size="sm"
          variant="ghost"
          onClick={onRemoveVersion}
          disabled={busy || isDefault}
          className="h-7 w-7 rounded-md p-0 text-destructive/80 hover:bg-destructive/15 hover:text-destructive disabled:text-muted-foreground disabled:opacity-35"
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
