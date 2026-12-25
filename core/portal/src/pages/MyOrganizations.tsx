import ArrowBack from '@mui/icons-material/ArrowBack';
import OpenInNew from '@mui/icons-material/OpenInNew';
import { Alert, Box, Button, Card, CardContent, Link as MuiLink, Skeleton, Typography } from '@mui/material';
import { Link, useParams } from 'react-router-dom';
import { useApi } from '../api.ts';
import { PlanEnded } from '../components/platform/PlanStatus.tsx';
import { Page } from '../components/Page.tsx';
import { OrgLogo, OrgStatusChip, RoleChip, type MyOrgs } from '../components/platform/shared.tsx';

/**
 * The launcher: each organization the person belongs to, with the portals they may open. With an organization in the
 * address (after signing in on its own login page), only that one. Partners of an organization get the way to their
 * partner page; someone who is only a partner gets nothing else.
 */
export function MyOrganizationsPage() {
  const { slug } = useParams();
  const { data, error, reload } = useApi<MyOrgs>('/platform/me');
  const shown = data?.orgs.filter((org) => !slug || org.slug === slug) ?? [];
  const partnerUrl = (!slug && data?.partnerUrl) || null;
  const onlyPartner = partnerUrl !== null && !data?.admin && data?.orgs.length === 0;

  return (
    <Page
      title={onlyPartner ? 'My partner page' : (slug && shown[0]?.name) || 'My organizations'}
      description={onlyPartner ? 'You work with an organization as its partner.' : data?.admin ? 'As a platform administrator you can open every organization.' : 'Open a portal of an organization you belong to.'}
      back={slug && <MuiLink component={Link} to="/my-organizations" variant="body2" sx={{ display: 'inline-flex', alignItems: 'center', gap: 0.75, minHeight: 44 }}><ArrowBack sx={{ fontSize: 18 }} />All my organizations</MuiLink>}
    >
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={160} />}
      {data && data.orgs.length === 0 && !partnerUrl && (
        <Alert severity="info">You have not been added to an organization yet. Ask your administrator.</Alert>
      )}
      {slug && data && data.orgs.length > 0 && shown.length === 0 && <Alert severity="info">You do not belong to this organization.</Alert>}
      {shown.map((org) => (
        <Card key={org.slug}>
          <CardContent>
            <Box sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', columnGap: 2, rowGap: 1, mb: 2.5, minWidth: 0 }}>
              <OrgLogo name={org.name} logoUrl={org.logoUrl} size={48} />
              <Box sx={{ minWidth: 0, flex: '1 1 160px' }}>
                <Typography variant="h6" component="h3" sx={{ overflowWrap: 'anywhere' }}>{org.name}</Typography>
                <Typography variant="caption" color="text.secondary">{org.portals.length} portal{org.portals.length === 1 ? '' : 's'}</Typography>
              </Box>
              <Box sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1 }}>
                {org.role !== 'member' && <Button component={Link} to={`/my-organizations/${org.slug}/details`}>Details</Button>}
                {org.role !== 'member' && <Button component={Link} to={`/my-organizations/${org.slug}/plan`}>Plan</Button>}
                {org.role !== 'member' && <Button component={Link} to={`/my-organizations/${org.slug}/login-page`}>Login page</Button>}
                {org.role !== 'member' && <Button component={Link} to={`/my-organizations/${org.slug}/security`}>Security</Button>}
                <RoleChip role={org.role} />
                {org.status !== 'active' && <OrgStatusChip status={org.status} />}
              </Box>
            </Box>
            <PlanEnded plan={org.plan} />
            {org.portals.length === 0 && org.plan?.ended ? null : org.portals.length === 0 ? (
              <Typography variant="body2" color="text.secondary">No portals yet. Ask your administrator to give you access.</Typography>
            ) : (
              <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 140px), 1fr))', gap: 1.25, '@media (min-width: 600px)': { gridTemplateColumns: 'repeat(auto-fill, minmax(176px, 1fr))' } }}>
                {org.portals.map((portal) => (
                  <Button
                    key={portal.id} variant="outlined" href={portal.url} endIcon={<OpenInNew sx={{ fontSize: '16px !important' }} />}
                    sx={{ justifyContent: 'space-between', minWidth: 0, '& .MuiButton-endIcon': { ml: 0.5, display: { xs: 'none', sm: 'inherit' } } }}
                  >
                    <Box component="span" sx={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{portal.name}</Box>
                  </Button>
                ))}
              </Box>
            )}
          </CardContent>
        </Card>
      ))}
      {partnerUrl && (
        <Card>
          <CardContent sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 2 }}>
            <Box sx={{ minWidth: 0, flex: '1 1 220px' }}>
              <Typography variant="h6" component="h3">Partner page</Typography>
              <Typography variant="body2" color="text.secondary">What you and the organizations you work with share: your requests, papers and payments.</Typography>
            </Box>
            <Button variant="contained" href={partnerUrl} endIcon={<OpenInNew sx={{ fontSize: '16px !important' }} />} sx={{ minHeight: 44 }}>Open my partner page</Button>
          </CardContent>
        </Card>
      )}
    </Page>
  );
}
