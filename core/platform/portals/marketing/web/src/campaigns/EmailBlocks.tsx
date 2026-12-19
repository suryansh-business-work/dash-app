/** An email made of blocks, with how it will look beside them. */
import { errorMessage, FormRows, FormSelect, FormSwitch, FormText, formatValue, HtmlPreview, useDebounced, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { choices } from '../common.tsx';
import { Picture } from '../planner/Composer.tsx';
import { KINDS, newBlock, previewEmail, STARTS, type Block, type Design, type Page, type Theme } from './email.ts';

const ALIGN = choices({ left: 'Left', center: 'Middle', right: 'Right' });
const SIDE = choices({ left: 'Left of the text', right: 'Right of the text' });
const SIZE = choices({ small: 'Small', medium: 'Medium', large: 'Large' });
const WORDS = ['text', 'beside'];
const pair = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } } as const;
export const beside = { display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'minmax(0, 1fr) minmax(0, 1fr)' }, alignItems: 'start' } as const;

/** The email as people get it, a moment after the last change. */
export function EmailPage({ design, theme }: Readonly<{ design: Design; theme?: Theme }>) {
  const { org } = usePortal();
  const settled = useDebounced(JSON.stringify({ design, theme }), 400);
  const [seen, setSeen] = useState<{ page?: Page; error?: string }>({});
  useEffect(() => {
    let wanted = true;
    const show = (next: { page?: Page; error?: string }) => { if (wanted) setSeen(next); };
    previewEmail(org.slug, JSON.parse(settled) as { design: Design; theme?: Theme }).then((page) => show({ page }), (e: unknown) => show({ error: errorMessage(e) }));
    return () => { wanted = false; };
  }, [org.slug, settled]);
  const { page, error } = seen;
  return (
    <Stack spacing={1} sx={{ position: { lg: 'sticky' }, top: { lg: 80 } }}>
      <HtmlPreview html={page?.html ?? ''} title="How it looks" loading={!page && !error} error={error} height={520} />
      {page && (
        <Typography variant="body2" color={page.size > page.most ? 'error' : 'text.secondary'}>
          {formatValue(page.size, 'number')} of {formatValue(page.most, 'number')} characters. A name in [brackets] is different for everyone.
        </Typography>
      )}
    </Stack>
  );
}

export function EmailBlocks({ design, set }: Readonly<{ design: Design; set: (name: string, value: unknown) => void }>) {
  const { blocks } = design;
  return (
    <Box sx={beside}>
      <Stack spacing={2}>
        {blocks.length === 0 && (
          <Box role="group" aria-label="Start from" sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
            <Typography variant="body2" color="text.secondary">Start from:</Typography>
            {Object.entries(STARTS).map(([name, start]) => <Button key={name} variant="outlined" onClick={() => set('blocks', start)}>{name}</Button>)}
          </Box>
        )}
        <FormRows name="blocks" label="Block" max={30} reorderable addLabel="Add a block" newRow={() => newBlock('text')} rowTitle={(b: Block, n) => `${n + 1}. ${KINDS[b.kind]}`}>
          {(at, n) => <Fields block={blocks[n]!} at={at} set={set} />}
        </FormRows>
        <FormSwitch name="noLogo" label="Leave out the logo" />
      </Stack>
      <EmailPage design={design} />
    </Box>
  );
}

function Fields({ block: b, at, set }: Readonly<{ block: Block; at: (field: string) => string; set: (name: string, value: unknown) => void }>) {
  const picture = b.kind === 'picture' || b.kind === 'beside';
  return (
    <Stack spacing={2}>
      <FormSelect name={at('kind')} label="What it is" options={choices(KINDS)} />
      {(b.kind === 'title' || b.kind === 'beside') && <FormText name={at('title')} label={b.kind === 'title' ? 'Title' : 'Heading (optional)'} />}
      {WORDS.includes(b.kind) && <FormText name={at('text')} label="Text" multiline minRows={3} hint="An empty line starts a paragraph. Web addresses become links." />}
      {b.kind === 'button' && <FormText name={at('label')} label="What it says" />}
      {picture && (
        <>
          <Picture
            address={b.picture}
            field={<FormText name={at('picture')} label="Picture address" hint="It has to start with https://" />}
            onPicked={(address, shows) => {
              set(at('picture'), address);
              if (shows && !b.alt) set(at('alt'), shows);
            }}
          />
          <FormText name={at('alt')} label="What the picture shows" hint="Many mail programs hide pictures at first and show this." />
        </>
      )}
      {(picture || b.kind === 'button') && <FormText name={at('link')} label={b.kind === 'button' ? 'Where it leads' : 'Where it leads (optional)'} hint="https://, mailto: or tel:" />}
      {b.kind !== 'line' && (
        <Box sx={pair}>
          {b.kind !== 'space' && <FormSelect name={at('align')} label={b.kind === 'beside' ? 'Picture' : 'Place'} options={b.kind === 'beside' ? SIDE : ALIGN} />}
          {!['text', 'button'].includes(b.kind) && <FormSelect name={at('size')} label="Size" options={SIZE} />}
        </Box>
      )}
    </Stack>
  );
}
