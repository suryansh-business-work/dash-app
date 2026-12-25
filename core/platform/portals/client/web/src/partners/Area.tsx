/**
 * `/partner`, the side of somebody who works for an approved partner. They sign in with their DashApp account and are
 * no member of the organization: the server answers only what is their partner's own.
 */
import { Card, dates, Empty, formatDateTime, formatMoney, Loading, msg, Problem, Stat, t, TrendChart, UrlTabs, useApi } from '@dashapp/platform-ui';
import OndemandVideoOutlined from '@mui/icons-material/OndemandVideoOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, type ReactNode } from 'react';
import { Link, Navigate, Route, Routes, useParams } from 'react-router-dom';
import { sendFile, type Home, type Reading, type Seats as Places, type Text } from './api.ts';
import { Banners } from './Banners.tsx';
import { BookingsCard } from './Bookings.tsx';
import { Frame, Head, State, type Sending } from './common.tsx';
import { Gigs } from './Gigs.tsx';
import { Money } from './Money.tsx';
import { PhoneCard } from './Phone.tsx';
import { Papers, Requests } from './Requests.tsx';
import { sideOf, Switcher } from './Switcher.tsx';

export function Area() {
  return (
    <Frame>
      <Routes>
        <Route path="/partner" element={<Seats />} />
        <Route path="/partner/:org/:partner" element={<Side />} />
        <Route path="*" element={<Navigate to="/partner" replace />} />
      </Routes>
    </Frame>
  );
}

/** Where the person may go: straight on when they work for one partner only. */
function Seats() {
  const { data, error, reload } = useApi<Places>('/api/partner');
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  if (data.partners.length === 1) return <Navigate to={sideOf(data.partners[0]!)} replace />;
  return (
    <>
      <Typography variant="h1">{t('Your organizations')}</Typography>
      {data.partners.length === 0 && (
        <Alert severity="info">{t('Nothing is shared with {{email}}. If you applied with another address, sign in with that one.', { email: data.email })}</Alert>
      )}
      <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {data.partners.map((s) => (
          <li key={s.org + s.partner}>
            <Button component={Link} to={sideOf(s)} variant="outlined" color="inherit" fullWidth sx={{ justifyContent: 'flex-start', textAlign: 'left', overflowWrap: 'anywhere' }}>{s.orgName} · {s.name}</Button>
          </li>
        ))}
      </Stack>
    </>
  );
}

/** One partner. Another one starts from nothing, so that nobody sees the numbers of the last while it loads. */
function Side() {
  const { org = '', partner = '' } = useParams();
  const here = sideOf({ org, partner });
  return <><Switcher here={here} /><Open key={here} path={`/api${here}`} /></>;
}

function Open({ path }: Readonly<{ path: string }>) {
  const { data, error, reload } = useApi<Home>(path);
  const files = useMemo<Sending>(() => ({ maxMb: data?.maxMb ?? 0, maxFiles: data?.maxFiles ?? 0, send: (f) => sendFile(`${path}/files`, f) }), [path, data]);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const shared = { path, home: data, files, onChange: reload };
  return (
    <>
      <Head org={data.org} logo={data.logo} title={data.name} intro={t('You are signed in as {{email}}.', { email: data.email })} />
      {data.videos && <Box><Button href={data.videos} target="_blank" rel="noopener noreferrer" variant="outlined" color="inherit" startIcon={<OndemandVideoOutlined />}>{t('Learning videos')}</Button></Box>}
      <UrlTabs
        label={t('Your side')}
        items={[
          { value: 'overview', label: t('Overview'), content: <Overview path={path} home={data} /> },
          { value: 'requests', label: t('Requests'), count: data.waiting || null, content: <Requests {...shared} /> },
          ...(data.papers.length > 0 ? [{ value: 'documents', label: t('Documents'), content: <Papers {...shared} /> }] : []),
          ...(data.gigs ? [{ value: 'gigs', label: t('My gigs'), content: <Gigs path={path} email={data.email} /> }] : []),
          { value: 'banners', label: t('Banners'), content: <Banners path={path} send={files.send} /> },
          { value: 'money', label: t('Money'), content: <Money path={path} email={data.email} /> },
          { value: 'reading', label: t('Policies and answers'), content: <ReadingTab path={path} /> },
        ]}
      />
    </>
  );
}

const KINDS: Record<string, string> = { application: msg('Application'), document: msg('Document'), service: msg('Extra service'), support: msg('Question') };

function Overview({ path, home }: Readonly<{ path: string; home: Home }>) {
  const { currency, paid, coming } = home.money;
  const missing = home.papers.filter((p) => p.required && ['missing', 'declined'].includes(p.status));
  const kinds = home.services.filter((s) => home.kinds.includes(s.value)).map((s) => s.label).join(', ');
  return (
    <Stack spacing={2}>
      {missing.length > 0 && (
        <Alert severity="warning" action={<Button color="inherit" component={Link} to="?selectedtab=documents">{t('Send them')}</Button>}>
          {t('We still need: {{papers}}', { papers: missing.map((p) => p.label).join(', ') })}
        </Alert>
      )}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))' }}>
        <Stat label={t('Waiting for your answer')} value={home.waiting} />
        <Stat label={t('With us')} value={home.open} />
        <Stat label={t('Paid to you')} value={formatMoney(paid, currency)} />
        <Stat label={t('On its way')} value={formatMoney(coming, currency)} />
      </Box>
      {kinds && <Typography variant="body2">{t('You work with us as: {{kinds}}', { kinds })}</Typography>}
      <Card>
        <TrendChart
          title={t('Your money, month by month')} description={t('Earned: paid to you or put into a wallet. Paid: what left for your account.')} type="bar" format="currency" currency={currency}
          labels={home.trend.months.map((m) => dates.formatMonth(m.slice(0, 7)))} series={[{ key: 'earned', label: t('Earned'), data: home.trend.earned }, { key: 'paid', label: t('Paid'), data: home.trend.paid }]}
        />
      </Card>
      {home.bookings && <BookingsCard all={home.bookings} />}
      <Card title={t('Latest requests')}>
        {home.recent.length === 0 && <Empty>{t('You have not asked for anything yet.')}</Empty>}
        <Stack component="ul" spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {home.recent.map((c) => (
            <Stack component="li" key={c.id} direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
              <Button component={Link} to={`?selectedtab=requests&case=${c.id}`} color="inherit" sx={{ overflowWrap: 'anywhere', textAlign: 'left' }}>{c.number} {c.title}</Button>
              <State of={c.status} />
              <Typography variant="caption" color="text.secondary">{t(KINDS[c.kind]!)} · {formatDateTime(c.updatedAt)}</Typography>
            </Stack>
          ))}
        </Stack>
      </Card>
      <PhoneCard path={path} start={home.phone} />
    </Stack>
  );
}

function ReadingTab({ path }: Readonly<{ path: string }>) {
  const { data, error, reload } = useApi<Reading>(`${path}/reading`);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const topics = [...new Set(data.faqs.map((f) => f.topic))].sort();
  return (
    <Stack spacing={2}>
      <Card title={t('Policies')}><Texts all={data.policies} empty={t('No policy is published.')} /></Card>
      <Card title={t('Questions and answers')}>
        {topics.length === 0 && <Empty>{t('There are no answers here yet.')}</Empty>}
        {topics.map((topic) => (
          <Box component="section" key={topic} sx={{ mb: 2 }}>
            {topic && <Typography variant="h3" gutterBottom>{topic}</Typography>}
            <Texts all={data.faqs.filter((f) => f.topic === topic)} empty="" />
          </Box>
        ))}
      </Card>
    </Stack>
  );
}

function Texts({ all, empty }: Readonly<{ all: Text[]; empty: string }>): ReactNode {
  if (all.length === 0) return <Empty>{empty}</Empty>;
  return all.map((p) => (
    <Box component="details" key={p.title + p.since} sx={{ borderTop: 1, borderColor: 'divider', '& summary': { minHeight: 44, py: 1.25, cursor: 'pointer', fontWeight: 600 } }}>
      <summary>{p.title}</summary>
      <Typography variant="body2" sx={{ pb: 2, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{p.text}</Typography>
    </Box>
  ));
}
