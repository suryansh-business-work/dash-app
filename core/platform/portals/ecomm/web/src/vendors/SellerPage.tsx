/** My seller pages: where a seller of the shop applies, and, once approved, sees their sales, ships their orders and asks for their products, places and removals. */
import { FormCheckbox, FormText, notifySuccess, rules, SectionHeader, useApi, useSchemaForm, Wizard, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { FormAddress, Loaded, Row, useShop } from '../common.tsx';
import { Heading, label, SELLER_STATUS, send, when } from './parts.tsx';
import type { Rules, Seller } from './types.ts';
import { Workspace } from './Workspace.tsx';

type Mine = Seller & { rules: Rules };

const paper = y.object({ kind: rules.text().required('Say what this paper is.'), number: rules.text().required('Enter its number.'), note: rules.text() });
const address = y.object({
  name: rules.text().required('Name a person to ask.'), phone: rules.text().test('phone', 'Use a phone number with at least 10 digits.', (v) => String(v).replace(/\D/g, '').length >= 10),
  line1: rules.text().required('Fill this in.'), line2: rules.text(), city: rules.text().required('Fill this in.'), region: rules.text().required('Fill this in.'),
  postalCode: rules.text().test('code', 'Use 3 to 10 characters.', (v) => String(v).length >= 3 && String(v).length <= 10), country: rules.text().required('Fill this in.'),
});
const schema = y.object({
  name: rules.text().required('Name your business.'),
  profile: y.object({ legalName: rules.text().required('Enter the name on your papers.'), taxId: rules.text(), website: rules.text(), logo: rules.text(500).test('logo', 'Use an address that starts with https://.', (v) => !v || /^https:\/\/\S+$/.test(String(v))), about: rules.text(2000).test('about', 'Say in a few words what you sell (at least 20 characters).', (v) => String(v).length >= 20) }),
  address, papers: y.array().of(paper).defined(), accept: y.boolean().oneOf([true], 'Agree to the terms to send the application.').defined(),
});

/** The steps of an application: the business, where it is, its papers, and the terms. `Save for later` keeps what is typed. */
function Application({ me, reload }: Readonly<{ me: Mine; reload: () => void }>) {
  const { api } = useShop();
  const rows = Math.max(me.rules.papersNeeded, me.papers.length);
  const form = useSchemaForm(schema, {
    defaultValues: {
      name: me.name, profile: { logo: '', ...me.profile }, address: me.address, accept: false,
      papers: Array.from({ length: rows }, (_, i) => me.papers[i] ?? { kind: '', number: '', note: '' }),
    },
    onSubmit: async ({ accept, ...values }) => {
      await send(`${api}/seller/application`, { ...values, step: 4 }, 'PUT');
      await send(`${api}/seller/application/submit`, { accept, version: me.rules.version });
      notifySuccess('Your application was sent. The shop will look at it.');
      reload();
    },
  });
  const later = async () => {
    const { accept: _, ...values } = form.getValues();
    await send(`${api}/seller/application`, { ...values, step: 1 }, 'PUT');
    notifySuccess('Saved. Come back any time.');
  };
  return (
    <Stack spacing={2}>
      {me.status === 'changes' && <Alert severity="warning">The shop asks for changes: {me.note}</Alert>}
      <Wizard form={form} submitLabel="Send the application" steps={[
        { label: 'Your business', fields: ['name', 'profile'], content: (
          <Stack spacing={1.5}>
            <FormText name="name" label="How you are called on the shop page" size="small" required />
            <Row>
              <FormText name="profile.legalName" label="Name on your papers" size="small" required />
              <FormText name="profile.taxId" label="Tax or company number" size="small" />
              <FormText name="profile.website" label="Website" size="small" />
            </Row>
            <FormText name="profile.logo" label="Address of your logo" size="small" hint="A picture on the web, starting with https://. It stands on your page of the shop." />
            <FormText name="profile.about" label="What you sell" size="small" multiline minRows={3} hint="A few lines, at least 20 characters." required />
          </Stack>
        ) },
        { label: 'Where you are', fields: ['address'], content: <FormAddress name="address" group="Business address" /> },
        { label: 'Papers', fields: ['papers'], optional: rows === 0, content: (
          <Stack spacing={1.5}>
            {form.errors.papers && <Alert severity="error">{form.errors.papers}</Alert>}
            <Typography variant="body2" color="text.secondary">{rows ? `The shop asks for ${me.rules.papersNeeded} papers. Write what each is and its number; the shop looks at the papers themselves outside this page.` : 'The shop asks for no papers.'}</Typography>
            {Array.from({ length: rows }, (_, i) => (
              <Row key={i} columns={3}>
                <FormText name={`papers.${i}.kind`} label={`Paper ${i + 1}: what it is`} size="small" hint="A tax certificate, a licence" />
                <FormText name={`papers.${i}.number`} label={`Paper ${i + 1}: its number`} size="small" />
                <FormText name={`papers.${i}.note`} label={`Paper ${i + 1}: a note`} size="small" />
              </Row>
            ))}
          </Stack>
        ) },
        { label: 'Terms', fields: ['accept'], content: (
          <Stack spacing={1.5}>
            <Heading>What you agree to (version {me.rules.version})</Heading>
            <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{me.rules.agreement}</Typography>
            <FormCheckbox name="accept" label="I have read the terms and agree to them" />
          </Stack>
        ) },
      ]} />
      <Button color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => void later()}>Save for later</Button>
    </Stack>
  );
}

const WAITING: Record<string, string> = {
  pending: 'The shop is looking at your application. You will get an email when there is an answer.',
  rejected: 'The shop did not accept your application.',
  suspended: 'The shop paused your selling. Your products are hidden until it is lifted.',
  removed: 'You are no longer a seller of this shop.',
};

function Home({ me, reload }: Readonly<{ me: Mine; reload: () => void }>) {
  if (me.status === 'approved') return <Workspace />;
  if (WAITING[me.status]) {
    return (
      <Stack spacing={1.5}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>{label(SELLER_STATUS, me.status)}{me.submittedAt && <Typography variant="body2">Sent {when(me.submittedAt)}</Typography>}</Stack>
        <Alert severity={me.status === 'pending' ? 'info' : 'warning'}>{WAITING[me.status]}{me.note && ` ${me.note}`}</Alert>
      </Stack>
    );
  }
  return <Application me={me} reload={reload} />;
}

export function SellerPage({ title }: Readonly<{ title: string }>) {
  const { api } = useShop();
  const state = useApi<Mine>(`${api}/seller`);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Your application, your products, orders and money in this shop." />
      <Loaded state={state}>{(me) => <Home me={me} reload={state.reload} />}</Loaded>
    </Stack>
  );
}
