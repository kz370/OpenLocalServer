import type { VmRuntimeEntry } from './api'

export interface CommandExample {
  label: string
  cmd: string
}

export interface ToolUsage {
  exe: string
  commands: CommandExample[]
  note: string
}

const KNOWN_TOOL_USAGE: Record<string, ToolUsage> = {
  git: {
    exe: 'git.exe',
    commands: [
      { label: 'Check version', cmd: 'git --version' },
      { label: 'Clone a repo', cmd: 'git clone https://github.com/user/repo.git' },
      { label: 'Repo status', cmd: 'git status' },
    ],
    note: 'Portable Git installed under OLS runtimes (also usable directly via <OLS data>\\runtimes\\git\\<version>\\cmd\\git.exe).',
  },
  sqlite: {
    exe: 'sqlite3.exe',
    commands: [
      { label: 'Check version', cmd: 'sqlite3 --version' },
      { label: 'Open a database', cmd: 'sqlite3 app.db' },
      { label: 'Run a quick query', cmd: 'sqlite3 app.db ".tables"' },
    ],
    note: 'SQLite CLI for inspecting or querying local .db/.sqlite files.',
  },
  k6: {
    exe: 'k6.exe',
    commands: [
      { label: 'Check version', cmd: 'k6 version' },
      { label: 'Run load test', cmd: 'k6 run script.js' },
      { label: 'Quick smoke test', cmd: 'k6 run --vus 5 --duration 10s script.js' },
    ],
    note: 'Run HTTP and API load tests directly from a JavaScript test script.',
  },
  caddy: {
    exe: 'caddy.exe',
    commands: [
      { label: 'Check version', cmd: 'caddy version' },
      { label: 'Start from Caddyfile', cmd: 'caddy run --config Caddyfile' },
      { label: 'Validate config', cmd: 'caddy validate --config Caddyfile' },
    ],
    note: 'OLS manages Caddy automatically as a web server, or you can invoke caddy.exe manually.',
  },
  nginx: {
    exe: 'nginx.exe',
    commands: [
      { label: 'Check version', cmd: 'nginx -v' },
      { label: 'Test config', cmd: 'nginx -t' },
      { label: 'Reload config', cmd: 'nginx -s reload' },
    ],
    note: 'OLS manages Nginx services automatically; use these commands for manual checks.',
  },
  apache: {
    exe: 'httpd.exe',
    commands: [
      { label: 'Check version', cmd: 'httpd -v' },
      { label: 'Test config', cmd: 'httpd -t' },
      { label: 'List loaded modules', cmd: 'httpd -M' },
    ],
    note: 'OLS manages Apache HTTP Server automatically; use these commands for manual checks.',
  },
  mariadb: {
    exe: 'mariadb.exe',
    commands: [
      { label: 'Check version', cmd: 'mariadb --version' },
      { label: 'Connect to server', cmd: 'mariadb -u root -P 3306' },
      { label: 'Export database', cmd: 'mariadb-dump -u root mydb > dump.sql' },
    ],
    note: 'Start MariaDB in OLS first, then connect with the CLI client in bin\\.',
  },
  postgres: {
    exe: 'psql.exe',
    commands: [
      { label: 'Check version', cmd: 'psql --version' },
      { label: 'Connect to database', cmd: 'psql -h 127.0.0.1 -p 5432 -U postgres' },
      { label: 'List databases', cmd: 'psql -U postgres -l' },
    ],
    note: 'Start PostgreSQL in OLS first, then connect with psql.exe in bin\\.',
  },
  mongodb: {
    exe: 'mongod.exe',
    commands: [
      { label: 'Check version', cmd: 'mongod --version' },
      { label: 'Start manually', cmd: 'mongod --dbpath ./data' },
    ],
    note: 'OLS manages MongoDB server automatically. Use mongosh if installed separately for queries.',
  },
  redis: {
    exe: 'redis-cli.exe',
    commands: [
      { label: 'Check version', cmd: 'redis-cli --version' },
      { label: 'Ping server', cmd: 'redis-cli ping' },
      { label: 'Open interactive CLI', cmd: 'redis-cli -h 127.0.0.1 -p 6379' },
    ],
    note: 'Start Redis in OLS first, then connect with redis-cli.exe.',
  },
  memcached: {
    exe: 'memcached.exe',
    commands: [
      { label: 'Check version', cmd: 'memcached -h' },
      { label: 'Start on default port', cmd: 'memcached -p 11211 -m 64' },
    ],
    note: 'OLS manages Memcached automatically on port 11211.',
  },
  mailpit: {
    exe: 'mailpit.exe',
    commands: [
      { label: 'Check version', cmd: 'mailpit version' },
      { label: 'Start local SMTP + UI', cmd: 'mailpit' },
    ],
    note: 'OLS manages Mailpit automatically (SMTP on 1025, web UI on 8025).',
  },
  go: {
    exe: 'go.exe',
    commands: [
      { label: 'Check version', cmd: 'go version' },
      { label: 'Run a Go file', cmd: 'go run main.go' },
      { label: 'Build binary', cmd: 'go build ./...' },
    ],
    note: 'Installed under <OLS data>\\runtimes\\go\\<version>\\go\\bin\\go.exe.',
  },
  bun: {
    exe: 'bun.exe',
    commands: [
      { label: 'Check version', cmd: 'bun --version' },
      { label: 'Run script', cmd: 'bun run index.ts' },
      { label: 'Install packages', cmd: 'bun install' },
    ],
    note: 'Installed under <OLS data>\\runtimes\\bun\\<version>\\bun.exe.',
  },
  java: {
    exe: 'java.exe',
    commands: [
      { label: 'Check version', cmd: 'java -version' },
      { label: 'Run a JAR', cmd: 'java -jar app.jar' },
      { label: 'Compile source', cmd: 'javac Main.java' },
    ],
    note: 'Installed under <OLS data>\\runtimes\\java\\<version>\\bin\\java.exe.',
  },
  dotnet: {
    exe: 'dotnet.exe',
    commands: [
      { label: 'Check version', cmd: 'dotnet --version' },
      { label: 'Run project', cmd: 'dotnet run' },
      { label: 'List SDKs', cmd: 'dotnet --list-sdks' },
    ],
    note: 'Installed under <OLS data>\\runtimes\\dotnet\\<version>\\dotnet.exe.',
  },
}

function extractBinaryFromYaml(rawYaml?: string | null): string | null {
  if (!rawYaml) return null
  const m = /^\s*binary:\s*['"]?([^'"\r\n]+)['"]?/m.exec(rawYaml)
  return m?.[1]?.trim() || null
}

function baseCommandName(binaryPath: string): string {
  const leaf = binaryPath.replace(/\\/g, '/').split('/').pop() ?? binaryPath
  return leaf.replace(/\.exe$/i, '')
}

export function getToolUsage(entry: VmRuntimeEntry): ToolUsage {
  const known = KNOWN_TOOL_USAGE[entry.id.toLowerCase()]
  if (known) return known

  const yamlBin = extractBinaryFromYaml(entry.raw_yaml)
  const exe = yamlBin ? yamlBin.replace(/\\/g, '/').split('/').pop() || yamlBin : `${entry.id}.exe`
  const cmd = baseCommandName(exe)

  if (entry.source === 'local') {
    const folder = entry.description.replace(/^Local folder:\s*/i, '').trim()
    return {
      exe,
      commands: [
        { label: 'Check version', cmd: `${cmd} --version` },
        { label: 'Run by full path', cmd: `"${folder}\\${exe}" --help` },
      ],
      note: 'Registered from a local folder. Add that folder to your PATH or invoke the executable directly.',
    }
  }

  return {
    exe,
    commands: [
      { label: 'Check version', cmd: `${cmd} --version` },
      { label: 'Show help', cmd: `${cmd} --help` },
    ],
    note: `Installed under <OLS data>\\runtimes\\${entry.id}\\<version>\\${yamlBin ?? exe}.`,
  }
}
