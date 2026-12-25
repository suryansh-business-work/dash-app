/** The Leads section's calls (`/api/o/:org/crm/leads…`) and the shapes they answer with. */
import { request, type ColumnFilter, type EmailStatus, type Job, type PortalRecord } from '@dashapp/platform-ui';
import { crmPath, type CustomField, type GroupId, type Shown, type Option, type Stage, type StageSets } from '../api.ts';

export type Contact = { name: string; role: string; phone: string; whatsapp: string; email: string };
export type SocialLink = { name: string; url: string };
export type Service = { service: string; customName: string; description: string };
export type Profile = {
  handle: string;
  followers: number | null;
  engagementRate: number | null;
  niches: string[];
  profileLinks: string[];
  collaborationTypes: string[];
  rateCard: string;
  communityType: string;
  members: number | null;
  meetupFrequency: string;
  communityLink: string;
  interests: string[];
  partnershipInterests: string[];
  socialLinks: SocialLink[];
  services: Service[];
};

/** The lead form's values, as the server reads them (`LeadInput`). */
export type LeadValues = {
  name: string;
  company: string;
  leadType: string;
  category: string;
  contacts: Contact[];
  website: string;
  socialProfile: string;
  city: string;
  area: string;
  mapLink: string;
  platform: string;
  profile: Profile;
  photo: unknown;
  tags: string[];
  customValues: Record<string, unknown>;
  pipelineStage: string;
  priority: string;
  leadSource: string;
  assignee: string;
  owner: string;
  nextFollowUp: string;
  value: number | null;
  doNotContact: boolean;
  lostReason: string;
  notes: string;
};

export type QualitySummary = {
  score: number;
  maxScore: number;
  classification: string;
  classificationLabel: string;
  qualification: string;
  verification: string;
  failedGates: string[];
  factors: Array<{ label: string; points: number; max: number }>;
};

/** One row of the leads table. */
export type LeadRow = {
  id: string;
  version: number;
  createdAt: string;
  updatedAt: string;
  values: Record<string, unknown>;
  isDuplicate: boolean;
  assigneeName: string;
  quality: QualitySummary | null;
  distanceKm: number | null;
  geoPrecision: 'pin' | 'area' | 'city' | null;
  followers?: number | null;
  members?: number | null;
  /** The first person of the organization this lead is the same as, and how many there are. */
  knownPerson?: { kind: string; label: string; count: number; lastSeen: string; devices: { app: string; device: string }[] } | null;
};
export type LeadPage = { items: LeadRow[]; total: number; page: number; pageSize: number; unlocated: number | null; lowQuality: number };

export type FormStage = Stage & { allowed: boolean };
export type FormMeta = StageSets<FormStage> & {
  lead: PortalRecord | null;
  fields: CustomField[];
  /** Where the form's built-in details show. */
  groups: Record<GroupId, Shown>;
  options: {
    leadTypes: Option[];
    priorities: Option[];
    sources: Option[];
    platforms: Option[];
    lostReasons: Option[];
    collaborationTypes: Option[];
    communityTypes: Option[];
    meetupFrequencies: Option[];
  };
  cities: string[];
  /** Each city's areas, from the location list. */
  areas?: Record<string, string[]>;
  /** The managed "lead-categories" list the required Category is picked from ("Other" last). */
  categories?: string[];
  canManage: boolean;
};

export type DuplicateMatch = { id: string; name: string; leadType: string; typeLabel: string; matched: string; value: string; field: string };
export type StatusView = { id: string; version: number; pipelineStage: string; stages: Array<{ key: string; name: string; outcome: string; tone: string; allowed: boolean }> };
export type Area = { name: string; lat: number; lng: number };
export type Place = { name: string; lat: number; lng: number; areas?: Area[] };
/** A nearby search: around a position, or around a city (and area) of the location list. */
export type Near = { lat: number; lng: number; radiusKm: number; city?: string; area?: string };
export type Suggestion = { stages: Stage[]; reason: string };

const enc = encodeURIComponent;
export const leadsPath = (org: string) => `${crmPath(org)}/leads`;
export const formPath = (org: string, id: string) => `${leadsPath(org)}/${enc(id)}/form`;
export const metaPath = (org: string) => `${leadsPath(org)}/meta`;
export const placesPath = (org: string) => `${crmPath(org)}/places`;

/** `?q=…&page=…&filters=[…]&lat=…` for the leads table. */
export function tableQuery(q: { search: string; page: number; pageSize: number; sort: { field: string; dir: 'asc' | 'desc' } | null; filters: readonly ColumnFilter[] }, near: Near | null): string {
  const p = new URLSearchParams();
  if (q.search.trim()) p.set('q', q.search.trim());
  p.set('page', String(q.page));
  p.set('pageSize', String(q.pageSize));
  if (q.sort) {
    p.set('sort', q.sort.field);
    p.set('dir', q.sort.dir);
  }
  if (q.filters.length) p.set('filters', JSON.stringify(q.filters));
  if (near) {
    if (near.city) {
      p.set('city', near.city);
      if (near.area) p.set('area', near.area);
    } else {
      p.set('lat', String(near.lat));
      p.set('lng', String(near.lng));
    }
    p.set('radiusKm', String(near.radiusKm));
  }
  return `?${p.toString()}`;
}

export const listLeads = (org: string, query: string, signal?: AbortSignal) => request<LeadPage>(`${leadsPath(org)}${query}`, { signal });
export const createLead = (org: string, values: Partial<LeadValues>) => request<{ lead: PortalRecord }>(leadsPath(org), { method: 'POST', body: { values } });
export const updateLead = (org: string, id: string, values: Partial<LeadValues>, version?: number) =>
  request<{ lead: PortalRecord }>(formPath(org, id), { method: 'PUT', body: { values, version } });
export const deleteLead = (org: string, id: string, version?: number) =>
  request<null>(`${formPath(org, id)}${version === undefined ? '' : `?version=${version}`}`, { method: 'DELETE' });
export const checkDuplicates = (org: string, contacts: Contact[], website: string, exclude?: string) =>
  request<{ items: DuplicateMatch[] }>(`${leadsPath(org)}/duplicates`, { method: 'POST', body: { contacts, website, exclude } });
export const startRescore = (org: string) => request<Job>(`${leadsPath(org)}/rescore`, { method: 'POST', body: {} });
export const emailStatuses = (org: string, emails: string[]) =>
  request<{ statuses: Record<string, { status: EmailStatus }> }>(`${crmPath(org)}/email-statuses`, { method: 'POST', body: { emails } });
export const verifyEmail = (org: string, email: string) =>
  request<{ results: PortalRecord[] }>(`${crmPath(org)}/tools/verify`, { method: 'POST', body: { emails: [email], origin: 'single' } });
export const leadStatus = (org: string, id: string) => request<StatusView>(`${leadsPath(org)}/${enc(id)}/status`);
export const setLeadStatus = (org: string, id: string, stage: string, version?: number, lostReason?: string) =>
  request<{ lead: PortalRecord; status: StatusView }>(`${leadsPath(org)}/${enc(id)}/status`, { method: 'POST', body: { stage, version, lostReason } });
export const suggestStages = (org: string, leadType: string, goal: string) => request<Suggestion>(`${crmPath(org)}/settings/stages/suggest`, { method: 'POST', body: { leadType, goal } });
export const saveField = (org: string, field: CustomField) =>
  request<{ field: CustomField; revision: number }>(`${crmPath(org)}/settings/fields/${field.key ? enc(field.key) : 'new'}`, { method: 'PUT', body: field });
export const deleteField = (org: string, key: string) => request<null>(`${crmPath(org)}/settings/fields/${enc(key)}`, { method: 'DELETE' });
export const reorderFields = (org: string, keys: string[]) => request<{ fields: CustomField[]; revision: number }>(`${crmPath(org)}/settings/fields/reorder`, { method: 'POST', body: { keys } });

export const serviceTitles = (org: string, leadType: string, category: string, signal?: AbortSignal) =>
  request<{ titles: string[] }>(`${leadsPath(org)}/service-titles?${new URLSearchParams({ leadType, category }).toString()}`, { signal });
export const startLocate = (org: string) => request<Job>(`${leadsPath(org)}/locate`, { method: 'POST', body: {} });
export const locationsPath = (org: string) => `${crmPath(org)}/settings/locations`;
export type LocationList = { cities: Place[]; revision: number };
export const saveLocations = (org: string, cities: Place[], revision: number) =>
  request<LocationList & { job: Job }>(locationsPath(org), { method: 'PUT', body: { cities, revision } });
