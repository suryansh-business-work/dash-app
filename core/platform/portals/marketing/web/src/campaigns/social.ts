/** Social campaigns: posts of the planner that are planned, launched and counted together (`/o/:org/social-campaigns/...`). */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';

/** A figure no network gave is null. */
export type PostFigures = { posts: number; published: number; waiting: number; failed: number; likes: number | null; comments: number | null; shares: number | null; views: number | null };
export type CampaignPost = PortalRecord & { problems: string[] };
export type SocialDetail = {
  campaign: PortalRecord;
  posts: CampaignPost[];
  figures: PostFigures;
  networks: Array<PostFigures & { network: string }>;
  links: Array<{ id: string; label: string; code: string; clicks: number }>;
  approvals: PortalRecord[];
};
export const socialPath = (org: string, id: string) => `${orgApi(org)}/social-campaigns/${encodeURIComponent(id)}`;
const post = <T>(path: string, body: unknown) => request<T>(path, { method: 'POST', body });
/** Posts of the planner join the campaign, or leave it. */
export const takePosts = (org: string, id: string, ids: string[], out: boolean) => post<SocialDetail>(`${socialPath(org, id)}/posts`, { ids, out });
/** Without `at` every draft gets a free posting time of the planner. */
export const planPosts = (org: string, id: string, body: { ids: string[]; at: string; gapHours: number }) => post<SocialDetail>(`${socialPath(org, id)}/times`, body);
