/** The notice beside an upload that AI checks: a chip that opens how the check works, in the organization's own words. */
import { useApi, usePortal } from '@dashapp/platform-ui';
import InfoOutlined from '@mui/icons-material/InfoOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Typography from '@mui/material/Typography';
import { useId, useState } from 'react';
import { noticePath, type Notice } from './api.ts';

/** Said when the settings cannot be read: people are told about the check all the same. */
const USUAL: Notice = {
  shown: true, label: 'AI checks uploads', title: 'How uploaded images are checked', intro: 'Images you upload are checked by an AI model for content that breaks the rules.', points: [],
  footnote: 'A person makes the final call on anything the model flags.', close: 'Got it',
};

/** What the notice explains, under its title. */
export function NoticeWords({ notice }: Readonly<{ notice: Pick<Notice, 'intro' | 'points' | 'footnote'> }>) {
  return (
    <>
      {notice.intro && <Typography variant="body2" gutterBottom>{notice.intro}</Typography>}
      {notice.points.length > 0 && <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{notice.points.map((p) => <li key={p}><Typography variant="body2">{p}</Typography></li>)}</Box>}
      {notice.footnote && <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 1 }}>{notice.footnote}</Typography>}
    </>
  );
}

export function UploadNotice() {
  const { org } = usePortal();
  const { data, error } = useApi<Notice>(noticePath(org.slug));
  const [open, setOpen] = useState(false);
  const id = useId();
  const notice = error ? USUAL : data;
  if (!notice?.shown) return null;
  return (
    <>
      <Chip icon={<InfoOutlined />} label={notice.label} onClick={() => setOpen(true)} aria-haspopup="dialog" sx={{ alignSelf: 'flex-start', minHeight: 44, maxWidth: '100%', borderRadius: 22 }} />
      {open && (
        <Dialog open onClose={() => setOpen(false)} maxWidth="xs" fullWidth aria-labelledby={id}>
          <DialogTitle id={id}>{notice.title}</DialogTitle>
          <DialogContent dividers><NoticeWords notice={notice} /></DialogContent>
          <DialogActions><Button variant="contained" onClick={() => setOpen(false)}>{notice.close}</Button></DialogActions>
        </Dialog>
      )}
    </>
  );
}
