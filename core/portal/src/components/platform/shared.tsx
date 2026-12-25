import type { SubscriptionView } from '../../../server/platform/plans.ts';
import { Avatar, Chip } from '@mui/material';
import { toSlug } from '../../api.ts';
import { initials } from '../UserAvatar.tsx';

/** Shapes of /api/platform/* (core/portal/server/platform/routes.ts). */
export type Role = 'owner' | 'admin' | 'member';
export type OrgStatus = 'active' | 'suspended';
export type Org = {
  slug: string; name: string; status: OrgStatus; version: number; hasLogo: boolean; logoUrl: string | null;
  memberCount: number; createdAt: number; updatedAt: number;
};
export type Member = { email: string; role: Role; portals: string[]; version: number; invitedBy: string; createdAt: number; updatedAt: number };
export type OrgDetail = Org & { members: Member[] };
export type CatalogApp = { id: string; name: string; group: string; icon: string; port: number; summary: string; url: string };
export type Catalog = {
  domain: string;
  superadmin: { id: string; name: string; host: string; port: number; summary: string };
  groups: Array<{ id: string; name: string; summary: string }>;
  apps: CatalogApp[];
};
/** The plan as everyone in the organization sees it; owners and admins open its page for more. */
export type MyPlan = { name: string; status: SubscriptionView['status']; endsAt: number | null; ended: boolean };
export type MyOrg = Org & { role: Role; portals: Array<{ id: string; name: string; url: string }>; plan: MyPlan | null };
export type MyOrgs = { admin: boolean; partnerUrl: string | null; orgs: MyOrg[] };

export const ROLES: Array<{ value: Role; label: string; hint: string }> = [
  { value: 'owner', label: 'Owner', hint: 'Every portal; runs the organization' },
  { value: 'admin', label: 'Admin', hint: 'Every portal' },
  { value: 'member', label: 'Member', hint: 'Only the portals you pick' },
];

export const LOGO_TYPES = ['image/png', 'image/jpeg', 'image/webp'];
export const LOGO_MAX_BYTES = 256 * 1024;

/** An organization address from its name: lowercase words joined by dashes, at most 40 characters. */
export function slugFromName(name: string): string {
  return toSlug(name).slice(0, 40).replace(/-+$/, '');
}

/** The organization's logo, or its initials. */
export function OrgLogo({ name, logoUrl, size = 28 }: Readonly<{ name: string; logoUrl: string | null; size?: number }>) {
  return (
    <Avatar
      variant="rounded" alt={name} src={logoUrl ?? undefined}
      sx={{ width: size, height: size, fontSize: size * 0.4, fontWeight: 700, bgcolor: logoUrl ? 'background.paper' : 'secondary.main', color: 'secondary.contrastText', border: logoUrl ? 1 : 0, borderColor: 'divider', '& img': { objectFit: 'contain' } }}
    >
      {initials(name)}
    </Avatar>
  );
}

export function OrgStatusChip({ status }: Readonly<{ status: string }>) {
  return status === 'active'
    ? <Chip label="Active" color="success" variant="outlined" />
    : <Chip label="Suspended" color="warning" variant="outlined" />;
}

export function RoleChip({ role }: Readonly<{ role: Role }>) {
  return <Chip label={ROLES.find((r) => r.value === role)?.label ?? role} variant={role === 'member' ? 'outlined' : 'filled'} />;
}

/** What giving someone access did (POST /api/platform/orgs/:slug/access, or `access` on a new organization). */
export type AccessResult = {
  email: string; role: 'owner' | 'admin'; account: 'created' | 'existing' | 'reset';
  emailed: boolean; emailError: string | null; password: string | null;
};
