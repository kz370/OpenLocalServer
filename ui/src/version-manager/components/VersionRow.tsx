import { ArrowUpCircle, Check, Copy, Loader2, Pencil, Sparkles, Trash2, Wrench, X } from 'lucide-react'
import { useState } from 'react'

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
  isLatestInBranch = true,
  pendingRemoval = false,
  supersededBy,
  aliases,
  updateVersion,
  autoAliasName,
  busy,
  rowBusy = false,
  onSetDefault,
  onUpdate,
  onAutoAlias,
  onAddAlias,
  onEditAlias,
  onRemoveAlias,
  onRemoveVersion,
}: {
  tool: VmTool
  version: string
  isDefault: boolean
  isLatestInBranch?: boolean
  pendingRemoval?: boolean
  supersededBy?: string | null
  aliases: AliasStatus[]
  updateVersion?: string | null
  autoAliasName?: string
  busy: boolean
  rowBusy?: boolean
  onSetDefault: () => void
  onUpdate?: () => void
  onAutoAlias: () => void
  onAddAlias: () => void
  onEditAlias: (alias: AliasStatus) => void
  onRemoveAlias: (name: string) => void
  onRemoveVersion: () => void
}) {
  const [copied, setCopied] = useState<string | null>(null)
  const isDisabled = busy || rowBusy
  // The default row always shows the direct plain command (`php`, `node`, `python`)
  // as its primary command; any custom aliases on that row stay visible next to it.
  const primaryAlias = isDefault ? null : aliases[0] ?? null
  const extraAliases = isDefault ? aliases : aliases.slice(1)
  // Only the newest installed patch in a minor line claims `olsc php@8.5`; older patches
  // show their exact version so two rows never look like the same command.
  const fallbackCmd = isDefault
    ? tool
    : isLatestInBranch
      ? `olsc ${tool}@${shortVersion(tool, version)}`
      : `olsc ${tool}@${version}`

  const copyName = (name: string) => {
    void navigator.clipboard.writeText(name).then(() => {
      setCopied(name)
      setTimeout(() => setCopied((prev) => (prev === name ? null : prev)), 1500)
    })
  }

  const openEditor = () => {
    if (isDisabled) return
    if (primaryAlias) {
      onEditAlias(primaryAlias)
    } else {
      onAddAlias()
    }
  }

  return (
    <div
      className={cn(
        'flex flex-wrap items-center gap-x-3 gap-y-1.5 px-3 py-2 text-xs transition-colors sm:flex-nowrap',
        isDefault
          ? 'bg-primary/8 hover:bg-primary/12'
          : pendingRemoval
            ? 'bg-warning/5 opacity-85 hover:bg-warning/10'
            : 'hover:bg-muted/40',
      )}
    >
      <div className="flex w-44 shrink-0 flex-wrap items-center gap-1.5">
        <span className="font-mono text-[13px] font-semibold tracking-tight text-foreground">
          {version}
        </span>
        {pendingRemoval ? (
          <span
            className="rounded border border-warning/40 bg-warning/15 px-1.5 py-0.5 text-[10px] font-medium text-warning"
            title={
              supersededBy
                ? `Replaced by ${supersededBy}. Will be removed automatically once nothing is using it.`
                : 'Will be removed automatically once nothing is using it.'
            }
          >
            Pending removal
          </span>
        ) : !isLatestInBranch && !isDefault ? (
          <span
            className="rounded border border-border/70 bg-muted/60 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground"
            title={
              supersededBy
                ? `Older patch — newer ${supersededBy} is installed in this release line.`
                : 'Older patch in this release line.'
            }
          >
            Older patch
          </span>
        ) : null}
      </div>

      <div
        className={cn(
          'flex min-w-0 flex-1 gap-1.5',
          isDefault ? 'flex-col items-start' : 'flex-wrap items-center',
        )}
      >
        {isDefault && (
          <div
            className="inline-flex h-7 items-center gap-1.5 rounded-md border border-primary/40 bg-primary/10 px-2.5 text-[11px] text-foreground"
            title={`Built-in default command on PATH: ${tool}`}
          >
            <span className="font-mono font-semibold">{tool}</span>
            <button
              type="button"
              onClick={() => copyName(tool)}
              aria-label={`Copy ${tool}`}
              title={`Copy ${tool}`}
              className="cursor-pointer rounded p-0.5 text-muted-foreground transition-colors hover:bg-primary/15 hover:text-primary"
            >
              {copied === tool ? (
                <Check className="size-3 text-success" />
              ) : (
                <Copy className="size-3" />
              )}
            </button>
          </div>
        )}

        {(!isDefault || extraAliases.length === 0) && (
          <div
            className={cn(
              'inline-flex h-7 max-w-full items-center justify-between gap-2 rounded-md border px-2.5 text-[11px]',
              'w-56',
              primaryAlias
                ? primaryAlias.broken
                  ? 'border-destructive/50 bg-destructive/10 text-destructive'
                  : 'border-border/80 bg-muted/45 text-foreground'
                : 'border-dashed border-border/70 bg-muted/25 text-muted-foreground',
            )}
            title={
              primaryAlias
                ? primaryAlias.warning ??
                  (primaryAlias.broken
                    ? 'Target folder is missing — click to edit'
                    : `Command alias: ${primaryAlias.name} (click to edit)`)
                : isDefault
                  ? `Add a custom alias for ${version}`
                  : `No alias set — run with ${fallbackCmd} (click to add alias)`
            }
          >
            <button
              type="button"
              onClick={openEditor}
              disabled={isDisabled}
              className="min-w-0 flex-1 cursor-pointer truncate text-left font-mono font-medium transition-colors hover:text-foreground disabled:cursor-not-allowed disabled:opacity-50"
              aria-label={
                primaryAlias
                  ? `Edit command name ${primaryAlias.name}`
                  : `Add command name for ${version}`
              }
            >
              {primaryAlias ? primaryAlias.name : isDefault ? 'Add alias' : fallbackCmd}
            </button>
            <span className="flex shrink-0 items-center gap-0.5">
              {primaryAlias?.broken && (
                <button
                  type="button"
                  onClick={openEditor}
                  aria-label={`Repair ${primaryAlias.name}`}
                  title="Repair alias"
                  className="cursor-pointer rounded p-1 text-warning transition-colors hover:bg-warning/15"
                >
                  <Wrench className="size-3" />
                </button>
              )}
              <button
                type="button"
                onClick={openEditor}
                disabled={isDisabled}
                aria-label={
                  primaryAlias
                    ? `Edit command name ${primaryAlias.name}`
                    : `Add command name for ${version}`
                }
                title={primaryAlias ? 'Edit alias' : 'Add alias'}
                className="cursor-pointer rounded p-1 text-sky-400 transition-colors hover:bg-sky-500/15 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <Pencil className="size-3" />
              </button>
              {!isDefault && (
                <>
                  <button
                    type="button"
                    onClick={() => copyName(primaryAlias ? primaryAlias.name : fallbackCmd)}
                    aria-label={`Copy ${primaryAlias ? primaryAlias.name : fallbackCmd}`}
                    title={`Copy ${primaryAlias ? primaryAlias.name : fallbackCmd}`}
                    className="cursor-pointer rounded p-1 text-muted-foreground transition-colors hover:bg-primary/15 hover:text-primary"
                  >
                    {(primaryAlias ? copied === primaryAlias.name : copied === fallbackCmd) ? (
                      <Check className="size-3 text-success" />
                    ) : (
                      <Copy className="size-3" />
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => primaryAlias && onRemoveAlias(primaryAlias.name)}
                    disabled={isDisabled || !primaryAlias}
                    aria-label={
                      primaryAlias ? `Remove alias ${primaryAlias.name}` : 'No alias to remove'
                    }
                    title={primaryAlias ? `Remove alias "${primaryAlias.name}"` : 'No alias set'}
                    className="cursor-pointer rounded p-1 text-muted-foreground transition-colors hover:bg-destructive/15 hover:text-destructive disabled:cursor-default disabled:opacity-30 disabled:hover:bg-transparent disabled:hover:text-muted-foreground"
                  >
                    <X className="size-3" />
                  </button>
                </>
              )}
            </span>
          </div>
        )}

        {extraAliases.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5">
            {extraAliases.map((a) => (
              <div
                key={a.name}
                className={cn(
                  'inline-flex h-7 items-center gap-1.5 rounded-md border px-2 text-[11px]',
                  a.broken
                    ? 'border-destructive/50 bg-destructive/10 text-destructive'
                    : 'border-border/80 bg-muted/45 text-foreground',
                )}
                title={a.warning ?? `Command alias: ${a.name} (click to edit)`}
              >
                {a.broken && (
                  <button
                    type="button"
                    onClick={() => onEditAlias(a)}
                    disabled={isDisabled}
                    aria-label={`Repair ${a.name}`}
                    title="Repair alias"
                    className="cursor-pointer rounded p-0.5 text-warning transition-colors hover:bg-warning/15 disabled:opacity-40"
                  >
                    <Wrench className="size-3" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => onEditAlias(a)}
                  disabled={isDisabled}
                  className="cursor-pointer font-mono font-medium hover:underline disabled:opacity-40"
                >
                  {a.name}
                </button>
                <button
                  type="button"
                  onClick={() => onEditAlias(a)}
                  disabled={isDisabled}
                  aria-label={`Edit alias ${a.name}`}
                  title={`Edit alias "${a.name}"`}
                  className="cursor-pointer rounded p-0.5 text-sky-400 transition-colors hover:bg-sky-500/15 disabled:opacity-40"
                >
                  <Pencil className="size-3" />
                </button>
                <button
                  type="button"
                  onClick={() => copyName(a.name)}
                  aria-label={`Copy ${a.name}`}
                  title={`Copy ${a.name}`}
                  className="cursor-pointer rounded p-0.5 text-muted-foreground hover:text-primary"
                >
                  {copied === a.name ? (
                    <Check className="size-3 text-success" />
                  ) : (
                    <Copy className="size-3" />
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => onRemoveAlias(a.name)}
                  aria-label={`Remove alias ${a.name}`}
                  className="cursor-pointer rounded p-0.5 text-muted-foreground hover:text-destructive"
                >
                  <X className="size-3" />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="flex shrink-0 items-center justify-end gap-2">
        {updateVersion && onUpdate && (
          <Button
            size="sm"
            variant="outline"
            onClick={onUpdate}
            disabled={isDisabled}
            className="h-7 gap-1 rounded-md border-primary/40 bg-primary/10 px-2 text-[11px] font-medium text-primary hover:bg-primary hover:text-primary-foreground"
            title={`Download ${updateVersion}, move default/aliases over, and remove ${version}`}
          >
            <ArrowUpCircle className="size-3" />
            Update → {updateVersion}
          </Button>
        )}

        <div className="flex w-24 shrink-0 items-center justify-center">
          {isDefault ? (
            <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-emerald-400">
              <span aria-hidden="true" className="size-1.5 rounded-full bg-emerald-400" />
              Default
            </span>
          ) : (
            <button
              type="button"
              onClick={onSetDefault}
              disabled={isDisabled}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-md px-2 text-[11px] font-medium text-emerald-400 transition-colors hover:bg-emerald-500/10 disabled:cursor-not-allowed disabled:opacity-40"
              title="Set as the default version used by plain php / node / python commands."
            >
              <Check className="size-3" />
              Set default
            </button>
          )}
        </div>

        <button
          type="button"
          onClick={onAutoAlias}
          disabled={isDisabled}
          className="inline-flex h-7 w-24 shrink-0 cursor-pointer items-center justify-center gap-1 rounded-md px-2 text-[11px] font-medium text-amber-400 transition-colors hover:bg-amber-500/10 disabled:cursor-not-allowed disabled:opacity-40"
          title={
            autoAliasName
              ? `Auto-create alias "${autoAliasName}"`
              : 'Auto-create default alias'
          }
        >
          {rowBusy ? <Loader2 className="size-3 animate-spin" /> : <Sparkles className="size-3" />}
          Auto alias
        </button>

        <Button
          size="sm"
          variant="ghost"
          onClick={onRemoveVersion}
          disabled={isDisabled || isDefault}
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
