/** Companies, contacts and deals: the answer of their pages (`/crm/{module}/{id}/page`) and turning a lead into them. */
import { request, type PortalRecord } from '@dashapp/platform-ui';
import { crmPath } from '../api.ts';

export type SalesModule = 'companies' | 'contacts' | 'deals';
export type Kind = 'note' | 'task' | 'call' | 'meeting' | 'email' | 'deal' | 'lead' | 'reminder' | 'campaign' | 'form' | 'chat' | 'ticket';
export type Line = { kind: Kind; id: string; at: string; title: string; detail: string; status: string; by: string; link: string };
export type SalesPageAnswer = {
  record: PortalRecord;
  companies: PortalRecord[];
  contacts: PortalRecord[];
  deals: PortalRecord[];
  leads: Array<{ id: string; name: string; stage: string }>;
  activities: PortalRecord[];
  totals: { open: number; won: number; timeline: number };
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
