import ArrowBack from '@mui/icons-material/ArrowBack';
import { Alert, Box, Button, Link as MuiLink, Skeleton, Stack, Typography } from '@mui/material';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { useApi } from '../api.ts';
import { CardGrid, Page } from '../components/Page.tsx';
import { DeleteOrgCard } from '../components/platform/DeleteOrgCard.tsx';
import { LoginPageCard, OrgDetailsCard, PlanCard, SecurityCard } from '../components/platform/LoginPageCard.tsx';
import { LogoCard } from '../components/platform/LogoCard.tsx';
import { MembersCard } from '../components/platform/MembersCard.tsx';
import { OrgHistoryCard } from '../components/platform/OrgHistoryCard.tsx';
import { OrgSettingsCard } from '../components/platform/OrgSettingsCard.tsx';
import { OrgLogo, OrgStatusChip, type Catalog, type OrgDetail } from '../components/platform/shared.tsx';
import { formatDateTime } from '../dates.tsx';
import { monoFont } from '../theme.ts';

/** One organization: details, logo, members and the danger zone (platform admins). */
export function OrganizationDetailPage() {
  const { slug = '' } = useParams();
  const navigate = useNavigate();
  const { data: org, error, reload } = useApi<OrgDetail>(`/platform/orgs/${encodeURIComponent(slug)}`);
  const { data: catalog } = useApi<Catalog>('/platform/catalog');

  const back = <MuiLink component={Link} to="/organizations" variant="body2" sx={{ display: 'inline-flex', alignItems: 'center', gap: 0.75, minHeight: 32 }}><ArrowBack sx={{ fontSize: 18 }} />Organizations</MuiLink>;

  if (error) {
    return (
      <Stack spacing={2.5}>
        {back}
        <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>
      </Stack>
    );
  }
  if (!org) return <Stack spacing={2.5}>{back}<Skeleton variant="rounded" height={240} /></Stack>;

  return (
    <Page
      back={back} title={org.name} icon={<OrgLogo name={org.name} logoUrl={org.logoUrl} size={52} />} badge={<OrgStatusChip status={org.status} />}
      description={<Typography component="span" variant="body2"><Box component="span" sx={{ fontFamily: monoFont }}>{org.slug}</Box> · updated {formatDateTime(org.updatedAt)}</Typography>}
    >
      <CardGrid sx={{ alignItems: 'start' }}>
        <OrgSettingsCard key={org.version} org={org} onSaved={() => void reload()} onReload={() => void reload()} />
        <LogoCard org={org} onChanged={() => void reload()} />
      </CardGrid>
      <OrgDetailsCard org={org} />
      <PlanCard org={org} />
      <LoginPageCard org={org} />
      <SecurityCard org={org} />
      <MembersCard org={org} catalog={catalog} onChanged={() => void reload()} />
      <OrgHistoryCard key={`${org.version}-${org.members.map((m) => m.version).join()}`} slug={org.slug} />
      <DeleteOrgCard org={org} onDeleted={() => void navigate('/organizations', { replace: true })} />
    </Page>
  );
}
