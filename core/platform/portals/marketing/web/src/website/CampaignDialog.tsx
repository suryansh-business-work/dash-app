/** The form of a website campaign: what it says, where and when it shows, and what it asks. */
import {
  FormColor, FormDateTime, FormDialog, FormNumber, FormRows, FormSelect, FormSwitch, FormText, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, instant, localInput } from '../common.tsx';
import { paths, webCampaignSchema } from '../schemas.ts';
import { DEVICES, EFFECTS, isBar, KINDS, newCampaign, newVariant, saveCampaign, TRIGGERS, type CampaignInput, type Span, type Variant, type WebCampaign } from './api.ts';
import { Preview } from './Preview.tsx';
import { STARTS } from './templates.ts';

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } };
const heading = (title: string) => <Typography variant="subtitle2" component="h3">{title}</Typography>;

/** A campaign as the form holds it: days of this clock, paths as lines, numbers as text. */
const typed = (c: CampaignInput) => ({
  ...c, startsAt: localInput(c.startsAt), endsAt: localInput(c.endsAt), pages: c.pages.join('\n'), exceptPages: c.exceptPages.join('\n'),
  triggerValue: String(c.triggerValue), againHours: String(c.againHours), maxViews: String(c.maxViews),
  dates: c.dates.map((d) => ({ startsAt: localInput(d.startsAt), endsAt: localInput(d.endsAt) })), priority: String(c.priority),
});

export function CampaignDialog({ campaign, kind, onClose, onDone }: Readonly<{ campaign: WebCampaign | null; kind: string; onClose: () => void; onDone: (c: WebCampaign) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(webCampaignSchema, {
    defaultValues: typed(campaign ?? newCampaign(kind)),
    onSubmit: async (v) => onDone(await saveCampaign(org.slug, campaign, {
      ...(v as unknown as CampaignInput), startsAt: instant(v.startsAt), endsAt: instant(v.endsAt), dates: v.yearly ? [] : v.dates.map((d) => ({ startsAt: instant(d.startsAt), endsAt: instant(d.endsAt) })), pages: paths(v.pages), exceptPages: paths(v.exceptPages),
    })),
  });
  const [start, setStart] = useState('');
  const c = form.watch();
  const look = c.kind === 'look';
  const asks = !isBar(c.kind);
  const many = c.variants.length > 1;

  return (
    <FormDialog
      title={campaign ? `Edit ${campaign.name}` : 'New website campaign'}
      description={campaign ? 'What it was stays as a version; you can put it back.' : 'It starts as a draft. Nothing shows on the website until you start it.'}
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      {!campaign && (
        <TextField
          select label="Start from" value={start} helperText={STARTS[start]?.about ?? 'Pick one that is ready, or begin with nothing'} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
          onChange={(e) => {
            setStart(e.target.value);
            form.reset(typed(STARTS[e.target.value]?.campaign() ?? newCampaign(c.kind)));
          }}
        >
          <MenuItem value="">Nothing</MenuItem>
          {Object.entries(STARTS).map(([value, s]) => <MenuItem key={value} value={value}>{s.label}</MenuItem>)}
        </TextField>
      )}
      <FormText name="name" label="Name" hint="For your team; visitors do not see it" />
      <FormSelect name="kind" label="What it is" options={choices(KINDS)} disabled={Boolean(campaign)} onChange={(next) => form.reset({ ...typed(newCampaign(next)), name: c.name })} />
      {look && (
        <MoreFields title={t('Colour, effect and logo')} defaultExpanded>
          <Stack spacing={2.5}>
            <FormColor name="accent" label="Accent colour" hint="The website reads it as --brand-accent; the ribbon uses it too" />
            <Box sx={two}>
              <FormSelect name="effect" label="On the page" options={choices(EFFECTS)} hint="People who asked for less movement get no confetti" />
              <FormText name="logo" label="Logo for these days" hint="https://… It takes the place of the picture marked data-dash-logo" />
            </Box>
          </Stack>
        </MoreFields>
      )}
      {c.kind === 'banner' && <FormText name="place" label="Where it goes" hint={`The id of an element of your page. Put <div id="${c.place || 'dash-banner'}"></div> there once.`} />}

      {heading(look ? 'Ribbon' : 'What it says')}
      <Typography variant="body2" color="text.secondary">
        {look ? 'A thin ribbon at the top of every page. Leave it empty to change the colour only.' : 'With more than one version, each visitor keeps seeing the same one and the results say which does better.'}
      </Typography>
      <FormRows<Variant> name="variants" label="Version" newRow={newVariant} min={1} max={look ? 1 : 4} addLabel="Add a version to test">
        {(nameOf, index) => {
          const v = c.variants[index]!;
          const own = Boolean(v.background);
          const colours = (on: boolean) => {
            form.setValue(nameOf('background') as 'name', on ? '#ffffff' : '', { shouldDirty: true });
            form.setValue(nameOf('color') as 'name', on ? '#111111' : '', { shouldDirty: true });
          };
          return (
            <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 360px' } }}>
              <Stack spacing={1.5}>
                <FormText name={nameOf('title')} label="Title" />
                <FormText name={nameOf('text')} label="Text" multiline />
                <FormText name={nameOf('buttonLabel')} label="Button" />
                {!c.form.on && <FormText name={nameOf('buttonLink')} label="Button goes to" hint="https://… or a path like /sale" />}
                <MoreFields title={t('Pictures and colours')}>
                  <Stack spacing={1.5}>
                    <FormText name={nameOf('image')} label="Picture address" hint="https://…" />
                    {asks && <FormText name={nameOf('video')} label="Video address" hint="https://… to an mp4 or webm file. It starts without sound" />}
                    {many && <FormNumber name={nameOf('weight')} label="Share" hint="How often it shows next to the others, 1 to 100" />}
                    <FormControlLabel control={<Switch checked={own} onChange={(e) => colours(e.target.checked)} />} label="Own colours" />
                    {own && <FormColor name={nameOf('background')} label="Background" />}
                    {own && <FormColor name={nameOf('color')} label="Text colour" />}
                  </Stack>
                </MoreFields>
              </Stack>
              <Box><Preview campaign={c as unknown as CampaignInput} variant={v} /></Box>
            </Box>
          );
        }}
      </FormRows>

      {asks && (
        <>
          {heading('Form')}
          <FormSwitch name="form.on" label="Ask for an email address" />
          {c.form.on && (
            <>
              <FormText name="form.consent" label="What people agree to" hint="They tick it themselves; it is kept with the lead" multiline />
              <MoreFields title={t('More form options')}>
                <Stack spacing={2.5}>
                  <FormSwitch name="form.askName" label="Ask for the name" />
                  <FormSwitch name="form.askPhone" label="Ask for the phone number" />
                  <FormSwitch name="form.askMessage" label="Offer a text box for a message" />
                  <FormText name="form.thanks" label="Thanks" />
                </Stack>
              </MoreFields>
            </>
          )}
        </>
      )}

      <MoreFields title={t('Dates')}>
        <Stack spacing={2.5}>
          <Box sx={two}>
            <FormDateTime name="startsAt" label="Starts" hint="Empty: no limit" />
            <FormDateTime name="endsAt" label="Ends" hint="Empty: no limit" />
          </Box>
          <FormSwitch name="countdown" label="Show the time that is left until it ends" />
          <FormSwitch name="yearly" label="The same days every year" />
          {!c.yearly && (
            <>
              <Typography variant="body2" color="text.secondary">A festival that moves, like Diwali or Eid, gets a line for each year.</Typography>
              <FormRows<Span> name="dates" label="More dates" newRow={() => ({ startsAt: '', endsAt: '' })} max={30} addLabel="Add dates">
                {(at) => (
                  <Box sx={two}>
                    <FormDateTime name={at('startsAt')} label="From" />
                    <FormDateTime name={at('endsAt')} label="Until" />
                  </Box>
                )}
              </FormRows>
            </>
          )}
        </Stack>
      </MoreFields>
      <MoreFields title={t('Where and how often')}>
        <Stack spacing={2.5}>
          <Box sx={two}>
            <FormText name="pages" label="Show on these pages" hint="One per line, like /sale or /shop/*. Empty: every page" multiline minRows={2} />
            <FormText name="exceptPages" label="Never on these pages" hint="For example /checkout*" multiline minRows={2} />
          </Box>
          <Box sx={two}>
            <FormSelect name="device" label="Devices" options={choices(DEVICES)} />
            {!look && <FormSelect name="trigger" label="When it shows" options={choices(TRIGGERS)} onChange={(next) => form.setValue('triggerValue', next === 'scroll' ? '50' : '5')} />}
            {c.trigger === 'delay' && <FormNumber name="triggerValue" label="Seconds" hint="From 1 to 600" />}
            {c.trigger === 'scroll' && <FormNumber name="triggerValue" label="Percent of the page" hint="From 1 to 100" />}
            <FormNumber name="againHours" label="Hours until it comes back" hint="After somebody closed it. 0: never again" />
            <FormNumber name="maxViews" label="Times one visitor sees it" hint="0: no limit" />
            <FormNumber name="priority" label="Priority" hint="Of several for the same place, the highest shows" />
          </Box>
          <FormSwitch name="onceDone" label={c.form.on ? 'Not again for people who sent the form' : 'Not again for people who pressed the button'} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
