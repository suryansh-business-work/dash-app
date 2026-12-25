/** Companies, contacts and deals: the answer of their pages (`/crm/{module}/{id}/page`) and turning a lead into them. */
import { request, type PortalRecord } from '@dashapp/platform-ui';
import { crmPath } from '../api.ts';

export type SalesModule = 'companies' | 'contacts' | 'deals';
export type Kind = 'note' | 'task' | 'call' | 'meeting' | 'email' | 'deal' | 'lead' | 'reminder' | 'campaign' | 'form' | 'chat' | 'ticket' | BusinessKind;
/** Records of other portals about a client, shown to people who may open that portal. */
export type BusinessKind = 'invoice' | 'payment' | 'refund' | 'project' | 'contract' | 'paper';
export type Business = { kind: BusinessKind; id: string; at: string; title: string; status: string; amount: number | null; owed: number | null; due: string; link: string };
export type Line = { kind: Kind; id: string; at: string; title: string; detail: string; status: string; by: string; link: string };
export type SalesPageAnswer = {
  record: PortalRecord;
  companies: PortalRecord[];
  contacts: PortalRecord[];
  deals: PortalRecord[];
  leads: Array<{ id: string; name: string; stage: string }>;
  activities: PortalRecord[];
  totals: { open: number; won: number; owed: number; timeline: number };
  business: Business[];
  timeline: Line[];
};
export const salesPagePath = (org: string, module: SalesModule, id: string) => `${crmPath(org)}/${module}/${encodeURIComponent(id)}/page`;

type Brief = { id: string; name: string } | null;
export type ConvertPreview = {
  company: string | null;
  contact: string;
  email: string;
  phone: string;
  deal: string;
  value: number | null;
  found: { company: Brief; contact: Brief; deal: Brief };
  converted: boolean;
};
export type ConvertBody = { company: string; contact: string; withDeal: boolean; deal: string; value: number | null; expectedClose: string };
export type Converted = { company: Brief; contact: Brief; deal: Brief };
export const convertPath = (org: string, lead: string) => `${crmPath(org)}/leads/${encodeURIComponent(lead)}/convert`;
export const convertLead = (org: string, lead: string, body: ConvertBody) => request<Converted>(convertPath(org, lead), { method: 'POST', body });

export type Hint = { tone: 'good' | 'warn' | 'bad'; text: string; value: number | null; deals: string[] };
export type ScoredDeal = {
  id: string; name: string; company: string; owner: string; stage: string; value: number; chance: number; weighted: number; expectedClose: string; inStage: number; score: number;
  reasons: Array<{ points: number; of: number; text: string }>;
};
export type Forecast = {
  totals: { open: number; value: number; weighted: number; won: number; lost: number };
  /** `month` is YYYY-MM, or empty for deals without a close date. */
  months: Array<{ month: string; value: number; weighted: number; deals: number }>;
  owners: Array<{ owner: string; won: number; deals: number; open: number }>;
  hints: Hint[];
  deals: ScoredDeal[];
};
export const forecastPath = (org: string) => `${crmPath(org)}/sales/forecast`;
