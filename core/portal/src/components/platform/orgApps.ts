/** An organization's apps as its home page lists them: in the catalog's groups, each with icon and description. */
import type { Catalog } from './shared.tsx';

export type AppItem = { id: string; icon: string; name: string; summary: string; url: string };
export type AppSection = { id: string; name: string; items: AppItem[] };

/**
 * `portals` are the ones the person may open, at the organization's addresses. Groups and apps follow the catalog's
 * order; a portal the catalog does not know (or all of them, when it could not be loaded) is listed last under "Apps".
 */
export function orgApps(portals: ReadonlyArray<{ id: string; name: string; url: string }>, catalog: Catalog | null): AppSection[] {
  const open = new Map(portals.map((portal) => [portal.id, portal]));
  const { groups, apps } = catalog ?? { groups: [], apps: [] };
  const sections = groups.map((group) => ({
    id: group.id, name: group.name,
    items: apps.filter((app) => app.group === group.id).flatMap((app) => {
      const portal = open.get(app.id);
      if (!portal) return [];
      open.delete(app.id);
      return [{ id: app.id, icon: app.icon, name: portal.name, summary: app.summary, url: portal.url }];
    }),
  }));
  const rest = [...open.values()].map((portal) => ({ ...portal, icon: portal.id, summary: '' }));
  return [...sections, { id: 'other', name: 'Apps', items: rest }].filter((section) => section.items.length > 0);
}
