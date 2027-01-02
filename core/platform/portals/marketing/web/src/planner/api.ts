/** The social post planner (`/o/:org/planner/...`): writing, planning, checking and publishing posts. */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';

const enc = encodeURIComponent;
const base = (org: string) => `${orgApi(org)}/planner`;
const post = <T>(path: string, body: unknown) => request<T>(path, { method: 'POST', body });

// ---- Settings, goals and times ----
export type Slot = { weekday: number; time: string; network: string };
export type TagGroup = { name: string; tags: string[] };
export type PlannerSettings = {
  approvalRequired: boolean;
  parameters: string[];
  minScore: number;
  /** A post is checked by itself after it was saved here. */
  autoCheck: boolean;
  times: Slot[];
  labels: string[];
  /** A label's colour, like `#1565c0`; one without has the plain look. */
  labelColors: Record<string, string>;
  hashtagGroups: TagGroup[];
  goals: Record<string, number>;
  voice: string;
  version: number;
};
/**
 * What one network takes: `media` is "any", "video" or "" (none needed); `most` pictures in a carousel, pictures only or not.
 */
export type NetworkRule = {
  id: string; name: string; max: number; media: string; text: boolean; formats: string[]; most: number; pictures: boolean; comment: boolean; removable: boolean;
};
export type Account = { id: string; name: string | null; network: string; status: string | null };
export type Planner = {
  goals: Array<{ network: string; goal: number; published: number; planned: number }>;
  best: Array<{ weekday: number; time: string; posts: number; engagement: number }>;
  settings: PlannerSettings;
  rules: NetworkRule[];
  guard: { paused: boolean; reason: string; by: string; at: string };
  accounts: Account[];
  offset: number;
  manager: boolean;
};
export const plannerPath = (org: string) => base(org);
export const savePlanner = (org: string, body: PlannerSettings) => request<PlannerSettings>(base(org), { method: 'PUT', body });
export const timesPath = (org: string, network: string) => `${base(org)}/times?network=${enc(network)}&count=4`;
export const setGuard = (org: string, paused: boolean, reason: string) => post<Planner['guard']>(`${base(org)}/guard`, { paused, reason });

// ---- Posts ----
export type PostRow = PortalRecord & { score?: number; stale?: boolean };
export const postsPath = (org: string) => `${base(org)}/posts`;
const one = (org: string, id: string) => `${postsPath(org)}/${enc(id)}`;

export type Target = { network: string; account: string };
/** What a post may be set to beyond its words; each network takes the ones it has. */
export type PostSettings = {
  aiGenerated: boolean; whoCanReply: string; topic: string; spoiler: boolean; paidPartnership: boolean; reelsTabOnly: boolean;
  linkedinVisibility: string; noReshare: boolean; youtubeVisibility: string; madeForKids: boolean; videoTags: string[]; quietUpload: boolean;
};
export type Compose = {
  title: string;
  text: string;
  captions: Record<string, string>;
  targets: Target[];
  media_url: string;
  media_urls: string[];
  formats: Record<string, string>;
  first_comment: string;
  alt_text: string;
  collaborators: string[];
  link: string;
  campaign: string;
  labels: string[];
  action: string;
  at: string;
  settings: PostSettings;
};
export const compose = (org: string, body: Compose) => post<{ posts: PortalRecord[] }>(postsPath(org), body);
export const editPost = (org: string, id: string, body: Compose) => request<{ post: PortalRecord }>(one(org, id), { method: 'PUT', body });

export type Check = { score: number; points: Array<{ parameter: string; score: number; reason: string }>; summary: string; betterText: string; low: boolean };
export type Analysis = { score: number; summary: string; worked: string[]; improve: string[]; tryNext: string[] };
export type Kept<T> = { report: T; by: string; at: string; stale: boolean };
export type PostDetail = {
  post: PortalRecord;
  problems: Record<string, string>;
  facts: { comparedWith: number; weekday: number | null; hour: number | null; characters: number; hashtags: number; figures: Array<{ key: string; value: number | null; average: number | null }> };
  check: Kept<Check> | null;
  analysis: Kept<Analysis> | null;
  approvals: PortalRecord[];
  tasks: PortalRecord[];
};
export const postPath = one;
export type PostAction = 'publish' | 'draft' | 'approval' | 'take-down' | 'copy' | 'delete';
export const actOn = (org: string, id: string, action: PostAction) => post<{ post: PortalRecord }>(`${one(org, id)}/do/${action}`, {});
export const byHand = (org: string, id: string, body: { assignee: string; due: string; note: string }) => post<unknown>(`${one(org, id)}/by-hand`, body);
export const markPosted = (org: string, id: string, url: string) => post<unknown>(`${one(org, id)}/posted`, { url });

export type BulkInput = { ids: string[]; action: string; at?: string; gap_hours?: number; amount?: number; unit?: string; add?: string[]; remove?: string[] };
export type BulkAnswer = { done: number; failed: number; results: Array<{ id: string; ok: boolean; message?: string | null }> };
export const bulkPosts = (org: string, body: BulkInput) => post<BulkAnswer>(`${base(org)}/bulk`, body);
export const checkPosts = (org: string, ids: string[]) => post<BulkAnswer>(`${base(org)}/check`, { ids });
export const analysePost = (org: string, id: string) => post<Analysis>(`${one(org, id)}/analysis`, {});

export type Average = { name: string; average: number; posts: number };
export type QualityFigures = {
  checked: number; average: number | null; low: number; minScore: number; byParameter: Average[]; byNetwork: Average[]; unchecked: number; checkNext: string[];
  improveFirst: Array<{ id: string; title: string; network: string; score: number; scheduledAt: string | null; weakest: { name: string; reason: string } | null }>;
};
export const qualityPath = (org: string) => `${base(org)}/quality`;

// ---- AI ----
export type Caption = { network: string; text: string; hashtags: string[] };
export const writeCaptions = (org: string, brief: string, networks: string[]) => post<{ captions: Caption[] }>(`${base(org)}/captions`, { brief, networks });
export type Idea = { title: string; brief: string; channel: string };
export const findIdeas = (org: string, topic: string, count: number) => post<{ ideas: Idea[] }>(`${base(org)}/ideas`, { topic, count });

/** A public address for a picture of the media library, for the networks to read it from. */
export const mediaAddress = (org: string, id: string) => post<{ url: string }>(`${orgApi(org)}/media/${enc(id)}/address`, {});
