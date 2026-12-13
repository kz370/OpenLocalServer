import { Trash2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { runCommand } from '@/core'
import { notify } from '@/lib/notify'
import type { CacheScanReport } from '@/version-manager/api'
import { CleanCacheDialog } from '@/version-manager/components/CleanCacheDialog'

export function AppCacheCard() {
  const [open, setOpen] = useState(false)
  const [scanning, setScanning] = useState(false)
  const [busy, setBusy] = useState(false)
  const [report, setReport] = useState<CacheScanReport | null>(null)

  const scan = useCallback((openIfFound = false) => {
    setScanning(true)
    void runCommand({ type: 'scan_app_cache' })
      .then((res) => {
        if (res.type === 'app_cache_scan') {
          const r = (res as { report: CacheScanReport }).report
          setReport(r)
          if (openIfFound) {
            if (r.total_bytes > 0) setOpen(true)
            else notify.info('Cache is already clean — nothing to remove.')
          }
        }
      })
      .catch((err: unknown) => {
        if (openIfFound) {
          notify.error('Could not scan app cache', {
            details: err instanceof Error ? err.message : String(err),
          })
        }
      })
      .finally(() => setScanning(false))
  }, [])

  useEffect(() => {
    scan(false)
  }, [scan])

  const nothingToClean = report !== null && report.total_bytes === 0

  const handleOpen = () => {
    if (nothingToClean) return
    if (report && report.total_bytes > 0) {
      setOpen(true)
      scan(false)
      return
    }
    scan(true)
  }

  const handleClean = (itemIds: string[]) => {
    setBusy(true)
    void runCommand({ type: 'clean_app_cache', item_ids: itemIds })
      .then((res) => {
        if (res.type === 'app_cache_cleaned') {
          const r = res.report
          const mb = (r.freed_bytes / (1024 * 1024)).toFixed(1)
          notify.success(
            `Cleaned ${r.removed_files} file${r.removed_files === 1 ? '' : 's'} (${mb} MB freed).`,
          )
          if (r.warnings.length > 0) {
            notify.warning('Some cache files could not be removed', {
              details: r.warnings.slice(0, 3).join('; '),
            })
          }
        }
        setOpen(false)
        scan(false)
      })
      .catch((err: unknown) => {
        notify.error('Cache cleanup failed', {
          details: err instanceof Error ? err.message : String(err),
        })
      })
      .finally(() => setBusy(false))
  }

  return (
    <>
      <Card>
        <CardHeader className="flex flex-row items-center justify-between gap-4 space-y-0">
          <div className="space-y-1">
            <CardTitle className="flex items-center gap-2 text-base">
              <Trash2 className="size-4 text-destructive" />
              App cache &amp; unused files
            </CardTitle>
            <CardDescription>
              Inspect and remove cached runtime downloads, unused Composer archives, old logs, and
              leftover temp files.
            </CardDescription>
          </div>
          <Button
            size="sm"
            variant="outline"
            disabled={scanning || nothingToClean}
            title={nothingToClean ? 'Nothing to clean right now.' : 'Inspect and clean cached files'}
            onClick={handleOpen}
          >
            <Trash2 className="size-3.5 text-destructive" />
            {nothingToClean ? 'Nothing to clean' : 'Clean cache…'}
          </Button>
        </CardHeader>
        <CardContent className="pt-0 text-xs text-muted-foreground">
          Active runtimes, databases, certificates, secrets, and your original PATH backup are
          never touched.
        </CardContent>
      </Card>

      <CleanCacheDialog
        open={open}
        report={report}
        scanning={scanning}
        busy={busy}
        onCancel={() => setOpen(false)}
        onConfirm={handleClean}
      />
    </>
  )
}
