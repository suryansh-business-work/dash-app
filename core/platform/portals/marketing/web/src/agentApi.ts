/** The routes of the agents and of what they draft, and the shapes the Marketing server answers with. */
import { orgApi, request } from '@dashapp/platform-ui';

const enc = encodeURIComponent;

/** What an agent may do, as the server names it. */
export const AGENT_CAN: Array<[string, string]> = [
  ['ideas', 'Content ideas'], ['posts', 'Social posts'], ['replies', 'Answers to comments'], ['email', 'Email campaign'], ['accounts', 'Check of the accounts'],
];
/** Days as the server counts them: 0 is Monday. */
export const DAYS: Array<[string, string]> = [['0', 'Monday'], ['1', 'Tuesday'], ['2', 'Wednesday'], ['3', 'Thursday'], ['4', 'Friday'], ['5', 'Saturday'], ['6', 'Sunday']];

export type AgentValues = {
  name: string; goal: string; can: string[]; networks: string[]; audience: string; most: number; days: number[]; hour: number; on: boolean; reviewer: string;
};
export type AgentRun = { id: string; status: string; startedAt: string };
export type Agent = AgentValues & { id: string; rev: number; next: string | null; waiting: number; lastRun: AgentRun | null };
export type AgentList = { items: Agent[]; manager: boolean };

export const agentsPath = (org: string) => `${orgApi(org)}/agents`;
/** Makes an agent, or changes `agent` (read with its `rev`, so a change made meanwhile is not overwritten). */
export const saveAgent = (org: string, agent: Agent | null, values: AgentValues) =>
  request<Agent>(agentsPath(org), { method: 'POST', body: { id: agent?.id, rev: agent?.rev, agent: values } });
export const removeAgent = (org: string, id: string) => request<{ removed: string }>(`${agentsPath(org)}/${enc(id)}`, { method: 'DELETE' });
export const runAgent = (org: string, id: string) => request<{ run: string }>(`${agentsPath(org)}/${enc(id)}/run`, { method: 'POST', body: {} });

/** What an agent drafted: a person decides each in the approval queue, after changing its words here. */
export type AgentDraft = {
  id: string; agent: string; kind: string; title: string; subject: string; text: string; network: string; mediaUrl: string; at: string; about: string; approval: string; status: string; note: string;
};
export type DraftEdit = { title: string; subject: string; text: string; mediaUrl: string; at: string };
export const draftsPath = (org: string, status: string) => `${orgApi(org)}/agent-drafts?status=${enc(status)}`;
export const editDraft = (org: string, id: string, body: DraftEdit) => request<AgentDraft>(`${orgApi(org)}/agent-drafts/${enc(id)}`, { method: 'PUT', body });
