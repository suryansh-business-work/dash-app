import { Alert, Button, Divider } from '@mui/material';
import { useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import type { SecondStep } from '../../../server/account/signIn.ts';
import { api, type PublicUser } from '../../api.ts';

const SAID: Record<string, string> = {
  cancelled: 'You did not go on with Google. Sign in here, or try it again.',
  failed: 'Signing in with Google did not work. Try again, or use your password.',
  unknown: 'No account here has the email address of that Google account. Choose another one, or sign in with your password.',
  unproven: 'Google cannot vouch for the address of that account, because it is not a Gmail or Google Workspace address. Sign in with your password.',
};

/** Coming back from Google (`?google=done`), the page asks for the session once, as after a password. */
export function useGoogleReturn(onReply: (reply: PublicUser | SecondStep) => void | Promise<void>): { working: boolean; problem: string | null } {
  const [params, setParams] = useSearchParams();
  const [answer] = useState(() => params.get('google'));
  const [working, setWorking] = useState(answer === 'done');
  const [problem, setProblem] = useState<string | null>(answer && answer !== 'done' ? SAID[answer] ?? SAID.failed ?? null : null);
  const asked = useRef(false);
  useEffect(() => {
    if (!answer || asked.current) return;
    asked.current = true;
    // Gone from the address, so a reload does not ask or say it again.
    setParams((now) => { now.delete('google'); return now; }, { replace: true });
    if (answer !== 'done') return;
    api<PublicUser | SecondStep>('/auth/google/finish', { method: 'POST' })
      .then(onReply)
      .catch((error: unknown) => setProblem(error instanceof Error ? error.message : SAID.failed ?? null))
      .finally(() => setWorking(false));
    // Once, for the answer the page opened with.
  }, [answer, onReply, setParams]);
  return { working, problem };
}

/** The way to Google. A link, because it leaves the app. `page`: the organization's login page to come back to. */
export function GoogleButton({ next, page }: Readonly<{ next: string | null; page: string | null }>) {
  const query = new URLSearchParams({ ...(next ? { next } : {}), ...(page ? { page } : {}) }).toString();
  return (
    <>
      <Divider sx={{ fontSize: 14, color: 'text.secondary' }}>or</Divider>
      <Button variant="outlined" fullWidth href={`/api/auth/google${query ? `?${query}` : ''}`} sx={{ minHeight: 50, fontSize: 16, color: 'text.primary', borderColor: 'text.disabled' }}>Continue with Google</Button>
    </>
  );
}

export const GoogleProblem = ({ children }: Readonly<{ children: string | null }>) => (children ? <Alert severity="warning" role="alert" sx={{ fontSize: 15 }}>{children}</Alert> : null);
