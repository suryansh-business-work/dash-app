/** Approvals: what waits for a decision, deciding it (managers), and every approval so far. */
import { canManage, Card, Form, formatDate, FormDialog, FormRadio, FormSubmit, FormSwitch, FormText, KeyValues, listQuery, moduleApi, ModuleSection, notifySuccess, sectionPath, SectionHeader, Stat, useApi, useConfirm, usePortal, useSchemaForm, withQuery, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { approvalRulesPath, approvalsSummaryPath, decide, saveApprovalRules, str, withdrawApproval, type ApprovalRules, type ApprovalSummary, type Page } from './api.ts';
import { choices, Empty, Loading, Problem, Status, useModule, useRun } from './common.tsx';
import { approvalRulesSchema, decisionSchema } from './schemas.ts';

const KINDS: Record<string, string> = { post: 'Post', campaign: 'Campaign', reply: 'Inbox answer', 'web-campaign': 'Website campaign', contest: 'Contest', 'contest-result': 'Winners', content: 'Content', banner: 'Banner', coupon: 'Coupon', other: 'Other' };
/** What a yes does. */
const DOES: Record<string, string> = {
  campaign: 'Approving launches the campaign.', reply: 'Approving sends the answer.', 'web-campaign': 'Approving puts it on the website.',
  contest: 'Approving opens the contest on its day.', 'contest-result': 'Approving publishes the winners for everybody.',
};

/** Where one can look at what a request is about: [button, section, the record in the address]. */
function about(v: PortalRecord['values']): [string, string, string] | null {
  if (str(v.campaign)) return ['Open the campaign', 'campaigns', `?campaign=${str(v.campaign)}`];
  if (v.kind === 'web-campaign') return ['Open the website campaign', 'website', `?web=${str(v.work)}`];
  if (v.kind === 'contest') return ['Open the contest', 'contests', `?contest=${str(v.work)}`];
  if (v.kind === 'contest-result') {
    const [what, id, period] = str(v.work).split(':');
    return what === 'contest' ? ['Open the contest', 'contests', `?contest=${id}`] : ['Open the leaderboard', 'points', `?board=${id}&period=${period}`];
  }
  if (v.kind !== 'reply') return null;
  return str(v.work) ? ['Open the chat', 'chats', `?chat=${str(v.work)}`] : ['Open the inbox', 'inbox', ''];
}

export function Approvals({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const module = useModule('approvals');
  const summary = useApi<ApprovalSummary>(approvalsSummaryPath(org.slug));
  const pending = useApi<Page>(withQuery(moduleApi(org.slug, 'approvals'), listQuery({ filters: { status: 'pending' }, pageSize: 50 })));
  const [deciding, setDeciding] = useState<PortalRecord | null>(null);
  const [reload, setReload] = useState(0);
  const manager = canManage(session, org);
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const reread = () => {
    setDeciding(null);
    pending.reload();
    summary.reload();
    setReload((n) => n + 1);
  };
  const takeBack = async (a: PortalRecord) => {
    if (!(await confirm({ title: 'Take the request back?', message: `${str(a.values.title)} can be changed again and goes nowhere until you ask again.`, confirmLabel: 'Take it back' }))) return;
    if (await run(() => withdrawApproval(org.slug, a.id), 'Taken back.')) reread();
  };

  const s = summary.data;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Posts and other work that needs a yes before it goes out." />
      {s && (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(4, 1fr)' } }}>
          <Stat label="Awaiting approval" value={s.awaiting} />
          <Stat label="Running now" value={s.runningNow} hint="Posts being published" />
          <Stat label="Failed this week" value={s.failedThisWeek} hint="Automation runs that failed" />
          <Stat label="Time to decide" value={s.medianDecisionHours === null ? '—' : `${s.medianDecisionHours} h`} hint="Median, request to decision" />
        </Box>
      )}
      {pending.loading && !pending.data && <Loading />}
      {pending.error && !pending.data && <Problem error={pending.error} retry={pending.reload} />}
      {pending.data && pending.data.items.length === 0 && (
        <Empty>Nothing to approve. Items appear here when an editor submits or an agent policy requires a check.</Empty>
      )}
      {pending.data?.items.map((a) => {
        const v = a.values;
        const look = about(v);
        return (
          <Card key={a.id} title={str(v.title)} action={<Status value={v.status} />}>
            <Stack spacing={1}>
              <KeyValues
                columns={3}
                items={[
                  ['Kind', KINDS[str(v.kind)] ?? str(v.kind)],
                  ['Asked by', str(v.requestedBy)],
                  ['Reviewer', str(v.reviewer) || 'Any manager'],
                  ['Due', str(v.dueDate) ? formatDate(str(v.dueDate)) : null],
                ]}
              />
              {str(v.details) && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(v.details)}</Typography>}
              <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
                {manager && (!str(v.reviewer) || str(v.reviewer).toLowerCase() === session.user.email.toLowerCase()) && <Button variant="contained" size="small" onClick={() => setDeciding(a)}>Decide</Button>}
                {manager && str(v.reviewer) && str(v.reviewer).toLowerCase() !== session.user.email.toLowerCase() && <Typography variant="body2" sx={{ alignSelf: 'center' }}>Only {str(v.reviewer)} decides this.</Typography>}
                {look && <Button component={Link} to={sectionPath(org.slug, look[1]) + look[2]} size="small">{look[0]}</Button>}
                {str(v.requestedBy).toLowerCase() === session.user.email.toLowerCase() && <Button size="small" color="inherit" disabled={busy} onClick={() => void takeBack(a)}>Take back</Button>}
              </Stack>
            </Stack>
          </Card>
        );
      })}
      {manager && <Rules />}
      <ModuleSection key={reload} module={module} title="All approvals" />
      {deciding && (
        <DecisionDialog
          approval={deciding}
          onClose={() => setDeciding(null)}
          onDone={reread}
        />
      )}
    </Stack>
  );
}

/** What members may not do alone. */
function Rules() {
  const { org } = usePortal();
  const rules = useApi<ApprovalRules>(approvalRulesPath(org.slug));
  if (!rules.data) return rules.error ? <Problem error={rules.error} retry={rules.reload} /> : <Loading />;
  return <RulesForm rules={rules.data} />;
}

function RulesForm({ rules }: Readonly<{ rules: ApprovalRules }>) {
  const { org } = usePortal();
  const form = useSchemaForm(approvalRulesSchema, {
    defaultValues: rules,
    onSubmit: async (v) => {
      await saveApprovalRules(org.slug, v);
      notifySuccess('Saved.');
    },
  });
  return (
    <Card title="What needs a yes">
      <Form form={form} label="What needs a yes">
        <Typography variant="body2">Members always ask before a campaign, a website campaign or a contest starts, and before winners are published. Whether posts need it is in the settings of the posts.</Typography>
        <FormSwitch name="replies" label="Members’ answers to comments and direct messages wait for an owner or admin" />
        <div><FormSubmit>Save</FormSubmit></div>
      </Form>
    </Card>
  );
}

const DECISIONS = { approved: 'Approve', 'changes-requested': 'Request changes', rejected: 'Reject' };

export function DecisionDialog({ approval, onClose, onDone }: Readonly<{ approval: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(decisionSchema, {
    defaultValues: { decision: 'approved', note: '' },
    onSubmit: async ({ decision, note }) => {
      await decide(org.slug, approval.id, decision, note);
      onDone();
    },
  });
  return (
    <FormDialog
      title="Decide"
      description={`${DOES[str(approval.values.kind)] ?? 'Approve to let it continue.'} Reject it or ask for changes to stop it, and say why in the note.`}
      submitLabel={DECISIONS[form.watch('decision') as keyof typeof DECISIONS]}
      onClose={onClose}
      form={form}
    >
      <Typography variant="body2">{str(approval.values.title)}</Typography>
      <FormRadio name="decision" label="Decision" options={choices(DECISIONS)} />
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}
