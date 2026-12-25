/** "App links": buttons to the organization's phone apps in the stores, put at the end of an email. */
import { errorMessage, notifyError, notifySuccess, notifyWarning, request, usePortal } from '@dashapp/platform-ui';
import PhoneIphoneOutlined from '@mui/icons-material/PhoneIphoneOutlined';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { templatesPath } from './api.ts';

export type StoreApp = { name: string; play: string; appStore: string };

const safe = (text: string) => text.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');

/** A section with the store buttons of every app, before the body closes (else at the end). */
export function insertApps(mjml: string, apps: StoreApp[]): string {
  const button = (href: string, label: string) => (href ? `<mj-button href="${safe(href)}">${label}</mj-button>` : '');
  const sections = apps.map((a) => `<mj-section><mj-column><mj-text align="center">Get ${safe(a.name)} on your phone</mj-text>${button(a.play, 'Get it on Google Play')}${button(a.appStore, 'Download on the App Store')}</mj-column></mj-section>`).join('\n');
  const end = mjml.lastIndexOf('</mj-body>');
  return end < 0 ? `${mjml}\n${sections}` : `${mjml.slice(0, end)}  ${sections}\n  ${mjml.slice(end)}`;
}

export function AppButtons({ value, onChange }: Readonly<{ value: string; onChange: (mjml: string) => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const put = async () => {
    setBusy(true);
    try {
      const { apps } = await request<{ apps: StoreApp[] }>(`${templatesPath(org.slug)}/apps`);
      if (apps.length === 0) {
        notifyWarning('No app has a store link yet. Add one in the Mobile Apps portal.');
      } else {
        onChange(insertApps(value, apps));
        notifySuccess('Inserted the app buttons');
      }
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return <Button size="small" startIcon={<PhoneIphoneOutlined />} disabled={busy} onClick={() => void put()}>App links</Button>;
}
