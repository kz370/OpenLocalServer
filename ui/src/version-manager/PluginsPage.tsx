import { Code2, Plus, Search, Trash2, X } from 'lucide-react'
import { useLayoutEffect, useRef, useState } from 'react'

import { TechTile } from '@/components/TechIcon'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { usePresence } from '@/lib/hooks'
import type { VmRuntimeEntry } from './api'

export function PluginsPage({
  entries,
  busy,
  onToggleEnabled,
  onOpenAdd,
  onRequestRemove,
}: {
  entries: VmRuntimeEntry[]
  busy: boolean
  onToggleEnabled: (id: string, enabled: boolean) => void
  onOpenAdd: () => void
  onRequestRemove: (entry: VmRuntimeEntry) => void
}) {
  const [viewingYaml, setViewingYaml] = useState<VmRuntimeEntry | null>(null)
  const [search, setSearch] = useState('')
  const yamlPresence = usePresence(!!viewingYaml)
  const lastYamlRef = useRef<VmRuntimeEntry | null>(null)
  if (viewingYaml) lastYamlRef.current = viewingYaml
  const yamlEntry = viewingYaml ?? lastYamlRef.current
  const rowRefs = useRef<Map<string, HTMLDivElement>>(new Map())
  const prevTops = useRef<Map<string, number>>(new Map())

  const orderKey = entries.map((e) => `${e.id}:${e.enabled ? 1 : 0}`).join('|')

  useLayoutEffect(() => {
    const nextTops = new Map<string, number>()
    const moved: { el: HTMLDivElement; dy: number }[] = []

    rowRefs.current.forEach((el, id) => {
      const top = el.getBoundingClientRect().top
      nextTops.set(id, top)
      const prev = prevTops.current.get(id)
      if (prev !== undefined) {
        const dy = prev - top
        if (Math.abs(dy) > 1) {
          moved.push({ el, dy })
        }
      }
    })

    prevTops.current = nextTops

    if (moved.length === 0) return

    for (const { el, dy } of moved) {
      el.style.transition = 'none'
      el.style.transform = `translate3d(0, ${dy}px, 0)`
      el.style.zIndex = '1'
      el.style.position = 'relative'
    }

    const frame = requestAnimationFrame(() => {
      for (const { el } of moved) {
        el.style.transition = 'transform 280ms cubic-bezier(0.22, 1, 0.36, 1)'
        el.style.transform = 'translate3d(0, 0, 0)'
      }
    })

    const cleanup = window.setTimeout(() => {
      for (const { el } of moved) {
        el.style.transition = ''
        el.style.transform = ''
        el.style.zIndex = ''
        el.style.position = ''
      }
    }, 320)

    return () => {
      cancelAnimationFrame(frame)
      window.clearTimeout(cleanup)
    }
  }, [orderKey])

  const q = search.trim().toLowerCase()
  const visibleEntries = q
    ? entries.filter(
        (e) =>
          e.name.toLowerCase().includes(q) ||
          e.id.toLowerCase().includes(q) ||
          e.source.toLowerCase().includes(q) ||
          e.description.toLowerCase().includes(q),
      )
    : entries

  const core = visibleEntries.filter((e) => e.source === 'core')
  const olsTools = visibleEntries.filter((e) => e.source === 'ols')
  const official = visibleEntries.filter((e) => e.source === 'official')
  const custom = visibleEntries.filter((e) => e.source === 'custom' || e.source === 'local')

  const renderSection = (
    title: string,
    subtitle: string,
    list: VmRuntimeEntry[],
    emptyAction?: { text: string; buttonLabel: string; onClick: () => void },
  ) => (
    <section className="space-y-2.5">
      <div>
        <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
          {title} ({list.length})
        </h2>
        <p className="text-xs text-muted-foreground/80">{subtitle}</p>
      </div>
      {list.length === 0 ? (
        emptyAction ? (
          <button
            type="button"
            disabled={busy}
            onClick={emptyAction.onClick}
            className="flex w-full flex-col items-center justify-center gap-2.5 rounded-xl border border-dashed border-border bg-card/50 px-4 py-6 text-center text-xs text-muted-foreground transition-colors hover:border-primary/50 hover:bg-card disabled:opacity-50"
          >
            <span>{emptyAction.text}</span>
            <span className="inline-flex items-center gap-1.5 rounded-lg border border-border bg-background/80 px-3 py-1.5 text-xs font-medium text-foreground shadow-sm">
              <Plus className="size-3.5 text-primary" />
              {emptyAction.buttonLabel}
            </span>
          </button>
        ) : (
          <div className="rounded-xl border border-dashed border-border bg-card/50 px-4 py-5 text-center text-xs text-muted-foreground" />
        )
      ) : (
        <div className="space-y-2">
          {[...list]
            .sort((a, b) => Number(b.enabled) - Number(a.enabled))
            .map((entry) => (
            <div
              key={entry.id}
              ref={(node) => {
                if (node) rowRefs.current.set(entry.id, node)
                else rowRefs.current.delete(entry.id)
              }}
              className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border/80 bg-card/80 px-4 py-3 transition-colors will-change-transform hover:border-border hover:bg-card"
            >
              <div className="flex min-w-0 flex-1 items-center gap-3">
                <TechTile id={entry.id} className="size-9" />
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-sm font-semibold text-foreground">{entry.name}</span>
                    {entry.versions.length > 0 && (
                      <span className="font-mono text-[11px] text-muted-foreground">
                        {entry.versions.length} version{entry.versions.length === 1 ? '' : 's'}
                      </span>
                    )}
                  </div>
                  <p className="truncate text-xs text-muted-foreground">{entry.description}</p>
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-2">
                <span className="flex w-16 justify-end">
                  <Badge variant="outline" className="px-1.5 py-0 text-[10px]">
                    {entry.source}
                  </Badge>
                </span>
                <span className="flex w-20 justify-end">
                  {entry.installed.length > 0 && (
                    <Badge variant="success" className="px-1.5 py-0 text-[10px] tabular-nums">
                      {entry.installed.length} installed
                    </Badge>
                  )}
                </span>
                {entry.raw_yaml && (
                  <Button
                    size="sm"
                    variant="ghost"
                    className="h-8 gap-1 rounded-lg px-2.5 text-xs text-muted-foreground"
                    onClick={() => setViewingYaml(entry)}
                    title="Inspect YAML manifest"
                  >
                    <Code2 className="size-3.5" />
                    YAML
                  </Button>
                )}
                {entry.removable && (
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => onRequestRemove(entry)}
                    title={`Remove custom plugin ${entry.name}`}
                    aria-label={`Remove ${entry.name}`}
                    className="h-8 w-8 rounded-lg p-0 text-destructive/80 hover:bg-destructive/15 hover:text-destructive"
                  >
                    <Trash2 className="size-3.5" />
                  </Button>
                )}
                <Switch
                  checked={entry.enabled}
                  disabled={busy}
                  label={`Enable ${entry.name}`}
                  onChange={(next) => onToggleEnabled(entry.id, next)}
                />
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  )

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-border/60 bg-background/95 px-6 py-4 backdrop-blur-md">
        <div className="min-w-0 flex-1">
          <h1 className="text-xl font-semibold tracking-tight text-foreground">
            Runtimes &amp; Plugins
          </h1>
          <p className="text-sm text-muted-foreground">
            Enable or disable runtimes shown in the sidebar, or add custom YAML plugins for Go,
            Flutter, DB CLIs, and more.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <div className="relative">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search runtimes & plugins…"
              aria-label="Search runtimes and plugins"
              className="h-8 w-52 pl-8 pr-7 text-xs"
            />
            {search && (
              <button
                type="button"
                aria-label="Clear search"
                onClick={() => setSearch('')}
                className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-0.5 text-muted-foreground hover:text-foreground"
              >
                <X className="size-3" />
              </button>
            )}
          </div>
          <Button size="sm" onClick={onOpenAdd} disabled={busy} className="h-8 gap-1.5 rounded-lg">
            <Plus className="size-3.5" />
            Add runtime
          </Button>
        </div>
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-6">

      {q && visibleEntries.length === 0 ? (
        <div className="rounded-xl border border-dashed border-border bg-card/50 px-4 py-8 text-center text-xs text-muted-foreground">
          No runtimes or plugins match &ldquo;{search.trim()}&rdquo;.
        </div>
      ) : (
        <>
          {(!q || core.length > 0) && renderSection(
            'Built-in runtimes',
            'Managed natively with automatic downloads, PATH junctions, and aliases.',
            core,
          )}
          {(!q || olsTools.length > 0) && renderSection(
            'OLS-managed CLI & server tools',
            'Already managed by OLS with online release feeds and SHA-256 verification.',
            olsTools,
          )}
          {(!q || official.length > 0) && renderSection(
            'Official YAML plugins',
            'Curated single-version manifests shipped with OLS (SHA-256 verified).',
            official,
          )}
          {(!q || custom.length > 0) && renderSection(
            'Custom runtimes & plugins',
            'Added via Form, Local folder, or YAML. Duplicate IDs are prevented automatically.',
            custom,
            {
              text: 'No custom runtimes yet. Click here to add one with a form, local folder, or YAML.',
              buttonLabel: 'Add runtime',
              onClick: onOpenAdd,
            },
          )}
        </>
      )}

      </div>

      {yamlPresence.mounted && yamlEntry && (
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
          <div
            data-state={yamlPresence.state}
            className="modal-backdrop absolute inset-0 bg-black/65 backdrop-blur-sm"
            onClick={() => setViewingYaml(null)}
          />
          <div
            data-state={yamlPresence.state}
            role="dialog"
            aria-modal="true"
            style={{ backgroundColor: 'var(--dialog-surface, var(--card))' }}
            className="modal-panel relative flex max-h-[85vh] w-full max-w-2xl flex-col rounded-xl border border-border p-5 text-card-foreground shadow-2xl"
          >
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-base font-semibold">{yamlEntry.name} — YAML manifest</h2>
              <button
                type="button"
                aria-label="Close"
                onClick={() => setViewingYaml(null)}
                className="rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <X className="size-4" />
              </button>
            </div>
            <pre
              style={{ backgroundColor: 'var(--dialog-card, var(--background))' }}
              className="min-h-0 flex-1 overflow-auto rounded-lg border border-border p-3 font-mono text-xs text-foreground"
            >
              {yamlEntry.raw_yaml}
            </pre>
          </div>
        </div>
      )}
    </div>
  )
}
