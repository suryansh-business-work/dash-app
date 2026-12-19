/** Campaigns: the dashboard, the list, one campaign, making one, what a person got, and the sending rules. */
import { ModuleDataTable, ModuleSection, SectionHeader, UrlTabs, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useModule } from '../common.tsx';
import { CampaignPage } from './CampaignPage.tsx';
import { CampaignSettings } from './CampaignSettings.tsx';
import { CampaignWizard } from './CampaignWizard.tsx';
import { Compare } from './Compare.tsx';
import { Dashboard } from './Dashboard.tsx';
import { ByPerson } from './PersonHistory.tsx';
import { SocialDialog } from './SocialDialogs.tsx';

export function Campaigns({ title }: Readonly<{ title: string }>) {
  const module = useModule('campaigns');
  const [params, setParams] = useSearchParams();
  const [social, setSocial] = useState(false);
  const open = (id: string) => setParams({ campaign: id });
  const id = params.get('campaign');
  const edit = params.get('edit');
  if (edit !== null) return <CampaignWizard id={edit} onCancel={() => setParams(edit ? { campaign: edit } : {})} onDone={open} />;
  if (id) return <CampaignPage key={id} id={id} onBack={() => setParams({ selectedtab: 'all' })} onEdit={() => setParams({ edit: id })} onOpen={open} />;

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Email and WhatsApp to an audience, and social posts that go out together: check, approve and launch them, and see how they did."
        actions={(
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button onClick={() => setSocial(true)}>New social campaign</Button>
            <Button variant="contained" onClick={() => setParams({ edit: '' })}>New campaign</Button>
          </Stack>
        )}
      />
      <UrlTabs
        label="Campaign views"
        items={[
          { value: 'overview', label: 'Overview', content: <Dashboard onOpen={open} /> },
          { value: 'all', label: 'All campaigns', content: <ModuleDataTable module={module} tableId="marketing-campaigns" onRowClick={(r: PortalRecord) => open(r.id)} emptyText="No campaigns yet." /> },
          { value: 'compare', label: 'Compare', content: <Compare onOpen={open} /> },
          { value: 'person', label: 'By person', content: <ByPerson onOpen={open} /> },
          { value: 'plans', label: 'Budgets and other channels', content: <ModuleSection module={module} title="Budgets and other channels" /> },
          { value: 'rules', label: 'Sending rules', content: <CampaignSettings /> },
        ]}
      />
      {social && <SocialDialog onClose={() => setSocial(false)} onDone={(made) => { setSocial(false); open(made); }} />}
    </Stack>
  );
}
