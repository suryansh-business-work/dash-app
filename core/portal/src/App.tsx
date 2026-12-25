import { Box, CssBaseline, Drawer, LinearProgress, ThemeProvider, Typography, useMediaQuery } from '@mui/material';
import { lazy, Suspense, useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { Navigate, Route, Routes, useLocation, useMatch } from 'react-router-dom';
import { AuthProvider, useAuth, useIsAdmin, useIsOnlyPartner } from './auth.tsx';
import { AfterSignIn } from './components/AfterSignIn.tsx';
import { ErrorBoundary } from './components/ErrorBoundary.tsx';
import { Sidebar, SIDEBAR_WIDTH, type SidebarMode } from './components/Sidebar.tsx';
import { TopBar } from './components/TopBar.tsx';
import { DateProvider } from './dates.tsx';
import { createPortalTheme, type ThemeMode } from './theme.ts';
import { ThemeModeContext } from './themeMode.tsx';

const DashboardPage = lazy(() => import('./pages/Dashboard.tsx').then((m) => ({ default: m.DashboardPage })));
const StandardsPage = lazy(() => import('./pages/Standards.tsx').then((m) => ({ default: m.StandardsPage })));
const CreateAppPage = lazy(() => import('./pages/CreateApp.tsx').then((m) => ({ default: m.CreateAppPage })));
const ProjectsPage = lazy(() => import('./pages/Projects.tsx').then((m) => ({ default: m.ProjectsPage })));
const ProjectDetailPage = lazy(() => import('./pages/ProjectDetail.tsx').then((m) => ({ default: m.ProjectDetailPage })));
const PortalPage = lazy(() => import('./pages/PortalPage.tsx').then((m) => ({ default: m.PortalPage })));
const ConfigurationPage = lazy(() => import('./pages/Configuration.tsx').then((m) => ({ default: m.ConfigurationPage })));
const IntegrationsPage = lazy(() => import('./pages/Integrations.tsx').then((m) => ({ default: m.IntegrationsPage })));
const IntegrationRequestsPage = lazy(() => import('./pages/IntegrationRequests.tsx').then((m) => ({ default: m.IntegrationRequestsPage })));
const SuperAdminsPage = lazy(() => import('./pages/SuperAdmins.tsx').then((m) => ({ default: m.SuperAdminsPage })));
const ProfilePage = lazy(() => import('./pages/Profile.tsx').then((m) => ({ default: m.ProfilePage })));
const SignInPage = lazy(() => import('./pages/SignIn.tsx').then((m) => ({ default: m.SignInPage })));
const SignUpPage = lazy(() => import('./pages/SignUp.tsx').then((m) => ({ default: m.SignUpPage })));
const CompanySignUpPage = lazy(() => import('./pages/CompanySignUp.tsx').then((m) => ({ default: m.CompanySignUpPage })));
const ForgotPasswordPage = lazy(() => import('./pages/ForgotPassword.tsx').then((m) => ({ default: m.ForgotPasswordPage })));
const ResetPasswordPage = lazy(() => import('./pages/ResetPassword.tsx').then((m) => ({ default: m.ResetPasswordPage })));
const OrganizationsPage = lazy(() => import('./pages/Organizations.tsx').then((m) => ({ default: m.OrganizationsPage })));
const OrganizationDetailPage = lazy(() => import('./pages/OrganizationDetail.tsx').then((m) => ({ default: m.OrganizationDetailPage })));
const MyOrganizationsPage = lazy(() => import('./pages/MyOrganizations.tsx').then((m) => ({ default: m.MyOrganizationsPage })));
const LoginPageSetupPage = lazy(() => import('./pages/LoginPageSetup.tsx').then((m) => ({ default: m.LoginPageSetupPage })));
const StandardLoginPageSetupPage = lazy(() => import('./pages/StandardLoginPageSetup.tsx').then((m) => ({ default: m.StandardLoginPageSetupPage })));
const OrgLoginPage = lazy(() => import('./pages/OrgLogin.tsx').then((m) => ({ default: m.OrgLoginPage })));
const OrgEntryPage = lazy(() => import('./pages/OrgLogin.tsx').then((m) => ({ default: m.OrgEntryPage })));
const AccountRulesPage = lazy(() => import('./pages/AccountRules.tsx').then((m) => ({ default: m.AccountRulesPage })));
const AccountSetupPage = lazy(() => import('./pages/AccountSetup.tsx').then((m) => ({ default: m.AccountSetupPage })));
const OrgSecurityPage = lazy(() => import('./pages/OrgSecurity.tsx').then((m) => ({ default: m.OrgSecurityPage })));
const OrgProfilePage = lazy(() => import('./pages/OrgProfile.tsx').then((m) => ({ default: m.OrgProfilePage })));
const GrowthPage = lazy(() => import('./pages/Growth.tsx').then((m) => ({ default: m.GrowthPage })));
const PlansPage = lazy(() => import('./pages/Plans.tsx').then((m) => ({ default: m.PlansPage })));
const OrgPlanPage = lazy(() => import('./pages/OrgPlan.tsx').then((m) => ({ default: m.OrgPlanPage })));
const PortalLooksPage = lazy(() => import('./pages/PortalLooks.tsx').then((m) => ({ default: m.PortalLooksPage })));
const AppsPage = lazy(() => import('./pages/Apps.tsx').then((m) => ({ default: m.AppsPage })));

const loading = <LinearProgress aria-label="Loading" />;
/** Home of invited members (non-admins); admins keep the dashboard. */
export const MEMBER_HOME = '/my-organizations';

/** Platform-admin pages: members are sent to their organizations instead (the API answers them 403 anyway). */
function AdminOnly({ children }: Readonly<{ children: ReactNode }>) {
  return useIsAdmin() ? children : <Navigate to={MEMBER_HOME} replace />;
}

/** Pages for people of an organization: someone who is only its partner goes to the way to the partner page. */
function MembersOnly({ children }: Readonly<{ children: ReactNode }>) {
  return useIsOnlyPartner() ? <Navigate to={MEMBER_HOME} replace /> : children;
}

/** Signed out: remember where the person was going. */
function ToSignIn() {
  const location = useLocation();
  const path = `${location.pathname}${location.search}`;
  return <Navigate to={path === '/' ? '/signin' : `/signin?next=${encodeURIComponent(path)}`} replace />;
}
const CYCLE: Record<SidebarMode, SidebarMode> = { full: 'icon', icon: 'closed', closed: 'full' };

function stored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  const value = localStorage.getItem(key);
  return allowed.includes(value as T) ? (value as T) : fallback;
}

/** Sidebar mode (full → icon → closed), saved per browser and toggled with Ctrl+B. */
function useSidebarMode(isMobile: boolean) {
  const [mode, setModeState] = useState<SidebarMode>(() => (isMobile ? 'closed' : stored('portal-sidebar', ['full', 'icon', 'closed'], 'full')));
  const setMode = useCallback((next: SidebarMode) => {
    localStorage.setItem('portal-sidebar', next);
    setModeState(next);
  }, []);
  const cycle = useCallback(() => setModeState((current) => {
    const next = isMobile ? (current === 'closed' ? 'full' : 'closed') : CYCLE[current];
    localStorage.setItem('portal-sidebar', next);
    return next;
  }), [isMobile]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'b') {
        event.preventDefault();
        cycle();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [cycle]);

  return { mode, setMode, cycle };
}

function SignedInLayout({ mode, onToggleMode }: Readonly<{ mode: ThemeMode; onToggleMode: () => void }>) {
  const { state } = useAuth();
  const location = useLocation();
  const isMobile = useMediaQuery('(max-width: 899px)');
  const sidebar = useSidebarMode(isMobile);
  if (state.status !== 'signedIn') return null;

  const docked = !isMobile && sidebar.mode !== 'closed';
  const offset = docked ? SIDEBAR_WIDTH[sidebar.mode] : 0;

  return (
    <>
      {isMobile ? (
        <Drawer open={sidebar.mode !== 'closed'} onClose={() => sidebar.setMode('closed')} slotProps={{ paper: { sx: { borderRadius: 0 } } }}>
          <Sidebar mode="full" onModeChange={() => sidebar.setMode('closed')} onNavigate={() => sidebar.setMode('closed')} />
        </Drawer>
      ) : (
        docked && (
          <Box sx={{ position: 'fixed', inset: '0 auto 0 0', zIndex: 2 }}>
            <Sidebar mode={sidebar.mode} onModeChange={sidebar.setMode} />
          </Box>
        )
      )}
      <Box sx={{ ml: `${offset}px`, minHeight: '100vh', transition: 'margin 200ms ease', '@media (prefers-reduced-motion: reduce)': { transition: 'none' } }}>
        <TopBar user={state.user} mode={mode} onToggleMode={onToggleMode} sidebarMode={sidebar.mode} onCycleSidebar={sidebar.cycle} />
        <Box component="main" sx={{ px: { xs: 2, sm: 3, md: 4 }, pt: { xs: 2.5, md: 4 }, pb: { xs: 5, md: 8 } }}>
          <ErrorBoundary key={location.pathname}>
            <Suspense fallback={loading}>
              <Routes>
                <Route path="/" element={<AdminOnly><DashboardPage /></AdminOnly>} />
                <Route path="/organizations" element={<AdminOnly><OrganizationsPage /></AdminOnly>} />
                <Route path="/organizations/:slug" element={<AdminOnly><OrganizationDetailPage /></AdminOnly>} />
                <Route path="/organizations/:slug/login-page" element={<AdminOnly><LoginPageSetupPage back="/organizations" /></AdminOnly>} />
                <Route path="/organizations/:slug/login-page/portals" element={<AdminOnly><PortalLooksPage back="/organizations" /></AdminOnly>} />
                <Route path="/organizations/:slug/security" element={<AdminOnly><OrgSecurityPage back="/organizations" /></AdminOnly>} />
                <Route path="/organizations/:slug/details" element={<AdminOnly><OrgProfilePage back="/organizations" /></AdminOnly>} />
                <Route path="/organizations/:slug/plan" element={<AdminOnly><OrgPlanPage back="/organizations" /></AdminOnly>} />
                <Route path="/growth" element={<AdminOnly><GrowthPage /></AdminOnly>} />
                <Route path="/plans" element={<AdminOnly><PlansPage /></AdminOnly>} />
                <Route path="/standards" element={<AdminOnly><StandardsPage /></AdminOnly>} />
                <Route path="/create" element={<AdminOnly><CreateAppPage /></AdminOnly>} />
                <Route path="/projects" element={<AdminOnly><ProjectsPage /></AdminOnly>} />
                <Route path="/projects/:id" element={<AdminOnly><ProjectDetailPage /></AdminOnly>} />
                <Route path="/projects/:id/portal/:portal" element={<AdminOnly><PortalPage /></AdminOnly>} />
                <Route path="/config" element={<AdminOnly><ConfigurationPage /></AdminOnly>} />
                <Route path="/config/login-page" element={<AdminOnly><StandardLoginPageSetupPage /></AdminOnly>} />
                <Route path="/config/accounts" element={<AdminOnly><AccountRulesPage /></AdminOnly>} />
                <Route path="/integrations" element={<AdminOnly><IntegrationsPage /></AdminOnly>} />
                <Route path="/integration-requests" element={<AdminOnly><IntegrationRequestsPage /></AdminOnly>} />
                <Route path={MEMBER_HOME} element={<MyOrganizationsPage />} />
                <Route path={`${MEMBER_HOME}/:slug`} element={<MyOrganizationsPage />} />
                <Route path={`${MEMBER_HOME}/:slug/login-page`} element={<LoginPageSetupPage back={MEMBER_HOME} />} />
                <Route path={`${MEMBER_HOME}/:slug/login-page/portals`} element={<PortalLooksPage back={MEMBER_HOME} />} />
                <Route path={`${MEMBER_HOME}/:slug/security`} element={<OrgSecurityPage back={MEMBER_HOME} />} />
                <Route path={`${MEMBER_HOME}/:slug/details`} element={<OrgProfilePage back={MEMBER_HOME} />} />
                <Route path={`${MEMBER_HOME}/:slug/plan`} element={<OrgPlanPage back={MEMBER_HOME} />} />
                <Route path="/apps" element={<MembersOnly><AppsPage /></MembersOnly>} />
                <Route path="/super-admins" element={<AdminOnly><SuperAdminsPage /></AdminOnly>} />
                <Route path="/profile" element={<ProfilePage />} />
                <Route path="/signin" element={<AfterSignIn />} />
                <Route path="/signup" element={<AfterSignIn />} />
                <Route path="/signup/company" element={<Navigate to={MEMBER_HOME} replace />} />
                <Route path="/login" element={<AfterSignIn />} />
                <Route path="/forgot-password" element={<AfterSignIn />} />
                <Route path="*" element={<Typography>Page not found.</Typography>} />
              </Routes>
            </Suspense>
          </ErrorBoundary>
        </Box>
      </Box>
    </>
  );
}

function PortalRoutes({ mode, onToggleMode }: Readonly<{ mode: ThemeMode; onToggleMode: () => void }>) {
  const { state } = useAuth();
  const orgLogin = useMatch('/login/:slug/*');
  const orgReset = useMatch('/login/:slug/reset');
  const reset = useMatch('/reset-password');
  if (state.status === 'loading') return loading;
  // The emailed link works for someone who is signed in too: it signs them out everywhere.
  if (reset || orgReset) return <SignedOutRoutes />;
  if (state.status === 'signedIn' && state.setup) return <Suspense fallback={loading}><AccountSetupPage setup={state.setup} /></Suspense>;
  // An organization's own login page decides where its people go, outside the signed-in layout.
  if (state.status === 'signedIn' && orgLogin) {
    return <Suspense fallback={loading}><Routes><Route path="/login/:slug/*" element={<OrgEntryPage />} /></Routes></Suspense>;
  }
  if (state.status === 'signedIn') return <SignedInLayout mode={mode} onToggleMode={onToggleMode} />;
  return <SignedOutRoutes />;
}

function SignedOutRoutes() {
  return (
    <Suspense fallback={loading}>
      <Routes>
        <Route path="/signin" element={<SignInPage />} />
        <Route path="/signup" element={<SignUpPage />} />
        <Route path="/signup/company" element={<CompanySignUpPage />} />
        <Route path="/login" element={<Navigate to="/signin" replace />} />
        <Route path="/login/:slug" element={<OrgLoginPage />} />
        <Route path="/login/:slug/signup" element={<OrgLoginPage view="signup" />} />
        <Route path="/login/:slug/forgot" element={<OrgLoginPage view="forgot" />} />
        <Route path="/login/:slug/reset" element={<OrgLoginPage view="reset" />} />
        <Route path="/forgot-password" element={<ForgotPasswordPage />} />
        <Route path="/reset-password" element={<ResetPasswordPage />} />
        <Route path="*" element={<ToSignIn />} />
      </Routes>
    </Suspense>
  );
}

export function App() {
  const [mode, setMode] = useState<ThemeMode>(() => stored('portal-theme', ['light', 'dark'], 'light'));
  const theme = useMemo(() => createPortalTheme(mode), [mode]);

  const toggleMode = useCallback(() => {
    const next = mode === 'dark' ? 'light' : 'dark';
    localStorage.setItem('portal-theme', next);
    setMode(next);
  }, [mode]);
  const themeMode = useMemo(() => ({ mode, toggle: toggleMode }), [mode, toggleMode]);

  return (
    <ThemeProvider theme={theme}>
      <CssBaseline />
      <DateProvider>
        <ThemeModeContext value={themeMode}>
          <AuthProvider>
            <PortalRoutes mode={mode} onToggleMode={toggleMode} />
          </AuthProvider>
        </ThemeModeContext>
      </DateProvider>
    </ThemeProvider>
  );
}
