/** What both public survey pages (a link for one lead, an open link for everybody) are made of. */
import type { SurveySection } from '@dashapp/platform-ui';
import Avatar from '@mui/material/Avatar';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { StepperSection } from '../detail/tabsApi.ts';

export type PublicOrg = { name: string; logo: string | null };

export const toSections = (list: StepperSection[]): SurveySection[] =>
  list.map((s) => ({ key: s.key, title: s.title, questions: s.questions.map((q) => ({ key: q.key, label: q.label, kind: q.kind, required: q.required, options: q.options, hint: q.hint ?? undefined })) }));

export function Brand({ org }: Readonly<{ org: PublicOrg }>) {
  return (
    <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', mb: 2 }}>
      {org.logo ? <Avatar src={org.logo} alt={org.name} variant="rounded" /> : <Avatar variant="rounded">{org.name.slice(0, 1).toUpperCase()}</Avatar>}
      <Typography variant="subtitle1" component="p">{org.name}</Typography>
    </Stack>
  );
}

export function SurveyIntro({ title, description }: Readonly<{ title: string; description: string }>) {
  return (
    <>
      <Typography variant="h5" component="h1">{title}</Typography>
      {description && <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5 }}>{description}</Typography>}
    </>
  );
}
