import { createContext, useContext } from 'react';
import type { PortalDefinition, Session, SessionOrg } from './types.ts';

export type PortalContextValue = { definition: PortalDefinition; session: Session; org: SessionOrg; reload?: () => void };

export const PortalContext = createContext<PortalContextValue | null>(null);

/** The portal definition (as the organization uses it), the signed-in session, the open organization, and `reload` to read the session again. */
export function usePortal(): PortalContextValue {
  const value = useContext(PortalContext);
  if (!value) throw new Error('usePortal must be used inside an organization page');
  return value;
}

/** Owners and admins of the organization, and platform admins: they decide who may do what. */
export function isAdmin(session: Session, org: SessionOrg): boolean {
  return session.user.admin || org.role === 'owner' || org.role === 'admin';
}

/** Who runs this portal: owners, admins, and a member whose role from Admin gives Manage here (where the portal has such people). */
export function canManage(session: Session, org: SessionOrg): boolean {
  return isAdmin(session, org) || org.role === 'manager';
}

/** Path of a section in an organization; the overview is the organization's root. */
export function sectionPath(org: string, section: string | undefined): string {
  const base = `/o/${encodeURIComponent(org)}`;
  return section && section !== 'overview' ? `${base}/${encodeURIComponent(section)}` : base;
}
