/** What the server of this portal answers (`server/src/routes.rs`). */
import { orgApi } from '@dashapp/platform-ui';

export type Config = Record<string, unknown>;
export type Step = { id: string; kind: string; title: string; x: number; y: number; config: Config };
export type Edge = { from: string; exit: string; to: string };
export type Input = { key: string; label: string; kind: string; required: boolean; default: unknown; options: string[]; help: string };
export type Rule = { left: string; op: string; right: unknown };
export type EventStart = { event: string; match: string; rules: Rule[]; once: boolean };
export type Starts = { byHand: string; events: EventStart[] };
export type Limits = { maxSteps: number; maxTokens: number; runsPerDay: number; atOnce: number; whenBusy: string };
export type Drawing = { nodes: Step[]; edges: Edge[]; inputs: Input[]; starts: Starts; limits: Limits };
export type Issue = { node: string; level: 'error' | 'warning'; message: string };

export type FieldType =
  | 'value' | 'text' | 'longtext' | 'number' | 'select' | 'boolean' | 'pairs' | 'options' | 'rules' | 'list' | 'portal' | 'module' | 'workflow';
export type KindField = {
  key: string; type: FieldType; label: string; help?: string | null; required?: boolean; template?: boolean;
  options?: Array<{ value: string; label: string }>; default?: unknown; min?: number | null; max?: number | null;
};
export type Kind = { kind: string; group: string; label: string; description: string; exits: string[]; runs?: boolean; fields: KindField[] };
export type KnownField = { key: string; label: string; type: string; required?: boolean; options?: string[] };
export type Known = { portal: string; module: string; name: string; singular: string; writable: boolean; fields: KnownField[] };
export type Catalog = {
  kinds: { errorFields: KindField[]; kinds: Kind[] };
  operators: string[]; pipes: string[];
  portals: Array<{ id: string; name: string }>;
  known: Known[];
  seen: Array<{ event: string; fields: string[] }>;
  workflows: Array<{ id: string; name: string; inputs: Input[] | null }>;
  categories: Array<{ value: string; label: string }>;
  blocked: string[]; askFirst: string[];
};

export type FlowValues = {
  name: string; status: string; description?: string | null; goal?: string | null; owner?: string | null; category?: string | null;
  starts: string[]; madeWith?: string; liveRevision?: number | null;
};
export type Flow = {
  workflow: { id: string; values: FlowValues };
  revision: number; drawing: Drawing; issues: Issue[]; savedBy: string; savedAt: string;
  live: { revision: number; person: string; skipped: string | null; skippedAt: string | null } | null;
  may: { edit: boolean; manage: boolean; run: boolean };
};
export type FlowFigures = { runs: number; succeeded: number; failed: number; open: number; lastStatus: string; lastAt: string | null };
export type FlowRow = { id: string; values: FlowValues; updatedAt: string; createdBy: string; mayEdit: boolean; figures: FlowFigures | null };
export type FlowList = { items: FlowRow[]; mayManage: boolean };
export type Template = { id: string; name: string; description: string; goal: string; category: string; needs: string[]; drawing: Drawing };
export type Draft = { name: string; description: string; drawing: Drawing; issues: Issue[] };
export type Revision = { number: number; note: string; by: string; at: string; steps: number; live: boolean };
export type TrustRow = { node: string; trusted: boolean; changed: boolean; by: string | null; at: string | null; allowed: number; refused: number };
export type TrustList = { items: TrustRow[]; revision: number; mayChange: boolean };
export type Idea = {
  id: string; title: string; detail: string; impact: 'low' | 'medium' | 'high'; status: 'new' | 'applying' | 'applied' | 'dismissed'; by: string;
  revision: number | null; at: string;
};
export type StepFigures = { count: number; failed: number; waiting: number; tokens: number; ms: number };
export type Figures = {
  runs: number; succeeded: number; failed: number; tokens: number; changes: number; seconds: number;
  success: number | null; rating: number | null; right: number | null; score: number | null; steps: Record<string, StepFigures>;
};

export type RunLine = {
  id: string; workflow: string; name: string; revision: number; test: boolean; trigger: string; triggerLabel: string; startedBy: string;
  person: string; status: string; error: string; errorNode: string; steps: number; tokens: number; changes: number; rating: number;
  createdAt: string | null; startedAt: string | null; finishedAt: string | null; seconds: number | null;
};
export type RunPage = { items: RunLine[]; total: number; page: number; pageSize: number };
/** One turn of an AI agent. */
export type Turn = { why: string; tool: string; args: unknown; result: unknown; done: boolean };
export type StepRow = {
  id: string; key: string; path: string; node: string; kind: string; title: string; status: string; input: unknown; output: unknown;
  exit: string | null; error: string; wait: string | null; wakeAt: string | null; attempt: number; tokens: number; changed: string | null;
  startedAt: string | null; finishedAt: string | null; log: Turn[];
};
export type Question = {
  id: string; run: string; workflow: string; workflowName: string; kind: string; title: string; message: string;
  options: Array<{ key: string; label: string }>; approvers: string[]; startedBy: string; status: string; choice: string; comment: string;
  by: string; createdAt: string; expiresAt: string; answeredAt: string | null; mayAnswer: boolean;
};
export type RunDetail = RunLine & {
  drawing: Drawing; inputs: unknown; event: unknown; output: unknown; parent: { run: string } | null; origin: string | null;
  undoneBy: string | null; comment: string; ratedBy: string; stepRows: StepRow[]; approvals: Question[];
  children: Array<{ id: string; name: string; status: string }>;
  undo: { updates: Array<{ changed: string; title: string }>; created: Array<{ changed: string; title: string }> };
  mayControl: boolean;
};

export type Dashboard = {
  live: number; open: number; approvals: number; runs: number; succeeded: number; failed: number; stopped: number; tokens: number;
  changes: number; steps: number; seconds: number;
  byDay: Array<{ _id: string; runs: number; succeeded: number; failed: number }>;
  byWorkflow: Array<{ _id: string; name: string; runs: number; succeeded: number; failed: number }>;
  byTrigger: Array<{ _id: string; runs: number }>;
  failures: RunLine[]; paused: boolean; pausedBy: string; pausedAt: string | null;
};
export type Schedule = {
  id: string; workflow: string; name: string; cron: string; zone: string; inputs: Record<string, unknown>; startsOn: string; endsOn: string;
  maxRuns: number; runs: number; enabled: boolean; nextAt: string | null; lastAt: string | null; lastRun: string; note: string; version: number;
};
export type Settings = {
  paused: boolean; pausedBy: string; pausedAt: string | null; maxParallelRuns: number; maxRunsPerDay: number; maxStepsPerRun: number;
  maxTokensPerRun: number; approvalHours: number; retentionDays: number; notifyApprovals: boolean; notifyFailures: boolean;
  askFirst: string[]; blocked: string[]; allowedHosts: string[]; aiModel: string; version: number;
};
export type Decision = {
  id: string; createdAt: string;
  values: {
    question: string; workflow?: string; workflowId?: string; run?: string; step?: string; options?: string; choice: string; reason?: string;
    confidence?: number; madeBy?: string; verdict: string; better?: string | null; reviewedBy?: string;
  };
};

/** `/api/o/<org>/<path>`. */
export const at = (org: string, path: string) => `${orgApi(org)}/${path}`;
export const flowAt = (org: string, id: string, rest = '') => at(org, `flows/${encodeURIComponent(id)}${rest}`);
export const runAt = (org: string, id: string, rest = '') => at(org, `flow-runs/${encodeURIComponent(id)}${rest}`);
/** The pages of this portal. */
export const flowPage = (org: string, id: string) => `/o/${encodeURIComponent(org)}/workflows/${encodeURIComponent(id)}`;
export const runPage = (org: string, id: string) => `/o/${encodeURIComponent(org)}/runs/${encodeURIComponent(id)}`;
