import ErrorOutline from '@mui/icons-material/ErrorOutlineOutlined';
import ExpandMore from '@mui/icons-material/ExpandMore';
import { Accordion, AccordionDetails, AccordionSummary, Stack, Typography } from '@mui/material';
import { useCallback, useId, useState, type ReactNode } from 'react';

const WRONG = '[aria-invalid="true"]';

/**
 * The fields a form can be saved without, closed until wanted. Its inputs stay mounted, so their values are kept; when
 * one of them turns wrong it opens, goes to it and says so in its heading.
 */
export function MoreFields({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
  const [open, setOpen] = useState(false);
  const [bad, setBad] = useState(false);
  const id = useId();
  const watch = useCallback((body: HTMLDivElement | null) => {
    if (!body) return undefined;
    let was = false;
    const look = () => {
      const field = body.querySelector<HTMLElement>(WRONG);
      if (field && !was) {
        setOpen(true);
        // Once it shows: what is hidden takes no focus.
        setTimeout(() => field.focus(), 0);
      }
      was = !!field;
      setBad(was);
    };
    const changes = new MutationObserver(look);
    changes.observe(body, { subtree: true, childList: true, attributeFilter: ['aria-invalid'] });
    look();
    return () => changes.disconnect();
  }, []);
  return (
    <Accordion expanded={open} onChange={(_, next) => setOpen(next)} disableGutters variant="outlined" slotProps={{ transition: { unmountOnExit: false }, heading: { component: 'h3' } }} sx={{ '&:before': { display: 'none' }, ...(bad && { borderColor: 'error.main' }) }}>
      <AccordionSummary id={`${id}-summary`} aria-controls={`${id}-body`} expandIcon={<ExpandMore />} sx={bad ? { color: 'error.main' } : undefined}>
        {bad && <ErrorOutline fontSize="small" aria-hidden sx={{ mr: 1, alignSelf: 'center' }} />}
        <Typography component="span" variant="subtitle2" sx={{ fontWeight: 700 }}>{title}{bad && ' (has errors)'}</Typography>
      </AccordionSummary>
      <AccordionDetails id={`${id}-body`} ref={watch} sx={{ pt: 1.5 }}><Stack spacing={2.5}>{children}</Stack></AccordionDetails>
    </Accordion>
  );
}
