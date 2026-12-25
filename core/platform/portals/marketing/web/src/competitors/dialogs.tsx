/** Forms of the competitors: who they are, and what their public pages show on a day. */
import { FormDate, FormDialog, FormNumber, FormRows, FormSelect, FormText, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { choices, NETWORKS, today } from '../common.tsx';
import { competitorSchema, figuresSchema } from '../schemas.ts';
import { saveCompetitor, saveFigures, type Competitor, type Detail, type FiguresInput } from './api.ts';

const EMPTY = { name: '', status: 'active', category: '', website: '', place: '', note: '', accounts: [] as Competitor['accounts'] };

export function CompetitorDialog({ competitor, own, onClose, onDone }: Readonly<{ competitor: Competitor | null; own: boolean; onClose: () => void; onDone: (c: Competitor) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(competitorSchema, {
    defaultValues: competitor ?? EMPTY,
    onSubmit: async (values) => onDone(await saveCompetitor(org.slug, competitor?.id ?? null, { ...values, own, rev: competitor?.rev })),
  });
  const title = own ? 'Your own business' : 'Add a competitor';
  return (
    <FormDialog title={competitor ? `Edit ${competitor.name}` : title} onClose={onClose} form={form}>
      <FormText name="name" label="Name" />
      <FormRows name="accounts" label="Account" addLabel="Add an account" newRow={() => ({ network: 'instagram', handle: '' })} max={12}>
        {(nameOf, i) => (
          <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: { xs: '1fr', sm: '1fr 2fr' } }}>
            <FormSelect name={nameOf('network')} label={`Network ${i + 1}`} options={choices(NETWORKS)} />
            <FormText name={nameOf('handle')} label={`Name or link ${i + 1}`} />
          </Box>
        )}
      </FormRows>
      <MoreFields title={t('Details')}>
        <Stack spacing={2.5}>
          <FormText name="website" label="Website" hint="The web search counts its pages" />
          <FormText name="place" label="City or area" hint="Helps the places search find the right one" />
          <FormText name="category" label="Category" />
          {competitor && <FormSelect name="status" label="Status" options={choices({ active: 'Active', paused: 'Paused', archived: 'Archived' })} hint="Paused ones do not refresh by themselves; archived ones are not compared." />}
        </Stack>
      </MoreFields>
      <MoreFields title={t('Notes')} defaultExpanded={Boolean(competitor?.note)}>
        <FormText name="note" label="Note" multiline />
      </MoreFields>
    </FormDialog>
  );
}

type Asked = Array<[Exclude<keyof FiguresInput, 'network' | 'day'>, string, string?]>;
const SOCIAL: Asked = [
  ['followers', 'Followers', 'As the page shows them'],
  ['engagement', 'Engagement (%)', 'Likes, comments and shares of a usual post, as a part of the followers'],
  ['postsPerWeek', 'Posts a week'],
];
const PLACE: Asked = [['rating', 'Rating', 'From 0 to 5'], ['reviews', 'Number of ratings']];
const asked = (network: string) => (network === 'google' ? PLACE : SOCIAL);

export function FiguresDialog({ competitor, onClose, onDone }: Readonly<{ competitor: Competitor; onClose: () => void; onDone: (d: Detail) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(figuresSchema, {
    defaultValues: { network: competitor.accounts[0]?.network ?? 'instagram', day: today(), followers: '', engagement: '', postsPerWeek: '', rating: '', reviews: '' },
    onSubmit: async ({ network, day, ...values }) => onDone(await saveFigures(org.slug, competitor.id, { network, day, ...Object.fromEntries(asked(network).map(([k]) => [k, values[k]])) })),
  });
  return (
    <FormDialog title={`Figures of ${competitor.name}`} description="Write down what its public page shows. Leave a field empty when you do not know it." submitLabel="Save figures" onClose={onClose} form={form}>
      <FormSelect name="network" label="Where" options={choices({ ...NETWORKS, google: 'Google ratings' })} />
      <FormDate name="day" label="Day" />
      {asked(form.watch('network')).map(([k, label, hint]) => <FormNumber key={k} name={k} label={label} hint={hint} />)}
    </FormDialog>
  );
}
