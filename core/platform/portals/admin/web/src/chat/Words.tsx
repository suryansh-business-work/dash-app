/** The words of a message as people read them: blocks of code, code within a line, links, and a card for the first link. */
import { t, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { type LinkCard, linkCardApi } from './api.ts';
import { copyText } from './Selection.tsx';

export type Part = { kind: 'text' | 'code' | 'link'; text: string } | { kind: 'block'; text: string; language: string };

const BLOCK = /```([\w+#.-]*)[^\S\n]*\n?([\s\S]*?)```/g;
const WITHIN = /`([^`\n]+)`|(https?:\/\/[^\s<>"'`]+)/g;

/** A stop, comma or bracket after an address belongs to the sentence. */
function linkEnd(url: string): number {
  let end = url.length;
  while (/[.,;:!?)\]}]/.test(url[end - 1]!) && !(url[end - 1] === ')' && url.slice(0, end).split('(').length >= url.slice(0, end).split(')').length)) end -= 1;
  return end;
}

function inLine(text: string): Part[] {
  const out: Part[] = [];
  let at = 0;
  for (const m of text.matchAll(WITHIN)) {
    out.push({ kind: 'text', text: text.slice(at, m.index) });
    const link = m[2]?.slice(0, linkEnd(m[2]));
    out.push(link ? { kind: 'link', text: link } : { kind: 'code', text: m[1]! });
    at = m.index + (link ?? m[0]).length;
  }
  return [...out, { kind: 'text', text: text.slice(at) }];
}

/** Splits a message into its parts; nothing of it is ever read as HTML. */
export function partsOf(text: string): Part[] {
  const out: Part[] = [];
  let at = 0;
  for (const m of text.matchAll(BLOCK)) {
    out.push(...inLine(text.slice(at, m.index).replace(/\n$/, '')), { kind: 'block', language: m[1]!, text: m[2]!.replace(/\n$/, '') });
    at = m.index + m[0].length;
  }
  const rest = text.slice(at);
  return [...out, ...inLine(at ? rest.replace(/^\n/, '') : rest)].filter((p) => p.kind === 'block' || p.text);
}

/** The first address a card is made for. */
export const cardLink = (text: string): string | undefined => partsOf(text).find((p) => p.kind === 'link' && p.text.startsWith('https:'))?.text;

const code = { fontFamily: 'monospace', bgcolor: 'action.hover', borderRadius: 1 } as const;

function Block({ text, language }: Readonly<{ text: string; language: string }>) {
  return (
    <Box role="group" aria-label={language ? t('Code, {{language}}', { language }) : t('Code')} sx={{ ...code, my: 0.5, border: 1, borderColor: 'divider' }}>
      <Stack direction="row" sx={{ alignItems: 'center', justifyContent: 'space-between', pl: 1 }}>
        <Typography variant="caption" color="text.secondary">{language}</Typography>
        <Button size="small" onClick={() => void copyText(text)}>{t('Copy code')}</Button>
      </Stack>
      <Box component="pre" tabIndex={0} sx={{ m: 0, px: 1, pb: 1, overflowX: 'auto', fontFamily: 'inherit', whiteSpace: 'pre' }}>{text}</Box>
    </Box>
  );
}

export function Words({ text }: Readonly<{ text: string }>): ReactNode {
  return partsOf(text).map((p, i) => {
    if (p.kind === 'block') return <Block key={i} text={p.text} language={p.language} />;
    if (p.kind === 'code') return <Box key={i} component="code" sx={{ ...code, px: 0.5 }}>{p.text}</Box>;
    if (p.kind === 'link') return <Link key={i} href={p.text} target="_blank" rel="noopener noreferrer nofollow">{p.text}</Link>;
    return p.text;
  });
}

/** What the page behind a link says of itself. The server reads it; without an answer there is no card. */
export function LinkPreview({ url }: Readonly<{ url: string }>) {
  const { org } = usePortal();
  const card = useApi<{ card: LinkCard | null }>(linkCardApi(org.slug, url)).data?.card;
  if (!card) return null;
  return (
    <Link href={url} target="_blank" rel="noopener noreferrer nofollow" underline="none" color="inherit" sx={{ display: 'block', maxWidth: 420, my: 0.5, p: 1, borderLeft: 3, borderColor: 'primary.main', bgcolor: 'action.hover', borderRadius: 1 }}>
      <Typography variant="caption" color="text.secondary">{card.site === card.host ? card.host : `${card.site} · ${card.host}`}</Typography>
      <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{card.title}</Typography>
      {card.description && <Typography variant="body2" color="text.secondary">{card.description}</Typography>}
    </Link>
  );
}
