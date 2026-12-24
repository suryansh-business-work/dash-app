/**
 * What this organization records, for how long, and how. Every organization has its own: nothing here is shared between
 * them, and a new one starts with settings that record little.
 */
import {
  ApiError, Card, errorMessage, FormAutocomplete, FormCheckboxes, FormField, FormNumber, FormSelect, FormSwitch, FormTags, FormText, FormTime, msg, notifyError, notifySuccess, notifyWarning, RichTextEditor, rules,
  sectionPath, SectionedForm, t, useApi, usePortal, useSchemaForm, y, type FormSection,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link as To } from 'react-router-dom';
import { api, previewSettings, saveSettings, type ConsentText, type Named, type SavedSettings, type Settings as Values } from './api.ts';
import { Frame, Loaded, WEEK, weekOptions, While } from './common.tsx';
import { ConsentWords } from './Consent.tsx';

const CORNERS: ReadonlyArray<[string, string]> = [['top-left', msg('Top left')], ['top-right', msg('Top right')], ['bottom-left', msg('Bottom left')], ['bottom-right', msg('Bottom right')]];
const on = () => y.boolean().defined();
const days = () => y.array(y.string().oneOf(WEEK).defined()).defined();
const time = () => y.string().trim().required().matches(/^([01]\d|2[0-3]):[0-5]\d$/, msg('Enter a time like 09:00'));
/** The app may send a day up to a month late, so its details have to stay at least that long. */
const LEAST_DAYS = 35;

export const SETTINGS = y.object({
  intervalMinutes: rules.whole(1, 60), syncMinutes: rules.whole(1, 60),
  screenshots: y.object({ perInterval: rules.whole(0, 10), random: on(), blur: on(), maxWidth: rules.whole(640, 3840), quality: rules.whole(1, 100), sound: on(), inApp: on() }),
  windowTitles: on(),
  webcam: y.object({ enabled: on(), corner: y.string().oneOf(CORNERS.map(([value]) => value)).required() }),
  idle: y.object({ afterSeconds: rules.whole(60, 3600), pauseMinutes: rules.whole(0, 240) }),
  schedule: y.object({
    enabled: on(), start: time(),
    days: days().when('enabled', { is: true, then: (list) => list.min(1, msg('Choose at least one day')) }),
    stop: time().test('other', msg('Choose another time than the start'), (stop, { parent }) => stop !== parent.start),
  }),
  location: y.object({ enabled: on(), everyMinutes: rules.whole(5, 240), minMeters: rules.whole(50, 10_000) }),
  offComputer: y.object({ enabled: on(), maxDaysBack: rules.whole(1, 90) }),
  deleteScreenshots: y.object({ allowed: on(), withinMinutes: rules.whole(1, 10_080) }),
  keep: y.object({
    screenshotDays: rules.whole(0, 3650),
    activityDays: rules.whole(0, 3650).test('least', () => t('Use {{days}} days or more, or 0 to keep it', { days: LEAST_DAYS }), (n) => n === 0 || n >= LEAST_DAYS),
  }),
  work: y.object({ days: days(), targetMinutes: rules.whole(0, 1440), recordDaysOff: on() }),
  attendance: on(), askAttendance: on(),
  digest: y.object({ daily: on(), weekly: on(), hour: rules.whole(0, 23), to: y.array(rules.email().defined()).max(20).defined() }),
  ownReport: y.object({ daily: on(), weekly: on(), monthly: on(), hour: rules.whole(0, 23) }),
  billing: y.object({ currency: y.string().trim().uppercase().matches(/^[A-Z]{3}$/, { message: msg('Use three letters, such as EUR'), excludeEmptyString: true }).default('') }),
  loginLink: rules.text(300),
  consentText: rules.text(20_000), consentName: on(), consentPolicy: y.string().default(''),
  breaks: on(), defaultProject: y.string().default(''),
});

const escaped = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const asHtml = (text: string) => !text || text.startsWith('<') ? text : text.split(/\n{2,}/).map((p) => `<p>${escaped(p).replace(/\n/g, '<br>')}</p>`).join('');

/** What can be chosen, with what was chosen before and is gone, so that the field does not look empty. */
const offered = (list: readonly Named[], chosen: string, gone: string) => [
  ...list.map(({ id, name }) => ({ value: id, label: name })), ...(chosen && !list.some((p) => p.id === chosen) ? [{ value: chosen, label: gone }] : []),
];

const Pair = ({ children }: Readonly<{ children: ReactNode }>) => <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { sm: '1fr 1fr' }, alignItems: 'start' }}>{children}</Box>;
const Group = ({ children }: Readonly<{ children: ReactNode }>) => <Stack spacing={2}>{children}</Stack>;

/** The organization's own words. Plain text of before there was an editor opens as paragraphs. */
function OwnWords({ hint }: Readonly<{ hint: string }>) {
  return (
    <FormField<string> name="consentText">
      {({ value, onChange, error }) => <RichTextEditor label={t('Your own words')} value={asHtml(value)} onChange={onChange} maxLength={5000} error={Boolean(error)} helperText={error ?? hint} />}
    </FormField>
  );
}

/** The text people will be asked to accept, made of the values on the page. */
function Preview({ values, version }: Readonly<{ values: () => Promise<Values | null>; version: number }>) {
  const { org } = usePortal();
  const [text, setText] = useState<ConsentText | null>(null);
  const [busy, setBusy] = useState(false);
  const show = async () => {
    setBusy(true);
    try {
      const now = await values();
      if (now) setText((await previewSettings(org.slug, now, version)).consent);
      else notifyWarning(t('Correct the marked fields first.'));
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Stack spacing={1.5}>
      <Box><Button variant="outlined" color="inherit" disabled={busy} onClick={() => void show()}>{t('Show what people will read')}</Button></Box>
      {text && <Box role="region" aria-label={t('What people will read')} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 2 }}><ConsentWords consent={text} /></Box>}
    </Stack>
  );
}

function sections(org: string, saved: SavedSettings, preview: ReactNode, login: ReactNode): FormSection[] {
  return [
    {
      id: 'capture', title: t('What is recorded'), description: t('How often the app counts, and screenshots.'), fields: ['intervalMinutes', 'syncMinutes', 'screenshots', 'windowTitles', 'deleteScreenshots', 'webcam'],
      content: (
        <Group>
          <Pair>
            <FormNumber name="intervalMinutes" label={t('Minutes of a piece')} hint={t('Keys and clicks are counted for each piece. What people type is never recorded.')} />
            <FormNumber name="syncMinutes" label={t('Send every … minutes')} />
            <FormNumber name="screenshots.perInterval" label={t('Screenshots in each piece')} hint={t('0: no screenshots at all.')} />
            <FormNumber name="screenshots.maxWidth" label={t('Widest screenshot (pixels)')} />
            <FormNumber name="screenshots.quality" label={t('Picture quality (1 to 100)')} />
          </Pair>
          <FormSwitch name="screenshots.random" label={t('At a random moment of the piece')} />
          <FormSwitch name="screenshots.blur" label={t('Blur every screenshot before it leaves the computer')} />
          <FormSwitch name="screenshots.sound" label={t('Play a sound when one is taken')} />
          <FormSwitch name="screenshots.inApp" label={t('Show people their own screenshots in the app')} hint={t('On their page here they always see them.')} />
          <FormSwitch name="deleteScreenshots.allowed" label={t('People may delete a screenshot of their own')} />
          <While name="deleteScreenshots.allowed"><FormNumber name="deleteScreenshots.withinMinutes" label={t('Within … minutes after it was taken')} sx={{ maxWidth: 320 }} /></While>
          <FormSwitch name="windowTitles" label={t('Record window titles too')} hint={t('Titles can hold private words, such as the subject of an email. Off: only the names of the apps.')} />
          <FormSwitch name="webcam.enabled" label={t('Add a camera picture to each screenshot')} hint={t('Very personal. In many places you may not do this without a good reason.')} />
          <While name="webcam.enabled"><FormSelect name="webcam.corner" label={t('Corner of the camera picture')} options={CORNERS.map(([value, label]) => ({ value, label: t(label) }))} sx={{ maxWidth: 320 }} /></While>
        </Group>
      ),
    },
    {
      id: 'consent', title: t('Consent text'), description: t('Nothing is recorded before a person accepted it. A new text asks everybody again.'), fields: ['consentText', 'consentPolicy', 'consentName'],
      content: (
        <Group>
          <OwnWords hint={t('Why you track time, and whom to ask. The facts about what is recorded are added by themselves and cannot be removed.')} />
          <FormSelect
            name="consentPolicy" label={t('Policy')} none={t('No policy')} options={offered(saved.policies, saved.settings.consentPolicy, t('A policy that is no longer published'))} sx={{ maxWidth: 420 }}
            hint={t('A published policy of your Legal portal. People read it after your own words and sign it with their full name; a new wording asks them again.')}
          />
          <FormSwitch name="consentName" label={t('Ask for the full name')} hint={t('People type it when they accept, and it is kept with their consent. With a policy it is always asked for.')} />
          {preview}
        </Group>
      ),
    },
    {
      id: 'idle', title: t('Pauses and automatic start'), fields: ['idle', 'breaks', 'schedule'],
      content: (
        <Group>
          <Pair>
            <FormNumber name="idle.afterSeconds" label={t('Idle after … seconds without keyboard and mouse')} />
            <FormNumber name="idle.pauseMinutes" label={t('Stop after … idle minutes')} hint={t('0: never stop by itself.')} />
          </Pair>
          <FormSwitch name="breaks" label={t('Keep how long lunch, breaks, meetings and absences take')} hint={t('As people say it themselves with their status. Reports show it on its own; it never counts as work.')} />
          <FormSwitch name="schedule.enabled" label={t('Start and stop by itself')} hint={t('In each person’s own time zone. Only for people who accepted the consent text.')} />
          <While name="schedule.enabled">
            <FormCheckboxes name="schedule.days" label={t('On')} options={weekOptions()} />
            <Pair><FormTime name="schedule.start" label={t('Start')} /><FormTime name="schedule.stop" label={t('Stop')} hint={t('Earlier than the start: the next day.')} /></Pair>
          </While>
        </Group>
      ),
    },
    {
      id: 'work', title: t('Expected hours and attendance'), fields: ['work', 'attendance', 'askAttendance'],
      content: (
        <Group>
          <FormCheckboxes name="work.days" label={t('Working days')} options={weekOptions()} hint={t('For everybody without days of their own (People page).')} />
          <FormNumber name="work.targetMinutes" label={t('Minutes a day')} hint={t('480 is 8 hours. 0: nothing is expected.')} sx={{ maxWidth: 320 }} />
          <FormSwitch name="work.recordDaysOff" label={t('Allow recording on days off')} hint={t('Off: the app does not start on a day off, a holiday or a whole day of leave, and says why.')} />
          <FormSwitch name="attendance" label={t('The first session of a day marks the person as present')} hint={t('HR takes over the day, without any details.')} />
          <While name="attendance">
            <FormSwitch name="askAttendance" label={t('People mark their attendance before the app records')} hint={t('They choose how they work today, and can add a note. You name the marks on the page Lists.')} />
          </While>
        </Group>
      ),
    },
    {
      id: 'away', title: t('Off-computer time'), description: t('Meetings, visits and calls people claim.'), fields: ['offComputer'],
      content: (
        <Group>
          <FormSwitch name="offComputer.enabled" label={t('People may claim time away from the computer')} />
          <While name="offComputer.enabled"><FormNumber name="offComputer.maxDaysBack" label={t('At most … days back')} sx={{ maxWidth: 320 }} /></While>
          <Typography variant="body2">{t('The reasons to choose from are on the page')} <Link component={To} to={sectionPath(org, 'lists')}>{t('Lists')}</Link>.</Typography>
        </Group>
      ),
    },
    {
      id: 'places', title: t('Places'), description: t('Where the computer is while time is recorded.'), fields: ['location'],
      content: (
        <Group>
          <FormSwitch name="location.enabled" label={t('Record places')} hint={t('Off unless you need it: where somebody is, is personal. Each person has to allow it on their computer too.')} />
          <While name="location.enabled"><Pair><FormNumber name="location.everyMinutes" label={t('Every … minutes')} /><FormNumber name="location.minMeters" label={t('Only after … metres')} /></Pair></While>
        </Group>
      ),
    },
    {
      id: 'mails', title: t('Reports by email'), fields: ['digest', 'ownReport'],
      content: (
        <Group>
          <Typography variant="h3">{t('Hours of the team')}</Typography>
          <FormSwitch name="digest.daily" label={t('Team hours every day')} />
          <FormSwitch name="digest.weekly" label={t('Team hours every week')} />
          <FormNumber name="digest.hour" label={t('Team email at … o’clock (0 to 23)')} sx={{ maxWidth: 320 }} />
          <FormTags name="digest.to" label={t('To')} hint={t('Email addresses. Empty: your owners and admins.')} />
          <Typography variant="h3">{t('Their own hours, to each person')}</Typography>
          <FormSwitch name="ownReport.daily" label={t('Own hours every day')} />
          <FormSwitch name="ownReport.weekly" label={t('Own hours every week')} />
          <FormSwitch name="ownReport.monthly" label={t('Own hours every month')} />
          <FormNumber name="ownReport.hour" label={t('Own email at … o’clock (0 to 23)')} sx={{ maxWidth: 320 }} />
        </Group>
      ),
    },
    {
      id: 'billing', title: t('Billing and projects'), fields: ['billing', 'defaultProject'],
      content: (
        <Group>
          <FormAutocomplete name="billing.currency" label={t('Currency')} options={Intl.supportedValuesOf('currency').map((value) => ({ value, label: value }))} hint={t('Empty: the currency of your organization, {{currency}}.', { currency: saved.currency })} />
          <FormSelect
            name="defaultProject" label={t('Project for time without one')} none={t('No project')} options={offered(saved.projects, saved.settings.defaultProject, t('A project that is no longer open'))} sx={{ maxWidth: 420 }}
            hint={t('When somebody chose no project, the time counts for this one, if they may work on it.')}
          />
          <Typography variant="body2">
            <Link component={To} to={sectionPath(org, 'billing')}>{t('Rates and budgets')}</Link> · <Link component={To} to={sectionPath(org, 'projects')}>{t('Projects')}</Link> · <Link component={To} to={sectionPath(org, 'tasks')}>{t('Tasks')}</Link>
          </Typography>
        </Group>
      ),
    },
    {
      id: 'keep', title: t('How long it is kept'), description: t('After that it is deleted for good. The hours of a day stay.'), fields: ['keep'],
      content: (
        <Pair>
          <FormNumber name="keep.screenshotDays" label={t('Days to keep screenshots')} hint={t('0: forever. Keep them no longer than you need.')} />
          <FormNumber name="keep.activityDays" label={t('Days to keep counts, apps and places')} hint={t('35 or more; 0: forever.')} />
        </Pair>
      ),
    },
    { id: 'login', title: t('Sign-in of the app'), description: t('The app opens the login page of your organization in the browser. It never sees a password.'), fields: ['loginLink'], content: login },
  ];
}

const LABELS: Readonly<Record<string, string>> = {
  'schedule.days': msg('Days of the automatic start'), 'schedule.stop': msg('Stop'), 'schedule.start': msg('Start'), 'keep.activityDays': msg('Days to keep counts, apps and places'), loginLink: msg('Link of your login page'),
  'billing.currency': msg('Currency'), consentPolicy: msg('Policy'), defaultProject: msg('Project for time without one'), 'digest.to': msg('To'), consentText: msg('Your own words'),
};

function SettingsForm({ saved, onSaved }: Readonly<{ saved: SavedSettings; onSaved: (next: SavedSettings | null) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(SETTINGS, {
    defaultValues: saved.settings,
    onSubmit: async (values) => {
      try {
        const next = await saveSettings(org.slug, values as Values, saved.version);
        notifySuccess(next.consent.version === saved.consent.version ? t('Saved. The apps follow within a minute.') : t('Saved. Everybody is asked to accept the new consent text before more is recorded.'));
        onSaved(next);
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 409) throw e;
        notifyWarning(t('Somebody else changed the settings. These are the latest: make your change again.'));
        onSaved(null);
      }
    },
  });
  const values = async () => (await form.trigger() ? SETTINGS.cast(form.getValues()) as Values : null);
  const login = (
    <Stack spacing={2}>
      <FormText name="loginLink" label={t('Link of your login page')} hint={t('Such as “acme”, or the whole address. You make the page in the Admin portal. Empty: the standard login page.')} />
      <Typography variant="body2">{t('People can enter this link in the app to see your name, logo and picture before they sign in.')}</Typography>
    </Stack>
  );
  return (
    <SectionedForm
      form={form} sections={sections(org.slug, saved, <Preview values={values} version={saved.version} />, login)} continueLabel={null} labelOf={(key) => t(LABELS[key] ?? key)}
      status={form.changed && <Typography variant="body2">{t('Changes are not saved yet.')}</Typography>}
    />
  );
}

function Loadable() {
  const { org } = usePortal();
  const state = useApi<SavedSettings>(api(org.slug, 'settings'));
  const [newest, setNewest] = useState<SavedSettings | null>(null);
  const take = (next: SavedSettings | null) => {
    setNewest(next);
    if (!next) state.reload();
  };
  return (
    <Loaded state={state}>{(loaded) => {
      const saved = newest ?? loaded;
      if (!saved.mayEdit) {
        return (
          <Card>
            <Stack spacing={2}><Alert severity="info">{t('Only the owners and admins of {{org}} change these settings. This is what they are now.', { org: org.name })}</Alert><ConsentWords consent={saved.consent} /></Stack>
          </Card>
        );
      }
      return <SettingsForm key={saved.version} saved={saved} onSaved={take} />;
    }}</Loaded>
  );
}

export function Settings({ title }: Readonly<{ title: string }>) {
  return <Frame title={title} need="lead" description={t('What is recorded in your organization, and for how long. You start with settings that record little.')}>{() => <Loadable />}</Frame>;
}
