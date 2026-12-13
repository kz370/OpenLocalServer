import { Check, Copy, Terminal } from 'lucide-react'
import { useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import type { VmRuntimeEntry } from '../api'
import { getToolUsage } from '../toolUsage'

export function CommandUsageCard({
  entry,
  installedVersion,
  onToast,
}: {
  entry: VmRuntimeEntry
  installedVersion?: string
  onToast?: (msg: string) => void
}) {
  const usage = getToolUsage(entry)
  const [copiedCmd, setCopiedCmd] = useState<string | null>(null)

  const copy = (cmd: string) => {
    void navigator.clipboard?.writeText(cmd).then(() => {
      setCopiedCmd(cmd)
      onToast?.(`Copied: ${cmd}`)
      window.setTimeout(() => {
        setCopiedCmd((cur) => (cur === cmd ? null : cur))
      }, 1500)
    })
  }

  const note = installedVersion
    ? usage.note.replace(/<version>/g, installedVersion)
    : usage.note

  return (
    <section className="space-y-2.5 rounded-xl border border-border/80 bg-card/60 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Terminal className="size-4 text-primary" />
          <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            How to use commands
          </h2>
        </div>
        <Badge variant="outline" className="font-mono text-[11px]">
          {usage.exe}
        </Badge>
      </div>

      <p className="text-xs text-muted-foreground">{note}</p>

      <div className="space-y-1.5">
        {usage.commands.map((item) => {
          const isCopied = copiedCmd === item.cmd
          return (
            <div
              key={item.cmd}
              className="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-background/70 px-3 py-2"
            >
              <div className="flex min-w-0 flex-1 flex-col gap-0.5 sm:flex-row sm:items-center sm:gap-3">
                <span className="w-32 shrink-0 text-[11px] font-medium text-muted-foreground">
                  {item.label}
                </span>
                <code className="truncate font-mono text-xs text-foreground">{item.cmd}</code>
              </div>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => copy(item.cmd)}
                aria-label={`Copy ${item.cmd}`}
                className="h-7 shrink-0 gap-1 rounded-md px-2 text-xs text-muted-foreground hover:text-foreground"
              >
                {isCopied ? (
                  <Check className="size-3.5 text-emerald-500" />
                ) : (
                  <Copy className="size-3.5" />
                )}
                {isCopied ? 'Copied' : 'Copy'}
              </Button>
            </div>
          )
        })}
      </div>
    </section>
  )
}
