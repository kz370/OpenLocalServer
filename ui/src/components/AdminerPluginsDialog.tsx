import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { Download, FolderOpen, Loader2, Plus, Search, ShieldCheck, Trash2 } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog } from '@/components/ui/dialog'
import { Input, NumberInput } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { type AdminerPluginEntry, type AdminerPluginsReport, type Diagnostic, runCommand } from '@/core'
import {
  setAdminerShortcutPort,
  setAdminerTitlebarEnabled,
  useAdminerShortcutState,
} from '@/lib/adminerShortcut'
import { confirmAction } from '@/lib/confirm'
import { cn } from '@/lib/utils'

type KindFilter = 'all' | 'plugin' | 'driver' | 'installed'

/** Manage persistent Adminer plugins and driver plugins across Adminer version updates. */
export function AdminerPluginsDialog({
  open,
  layer = 'default',
  onClose,
}: {
  open: boolean
  layer?: 'default' | 'top'
  onClose: () => void
}) {
  const [report, setReport] = useState<AdminerPluginsReport | null>(null)
  const [adminerTheme, setAdminerTheme] = useState<'ols-glassy' | 'classic'>('ols-glassy')
  const [adminerAutostart, setAdminerAutostart] = useState(false)
  const adminerShortcut = useAdminerShortcutState()
  const [savedPort, setSavedPort] = useState(18080)
  const [portDraft, setPortDraft] = useState<number | null>(18080)
  const [savedLimit, setSavedLimit] = useState(50)
  const [limitDraft, setLimitDraft] = useState<number | null>(50)
  const [kindFilter, setKindFilter] = useState<KindFilter>('all')
  const [search, setSearch] = useState('')
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set())
  const [batchProgress, setBatchProgress] = useState<{ done: number; total: number; current: string } | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setError(null)
    setNotice(null)
    setSelectedIds(new Set())
    setBatchProgress(null)
    void runCommand({ type: 'list_adminer_plugins' })
      .then((res) => {
        if (res.type === 'adminer_plugins') setReport(res.report)
      })
      .catch((err) => {
        const d = err as Diagnostic
        setError(d.cause || d.problem)
      })
    void runCommand({ type: 'get_setting', key: 'adminer.theme' })
      .then((res) => {
        if (res.type === 'setting' && res.value === 'classic') setAdminerTheme('classic')
        else setAdminerTheme('ols-glassy')
      })
      .catch(() => undefined)
    void runCommand({ type: 'get_setting', key: 'adminer.autostart' })
      .then((res) => {
        if (res.type === 'setting') setAdminerAutostart(res.value === true)
      })
      .catch(() => undefined)
    void runCommand({ type: 'get_setting', key: 'adminer.port' })
      .then((res) => {
        const p = res.type === 'setting' && typeof res.value === 'number' && res.value >= 1024 ? Math.trunc(res.value) : 18080
        setSavedPort(p)
        setPortDraft(p)
      })
      .catch(() => undefined)
    void runCommand({ type: 'get_setting', key: 'adminer.select_limit' })
      .then((res) => {
        const n = res.type === 'setting' && typeof res.value === 'number' && res.value >= 1 && res.value <= 10000 ? Math.trunc(res.value) : 50
        setSavedLimit(n)
        setLimitDraft(n)
      })
      .catch(() => undefined)
  }, [open])

  async function saveAdminerLimit(limitValue: number) {
    if (!Number.isInteger(limitValue) || limitValue < 1 || limitValue > 10000) {
      setError('Default rows per page must be a whole number between 1 and 10000.')
      return
    }
    setBusy('limit')
    setError(null)
    setNotice(null)
    try {
      await runCommand({ type: 'set_setting', key: 'adminer.select_limit', value: limitValue })
      setSavedLimit(limitValue)
      setLimitDraft(limitValue)
      setNotice(`Default rows per page set to ${limitValue}. Refresh Adminer (F5) to apply.`)
    } catch (err) {
      const d = err as Diagnostic
      setError([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    } finally {
      setBusy(null)
    }
  }

  async function updateAdminerAutostart(enabled: boolean) {
    setAdminerAutostart(enabled)
    setError(null)
    try {
      await runCommand({ type: 'set_setting', key: 'adminer.autostart', value: enabled })
      setNotice(
        enabled
          ? 'Adminer will start automatically with OLS so open browser tabs keep working after restart.'
          : 'Adminer will start on demand when you click Open in Adminer.',
      )
    } catch (err) {
      setAdminerAutostart(!enabled)
      const d = err as Diagnostic
      setError([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    }
  }

  async function saveAdminerPort(portValue: number) {
    if (!Number.isInteger(portValue) || portValue < 1024 || portValue > 65535) {
      setError('Adminer port must be a whole number between 1024 and 65535.')
      return
    }
    setBusy('port')
    setError(null)
    setNotice(null)
    try {
      await runCommand({ type: 'set_setting', key: 'adminer.port', value: portValue })
      setSavedPort(portValue)
      setPortDraft(portValue)
      setAdminerShortcutPort(portValue)
      setNotice(`Adminer port saved (${portValue}). If Adminer was running, it moved to http://127.0.0.1:${portValue}/ automatically.`)
    } catch (err) {
      const d = err as Diagnostic
      setError([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    } finally {
      setBusy(null)
    }
  }

  async function updateAdminerTheme(useOlsTheme: boolean) {
    const next = useOlsTheme ? 'ols-glassy' : 'classic'
    setAdminerTheme(next)
    try {
      await runCommand({ type: 'set_setting', key: 'adminer.theme', value: next })
      setNotice(
        useOlsTheme
          ? 'Using OLS theme for Adminer. Refresh your Adminer tab (F5) to apply.'
          : 'Using default Adminer theme. Refresh your Adminer tab (F5) to apply.',
      )
    } catch (err) {
      const d = err as Diagnostic
      setError([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    }
  }

  async function act(key: string, fn: () => ReturnType<typeof runCommand>, done?: string) {
    setBusy(key)
    setError(null)
    setNotice(null)
    try {
      const res = await fn()
      if (res.type === 'adminer_plugins') setReport(res.report)
      if (done) setNotice(done)
    } catch (err) {
      const d = err as Diagnostic
      setError([d.problem, d.cause, d.fix].filter(Boolean).join(' '))
    } finally {
      setBusy(null)
    }
  }

  function toggleSelected(id: string, checked?: boolean) {
    setSelectedIds((prev) => {
      const next = new Set(prev)
      const shouldSelect = checked ?? !next.has(id)
      if (shouldSelect) next.add(id)
      else next.delete(id)
      return next
    })
  }

  async function installSelected() {
    const entries = (report?.plugins ?? []).filter((p) => !p.installed && selectedIds.has(p.id))
    if (entries.length === 0) return
    setError(null)
    setNotice(null)
    let installedCount = 0
    const failed: string[] = []

    for (let idx = 0; idx < entries.length; idx++) {
      const entry = entries[idx]
      setBusy(entry.id)
      setBatchProgress({ done: idx, total: entries.length, current: entry.name })
      try {
        const res = await runCommand({ type: 'install_adminer_plugin', id: entry.id })
        if (res.type === 'adminer_plugins') setReport(res.report)
        installedCount++
        setSelectedIds((prev) => {
          const next = new Set(prev)
          next.delete(entry.id)
          return next
        })
      } catch (err) {
        const d = err as Diagnostic
        failed.push(`${entry.filename}: ${d.cause || d.problem}`)
      }
    }

    setBusy(null)
    setBatchProgress(null)
    if (installedCount > 0) {
      setNotice(`Installed and enabled ${installedCount} of ${entries.length} selected ${entries.length === 1 ? 'item' : 'items'}.`)
    }
    if (failed.length > 0) {
      setError(failed.join(' | '))
    }
  }

  async function handleImport() {
    const selected = await openFileDialog({
      title: 'Import Adminer plugin or driver (.php)',
      filters: [{ name: 'PHP files', extensions: ['php'] }],
      multiple: false,
    })
    if (!selected || Array.isArray(selected)) return
    await act(
      'import',
      () => runCommand({ type: 'import_adminer_plugin', path: selected }),
      'Imported and enabled plugin. Changes take effect on next page refresh in Adminer.',
    )
  }

  async function handleRemove(entry: AdminerPluginEntry) {
    if (!(await confirmAction(`Remove Adminer ${entry.kind} "${entry.name}" (${entry.filename})?`, 'Remove plugin', 'Remove'))) {
      return
    }
    await act(
      entry.id,
      () => runCommand({ type: 'remove_adminer_plugin', id: entry.id }),
      `Removed ${entry.filename}.`,
    )
  }

  const counts = useMemo(() => {
    const list = report?.plugins ?? []
    return {
      all: list.length,
      plugin: list.filter((p) => p.kind === 'plugin').length,
      driver: list.filter((p) => p.kind === 'driver').length,
      installed: list.filter((p) => p.installed).length,
      enabled: list.filter((p) => p.enabled).length,
    }
  }, [report])

  const shown = useMemo(() => {
    const q = search.trim().toLowerCase()
    return (report?.plugins ?? []).filter((p) => {
      if (kindFilter === 'plugin' && p.kind !== 'plugin') return false
      if (kindFilter === 'driver' && p.kind !== 'driver') return false
      if (kindFilter === 'installed' && !p.installed) return false
      if (!q) return true
      return (
        p.name.toLowerCase().includes(q)
        || p.id.toLowerCase().includes(q)
        || p.description.toLowerCase().includes(q)
        || p.filename.toLowerCase().includes(q)
      )
    })
  }, [report, kindFilter, search])

  const installableShown = useMemo(() => shown.filter((p) => !p.installed), [shown])
  const allShownSelected = installableShown.length > 0 && installableShown.every((p) => selectedIds.has(p.id))
  const selectedInstallableCount = useMemo(
    () => (report?.plugins ?? []).filter((p) => !p.installed && selectedIds.has(p.id)).length,
    [report, selectedIds],
  )
  const isBusy = busy !== null || batchProgress !== null

  return (
    <Dialog
      open={open}
      layer={layer}
      wide
      scrollBody={false}
      onClose={onClose}
      title="Customize Adminer"
      description={
        report
          ? `${counts.enabled} active · ${counts.installed} installed · Adminer ${report.adminer_version ?? 'on-demand'}`
          : 'Loading Adminer plugins…'
      }
    >
      <div className="flex min-h-0 flex-1 flex-col gap-3">
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 rounded-lg border border-border/70 bg-muted/30 p-2.5">
          <div className="min-w-0 flex-1 space-y-1">
            <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
              <ShieldCheck className="size-3.5 text-emerald-500 shrink-0" />
              <span>Persisted across Adminer updates</span>
            </div>
            <p className="text-xs text-muted-foreground">
              Plugins and driver plugins are stored outside Adminer version folders, so updating Adminer never deletes them or requires re-downloading.
            </p>
            {report?.plugins_dir && (
              <p className="truncate font-mono text-[11px] text-muted-foreground" title={report.plugins_dir}>
                {report.plugins_dir}
              </p>
            )}
          </div>
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            {report?.plugins_dir && (
              <Button
                size="sm"
                variant="outline"
                className="h-8 gap-1.5 text-xs"
                onClick={() => void runCommand({ type: 'open_path', path: report.plugins_dir })}
                title="Open adminer-plugins folder in Explorer"
              >
                <FolderOpen className="size-3.5" /> Open folder
              </Button>
            )}
            <Button
              size="sm"
              variant="secondary"
              className="h-8 gap-1.5 text-xs"
              disabled={isBusy}
              onClick={() => void handleImport()}
            >
              {busy === 'import' ? <Loader2 className="size-3.5 animate-spin" /> : <Plus className="size-3.5" />}
              Import .php
            </Button>
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2.5 rounded-lg border border-border/70 bg-muted/20 px-3 py-2">
          <div className="flex flex-wrap items-center gap-3">
            <div
              className="flex items-center gap-2"
              title="Apply a glassy theme using your active OLS colors when opening Adminer"
            >
              <span className="text-xs font-medium text-foreground whitespace-nowrap">Use OLS theme</span>
              <Switch
                checked={report?.theme_compatible === false ? false : adminerTheme === 'ols-glassy'}
                disabled={report?.theme_compatible === false}
                onChange={(v) => void updateAdminerTheme(v)}
                label="Use OLS theme in Adminer"
              />
            </div>
            <span aria-hidden className="hidden h-4 w-px bg-border sm:inline-block" />
            <div
              className="flex items-center gap-2"
              title="Start Adminer's local server automatically when OLS opens so open browser tabs keep working on refresh"
            >
              <span className="text-xs font-medium text-foreground whitespace-nowrap">Start with OLS</span>
              <Switch
                checked={adminerAutostart}
                onChange={(v) => void updateAdminerAutostart(v)}
                label="Start Adminer automatically with OLS"
              />
            </div>
            <span aria-hidden className="hidden h-4 w-px bg-border sm:inline-block" />
            <div
              className="flex items-center gap-2"
              title="Show a quick-open Adminer button in the window titlebar"
            >
              <span className="text-xs font-medium text-foreground whitespace-nowrap">Titlebar button</span>
              <Switch
                checked={adminerShortcut.enabled}
                onChange={(v) => void setAdminerTitlebarEnabled(v).catch(() => undefined)}
                label="Show Adminer button in titlebar"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-4">
            <div className="flex flex-nowrap items-center gap-2">
              <span className="shrink-0 whitespace-nowrap text-xs font-medium text-muted-foreground">Rows/page</span>
              <div className="w-[108px] shrink-0">
                <NumberInput
                  label="Default rows per page"
                  value={limitDraft}
                  onChange={(n) => setLimitDraft(n === null ? null : Math.min(10000, n))}
                  min={1}
                  max={10000}
                  maxLength={5}
                  step={25}
                  title="Biggest safe value: 10000 rows per page (higher values can slow the browser or exhaust PHP memory)"
                  className="h-8 text-xs tabular-nums"
                />
              </div>
              {limitDraft !== null && limitDraft !== savedLimit && (
                <Button
                  size="sm"
                  className="h-8 shrink-0 px-2.5 text-xs"
                  disabled={isBusy}
                  onClick={() => void saveAdminerLimit(limitDraft)}
                >
                  {busy === 'limit' ? <Loader2 className="size-3 animate-spin" /> : 'Save'}
                </Button>
              )}
              {savedLimit !== 50 && (limitDraft === null || limitDraft === savedLimit) && (
                <Button
                  size="sm"
                  variant="ghost"
                  className="h-8 shrink-0 px-2 text-xs text-muted-foreground"
                  disabled={isBusy}
                  onClick={() => void saveAdminerLimit(50)}
                >
                  Reset
                </Button>
              )}
            </div>

            <div className="flex flex-nowrap items-center gap-2">
              <span className="shrink-0 whitespace-nowrap text-xs font-medium text-muted-foreground">Port</span>
              <div className="w-[116px] shrink-0">
                <NumberInput
                  label="Adminer port"
                  value={portDraft}
                  onChange={(n) => setPortDraft(n === null ? null : Math.min(65535, n))}
                  min={1024}
                  max={65535}
                  maxLength={5}
                  step={1}
                  className="h-8 text-xs tabular-nums"
                />
              </div>
              {portDraft !== null && portDraft !== savedPort && (
                <Button
                  size="sm"
                  className="h-8 shrink-0 px-2.5 text-xs"
                  disabled={isBusy}
                  onClick={() => void saveAdminerPort(portDraft)}
                >
                  {busy === 'port' ? <Loader2 className="size-3 animate-spin" /> : 'Save'}
                </Button>
              )}
              {savedPort !== 18080 && (portDraft === null || portDraft === savedPort) && (
                <Button
                  size="sm"
                  variant="ghost"
                  className="h-8 shrink-0 px-2 text-xs text-muted-foreground"
                  disabled={isBusy}
                  onClick={() => void saveAdminerPort(18080)}
                >
                  Reset
                </Button>
              )}
            </div>
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2">
          <div className="inline-flex rounded-lg border border-border bg-muted/40 p-0.5">
            {([
              ['all', `All (${counts.all})`],
              ['plugin', `Plugins (${counts.plugin})`],
              ['driver', `Drivers (${counts.driver})`],
              ['installed', `Installed (${counts.installed})`],
            ] as const).map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => setKindFilter(key)}
                className={cn(
                  'rounded-md px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer',
                  kindFilter === key
                    ? 'bg-background text-foreground shadow-xs'
                    : 'text-muted-foreground hover:text-foreground',
                )}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="relative w-full sm:w-64">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filter plugins or drivers…"
              className="h-8 pl-8 text-xs"
            />
          </div>
        </div>

        {(installableShown.length > 0 || selectedInstallableCount > 0) && (
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-lg border border-border/60 bg-muted/20 px-3 py-2">
            <label className="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground select-none hover:text-foreground">
              <Checkbox
                checked={allShownSelected}
                disabled={isBusy}
                onChange={(checked) => {
                  setSelectedIds((prev) => {
                    const next = new Set(prev)
                    for (const item of installableShown) {
                      if (checked) next.add(item.id)
                      else next.delete(item.id)
                    }
                    return next
                  })
                }}
              />
              <span>
                Select all available shown ({installableShown.length})
              </span>
            </label>
            <div className="flex items-center gap-2">
              {selectedInstallableCount > 0 && (
                <>
                  <Button
                    size="sm"
                    variant="ghost"
                    className="h-7 px-2 text-xs"
                    disabled={isBusy}
                    onClick={() => setSelectedIds(new Set())}
                  >
                    Clear
                  </Button>
                  <Button
                    size="sm"
                    className="h-7 gap-1.5 px-3 text-xs"
                    disabled={isBusy}
                    onClick={() => void installSelected()}
                  >
                    {batchProgress ? <Loader2 className="size-3.5 animate-spin" /> : <Download className="size-3.5" />}
                    {batchProgress
                      ? `Installing ${batchProgress.done + 1}/${batchProgress.total}…`
                      : `Install selected (${selectedInstallableCount})`}
                  </Button>
                </>
              )}
            </div>
          </div>
        )}

        {report?.theme_compatible === false && (
          <p className="shrink-0 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-700 dark:text-amber-300">
            OLS theme is paused for Adminer {report.adminer_version} (built for Adminer 6.x) to prevent broken UI. Adminer uses its default theme until an OLS update adds support.
          </p>
        )}
        {batchProgress && (
          <p className="shrink-0 rounded-md border border-border bg-muted/40 px-3 py-2 text-xs text-foreground">
            Downloading and verifying <span className="font-medium">{batchProgress.current}</span> ({batchProgress.done + 1} of {batchProgress.total})…
          </p>
        )}
        {notice && !batchProgress && <p className="shrink-0 rounded-md border border-border bg-muted/40 px-3 py-2 text-xs text-foreground">{notice}</p>}
        {error && (
          <p className="shrink-0 whitespace-pre-line break-words [overflow-wrap:anywhere] rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2 font-mono text-[11px] leading-relaxed text-destructive">
            {error}
          </p>
        )}

        <div className="min-h-0 flex-1 divide-y divide-border overflow-y-auto overscroll-contain ols-scroll rounded-lg border border-border">
          {shown.map((entry) => {
            const checked = !entry.installed && selectedIds.has(entry.id)
            return (
              <div
                key={entry.id}
                className={cn(
                  'flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5 transition-colors',
                  !entry.installed && 'cursor-pointer hover:bg-muted/30',
                  checked && 'bg-primary/5',
                )}
                onClick={!entry.installed && !isBusy ? () => toggleSelected(entry.id) : undefined}
              >
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  {!entry.installed ? (
                    <span
                      className="pt-0.5 shrink-0"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <Checkbox
                        checked={checked}
                        disabled={isBusy}
                        label={`Select ${entry.name}`}
                        onChange={(v) => toggleSelected(entry.id, v)}
                      />
                    </span>
                  ) : (
                    <span aria-hidden className="w-4 shrink-0" />
                  )}
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-sm font-medium">{entry.name}</span>
                      <Badge variant={entry.kind === 'driver' ? 'default' : 'secondary'} className="h-4 px-1.5 text-[10px]">
                        {entry.kind === 'driver' ? 'Driver' : 'Plugin'}
                      </Badge>
                      {entry.custom && (
                        <Badge variant="outline" className="h-4 px-1.5 text-[10px]">
                          Custom
                        </Badge>
                      )}
                      <span className="font-mono text-[11px] text-muted-foreground">{entry.filename}</span>
                    </div>
                    <p className="text-xs text-muted-foreground">{entry.description}</p>
                    {entry.note && <p className="text-[11px] text-amber-600 dark:text-amber-400">{entry.note}</p>}
                  </div>
                </div>

                <div
                  className="flex shrink-0 items-center gap-2"
                  onClick={(e) => e.stopPropagation()}
                >
                  {entry.installed ? (
                    <>
                      <div className="flex items-center gap-2">
                        <span className="text-xs text-muted-foreground">{entry.enabled ? 'Enabled' : 'Disabled'}</span>
                        <Switch
                          checked={entry.enabled}
                          disabled={isBusy}
                          onChange={(v) =>
                            void act(
                              entry.id,
                              () => runCommand({ type: 'set_adminer_plugin_enabled', id: entry.id, enabled: v }),
                              `${entry.filename} ${v ? 'enabled' : 'disabled'}.`,
                            )
                          }
                          label={`Toggle ${entry.name}`}
                        />
                      </div>
                      <Button
                        size="sm"
                        variant="ghost"
                        className="size-8 p-0 text-muted-foreground hover:text-destructive"
                        disabled={isBusy}
                        title={`Remove ${entry.filename}`}
                        onClick={() => void handleRemove(entry)}
                      >
                        {busy === entry.id ? <Loader2 className="size-3.5 animate-spin" /> : <Trash2 className="size-3.5" />}
                      </Button>
                    </>
                  ) : (
                    <Button
                      size="sm"
                      variant="outline"
                      className="h-8 gap-1.5 px-3 text-xs"
                      disabled={isBusy}
                      onClick={() =>
                        void act(
                          entry.id,
                          () => runCommand({ type: 'install_adminer_plugin', id: entry.id }),
                          `Installed and enabled ${entry.filename}.`,
                        )
                      }
                    >
                      {busy === entry.id ? <Loader2 className="size-3.5 animate-spin" /> : <Download className="size-3.5" />}
                      Install
                    </Button>
                  )}
                </div>
              </div>
            )
          })}
          {report && shown.length === 0 && (
            <p className="px-4 py-6 text-center text-xs text-muted-foreground">No Adminer plugins or drivers match your filter.</p>
          )}
        </div>
      </div>
    </Dialog>
  )
}
