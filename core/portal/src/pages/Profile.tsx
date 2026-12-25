import { Alert, Button, Skeleton, Tab, Tabs } from '@mui/material';
import { useSearchParams } from 'react-router-dom';
import type { Profile } from '../../server/profile.ts';
import { useApi, type PublicUser } from '../api.ts';
import { useAuth } from '../auth.tsx';
import { CardGrid, Page } from '../components/Page.tsx';
import { ContactCard } from '../components/profile/ContactCard.tsx';
import { EmailForm } from '../components/profile/EmailForm.tsx';
import { FormatsForm } from '../components/profile/FormatsForm.tsx';
import { PasswordForm } from '../components/profile/PasswordForm.tsx';
import { LoginHistory } from '../components/profile/LoginHistory.tsx';
import { PersonalDetailsForm } from '../components/profile/PersonalDetailsForm.tsx';
import { PrivacyTab } from '../components/profile/PrivacyTab.tsx';
import { ProfileHeader } from '../components/profile/ProfileHeader.tsx';
import { DevicesCard } from '../components/security/DevicesCard.tsx';
import { TwoFactorCard } from '../components/security/TwoFactorCard.tsx';

const TABS = ['details', 'security', 'privacy'] as const;

export function ProfilePage() {
  const { data, error, reload, setData } = useApi<Profile>('/profile');
  const { setUser } = useAuth();
  const [params, setParams] = useSearchParams();
  const tab = TABS.find((id) => id === params.get('tab')) ?? 'details';

  const onUserChanged = (user: PublicUser) => {
    setUser(user);
    setData((current) => (current ? { ...current, user } : current));
  };

  if (error) return <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>;
  if (!data) return <Skeleton variant="rounded" height={480} />;

  return (
    <Page title="Profile" description="Your name, how you sign in, and your data.">
      <ProfileHeader user={data.user} onChanged={onUserChanged} />
      <Tabs value={tab} onChange={(_, value: string) => setParams(value === 'details' ? {} : { tab: value })} aria-label="Parts of your profile">
        <Tab value="details" label="Details" />
        <Tab value="security" label="Security" />
        <Tab value="privacy" label="Privacy" />
      </Tabs>
      {tab === 'details' && (
        <CardGrid from="lg" sx={{ alignItems: 'start' }}>
          <PersonalDetailsForm user={data.user} onSaved={onUserChanged} />
          <FormatsForm user={data.user} onSaved={onUserChanged} />
          {data.codesByEmail ? <ContactCard user={data.user} onSaved={onUserChanged} /> : <EmailForm user={data.user} onSaved={onUserChanged} />}
        </CardGrid>
      )}
      {tab === 'security' && (
        <>
          <TwoFactorCard onChanged={() => void reload()} />
          {/* A changed password or second step signs devices out, so the list follows the profile. */}
          <DevicesCard key={data.activeSessions} />
          <PasswordForm onChanged={() => void reload()} />
          <LoginHistory items={data.loginHistory} />
        </>
      )}
      {tab === 'privacy' && <PrivacyTab user={data.user} />}
    </Page>
  );
}
