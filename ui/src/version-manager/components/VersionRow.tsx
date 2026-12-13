import { Check, Copy, Plus, Trash2, Wrench, X } from 'lucide-react'
import { useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import type { AliasStatus } from '../api'

export function VersionRow({
  version,
  isDefault,
  aliases,
  busy,
  onSetDefault,
  onAddAlias,
  onEditAlias,
  onRemoveAlias,
  onRemoveVersion,
}: {
  version: string
  isDefault: boolean
  aliases: AliasStatus[]
  busy: boolean
  onSetDefault: () => void
  onAddAlias: () => void
  onEditAlias: (alias: AliasStatus) => void
  onRemoveAlias: (name: string) => void
  onRemoveVersion: () => void
}) {
  const [copied, setCopied] = useState<string | null>(null)

  const copyName = (name: string) => {
    void navigator.clipboard.writeText(name).then(() => {
      setCopied(name)
      setTimeout(() => setCopied((prev) => (prev === name ? null : prev)), 1500)
    })
  }

  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border bg-card px-4 py-3">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <span className="font-mono text-sm font-semibold">{version}</span>
        {isDefault && <Badge variant="success">Default</Badge>}

        {aliases.map((a) => (
          <div
            key={a.name}
            className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs ${
              a.broken
                ? 'border-destructive/50 bg-destructive/10 text-destructive'
                : 'border-border bg-muted/60 text-foreground'
            }`}
            title={a.warning ?? (a.broken ? 'Target folder is missing' : `Command alias: ${a.name}`)}
          >
            <button
              type="button"
              className="font-mono hover:underline"
              onClick={() => onEditAlias(a)}
              aria-label={`Edit command name ${a.name}`}
            >
              {a.name}
            </button>
            <button
              type="button"
              onClick={() => copyName(a.name)}
              aria-label={`Copy ${a.name}`}
              title={`Copy ${a.name}`}
              className="opacity-70 hover:opacity-100"
            >
              {copied === a.name ? <Check className="size-3" /> : <Copy className="size-3" />}
            </button>
            {a.broken && (
              <button
                type="button"
                onClick={() => onEditAlias(a)}
                aria-label={`Repair ${a.name}`}
                title="Repair alias"
                className="opacity-80 hover:opacity-100"
              >
                <Wrench className="size-3" />
              </button>
            )}
            <button
              type="button"
              onClick={() => onRemoveAlias(a.name)}
              aria-label={`Remove alias ${a.name}`}
              title="Remove command name"
              className="opacity-70 hover:opacity-100"
            >
              <X className="size-3" />
            </button>
          </div>
        ))}
      </div>

      <div className="flex items-center gap-2">
        {!isDefault && (
          <Button
            size="sm"
            onClick={onSetDefault}
            disabled={busy}
            title="Plain php / node / python in any new terminal will run this version."
          >
            Set as default
          </Button>
        )}
        <Button size="sm" variant="outline" onClick={onAddAlias} disabled={busy}>
          <Plus className="size-3.5" />
          Command name
        </Button>
        <Button
          size="sm"
          variant="outline"
          onClick={onRemoveVersion}
          disabled={busy || isDefault}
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
