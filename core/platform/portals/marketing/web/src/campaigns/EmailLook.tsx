/** How every email made of blocks looks, and what the organization knows about its contacts beyond the usual fields. */
import {
  canManage, Card, Form, FormColor, FormNumber, FormRows, FormSelect, FormSubmit, FormText, notifySuccess, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { choices, Loading, plural, Problem } from '../common.tsx';
import { Picture } from '../planner/Composer.tsx';
import { ownFieldsSchema, themeSchema } from '../schemas.ts';
import { beside, EmailPage } from './EmailBlocks.tsx';
import { FONTS, ownFieldsPath, saveOwnFields, saveTheme, STARTS, themePath, type OwnField, type OwnFields as Own, type Theme } from './email.ts';

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } } as const;
/** What the look is tried on. */
const SAMPLE = { noLogo: false, blocks: STARTS.Invitation! };

export function EmailLook() {
  const { org } = usePortal();
  const theme = useApi<Theme>(themePath(org.slug));
  if (!theme.data) return theme.error ? <Problem error={theme.error} retry={theme.reload} /> : <Loading />;
  return <LookForm theme={theme.data} />;
}

function LookForm({ theme }: Readonly<{ theme: Theme }>) {
  const { org, session } = usePortal();
  const locked = { disabled: !canManage(session, org) };
  const form = useSchemaForm(themeSchema, {
    defaultValues: { ...theme, logoWidth: String(theme.logoWidth), round: String(theme.round) },
    onSubmit: async (v) => {
      const { changed } = await saveTheme(org.slug, v);
      notifySuccess(changed ? `Saved. ${plural(changed, 'campaign has', 'campaigns have')} the new look.` : 'Saved. Campaigns take it from now on.');
    },
  });
  const now = form.watch();
  return (
    <Card title="Look of emails made of blocks">
      <Form form={form} label="Look of emails">
        <Box sx={beside}>
          <Stack spacing={2}>
            <Picture
              address={now.logo}
              {...locked}
              pick="Pick a logo from the media library"
              field={<FormText name="logo" label="Logo address (optional)" hint="It has to start with https://" {...locked} />}
              onPicked={(address, shows) => {
                form.setValue('logo', address, { shouldDirty: true });
                if (shows && !now.logoAlt) form.setValue('logoAlt', shows);
              }}
            />
            {now.logo && (
              <>
                <FormText name="logoAlt" label="What the logo says" {...locked} />
                <Box sx={two}>
                  <FormNumber name="logoWidth" label="Width of the logo" hint="40 to 560" {...locked} />
                  <FormSelect name="logoAlign" label="Place of the logo" options={choices({ left: 'Left', center: 'Middle' })} {...locked} />
                </Box>
              </>
            )}
            <Box sx={two}>
              <FormColor name="accent" label="Buttons and links" {...locked} />
              <FormColor name="ink" label="Text" {...locked} />
              <FormColor name="paper" label="Paper" {...locked} />
              <FormColor name="background" label="Around the paper" {...locked} />
              <FormSelect name="font" label="Font" options={choices(FONTS)} {...locked} />
              <FormNumber name="round" label="Round corners" hint="0 to 24" {...locked} />
            </Box>
            <FormText name="footer" label="Last lines (optional)" multiline minRows={2} hint="Who you are and where. The way to unsubscribe comes by itself." {...locked} />
            {!locked.disabled && <div><FormSubmit>Save look</FormSubmit></div>}
          </Stack>
          <EmailPage design={SAMPLE} theme={{ ...now, logoWidth: Number(now.logoWidth), round: Number(now.round) }} />
        </Box>
      </Form>
    </Card>
  );
}

export function OwnFields() {
  const { org } = usePortal();
  const own = useApi<Own>(ownFieldsPath(org.slug));
  if (!own.data) return own.error ? <Problem error={own.error} retry={own.reload} /> : <Loading />;
  return <OwnForm items={own.data.items} />;
}

function OwnForm({ items }: Readonly<{ items: OwnField[] }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const form = useSchemaForm(ownFieldsSchema, {
    defaultValues: { items },
    onSubmit: async (v) => {
      form.reset(await saveOwnFields(org.slug, v as Own));
      notifySuccess('Own fields saved.');
    },
  });
  return (
    <Card title="Your own contact fields">
      <Form form={form} label="Your own contact fields">
        <Typography variant="body2">What you know about a contact beyond name, company and city: a birthday, a plan, a size. Write the values into Own fields of the contact, one per line like birthday: 4 May, and use {'{{birthday|soon}}'} in a message.</Typography>
        <FormRows name="items" label="Field" max={20} disabled={!manager} addLabel="Add a field" newRow={() => ({ key: '', label: '' })}>
          {(at) => (
            <Box sx={two}>
              <FormText name={at('label')} label="Name" disabled={!manager} />
              <FormText name={at('key')} label="In a message" hint="Small letters, digits and _. Empty: made from the name." disabled={!manager} />
            </Box>
          )}
        </FormRows>
        {manager && <div><FormSubmit>Save fields</FormSubmit></div>}
      </Form>
    </Card>
  );
}
