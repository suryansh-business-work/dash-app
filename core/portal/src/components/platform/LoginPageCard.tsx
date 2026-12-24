import { Box, Button, Card, CardContent, Typography } from '@mui/material';
import { Link } from 'react-router-dom';
import type { Org } from './shared.tsx';

function SetupCard({ title, text, to, action }: Readonly<{ title: string; text: string; to: string; action: string }>) {
  return (
    <Card>
      <CardContent sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 2 }}>
        <Box sx={{ flex: '1 1 260px', minWidth: 0 }}>
          <Typography variant="h6" component="h3">{title}</Typography>
          <Typography variant="body2" color="text.secondary">{text}</Typography>
        </Box>
        <Button variant="outlined" component={Link} to={to}>{action}</Button>
      </CardContent>
    </Card>
  );
}

/** The way from an organization to the setup of its own login page. */
export function LoginPageCard({ org }: Readonly<{ org: Org }>) {
  return (
    <SetupCard
      title="Login page" to={`/organizations/${org.slug}/login-page`} action="Set up login page"
      text="A sign-in page with its own link, pictures, words, logo and colour. Its owners and admins can change it too, from My organizations."
    />
  );
}

/** What it is in law, its tax and its address. */
export function OrgDetailsCard({ org }: Readonly<{ org: Org }>) {
  return <SetupCard title="Details" to={`/organizations/${org.slug}/details`} action="Open" text="Legal name, tax numbers, address, currency, language and time zone, told to every portal of the organization." />;
}

/** What it may use, and until when. */
export function PlanCard({ org }: Readonly<{ org: Org }>) {
  return <SetupCard title="Plan" to={`/organizations/${org.slug}/plan`} action="Open" text="How many people it can have, which portals are in it, its AI spending and when it ends. Without a plan there are no limits." />;
}

/** What its people need to sign in. */
export function SecurityCard({ org }: Readonly<{ org: Org }>) {
  return <SetupCard title="Sign-in security" to={`/organizations/${org.slug}/security`} action="Open" text="Require two-step sign-in, set a minimum age, and help someone who lost their phone." />;
}

/** The rules for every account. */
export function AccountRulesCard() {
  return <SetupCard title="Account rules" to="/config/accounts" action="Open" text="Minimum age, the terms people agree to, and deleting an account." />;
}

/** The same for the page everyone else sees. */
export function StandardLoginPageCard() {
  return (
    <SetupCard
      title="Standard login page" to="/config/login-page" action="Set up login page"
      text="The picture, for light and dark mode, and the words on it, for everyone who signs in without an organization’s own link."
    />
  );
}
