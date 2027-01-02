/** What a post may be set to beyond its words. A setting shows only when a network that has it was picked. */
import { FormCheckbox, FormSelect, FormTags, FormText, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { choices } from '../common.tsx';
import type { PostSettings } from './api.ts';

/** The settings a post has, as the form holds them: what was never set is empty. */
export function settingsOf(v: Record<string, unknown>): PostSettings {
  const word = (key: keyof PostSettings) => (typeof v[key] === 'string' ? (v[key] as string) : '');
  const flag = (key: keyof PostSettings) => v[key] === true;
  return {
    aiGenerated: flag('aiGenerated'), whoCanReply: word('whoCanReply'), topic: word('topic'), spoiler: flag('spoiler'), paidPartnership: flag('paidPartnership'),
    reelsTabOnly: flag('reelsTabOnly'), linkedinVisibility: word('linkedinVisibility'), noReshare: flag('noReshare'), youtubeVisibility: word('youtubeVisibility'),
    madeForKids: flag('madeForKids'), videoTags: Array.isArray(v.videoTags) ? (v.videoTags as string[]) : [], quietUpload: flag('quietUpload'),
  };
}

const any = (networks: string[], ...on: string[]) => on.some((n) => networks.includes(n));

/** The AI label, which the networks ask for on pictures and videos an AI made. */
export function AiLabel({ networks }: Readonly<{ networks: string[] }>) {
  if (!any(networks, 'facebook', 'instagram', 'threads', 'x', 'youtube')) return null;
  return <FormCheckbox name="settings.aiGenerated" label={t('Made with AI (AI label)')} hint={t('Instagram, Threads, X, YouTube, and Facebook reels and video stories show it. LinkedIn has no label.')} />;
}

export function NetworkSettings({ networks }: Readonly<{ networks: string[] }>) {
  return (
    <Stack spacing={2.5}>
      {any(networks, 'threads', 'x') && (
        <FormSelect name="settings.whoCanReply" label={t('Who can reply (Threads and X)')} none={t('Everyone')} options={choices({ following: t('Accounts you follow'), mentioned: t('Mentioned accounts only') })} />
      )}
      {any(networks, 'threads') && (
        <>
          <FormText name="settings.topic" label={t('Topic (Threads)')} hint={t('Up to 50 characters, without dots or "&".')} />
          <FormCheckbox name="settings.spoiler" label={t('Hide the picture or video as a spoiler (Threads)')} />
        </>
      )}
      {any(networks, 'x', 'youtube') && <FormCheckbox name="settings.paidPartnership" label={t('Paid promotion (X and YouTube)')} />}
      {any(networks, 'instagram') && <FormCheckbox name="settings.reelsTabOnly" label={t('Show a reel in the Reels tab only (Instagram)')} />}
      {any(networks, 'linkedin') && (
        <Box>
          <FormSelect name="settings.linkedinVisibility" label={t('Who sees it on LinkedIn')} none={t('Anyone')} options={choices({ connections: t('Connections only') })} />
          <FormCheckbox name="settings.noReshare" label={t('Nobody can repost it (LinkedIn)')} />
        </Box>
      )}
      {any(networks, 'youtube') && (
        <>
          <FormSelect name="settings.youtubeVisibility" label={t('Who sees it on YouTube')} none={t('What the connection says')} options={choices({ public: t('Public'), unlisted: t('Unlisted'), private: t('Private') })} />
          <FormTags name="settings.videoTags" label={t('Video tags (YouTube)')} />
          <FormCheckbox name="settings.madeForKids" label={t('Made for kids (YouTube)')} />
          <FormCheckbox name="settings.quietUpload" label={t('Do not notify subscribers (YouTube)')} />
        </>
      )}
    </Stack>
  );
}
