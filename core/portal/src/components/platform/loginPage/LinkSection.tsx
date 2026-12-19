import AddLink from '@mui/icons-material/AddLink';
import ContentCopy from '@mui/icons-material/ContentCopyOutlined';
import OpenInNew from '@mui/icons-material/OpenInNew';
import { Alert, Box, Button, Stack, TextField, Typography } from '@mui/material';
import { useEffect, useState, type Ref } from 'react';
import { LINK_MAX } from '../../../../server/platform/loginPageRules.ts';
import { api } from '../../../api.ts';
import { check } from '../../../forms/check.ts';
import { linkSlug } from '../../../forms/loginPage.ts';
import { monoFont } from '../../../theme.ts';

type LinkState = { slug: string; available: boolean; message: string | null };
type Props = Readonly<{
  org: string; base: string; value: string; error?: string | undefined;
  /** The link people use now ('' when there is none) and whether it works. */
  saved: { slug: string; enabled: boolean };
  onChange: (slug: string) => void; onCreated: (slug: string) => void;
  /** The field, or the button while there is no link: a wrong link puts the focus there. */
  inputRef?: Ref<any>;
}>;

/** Creates, checks, copies and changes the page's link. */
export function LinkSection({ org, base, value, error, saved, onChange, onCreated, inputRef }: Props) {
  const [state, setState] = useState<LinkState | 'unknown' | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState<'yes' | 'no' | null>(null);
  const path = `/platform/orgs/${encodeURIComponent(org)}/login-page/link`;
  const parsed = check(linkSlug, value);
  const slug = 'value' in parsed ? parsed.value : null;
  const changed = slug !== saved.slug;

  // Ask whether it is free a moment after the typing stops. Save asks again, so a failed check stops nobody.
  useEffect(() => {
    setState(null);
    if (!slug || slug === saved.slug) return;
    let current = true;
    const timer = setTimeout(() => {
      api<LinkState>(`${path}?slug=${encodeURIComponent(slug)}`).then((answer) => current && setState(answer), () => current && setState('unknown'));
    }, 400);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [slug, saved.slug, path]);

  useEffect(() => setCopied(null), [saved.slug, changed]);

  const propose = async (done: (proposed: string) => void) => {
    setBusy(true);
    setProblem(null);
    try {
      done((await api<LinkState>(path)).slug);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : 'Could not propose a link');
    } finally {
      setBusy(false);
    }
  };

  if (value === '' && !saved.slug) {
    return (
      <Stack spacing={1}>
        <Typography variant="body2" color="text.secondary">Create the link people open to sign in. It is made from the organization’s name, and you can change it.</Typography>
        <Box><Button ref={inputRef} variant="contained" startIcon={<AddLink />} onClick={() => void propose(onCreated)} disabled={busy}>{busy ? 'Creating…' : 'Create link'}</Button></Box>
        {(problem ?? error) && <Alert severity="error">{problem ?? error}</Alert>}
      </Stack>
    );
  }

  const checked = state === 'unknown' ? null : state;
  const bad = error ?? ('value' in parsed ? null : parsed.errors[0]) ?? (checked && !checked.available ? checked.message : null);
  let hint = `3 to ${LINK_MAX} lowercase letters, digits and dashes.`;
  if (changed && state === 'unknown') hint = 'Could not check this link now. It is checked again when you save.';
  else if (changed) hint = checked?.available ? 'This link is free.' : 'Checking…';
  const url = `${base}${saved.slug}`;
  const copy = () => {
    const write = navigator.clipboard ? navigator.clipboard.writeText(url) : Promise.reject(new Error('no clipboard'));
    write.then(() => setCopied('yes'), () => setCopied('no'));
  };

  return (
    <Stack spacing={1.25}>
      <TextField
        label="Link" inputRef={inputRef} value={value} onChange={(event) => onChange(event.target.value)} error={!!bad} helperText={<span aria-live="polite">{bad ?? hint}</span>}
        slotProps={{ htmlInput: { autoCapitalize: 'none', autoComplete: 'off', spellCheck: false, maxLength: LINK_MAX + 10 } }}
      />
      <Typography variant="body2" sx={{ fontFamily: monoFont, fontSize: 14, wordBreak: 'break-all' }}>{base}{slug ?? value}</Typography>
      {changed && saved.slug && saved.enabled && (
        <Alert severity="warning">The current link, /login/{saved.slug}, stops working as soon as you save. People who saved it need the new one.</Alert>
      )}
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', rowGap: 1 }}>
        {saved.slug && !changed && (
          <>
            <Button variant="outlined" startIcon={<ContentCopy />} onClick={copy}>Copy link</Button>
            {saved.enabled && <Button startIcon={<OpenInNew />} href={url} target="_blank" rel="noreferrer">Open</Button>}
          </>
        )}
        {changed && saved.slug && <Button variant="outlined" onClick={() => onChange(saved.slug)}>Keep the current link</Button>}
        {saved.slug && <Button onClick={() => void propose(onChange)} disabled={busy}>{busy ? 'Looking…' : 'Propose a new link'}</Button>}
      </Stack>
      <Typography variant="caption" color={copied === 'no' ? 'error' : 'text.secondary'} aria-live="polite" sx={{ '&:empty': { display: 'none' } }}>
        {copied === 'yes' ? 'Link copied.' : copied === 'no' ? 'Could not copy. Select the link above and copy it.' : ''}
      </Typography>
      {problem && <Alert severity="error">{problem}</Alert>}
    </Stack>
  );
}
