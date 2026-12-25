import ErrorOutline from '@mui/icons-material/ErrorOutlineOutlined';
import ExpandMore from '@mui/icons-material/ExpandMore';
import { Accordion, AccordionDetails, AccordionSummary, Stack, Typography } from '@mui/material';
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';

/**
 * The fields a form can be saved without, closed until wanted. Its inputs stay mounted, so their values are kept, and
 * it opens by itself when one of them is wrong.
 */
export function MoreFields({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const inside = useRef<HTMLDivElement>(null);
  const wrong = useRef(false);
  const [bad, setBad] = useState(false);
  useEffect(() => {
    const field = inside.current?.querySelector<HTMLElement>('[aria-invalid="true"]');
    // Only when it turns wrong: a person may close it again.
    if (field && !wrong.current && !open) {
      setOpen(true);
      // Once it shows: what is hidden takes no focus.
      setTimeout(() => field.focus(), 0);
    }
    wrong.current = !!field;
    setBad(!!field);
  });
  return (
    <Accordion expanded={open} onChange={(_, next) => setOpen(next)} disableGutters variant="outlined" slotProps={{ transition: { unmountOnExit: false }, heading: { component: 'h3' } }} sx={{ '&:before': { display: 'none' }, ...(bad && { borderColor: 'error.main' }) }}>
      <AccordionSummary id={`${id}-summary`} aria-controls={`${id}-body`} expandIcon={<ExpandMore />} sx={bad ? { color: 'error.main' } : undefined}>
        {bad && <ErrorOutline fontSize="small" aria-hidden sx={{ mr: 1, alignSelf: 'center' }} />}
        <Typography component="span" variant="subtitle2" sx={{ fontWeight: 700 }}>{title}{bad && ' (has errors)'}</Typography>
      </AccordionSummary>
      <AccordionDetails id={`${id}-body`} ref={inside} sx={{ pt: 1.5 }}><Stack spacing={2.5}>{children}</Stack></AccordionDetails>
    </Accordion>
  );
}
