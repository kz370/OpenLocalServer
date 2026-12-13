import { ArrowUpCircle, Check, Download, Info, RefreshCw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { TechTile } from '@/components/TechIcon'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  filterLatestPatchPerBranch,
  findPatchUpdates,
  parseDiagnostic,
  vmApi,
  type Diagnostic,
  type ToolListResponse,
  type VmRuntimeEntry,
  type VmTool,
} from './api'
import { CommandUsageCard } from './components/CommandUsageCard'
import { InstallProgress, type ActiveInstall } from './components/InstallProgress'

export function OlsToolPage({
  entry,
  activeInstalls,
  busy,
  onError,
  onToast,
  onPauseToggle,
  onCancelInstall,
}: {
  entry: VmRuntimeEntry
  activeInstalls: Record<string, ActiveInstall>
  busy: boolean
  onError: (d: Diagnostic) => void
  onToast: (msg: string) => void
  onPauseToggle: (id: string, version: string, paused: boolean) => void
  onCancelInstall: (id: string, version: string) => void
}) {
  const [data, setData] = useState<ToolListResponse | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const [search, setSearch] = useState('')
  const [catalogNote, setCatalogNote] = useState<string | null>(null)

  const load = useCallback(async () => {
    try {
      const res = await vmApi.list(entry.id as VmTool)
      setData(res)
    } catch (err) {
      onError(parseDiagnostic(err))
    }
  }, [entry.id, onError])

  const refresh = useCallback(async () => {
    setRefreshing(true)
    try {
      await vmApi.refresh(entry.id as VmTool)
      setCatalogNote(null)
      await load()
    } catch (err) {
      const diag = parseDiagnostic(err)
      if (diag.cause.includes('Online version lists are not available')) {
        setCatalogNote(
          `Shows built-in OLS catalog versions (online release feed is not available for ${entry.name}).`,
        )
      } else {
        onError(diag)
      }
    } finally {
      setRefreshing(false)
    }
  }, [entry.id, entry.name, load, onError])

  useEffect(() => {
    setCatalogNote(null)
    void load().then(() => void refresh())
  }, [entry.id]) // eslint-disable-line react-hooks/exhaustive-deps

  const installed = data?.installed ?? entry.installed
  const allAvail = data?.available ?? []
  const patchUpdates = findPatchUpdates('php', installed, allAvail)
  const updateTargets = new Set(Object.values(patchUpdates))
  const pendingUpdates = Object.entries(patchUpdates)
  const available = search.trim()
    ? allAvail.filter((v) => v.toLowerCase().includes(search.trim().toLowerCase()))
    : filterLatestPatchPerBranch('php', allAvail).filter((v) => !updateTargets.has(v))

  const startInstall = (ver: string, isUpdate = false) => {
    void vmApi
      .install(entry.id as VmTool, ver)
      .then(() =>
        onToast(
          isUpdate
            ? `Started updating ${entry.name} to ${ver}.`
            : `Started installing ${entry.name} ${ver}.`,
        ),
      )
      .catch((e) => onError(parseDiagnostic(e)))
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-border/60 bg-background/95 px-6 py-4 backdrop-blur-md">
        <div className="flex items-center gap-3">
          <TechTile id={entry.id} className="size-10" />
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-xl font-semibold tracking-tight text-foreground">{entry.name}</h1>
              <Badge variant="outline" className="text-[10px]">
                OLS-managed
              </Badge>
            </div>
            <p className="text-sm text-muted-foreground">{entry.description}</p>
          </div>
        </div>
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6">
        <CommandUsageCard
          entry={entry}
          installedVersion={installed[0]}
          onToast={onToast}
        />

      <section className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            Installed ({installed.length})
          </h2>
          {pendingUpdates.length > 0 && (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              className="h-7 gap-1.5 rounded-md border-primary/40 bg-primary/10 px-2.5 text-[11px] font-medium text-primary hover:bg-primary hover:text-primary-foreground"
              onClick={() => {
                for (const [, targetVer] of pendingUpdates) {
                  startInstall(targetVer, true)
                }
              }}
            >
              <ArrowUpCircle className="size-3.5" />
              Update all ({pendingUpdates.length})
            </Button>
          )}
        </div>
        {installed.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border bg-card/50 px-4 py-5 text-center text-xs text-muted-foreground">
            No {entry.name} versions installed yet.
          </div>
        ) : (
          <div className="divide-y divide-border/60 overflow-hidden rounded-xl border border-border/80 bg-card/60">
            <div className="hidden items-center gap-3 bg-muted/40 px-3 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-muted-foreground sm:flex">
              <span className="w-36 shrink-0">Version</span>
              <span className="min-w-0 flex-1">Status</span>
              <span className="shrink-0 text-right">Actions</span>
            </div>
            {installed.map((ver) => {
              const updateVer = patchUpdates[ver] ?? null
              const updateActive = updateVer ? activeInstalls[`${entry.id}@${updateVer}`] : undefined
              if (updateActive && updateVer) {
                return (
                  <div key={ver} className="p-2">
                    <InstallProgress
                      version={ver}
                      targetVersion={updateVer}
                      install={updateActive}
                      onPauseToggle={() =>
                        onPauseToggle(entry.id, updateVer, updateActive.state !== 'paused')
                      }
                      onCancel={() => onCancelInstall(entry.id, updateVer)}
                    />
                  </div>
                )
              }
              return (
                <div
                  key={ver}
                  className="flex flex-wrap items-center gap-x-3 gap-y-1.5 bg-primary/5 px-3 py-2 text-xs transition-colors hover:bg-primary/10 sm:flex-nowrap"
                >
                  <div className="flex w-36 shrink-0 items-center gap-2">
                    <span className="font-mono text-[13px] font-semibold tracking-tight text-foreground">
                      {ver}
                    </span>
                  </div>
                  <div className="flex min-w-0 flex-1 items-center gap-2">
                    <Badge variant="success" className="gap-1 px-1.5 py-0 text-[10px]">
                      <Check className="size-2.5" />
                      Installed
                    </Badge>
                    {updateVer && (
                      <span className="text-[11px] text-muted-foreground">
                        Patch {updateVer} available
                      </span>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center justify-end gap-1">
                    {updateVer && (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={busy}
                        onClick={() => startInstall(updateVer, true)}
                        className="h-7 gap-1 rounded-md border-primary/40 bg-primary/10 px-2.5 text-[11px] font-medium text-primary hover:bg-primary hover:text-primary-foreground"
                        title={`Install patch version ${updateVer}`}
                      >
                        <ArrowUpCircle className="size-3" />
                        Update {updateVer}
                      </Button>
                    )}
                  </div>
                </div>
              )
            })}
          </div>
        )}
      </section>

      <section className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            Available ({available.length})
          </h2>
          <div className="flex items-center gap-2">
            <Input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filter versions…"
              className="h-8 w-44 text-xs"
            />
            <Button size="sm" variant="outline" onClick={() => void refresh()} disabled={refreshing || busy}>
              <RefreshCw className={`size-3.5 ${refreshing ? 'animate-spin' : ''}`} />
              Refresh
            </Button>
          </div>
        </div>

        {catalogNote && (
          <div className="flex items-center gap-2 rounded-lg border border-border/70 bg-muted/40 px-3 py-2 text-xs text-muted-foreground">
            <Info className="size-3.5 shrink-0" />
            <span>{catalogNote}</span>
          </div>
        )}

        {available.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border bg-card/50 px-4 py-5 text-center text-xs text-muted-foreground">
            {refreshing
              ? `Loading ${entry.name} versions…`
              : pendingUpdates.length > 0
                ? 'All newer patches are shown in Installed above.'
                : 'No additional versions found.'}
          </div>
        ) : (
          <div className="max-h-72 divide-y divide-border/60 overflow-y-auto rounded-xl border border-border/80 bg-card/60">
            {available.slice(0, 60).map((ver) => {
              const active = activeInstalls[`${entry.id}@${ver}`]
              if (active) {
                return (
                  <div key={ver} className="p-2">
                    <InstallProgress
                      version={ver}
                      install={active}
                      onPauseToggle={() =>
                        onPauseToggle(entry.id, ver, active.state !== 'paused')
                      }
                      onCancel={() => onCancelInstall(entry.id, ver)}
                    />
                  </div>
                )
              }
              return (
                <div
                  key={ver}
                  className="flex items-center justify-between gap-4 px-3 py-2 transition-colors hover:bg-muted/40"
                >
                  <span className="min-w-24 font-mono text-[13px] font-semibold tracking-tight">
                    {ver}
                  </span>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    className="h-7 rounded-md px-2.5 text-[11px]"
                    onClick={() => startInstall(ver, false)}
                  >
                    <Download className="size-3.5" />
                    Install
                  </Button>
                </div>
              )
            })}
          </div>
        )}
      </section>
      </div>
    </div>
  )
}
