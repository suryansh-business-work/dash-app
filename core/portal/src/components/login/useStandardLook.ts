import { useEffect, useState } from 'react';
import { DEFAULT_STANDARD, type LoginPanel } from '../../../server/platform/loginPageRules.ts';
import { api } from '../../api.ts';

const BUILT_IN: LoginPanel = { ...DEFAULT_STANDARD, imageUrl: null, imageDarkUrl: null };

// Kept while people go from one sign-in page to the next.
let loaded: LoginPanel | null = null;

/** The picture and words super-admins chose for the standard page; null while they load. Without an answer, the built-in look. */
export function useStandardLook(wanted: boolean): LoginPanel | null {
  const [look, setLook] = useState(loaded);
  useEffect(() => {
    if (!wanted || look) return;
    let current = true;
    const show = (next: LoginPanel) => current && setLook(next);
    api<LoginPanel>('/login-page').then((next) => show(loaded = next), () => show(BUILT_IN));
    return () => {
      current = false;
    };
  }, [wanted, look]);
  return look;
}
