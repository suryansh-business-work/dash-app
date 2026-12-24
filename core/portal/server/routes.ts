import { spawn } from 'node:child_process';
import fs from 'node:fs';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { z } from 'zod';
import { findAgentBinary, isSkillLinked, linkSkill, type AgentKind } from './agents.ts';
import { accountRoutes } from './account/routes.ts';
import { changePassword, currentSession, refreshSso, requireUser, signOut, toPublic } from './auth.ts';
import { isOnlyPartner, isPlatformAdmin } from './platform/tenants.ts';
import { startChange } from './changeApp.ts';
import { APPS_DIR, REPO_ROOT, SKILL_DIR } from './config.ts';
import { createApp } from './createApp.ts';
import { dbStatus } from './db.ts';
import { createStandard, listEditableFiles, readEditable, standardsStats, writeEditable } from './files.ts';
import { integrationRoutes } from './integrationRoutes.ts';
import { removeAppIntegrations } from './integrations.ts';
import { cancelJob, deleteJob, jobDetail, listJobs, listRuns, runningCount, subscribe } from './jobs.ts';
import { republish } from './pipeline.ts';
import { platformRoutes } from './platform/routes.ts';
import { portalRoutes } from './portals/routes.ts';
import { removePortalData } from './portals/service.ts';
import { requestPasswordReset, resetPassword } from './passwordReset.ts';
import { saveFormats } from './account/formats.ts';
import { deletePhoto, getProfile, sendPhoto, updateProfile, uploadPhoto } from './profile.ts';
import { getProjectConfig, removeProjectConfig } from './projectConfig.ts';
import { readSettings, settingsSchema, writeSettings } from './settings.ts';
import { HttpError, parseInput, standardTitleSchema } from './validate.ts';

export const HANDLED = Symbol('handled');
export type Context = { req: IncomingMessage; res: ServerResponse; url: URL; params: string[]; body: unknown };
type Handler = (context: Context) => Promise<unknown>;
/**
 * Routes are private (signed-in users only) unless `public` is true. Private routes are for platform admins only
 * unless `member` is true: those answer every account, so each of them is about the person's own account, or checks
 * itself that the person is in the organization it is about. Invited members use their profile and the organization
 * launcher. Partners of an organization (platform/partners.ts) and people who are in none any more use their profile;
 * everything else answers both alike. While an organization waits for the person's second step, only the routes with
 * `setup` answer.
 *
 * `signed` routes are called by another service: no page of ours sends the header and origin the others need, and the
 * handler gets the body as the bytes that were signed. Each has to check that signature before anything else.
 */
export type Route = { method: string; pattern: RegExp; handler: Handler; public?: boolean; member?: boolean; setup?: boolean; signed?: boolean };

const agentSchema = z.enum(['claude', 'codex']);
const ID = '([0-9a-f-]{36})';

async function agentStatus(kind: AgentKind) {
  const settings = await readSettings();
  const binary = findAgentBinary(kind, kind === 'claude' ? settings.claudeBinary : settings.codexBinary);
  return { binary, skillLinked: isSkillLinked(kind) };
}

function openFolder(target: string): void {
  if (!fs.existsSync(target)) throw new HttpError(404, `${target} does not exist`);
  const openers: Partial<Record<NodeJS.Platform, string>> = { win32: 'explorer.exe', darwin: 'open' };
  spawn(openers[process.platform] ?? 'xdg-open', [target], { detached: true, stdio: 'ignore', windowsHide: false }).unref();
}

export const routes: Route[] = [
  ...accountRoutes,
  { method: 'POST', pattern: /^\/api\/auth\/forgot$/, public: true, handler: async ({ req, body }) => requestPasswordReset(req, body) },
  { method: 'POST', pattern: /^\/api\/auth\/reset$/, public: true, handler: async ({ req, body }) => resetPassword(req, body) },
  {
    method: 'GET', pattern: /^\/api\/auth\/me$/, public: true, handler: async ({ req, res }) => {
      const status = dbStatus();
      const open = status.connected ? await currentSession(req) : null;
      if (!open) return { user: null, admin: false, db: status };
      // Keep the portals' sign-in fresh while the super-admin is open.
      const setup = await refreshSso(res, open.user, open.session);
      const { email } = open.user;
      return { user: toPublic(open.user), admin: isPlatformAdmin(email), partner: await isOnlyPartner(email), db: status, ...(setup ? { setup } : {}) };
    },
  },
  { method: 'POST', pattern: /^\/api\/auth\/signout$/, member: true, setup: true, handler: async ({ req, res }) => signOut(req, res) },
  { member: true, setup: true, method: 'GET', pattern: /^\/api\/profile$/, handler: async ({ req }) => getProfile(req) },
  { member: true, method: 'PUT', pattern: /^\/api\/profile\/formats$/, handler: async ({ req, res, body }) => saveFormats(req, res, body) },
  { member: true, setup: true, method: 'PUT', pattern: /^\/api\/profile$/, handler: async ({ req, body }) => updateProfile(req, body) },
  { member: true, setup: true, method: 'PUT', pattern: /^\/api\/profile\/password$/, handler: async ({ req, body }) => changePassword(req, body) },
  { member: true, method: 'POST', pattern: /^\/api\/profile\/photo$/, handler: async ({ req, body }) => uploadPhoto(req, body) },
  { member: true, method: 'DELETE', pattern: /^\/api\/profile\/photo$/, handler: async ({ req }) => deletePhoto(req) },
  {
    member: true, method: 'GET', pattern: /^\/api\/profile\/photo$/, handler: async ({ req, res }) => {
      await sendPhoto(req, res);
      return HANDLED;
    },
  },
  { method: 'GET', pattern: /^\/api\/standards\/stats$/, handler: async () => standardsStats() },
  {
    method: 'GET', pattern: /^\/api\/overview$/, handler: async () => {
      const files = await listEditableFiles();
      const jobs = listJobs();
      return {
        repoRoot: REPO_ROOT,
        skillDir: SKILL_DIR,
        appsDir: APPS_DIR,
        standardsCount: files.filter((file) => file.group === 'Standards').length,
        filesCount: files.length,
        jobs: { total: jobs.length, running: runningCount() },
        agents: { claude: await agentStatus('claude'), codex: await agentStatus('codex') },
        db: dbStatus(),
        recentJobs: jobs.slice(0, 4),
      };
    },
  },
  { method: 'GET', pattern: /^\/api\/files$/, handler: async () => listEditableFiles() },
  { method: 'GET', pattern: /^\/api\/file$/, handler: async ({ url }) => readEditable(url.searchParams.get('path')) },
  {
    method: 'PUT', pattern: /^\/api\/file$/, handler: async ({ body }) => {
      const input = parseInput(z.object({ path: z.string(), content: z.string().max(2_000_000), baseHash: z.string().length(64) }), body);
      return writeEditable(input.path, input.content, input.baseHash);
    },
  },
  {
    method: 'POST', pattern: /^\/api\/standards$/, handler: async ({ body }) => {
      return createStandard(parseInput(z.object({ title: standardTitleSchema }), body).title);
    },
  },
  { method: 'GET', pattern: /^\/api\/settings$/, handler: async () => readSettings() },
  { method: 'PUT', pattern: /^\/api\/settings$/, handler: async ({ body }) => writeSettings(parseInput(settingsSchema, body)) },
  {
    method: 'POST', pattern: /^\/api\/skills\/(claude|codex)\/link$/, handler: async ({ params }) => {
      const kind = parseInput(agentSchema, params[0]);
      linkSkill(kind);
      return agentStatus(kind);
    },
  },
  {
    method: 'POST', pattern: /^\/api\/open-folder$/, handler: async ({ body }) => {
      const input = parseInput(z.object({ target: z.enum(['repo', 'skill', 'project']), jobId: z.string().optional() }), body);
      const folders = { repo: () => REPO_ROOT, skill: () => SKILL_DIR, project: () => jobDetail(input.jobId ?? '').projectDir };
      const folder = folders[input.target]();
      openFolder(folder);
      return { opened: folder };
    },
  },
  { method: 'GET', pattern: /^\/api\/jobs$/, handler: async () => listJobs() },
  ...platformRoutes,
  ...integrationRoutes,
  ...portalRoutes,
  // All apps are created inside <repo>/apps; the client cannot choose another location.
  { method: 'POST', pattern: /^\/api\/jobs$/, handler: async ({ req, body }) => createApp(body, await requireUser(req)) },
  { method: 'GET', pattern: new RegExp(`^/api/jobs/${ID}$`), handler: async ({ params }) => jobDetail(params[0] ?? '') },
  // Prompts: change an existing app with the update-app skill; each prompt is a run listed under its project.
  { method: 'GET', pattern: new RegExp(`^/api/projects/${ID}/runs$`), handler: async ({ params }) => listRuns(params[0] ?? '') },
  { method: 'POST', pattern: new RegExp(`^/api/projects/${ID}/prompts$`), handler: async ({ params, body }) => startChange(params[0] ?? '', body) },
  // Commit and push a finished run's app again (for example, after pulling newer commits).
  { method: 'POST', pattern: new RegExp(`^/api/jobs/${ID}/publish$`), handler: async ({ params }) => republish(params[0] ?? '') },
  { method: 'GET', pattern: new RegExp(`^/api/projects/${ID}/config$`), handler: async ({ params }) => getProjectConfig(params[0] ?? '') },
  { method: 'POST', pattern: new RegExp(`^/api/jobs/${ID}/cancel$`), handler: async ({ params }) => cancelJob(params[0] ?? '') },
  {
    method: 'DELETE', pattern: new RegExp(`^/api/jobs/${ID}$`), handler: async ({ params, body }) => {
      const id = params[0] ?? '';
      const input = parseInput(z.object({ deleteFolder: z.boolean(), confirmName: z.string().max(80).optional() }), body ?? {});
      const job = jobDetail(id);
      if (input.deleteFolder && input.confirmName !== job.displayName) {
        throw new HttpError(400, 'confirmName: Type the project name exactly to delete its folder');
      }
      // Check before removing anything, so a refused delete never leaves a project without its settings or portal data.
      if (job.status === 'running') throw new HttpError(409, 'Cancel the run before deleting the project');
      if (job.kind === 'create') await removePortalData(id);
      await removeProjectConfig(id);
      await removeAppIntegrations(id);
      return deleteJob(id, input.deleteFolder);
    },
  },
  {
    method: 'GET', pattern: new RegExp(`^/api/jobs/${ID}/events$`), handler: async ({ req, res, params }) => {
      const id = params[0] ?? '';
      const detail = jobDetail(id);
      res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store', connection: 'keep-alive' });
      for (const line of detail.logs) res.write(`event: log\ndata: ${JSON.stringify(line)}\n\n`);
      const { logs: _logs, ...status } = detail;
      res.write(`event: status\ndata: ${JSON.stringify(status)}\n\n`);
      const unsubscribe = subscribe(id, (event) => {
        res.write(`event: ${event.type}\ndata: ${JSON.stringify(event.type === 'log' ? event.line : event.job)}\n\n`);
      });
      const heartbeat = setInterval(() => res.write(': ping\n\n'), 25_000);
      req.on('close', () => {
        clearInterval(heartbeat);
        unsubscribe();
      });
      return HANDLED;
    },
  },
];
