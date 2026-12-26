import { Check, Eye, PlugZap, RefreshCw, Trash2 } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { ErrorCard } from '@/components/ErrorCard'
import { Spinner } from '@/components/Spinner'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Dialog } from '@/components/ui/dialog'
import { Toggle } from '@/components/ui/form'
import { type McpClientPreview, type McpClientStatus, runCommand } from '@/core'
import { confirmAction } from '@/lib/confirm'
import { useAction } from '@/lib/hooks'
import { notify } from '@/lib/notify'

/** One-click MCP configuration for Claude Desktop, Cursor, VS Code, Windsurf and Claude Code. */
export function McpClientsCard({ mcpEnabled }: { mcpEnabled: boolean }) {
  const [open, setOpen] = useState(false)
  const [binaryPath, setBinaryPath] = useState<string | null>(null)
  const [clients, setClients] = useState<McpClientStatus[]>([])
  const [includeToken, setIncludeToken] = useState(true)
  const [preview, setPreview] = useState<McpClientPreview | null>(null)
  const { busy, error, setError, run } = useAction()

  const load = useCallback(async () => {
    const r = await runCommand({ type: 'list_mcp_clients' })
    if (r.type === 'mcp_clients') {
      setBinaryPath(r.binary_path)
      setClients(r.clients)
    }
  }, [])

  useEffect(() => {
    void load().catch((e) => setError(e))
  }, [load, setError, mcpEnabled])

  useEffect(() => {
    if (open) void load().catch((e) => setError(e))
  }, [open, load, setError])

  const configuredCount = clients.filter((c) => c.configured && !c.needs_update).length
  const needsUpdateCount = clients.filter((c) => c.configured && c.needs_update).length
  const detectedCount = clients.filter((c) => c.detected).length
  const summaryParts = [
    detectedCount > 0 ? `${detectedCount} detected` : null,
    configuredCount > 0 ? `${configuredCount} configured` : null,
    needsUpdateCount > 0 ? `${needsUpdateCount} need update` : null,
  ].filter(Boolean)

  async function openPreview(client: McpClientStatus) {
    await run(`preview:${client.id}`, async () => {
      const r = await runCommand({
        type: 'preview_mcp_client_setup',
        client_id: client.id,
        include_token: mcpEnabled && includeToken,
      })
      if (r.type === 'mcp_client_preview') setPreview(r.preview)
    })
  }

  async function applyClient(clientId: string) {
    await run(`apply:${clientId}`, async () => {
      const r = await runCommand({
        type: 'apply_mcp_client_setup',
        client_id: clientId,
        include_token: mcpEnabled && includeToken,
      })
      if (r.type === 'mcp_clients') {
        setBinaryPath(r.binary_path)
        setClients(r.clients)
      }
      setPreview(null)
      notify.success('Restart the AI client if it is currently open.', { title: 'MCP client updated' })
    })
  }

  async function removeClient(client: McpClientStatus) {
    if (!(await confirmAction(`Remove the OLS MCP server entry from ${client.name}? A backup of the config file will be kept.`))) return
    await run(`remove:${client.id}`, async () => {
      const r = await runCommand({ type: 'remove_mcp_client_setup', client_id: client.id })
      if (r.type === 'mcp_clients') {
        setBinaryPath(r.binary_path)
        setClients(r.clients)
      }
      notify.info(`Removed OLS from ${client.name}.`, { title: 'MCP entry removed' })
    })
  }

  return (
    <Card>
      <CardHeader className="py-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1">
            <CardTitle className="flex flex-wrap items-center gap-2 text-sm">
              Connect AI clients (1-click setup)
              {summaryParts.length > 0 && (
                <Badge variant={needsUpdateCount > 0 ? 'warning' : configuredCount > 0 ? 'success' : 'secondary'}>
                  {summaryParts.join(' · ')}
                </Badge>
              )}
            </CardTitle>
            <CardDescription className="mt-0.5">
              Writes the <code className="font-mono text-[11px]">ols</code> stdio MCP server entry into Claude Desktop, VS Code, Cursor, Windsurf, or Claude Code with a backup first.
            </CardDescription>
          </div>
          <Button size="sm" onClick={() => setOpen(true)}>
            <PlugZap className="size-3.5" /> Configure clients
          </Button>
        </div>
      </CardHeader>

      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        title="Connect AI clients (1-click setup)"
        description="Writes the ols stdio MCP server entry into your AI host config while keeping existing servers intact and creating a backup first."
        size="form"
        footer={
          <>
            <Button variant="ghost" onClick={() => run('refresh', load)} disabled={busy !== null}>
              {busy === 'refresh' ? <Spinner /> : <RefreshCw className="size-4" />} Refresh
            </Button>
            <Button onClick={() => setOpen(false)}>Done</Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          <ErrorCard error={error} onDismiss={() => setError(null)} overlay />

          <div className="rounded-md border border-border bg-muted/40 px-3 py-2 text-xs">
            <span className="font-medium">MCP server binary: </span>
            {binaryPath ? (
              <code className="break-all font-mono text-[11px]">{binaryPath}</code>
            ) : (
              <span className="text-warning">ols-mcp.exe was not found next to OLS or on PATH.</span>
            )}
          </div>

          {mcpEnabled && (
            <Toggle
              checked={includeToken}
              onChange={setIncludeToken}
              label="Include saved OLS_MCP_TOKEN in client config"
              hint="Required if the client does not inject the token itself. Stores the token in plaintext inside that client's JSON file."
            />
          )}

          <div className="flex flex-col gap-2">
            {clients.map((c) => (
              <div key={c.id} className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border px-3 py-2.5">
                <div className="min-w-0 flex-1">
                  <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
                    {c.name}
                    {c.configured && !c.needs_update && <Badge variant="success">configured</Badge>}
                    {c.configured && c.needs_update && <Badge variant="warning">needs update</Badge>}
                    {!c.configured && c.detected && <Badge variant="secondary">detected</Badge>}
                    {!c.configured && !c.detected && <Badge variant="outline">not found</Badge>}
                  </p>
                  <p className="truncate font-mono text-[11px] text-muted-foreground" title={c.config_path}>
                    {c.config_path}
                  </p>
                  {c.parse_error && <p className="mt-1 text-xs text-destructive">{c.parse_error}</p>}
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={!binaryPath || !!c.parse_error || busy !== null}
                    onClick={() => openPreview(c)}
                  >
                    {busy === `preview:${c.id}` ? <Spinner /> : <Eye className="size-3.5" />} Preview
                  </Button>
                  <Button
                    size="sm"
                    variant={c.configured && !c.needs_update ? 'secondary' : 'default'}
                    disabled={!binaryPath || !!c.parse_error || busy !== null}
                    onClick={() => applyClient(c.id)}
                  >
                    {busy === `apply:${c.id}` ? <Spinner /> : <PlugZap className="size-3.5" />}
                    {c.configured ? (c.needs_update ? 'Update' : 'Reapply') : 'Configure'}
                  </Button>
                  {c.configured && (
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={!!c.parse_error || busy !== null}
                      onClick={() => removeClient(c)}
                      aria-label={`Remove OLS from ${c.name}`}
                    >
                      <Trash2 className="size-3.5" />
                    </Button>
                  )}
                </div>
              </div>
            ))}
          </div>
        </div>
      </Dialog>

      <Dialog
        open={preview !== null}
        onClose={() => setPreview(null)}
        title={preview ? `${preview.client_name} config preview` : ''}
        description={preview?.config_path}
        footer={
          <>
            <Button variant="ghost" onClick={() => setPreview(null)}>Cancel</Button>
            <Button
              disabled={!preview || busy !== null}
              onClick={() => preview && applyClient(preview.client_id)}
            >
              <Check className="size-4" /> Write config (with backup)
            </Button>
          </>
        }
      >
        {preview && (
          <div className="flex flex-col gap-3">
            {preview.warning && (
              <p className="rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-xs text-warning">
                {preview.warning}
              </p>
            )}
            <div className="grid gap-3 md:grid-cols-2">
              <div>
                <p className="mb-1 text-xs font-medium text-muted-foreground">Before</p>
                <pre className="max-h-72 overflow-auto rounded-md border border-border bg-muted/50 p-2 font-mono text-[11px]">
                  {preview.before_json}
                </pre>
              </div>
              <div>
                <p className="mb-1 text-xs font-medium text-muted-foreground">After</p>
                <pre className="max-h-72 overflow-auto rounded-md border border-border bg-muted/50 p-2 font-mono text-[11px]">
                  {preview.after_json}
                </pre>
              </div>
            </div>
          </div>
        )}
      </Dialog>
    </Card>
  )
}
