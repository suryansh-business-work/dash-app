/**
 * The organization's plain lists (departments, locations, policies, partners, people who want to hear about a plan):
 * the shared list page, which only owners and admins may write to. The server refuses everyone else as well.
 */
import { Card, FormDialog, FormText, ModuleSection, notifySuccess, Problem, Stat, UrlTabs, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useMemo, useState } from 'react';
import { interestPath, tellPlan, type Interest, type PlanInterest as Plan } from './api.ts';
import { ReadOnly, useManager } from './common.tsx';
import { PartnerPeople } from './PartnerPeople.tsx';
import { Lines, useModule } from './people.tsx';
import { launchSchema } from './waitlist/schemas.ts';

type Page = Readonly<{ title: string }>;

/** A module's list page; `without` are fields that have a page of their own. */
function ManagedList({ id, title, without = '' }: Page & Readonly<{ id: string; without?: string }>) {
  const manager = useManager();
  const module = useModule(id);
  const shown = useMemo(() => ({
    ...module,
    fields: module.fields.filter((f) => f.key !== without),
    writes: manager ? module.writes : ('extension' as const),
  }), [module, manager, without]);
  return (
    <Stack spacing={2}>
      {!manager && <ReadOnly />}
      <ModuleSection module={shown} title={title} level={1} />
    </Stack>
  );
}

export const Departments = ({ title }: Page) => <ManagedList id="departments" title={title} />;
/** The zones are text for machines here: they are edited under Service areas, and stay as they are in this form. */
export const Locations = ({ title }: Page) => <ManagedList id="locations" title={title} without="zones" />;
export const Policies = ({ title }: Page) => <ManagedList id="policies" title={title} />;
/** The companies, and who works for them. */
export const Partners = ({ title }: Page) => (
  <UrlTabs
    label="Partners"
    items={[
      { value: 'companies', label: 'Companies', content: <ManagedList id="partners" title={title} without="people" /> },
      { value: 'people', label: 'People', content: <PartnerPeople /> },
    ]}
  />
);

/** Who asked to hear about membership. A plain member only finds their own address. */
export function Subscribers({ title }: Page) {
  const manager = useManager();
  return (
    <Stack spacing={2}>
      {manager && <PlanInterest />}
      <ManagedList id="membership-subscribers" title={title} />
    </Stack>
  );
}

/** One email to each who waits to hear about a plan and was not told yet. */
function TellDialog({ plan, onClose, onSent }: Readonly<{ plan: Plan; onClose: () => void; onSent: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(launchSchema, {
    defaultValues: { subject: `${plan.plan} is open`, text: 'Hello {{name}},\n\n{{plan}} is open now. Come and join us!' },
    onSubmit: async (v) => {
      const { sent, left } = await tellPlan(org.slug, { ...v, plan: plan.id });
      notifySuccess(left > 0 ? `${sent} emails are on their way. ${left} people still wait: send again for the rest.` : `${sent} emails are on their way.`);
      onSent();
    },
  });
  return (
    <FormDialog title={`Tell those who wait for ${plan.plan}`} description={`${plan.toTell} people get one email each. It cannot be taken back. Who unsubscribed gets none.`} form={form} submitLabel="Send the emails" busyLabel="Sending…" onClose={onClose}>
      <FormText name="subject" label="Subject" required />
      <FormText name="text" label="Text" hint="{{name}} is the person's name, {{plan}} the plan." required multiline minRows={5} />
    </FormDialog>
  );
}

function PlanInterest() {
  const { org } = usePortal();
  const answer = useApi<{ total: Interest; plans: Plan[] }>(interestPath(org.slug));
  const [telling, setTelling] = useState<Plan | null>(null);
  if (answer.error) return <Problem error={answer.error} retry={answer.reload} />;
  if (!answer.data) return null;
  const { total, plans } = answer.data;
  const asked = plans.filter((p) => p.subscribed + p.members + p.unsubscribed > 0);
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' } }}>
        <Stat label="Waiting to hear" value={total.subscribed} />
        <Stat label="Became members" value={total.members} />
        <Stat label="Unsubscribed" value={total.unsubscribed} />
      </Box>
      {asked.length > 0 && (
        <Card title="Interest by plan">
          <Lines
            label="Interest by plan"
            heads={['Plan', 'Waiting', 'Told', 'Members', 'Unsubscribed', 'Do']}
            rows={asked.map((p) => ({
              id: p.id,
              cells: [
                p.plan ?? 'No plan named', p.subscribed, p.told || '—', p.members, p.unsubscribed,
                p.id ? <Button key="tell" size="small" variant="outlined" color="inherit" aria-label={`Tell them: ${p.plan}`} disabled={p.toTell === 0} onClick={() => setTelling(p)} sx={{ minHeight: 44 }}>Tell them</Button> : '—',
              ],
            }))}
          />
        </Card>
      )}
      {telling && <TellDialog plan={telling} onClose={() => setTelling(null)} onSent={() => { setTelling(null); answer.reload(); }} />}
    </Stack>
  );
}
