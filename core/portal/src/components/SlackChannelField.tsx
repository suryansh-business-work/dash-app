import LockOutlined from '@mui/icons-material/LockOutlined';
import Tag from '@mui/icons-material/Tag';
import { MenuItem, TextField } from '@mui/material';
import type { Ref } from 'react';
import type { SlackChannel } from '../../server/clients/slack.ts';
import { useApi } from '../api.ts';

type Props = Readonly<{ value: string; onChange: (value: string) => void; error?: string; helperText?: string; inputRef?: Ref<any> }>;

/** Picks a Slack channel from the workspace when Slack is configured, or accepts a channel ID. */
export function SlackChannelField({ value, onChange, error, helperText, inputRef }: Props) {
  const { data, error: loadError } = useApi<SlackChannel[]>('/slack/channels');
  const help = error ?? loadError ?? helperText ?? 'Build and release updates for this app go here. Leave empty to use the default channel.';

  if (!data || data.length === 0) {
    return (
      <TextField
        label="Slack channel ID (optional)" placeholder="C0123456789" inputRef={inputRef} value={value} onChange={(event) => onChange(event.target.value)}
        error={!!error} helperText={help}
      />
    );
  }

  return (
    <TextField select label="Slack channel (optional)" inputRef={inputRef} value={value} onChange={(event) => onChange(event.target.value)} error={!!error} helperText={help}>
      <MenuItem value="">Default channel</MenuItem>
      {data.map((channel) => (
        <MenuItem key={channel.id} value={channel.id} sx={{ gap: 1 }}>
          {channel.isPrivate ? <LockOutlined sx={{ fontSize: 16 }} /> : <Tag sx={{ fontSize: 16 }} />}
          {channel.name}{channel.isMember ? '' : ' (invite the bot)'}
        </MenuItem>
      ))}
    </TextField>
  );
}
