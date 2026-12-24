import { sectionPath, usePortal, type CustomSections } from '@dashapp/platform-ui';
import { browserFetcher, SduiScreen } from '@dashapp/sdui';
import { useCallback } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { AiConnection } from './AiConnection.tsx';
import { ToPartners } from './partners/Switcher.tsx';

/** The section a screen route belongs to: `project/<id>` stays under Projects, `ticket/<id>` under Support. */
export function sectionOf(route: string): string {
  const head = route.replace(/\/.*$/, '');
  if (head === 'project' || head === 'projects') return 'projects';
  if (head === 'invoice' || head === 'payment' || head === 'payments') return 'payments';
  if (head === 'ticket' || head === 'support') return 'support';
  if (head === 'insights') return 'insights';
  return 'dashboard';
}

/** A route the screens API accepts: path segments of letters, digits and dashes. */
export const safeRoute = (route: string | null): string | null => (route && /^[a-z0-9-]+(\/[A-Za-z0-9_-]+)*$/.test(route) ? route : null);

/**
 * One portal section rendered from the server's SDUI screens: the section's own screen, or a deeper one named in the
 * address (`?r=project/<id>`), so every page has a link and the browser's back button works.
 */
function ScreenSection({ home }: Readonly<{ home: string }>) {
  const { org } = usePortal();
  const [search] = useSearchParams();
  const go = useNavigate();
  const route = safeRoute(search.get('r')) ?? home;
  const navigate = useCallback((to: string) => {
    const target = safeRoute(to);
    if (!target) return;
    const section = sectionOf(target);
    const base = sectionPath(org.slug, section);
    go(target === section ? base : `${base}?r=${encodeURIComponent(target)}`);
  }, [go, org.slug]);
  const api = `/api/o/${encodeURIComponent(org.slug)}/client`;
  return (
    <SduiScreen
      key={`${org.slug}/${home}`}
      screensUrl={`${api}/screens`}
      route={route}
      signalsUrl={`${api}/signals`}
      fetcher={browserFetcher}
      navigate={navigate}
      back={() => window.history.back()}
      onScreen={(s) => { document.title = `${s.title} · DashApp Client`; }}
    />
  );
}

const screen = (home: string) => function Section() { return <ScreenSection home={home} />; };

/** Every client page is a server screen, but the one with addresses to copy; the team's raw records stay the generic module pages. */
export const custom: CustomSections = {
  dashboard: screen('dashboard'),
  projects: screen('projects'),
  payments: screen('payments'),
  support: screen('support'),
  insights: screen('insights'),
  ai: AiConnection,
  header: ToPartners,
};
