import { type PortConflictInfo, runCommand } from '@/core'

export interface CompanionPortMove {
  primaryLabel: string
  secondaryLabel: string
  port: number
  nextPort: number
  alsoInUse: boolean
}

export interface PortConflictState {
  info: PortConflictInfo
  companion: CompanionPortMove | null
}

const WEB_SERVER_IDS = new Set(['nginx', 'apache', 'caddy'])

/**
 * Inspects `port` and (for web servers and Mailpit) also resolves its companion port
 * up front so `PortConflictDialog` renders once with its final title, summary, and button.
 */
export async function inspectPortConflictWithCompanion(
  port: number,
  serviceId?: string,
): Promise<PortConflictState | null> {
  const res = await runCommand({ type: 'inspect_port_conflict', port }).catch(() => null)
  if (!res || res.type !== 'port_conflict' || res.info.status.status !== 'in_use') {
    return null
  }
  const info = res.info
  let companion: CompanionPortMove | null = null

  if (serviceId && WEB_SERVER_IDS.has(serviceId)) {
    const dash = await runCommand({ type: 'get_dashboard' }).catch(() => null)
    if (dash?.type === 'dashboard') {
      const srv = dash.data.web.servers.find((s) => s.id === serviceId)
      const httpsPort = srv?.https_port ?? dash.data.web.https_port
      if (httpsPort && httpsPort !== info.port) {
        const httpsRes = await runCommand({ type: 'inspect_port_conflict', port: httpsPort }).catch(() => null)
        if (httpsRes?.type === 'port_conflict') {
          const alsoInUse = httpsRes.info.status.status === 'in_use'
          if (alsoInUse || httpsPort === info.next_available_port) {
            companion = {
              primaryLabel: 'HTTP',
              secondaryLabel: 'HTTPS',
              port: httpsPort,
              nextPort: httpsRes.info.next_available_port ?? httpsPort + 1,
              alsoInUse,
            }
          }
        }
      }
    }
  } else if (serviceId === 'mailpit') {
    const smtpPort = 1025
    const smtpRes = await runCommand({ type: 'inspect_port_conflict', port: smtpPort }).catch(() => null)
    if (smtpRes?.type === 'port_conflict') {
      companion = {
        primaryLabel: 'UI',
        secondaryLabel: 'SMTP',
        port: smtpPort,
        nextPort: smtpRes.info.next_available_port ?? smtpPort + 1,
        alsoInUse: smtpRes.info.status.status === 'in_use',
      }
    }
  }

  return { info, companion }
}
