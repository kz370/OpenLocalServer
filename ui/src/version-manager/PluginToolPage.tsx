import { Check, Download, Trash2 } from 'lucide-react'

import { TechTile } from '@/components/TechIcon'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import type { VmRuntimeEntry } from './api'
import { CommandUsageCard } from './components/CommandUsageCard'

export function PluginToolPage({
  entry,
  busy,
  onInstall,
  onRemove,
  onToast,
}: {
  entry: VmRuntimeEntry
  busy: boolean
  onInstall: (version: string) => void
  onRemove: (version: string) => void
  onToast?: (msg: string) => void
}) {
  const installedSet = new Set(entry.installed)

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 items-center gap-3 border-b border-border/60 bg-background/95 px-6 py-4 backdrop-blur-md">
        <TechTile id={entry.id} className="size-10" />
        <div>
          <div className="flex items-center gap-2">
            <h1 className="text-xl font-semibold tracking-tight text-foreground">{entry.name}</h1>
            <Badge variant="outline" className="text-[10px]">
              {entry.source} plugin
            </Badge>
          </div>
          <p className="text-sm text-muted-foreground">{entry.description}</p>
        </div>
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6">
        <CommandUsageCard
          entry={entry}
          installedVersion={entry.installed[0]}
          onToast={onToast}
        />

      <section className="space-y-2.5">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
          Versions in YAML manifest ({entry.versions.length})
        </h2>
        <div className="space-y-2">
          {entry.versions.map((ver) => {
            const installed = installedSet.has(ver)
            return (
              <div
                key={ver}
                className={`flex items-center justify-between gap-4 rounded-xl border px-4 py-3 ${
                  installed
                    ? 'border-primary/40 bg-primary/5'
                    : 'border-border/80 bg-card/80 hover:border-border hover:bg-card'
                }`}
              >
                <div className="flex items-center gap-2.5">
                  <span className="min-w-24 font-mono text-sm font-semibold">{ver}</span>
                  {installed && (
                    <Badge variant="success" className="gap-1 px-2 py-0.5 text-[11px]">
                      <Check className="size-3" />
                      Installed
                    </Badge>
                  )}
                </div>

                {installed ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => onRemove(ver)}
                    aria-label={`Remove ${entry.name} ${ver}`}
                    className="h-8 w-8 rounded-lg p-0 text-destructive/80 hover:bg-destructive/15 hover:text-destructive"
                  >
                    <Trash2 className="size-3.5" />
                  </Button>
                ) : (
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={() => onInstall(ver)}
                    className="h-8 rounded-lg text-xs"
                  >
                    <Download className="size-3.5" />
                    Install
                  </Button>
                )}
              </div>
            )
          })}
        </div>
      </section>
      </div>
    </div>
  )
}
