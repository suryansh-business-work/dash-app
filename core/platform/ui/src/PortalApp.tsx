import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import Paper from '@mui/material/Paper';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, type ComponentType, type ReactNode } from 'react';
import { BrowserRouter, Navigate, Route, Routes, useLocation, useParams } from 'react-router-dom';
import { TvPage } from './boards/BoardPage.tsx';
import { SharedBoard } from './boards/SharedBoard.tsx';
import { brandName, useBrand } from './brand/brand.ts';
import { t } from './i18n/texts.ts';
import { ApiError, useApi } from './api.ts';
import { PortalContext, sectionPath, type PortalContextValue } from './context.ts';
import { PanelBoundary } from './layout/SideDrawer.tsx';
import { RecordOpener } from './search/RecordOpener.tsx';
import { SEARCH_SECTION } from './search/GlobalSearch.tsx';
import { SearchPage } from './search/SearchPage.tsx';
import { ActivitySection } from './sections/ActivitySection.tsx';
import { EventsSection } from './sections/EventsSection.tsx';
import { ListsSection } from './sections/ListsSection.tsx';
import { MembersSection } from './sections/MembersSection.tsx';
import { ModuleSection } from './sections/ModuleSection.tsx';
import { OverviewSection } from './sections/OverviewSection.tsx';
import { Bell, BELL_SECTION, BellPage } from './shell/Bell.tsx';
import { ClosedPage, useClosed } from './shell/Closed.tsx';
import { BareShell, Shell, visibleSections } from './shell/Shell.tsx';
import { OrgSwitcher } from './shell/OrgSwitcher.tsx';
import { ColorModeProvider } from './colorMode.tsx';
import { ConfirmProvider } from './feedback/confirm.tsx';
import { useErrorReports } from './feedback/errorReports.ts';
import { useUsage } from './feedback/usage.ts';
import { ToastHost } from './feedback/notify.tsx';
import { DatePickerLayer } from './forms/DatePickerLayer.tsx';
import { translateDefinition } from './i18n/definition.ts';
import { LanguageGate } from './i18n/LanguageGate.tsx';
import { LanguageTheme } from './i18n/LanguageTheme.tsx';
import { applySetup, withSetup } from './setup.ts';
import type { PortalDefinition, Section, Session, SessionOrg, StoppedOrg } from './types.ts';

/**
 * Pages a portal supplies itself, by section id (sections of kind `custom`). `header` is no page: it is the portal's
 * own part of the header on every page of an organization, its `NoticeBell`; `title` is then the portal's name.
 */
export type CustomSections = Record<string, ComponentType<{ title: string }>>;
type DefinitionProps = Readonly<{ definition: PortalDefinition; custom?: CustomSections }>;
type SessionProps = Readonly<{ definition: PortalDefinition; session: Session; custom?: CustomSections; reload?: () => void }>;

function Panel({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
  return (
    <Paper variant="outlined" sx={{ p: 2.5, maxWidth: 440, width: '100%', textAlign: 'center' }}>
      <Typography variant="h2" sx={{ mb: 0.5 }}>{title}</Typography>
      {children}
    </Paper>
  );
}

/** The organization is one of theirs, and its plan is what keeps the portal closed: what is so, and who can change it. */
function StoppedOrgPage({ org, definition, session }: Readonly<{ org: StoppedOrg; definition: PortalDefinition; session: Session }>) {
  const { name, plan } = org;
  const canChange = org.role === 'owner' || org.role === 'admin';
  return (
    <BareShell session={session} portalName={definition.name}>
      <Panel title={org.ended ? t('The plan has ended') : t('Not in the plan')}>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>
          {org.ended
            ? t('The {{plan}} plan of {{name}} has ended, so its portals are closed. Nothing was deleted.', { plan, name })
            : t('{{portal}} is not in the {{plan}} plan of {{name}}.', { portal: definition.name, plan, name })}
          {' '}{!canChange && t('Ask an owner or admin of the organization to change the plan.')}
        </Typography>
        {canChange && <Button variant="contained" href={`${session.superadmin.url.replace(/\/$/, '')}/my-organizations/${org.slug}/plan`}>{t('Open the plan')}</Button>}
        {session.orgs.length > 0 && <OrgSwitcher orgs={session.orgs} current={null} />}
      </Panel>
    </BareShell>
  );
}

/** `/`: the first organization, or a note that there is none yet. */
function Home({ definition, session }: SessionProps) {
  const first = session.orgs[0];
  if (first) return <Navigate to={sectionPath(first.slug, undefined)} replace />;
  const stopped = session.stopped?.[0];
  if (stopped) return <StoppedOrgPage org={stopped} definition={definition} session={session} />;
  return (
    <BareShell session={session} portalName={definition.name}>
      <Panel title={t('No organization yet')}>
        <Typography variant="body2" color="text.secondary">
          {t('You are signed in as {{email}}, but no organization has given you access to {{portal}} yet. Ask your administrator to invite you.', { email: session.user.email, portal: definition.name })}
        </Typography>
      </Panel>
    </BareShell>
  );
}

function SectionBody({ section, definition, custom }: Readonly<{ section: Section; definition: PortalDefinition; custom?: CustomSections }>) {
  switch (section.kind) {
    case 'custom': {
      const Page = custom?.[section.id];
      return Page ? <Page title={section.label} /> : <Alert severity="error">{t('This portal has no page for “{{section}}”.', { section: section.label })}</Alert>;
    }
    case 'overview': {
      // A portal may draw its own overview (the Client portal's dashboard) by giving a page under the overview's id.
      const Page = custom?.[section.id];
      return Page ? <Page title={section.label} /> : <OverviewSection />;
    }
    case 'members': return <MembersSection title={section.label} />;
    case 'events': return <EventsSection title={section.label} />;
    case 'lists': return <ListsSection title={section.label} />;
    case 'activity': return <ActivitySection title={section.label} />;
    case 'module': {
      const module = definition.modules.find((m) => m.id === section.module);
      return module ? <ModuleSection module={module} title={section.label} level={1} /> : <Alert severity="error">{t('This section points at a module that does not exist.')}</Alert>;
    }
    default: return null;
  }
}

/** `/o/:org`, `/o/:org/:section`, anything under a section (`/o/:org/:section/*`), and `/tv/:org/:board`. */
function OrgPage({ definition, session, custom, reload }: SessionProps) {
  const params = useParams();
  // All routes that render this page have `:org`, so it is always set.
  const slug = params.org!;
  const org = session.orgs.find((o) => o.slug === slug) ?? null;
  const missing = org === null;

  useEffect(() => {
    if (missing) document.title = `${definition.name} · DashApp`;
  }, [missing, definition.name]);

  const stopped = !org && session.stopped?.find((o) => o.slug === slug);
  if (stopped) return <StoppedOrgPage org={stopped} definition={definition} session={session} />;
  if (!org) {
    return (
      <BareShell session={session} portalName={definition.name}>
        <Panel title={t('Organization not found')}>
          <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>
            {t('“{{slug}}” is not an organization you can open in {{portal}}. Choose one of yours.', { slug, portal: definition.name })}
          </Typography>
          {session.orgs.length > 0
            ? <OrgSwitcher orgs={session.orgs} current={null} section={params.section} />
            : <Typography variant="body2">{t('You have no organizations yet. Ask your administrator to invite you.')}</Typography>}
        </Panel>
      </BareShell>
    );
  }
  return (
    <LanguageGate org={org} portal={definition.id}>
      {params.board
        ? <OpenTv org={org} board={params.board} definition={definition} session={session} />
        : <OpenOrg org={org} wanted={params.section} definition={definition} session={session} custom={custom} reload={reload} />}
    </LanguageGate>
  );
}

/** The portal as the open organization set it up, in the language of the person and the look of the organization. */
function useOpen(org: SessionOrg, shared: PortalDefinition, session: Session, reload?: () => void): PortalContextValue {
  const { setup, i18n } = org;
  const readOnly = org.limits?.readOnly;
  const definition = useMemo(() => {
    const mine = translateDefinition(withSetup(shared, setup));
    // Who may only read sees every record as one that changes elsewhere; the server refuses the rest anyway.
    return readOnly ? { ...mine, modules: mine.modules.map((module) => ({ ...module, writes: 'extension' as const })) } : mine;
  }, [shared, setup, i18n, readOnly]);
  applySetup(setup);
  useBrand(org.brand ?? null);
  return useMemo(() => ({ definition, session, org, reload }), [definition, session, org, reload]);
}

/** `/tv/:org/:board`: one dashboard of an organization on a TV. */
function OpenTv({ org, board, definition: shared, session }: SessionProps & Readonly<{ org: SessionOrg; board: string }>) {
  const context = useOpen(org, shared, session);
  useEffect(() => {
    document.title = [brandName(org), shared.name, 'DashApp'].join(' · ');
  }, [org, shared.name]);
  return <PortalContext.Provider value={context}><TvPage id={board} /></PortalContext.Provider>;
}

/** The open organization with its menu and the page of a section. */
function OpenOrg({ org, wanted, definition: shared, session, custom, reload }: SessionProps & Readonly<{ org: SessionOrg; wanted: string | undefined }>) {
  const context = useOpen(org, shared, session, reload);
  const { definition } = context;
  const sections = visibleSections(definition, session, org);
  // The results of the header's search, and the notices of all portals, are pages of every portal, whatever sections it has.
  const common = wanted === SEARCH_SECTION ? { title: t('Search results'), page: <SearchPage /> }
    : wanted === BELL_SECTION && session.bell ? { title: t('Notifications'), page: <BellPage /> } : null;
  const section = wanted ? sections.find((s) => s.id === wanted) : sections[0];
  const label = common ? common.title : section?.kind === 'overview' ? null : section?.label;

  useEffect(() => {
    document.title = [label, brandName(org), definition.name, 'DashApp'].filter(Boolean).join(' · ');
  }, [label, org, definition.name]);

  if (!section && !common) return <Navigate to={sectionPath(org.slug, undefined)} replace />;
  const Extra = custom?.header;
  const open = common ? wanted! : section!.id;

  return (
    <PortalContext.Provider value={context}>
      <Shell definition={definition} session={session} org={org} section={open} header={<>{Extra && <Extra key={org.slug} title={definition.name} />}{session.bell && <Bell key={`bell-${org.slug}`} />}</>}>
        <PanelBoundary key={`${org.slug}/${open}`}>
          {common?.page ?? <SectionBody section={section!} definition={definition} custom={custom} />}
        </PanelBoundary>
      </Shell>
      <RecordOpener />
    </PortalContext.Provider>
  );
}

function Centered({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ minHeight: '100vh', display: 'grid', placeItems: 'center', p: 2 }}>{children}</Box>;
}

/** Loads the session, then routes. */
function SessionGate({ definition, custom }: DefinitionProps) {
  const { data: session, error, reload } = useApi<Session>('/api/session');
  const { closed, looking, look } = useClosed(reload);
  const closedPage = closed && <ClosedPage closed={closed} portal={definition.name} looking={looking} look={() => void look()} />;
  if (error instanceof ApiError && error.status === 401) {
    return <Centered><Typography color="text.secondary">{t('Taking you to sign in…')}</Typography></Centered>;
  }
  if (closedPage && !session) return closedPage;
  if (error && !session) {
    return (
      <Centered>
        <Alert severity="error" action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{t('Could not open {{portal}}: {{message}}', { portal: definition.name, message: error.message })}</Alert>
      </Centered>
    );
  }
  if (!session) return <Centered><CircularProgress size={24} aria-label={t('Loading {{portal}}', { portal: definition.name })} /></Centered>;
  return (
    <>
      <Routes>
        <Route path="/" element={<Home definition={definition} session={session} />} />
        <Route path="/o/:org" element={<OrgPage definition={definition} session={session} custom={custom} reload={reload} />} />
        {/* A section owns everything under it (a record at /o/acme/leads/123 opens inside the Leads section). */}
        <Route path="/o/:org/:section/*" element={<OrgPage definition={definition} session={session} custom={custom} reload={reload} />} />
        <Route path="/tv/:org/:board" element={<OrgPage definition={definition} session={session} />} />
        <Route path="*" element={<Navigate to="/" replace />} />
      </Routes>
      {closedPage}
    </>
  );
}

/** A shared dashboard needs nobody signed in; everything else does. */
function Entry(props: DefinitionProps) {
  const token = /^\/shared\/([^/]+)\/?$/.exec(useLocation().pathname)?.[1];
  return token ? <SharedBoard key={token} token={token} /> : <SessionGate {...props} />;
}

/**
 * A whole portal web app, built from its definition (portal.json). `errorsTo` is the address under the organization's
 * API that takes errors of the pages (`feedback/errorReports.ts`): the engine's own, from where the Logs portal hears of
 * them, unless the portal has another. `usageTo` takes how the pages are used (`feedback/usage.ts`), for the Analytics portal.
 */
export function PortalApp({ definition, custom, errorsTo = 'screen-errors', usageTo = 'usage' }: DefinitionProps & Readonly<{ errorsTo?: string; usageTo?: string }>) {
  useErrorReports(errorsTo);
  useUsage(usageTo);
  return (
    <ColorModeProvider>
      <LanguageTheme>
        <ConfirmProvider>
          <BrowserRouter>
            <Entry definition={definition} custom={custom} />
          </BrowserRouter>
          <ToastHost />
          <DatePickerLayer />
        </ConfirmProvider>
      </LanguageTheme>
    </ColorModeProvider>
  );
}
