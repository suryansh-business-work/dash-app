/**
 * The MJML source with its toolbar: Format & tidy, Verify MJML, the image library and "Create / update with AI".
 */
import { CodeEditor, formatMarkup, ImageLibrary, notifyError, notifySuccess, notifyWarning, uploadFile, usePortal, type LibraryImage } from '@dashapp/platform-ui';
import AutoAwesomeIcon from '@mui/icons-material/AutoAwesome';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutlineOutlined';
import FormatAlignLeftIcon from '@mui/icons-material/FormatAlignLeft';
import PhotoLibraryOutlinedIcon from '@mui/icons-material/PhotoLibraryOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Paper from '@mui/material/Paper';
import Popover from '@mui/material/Popover';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { AppButtons } from './AppButtons.tsx';
import { addImage, removeImage, renderMjml, writeWithAi, type Template } from './api.ts';

const IMAGE_TYPES = 'image/png,image/jpeg,image/gif';

/** `<mj-image>` for a library image, put in before the last column closes (else before the body closes). */
export function insertImage(mjml: string, image: { url: string; name: string }): string {
  const tag = `<mj-image src="${image.url}" alt="${image.name.replace(/"/g, '&quot;')}" width="536px" padding="0 0 16px 0" />`;
  const column = mjml.lastIndexOf('</mj-column>');
  if (column >= 0) return `${mjml.slice(0, column)}  ${tag}\n        ${mjml.slice(column)}`;
  const body = mjml.lastIndexOf('</mj-body>');
  if (body >= 0) return `${mjml.slice(0, body)}  <mj-section><mj-column>${tag}</mj-column></mj-section>\n  ${mjml.slice(body)}`;
  return `${mjml}\n${tag}`;
}

type Props = Readonly<{
  template: Template;
  value: string;
  audience: string;
  error?: string;
  onChange: (mjml: string) => void;
  /** The template after an image was added or removed (saved at once). */
  onImages: (t: Template) => void;
}>;

export function MjmlPane({ template, value, audience, error, onChange, onImages }: Props) {
  const { org } = usePortal();
  const [library, setLibrary] = useState(false);
  const [aiAnchor, setAiAnchor] = useState<HTMLElement | null>(null);
  const [prompt, setPrompt] = useState('');
  const [writing, setWriting] = useState(false);
  const [issues, setIssues] = useState<string[] | null>(null);

  const verify = async () => {
    try {
      const r = await renderMjml(org.slug, value, {});
      setIssues(r.errors);
      if (r.errors.length) notifyWarning(`${r.errors.length} MJML issue(s)`);
      else notifySuccess('MJML looks good');
    } catch (e) {
      notifyError(e instanceof Error ? e.message : 'Verifying failed');
    }
  };

  const write = async () => {
    setWriting(true);
    try {
      const r = await writeWithAi(org.slug, prompt.trim(), value, audience);
      if (!r.mjml.includes('<mjml')) throw new Error('AI did not return MJML');
      onChange(r.mjml);
      setAiAnchor(null);
      setPrompt('');
      notifySuccess('The AI rewrote the MJML. Review it, then save.');
    } catch (e) {
      notifyError(e instanceof Error ? e.message : 'AI did not return MJML');
    } finally {
      setWriting(false);
    }
  };

  const images: LibraryImage[] = template.images.map((f) => ({ id: f.id, url: f.url, name: f.name, size: f.size }));

  return (
    <Paper variant="outlined" sx={{ p: 1.5, minWidth: 0 }}>
      <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1, mb: 1 }}>
        <Typography variant="subtitle2" component="h2" sx={{ flexGrow: 1 }}>MJML source</Typography>
        <Button size="small" startIcon={<FormatAlignLeftIcon />} onClick={() => onChange(formatMarkup(value))}>Format &amp; tidy</Button>
        <Button size="small" startIcon={<CheckCircleOutlineIcon />} onClick={() => void verify()}>Verify MJML</Button>
        <Button size="small" startIcon={<PhotoLibraryOutlinedIcon />} onClick={() => setLibrary(true)}>Image library</Button>
        <AppButtons value={value} onChange={onChange} />
        <Button size="small" variant="contained" startIcon={<AutoAwesomeIcon />} onClick={(e) => setAiAnchor(e.currentTarget)}>Create / update with AI</Button>
      </Stack>
      {issues && issues.length > 0 && (
        <Alert severity="warning" onClose={() => setIssues(null)} sx={{ mb: 1 }}>
          {issues.length} MJML issue(s): {issues.slice(0, 3).join('; ')}
        </Alert>
      )}
      <CodeEditor label="MJML" language="mjml" value={value} onChange={onChange} height={560} wrap error={Boolean(error)} helperText={error} />

      <Popover open={Boolean(aiAnchor)} anchorEl={aiAnchor} onClose={() => !writing && setAiAnchor(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }} transformOrigin={{ vertical: 'top', horizontal: 'right' }}>
        <Box sx={{ p: 2, width: 380, maxWidth: '90vw' }}>
          <Typography variant="subtitle2" sx={{ mb: 1 }}>Create / update MJML with AI</Typography>
          <TextField
            label="Prompt" fullWidth multiline minRows={3} autoFocus value={prompt} onChange={(e) => setPrompt(e.target.value)}
            placeholder="A festive offer email with a hero image and a call to action"
            helperText="The AI rewrites the MJML in the editor; nothing is saved until you save."
          />
          <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end', mt: 1.5 }}>
            <Button color="inherit" onClick={() => setAiAnchor(null)} disabled={writing}>Cancel</Button>
            <Button variant="contained" onClick={() => void write()} disabled={!prompt.trim() || writing}>{writing ? 'Writing…' : 'Apply'}</Button>
          </Stack>
        </Box>
      </Popover>

      {library && (
        <Dialog open onClose={() => setLibrary(false)} fullWidth maxWidth="md" aria-labelledby="image-library-title">
          <DialogTitle id="image-library-title">Image library</DialogTitle>
          <DialogContent>
            <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>
              Images for this template, each with a public link mail apps can load. Insert one as an &lt;mj-image&gt; or copy its link. PNG, JPG or GIF, max 10 MB.
            </Typography>
            <ImageLibrary
              images={images}
              accept={IMAGE_TYPES}
              maxSizeMb={10}
              limit={10}
              onUpload={async (file, _group, onProgress) => {
                const f = await uploadFile(org.slug, file, { module: 'email-templates', field: 'images' }, onProgress);
                onImages(await addImage(org.slug, template.id, f.id));
              }}
              onDelete={async (image) => {
                onImages(await removeImage(org.slug, template.id, image.id));
              }}
              onSelect={(image) => {
                onChange(insertImage(value, image));
                setLibrary(false);
                notifySuccess('Inserted <mj-image>');
              }}
            />
            {images.length === 0 && <Typography variant="body2" color="text.secondary" sx={{ mt: 1 }}>No images yet. Click Upload to add one.</Typography>}
          </DialogContent>
          <DialogActions><Button onClick={() => setLibrary(false)}>Close</Button></DialogActions>
        </Dialog>
      )}
    </Paper>
  );
}
