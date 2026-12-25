/** Website campaigns on the server (`/api/o/:org/web-campaigns…`) and the shapes it answers with. */
import { orgApi, request } from '@dashapp/platform-ui';

export type Variant = {
  id: string; weight: number; title: string; text: string; buttonLabel: string; buttonLink: string; image: string; /** Plays without sound; not in bars. */ video: string; background: string; color: string;
};
export type LeadForm = { on: boolean; askName: boolean; askPhone: boolean; askMessage: boolean; consent: string; thanks: string };
export type Span = { startsAt: string; endsAt: string };
export type CampaignInput = {
  name: string; kind: string; startsAt: string; endsAt: string; yearly: boolean; /** More times it shows, for a festival that moves. */ dates: Span[]; pages: string[]; exceptPages: string[]; device: string;
  trigger: string; triggerValue: number; againHours: number; /** 0: no limit. */ maxViews: number; onceDone: boolean; priority: number; variants: Variant[]; form: LeadForm; accent: string;
  countdown: boolean; /** The element of the website a banner goes into. */ place: string; effect: string; logo: string; winner: string;
};
export type Figures = { views: number; people: number; clicks: number; closes: number; leads: number; rate: number; closeRate: number };
export type WebCampaign = CampaignInput & {
  id: string; rev: number; status: string; state: string; from: string | null; until: string | null;
  meets: Array<{ id: string; name: string; priority: number }>; figures?: Figures;
};
export type Detail = {
  campaign: WebCampaign; total: Figures; variants: Array<Figures & { id: string; title: string }>; leader: string | null; sure: boolean; enough: number;
  days: string[]; viewsByDay: number[]; clicksByDay: number[]; leadsByDay: number[];
  pages: Array<Figures & { page: string }>; versions: Array<{ id: string; by: string; at: string; name: string }>;
};
export type Lead = {
  id: string; createdAt: string; updatedAt: string; campaign: string; campaignName: string; name: string; email: string; phone: string; message: string; page: string;
  consent: string; handled: boolean; times: number;
};
export type Safety = { off: boolean; reason: string; maxPerVisit: number };
export type Health = Safety & { errors: number; seenAt: string | null; seenOn: string | null; live: number };

/** One campaign in a visit that was only tried. */
export type Tried = { id: string; name: string; kind: string; state: string; priority: number };
export type Visit = { at: string; page: string; device: string; off: boolean; shows: Array<Tried & { when: string; campaign: CampaignInput }>; away: Array<Tried & { why: string }> };
export type Issue = { level: 'error' | 'warning' | 'info'; campaign: string; name: string; text: string };

export const KINDS: Record<string, string> = {
  popup: 'Pop-up', card: 'Corner card', bar: 'Top bar', bottom: 'Bar at the bottom', banner: 'Banner inside a page', page: 'Full page', look: 'Seasonal look',
};
/** The ones that are one line high. */
export const isBar = (kind: string): boolean => ['bar', 'bottom', 'look'].includes(kind);
export const EFFECTS: Record<string, string> = { '': 'Nothing more', lights: 'Lights along the top', confetti: 'Confetti, once a visit' };
export const DEVICES: Record<string, string> = { any: 'Every device', mobile: 'Phones', desktop: 'Computers' };
export const TRIGGERS: Record<string, string> = {
  load: 'When the page opens', delay: 'After some seconds', scroll: 'After some of the page was scrolled', exit: 'When the visitor is about to leave',
};

export const campaignsPath = (org: string) => `${orgApi(org)}/web-campaigns`;
export const campaignPath = (org: string, id: string) => `${campaignsPath(org)}/${encodeURIComponent(id)}`;
export const leadsPath = (org: string, campaign = '') => `${orgApi(org)}/web-leads?campaign=${encodeURIComponent(campaign)}`;
export const safetyPath = (org: string) => `${orgApi(org)}/web-safety`;

export const issuesPath = (org: string) => `${orgApi(org)}/web-issues`;
/** What a visitor of one page would see; nothing is shown or counted. */
export const tryVisit = (org: string, body: object) => request<Visit>(`${orgApi(org)}/web-visit`, { method: 'POST', body });

const post = (path: string) => request<WebCampaign>(path, { method: 'POST', body: {} });
export const saveCampaign = (org: string, old: WebCampaign | null, campaign: CampaignInput) =>
  request<WebCampaign>(old ? campaignPath(org, old.id) : campaignsPath(org), { method: old ? 'PUT' : 'POST', body: { campaign, rev: old?.rev } });
/** Sends a draft to the approval queue. */
export const askCampaign = (org: string, id: string, reviewer: string, note: string) =>
  request<WebCampaign>(`${campaignPath(org, id)}/ask`, { method: 'POST', body: { reviewer, note } });
/** What the state is called elsewhere in Marketing. */
export const shownState = (state: string) => (state === 'waiting' ? 'pending-approval' : state);
/** start, pause, stop, copy, remove, test, `winner/a` or `versions/<id>`. */
export const act = (org: string, id: string, action: string) => post(`${campaignPath(org, id)}/${action}`);
/** done, open or remove. */
export const leadAct = (org: string, id: string, action: string) => post(`${orgApi(org)}/web-leads/${encodeURIComponent(id)}/${action}`);
export const saveSafety = (org: string, body: Safety) => request<Safety>(safetyPath(org), { method: 'PUT', body });

const LOOK = { background: '', color: '' };
export const newVariant = (): Variant => ({ id: '', weight: 50, title: '', text: '', buttonLabel: '', buttonLink: '', image: '', video: '', ...LOOK });
export const newCampaign = (kind: string): CampaignInput => ({
  name: '', kind, startsAt: '', endsAt: '', yearly: kind === 'look', dates: [], pages: [], exceptPages: [], device: 'any', trigger: 'load', triggerValue: 0,
  againHours: 168, maxViews: 0, onceDone: false, priority: 50, variants: [newVariant()],
  form: { on: false, askName: true, askPhone: false, askMessage: false, consent: 'Send me news and offers by email. I can stop it any time.', thanks: 'Thank you. We will be in touch.' },
  accent: kind === 'look' ? '#b3261e' : '', countdown: false, place: kind === 'banner' ? 'dash-banner' : '', effect: '', logo: '', winner: '',
});
