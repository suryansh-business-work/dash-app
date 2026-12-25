import ErrorOutline from '@mui/icons-material/ErrorOutlineOutlined';
import ExpandMore from '@mui/icons-material/ExpandMore';
import Accordion from '@mui/material/Accordion';
import AccordionDetails from '@mui/material/AccordionDetails';
import AccordionSummary from '@mui/material/AccordionSummary';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { t } from '../i18n/texts.ts';

type Props = Readonly<{
  /** What kind of fields are inside ("Address", "Scheduling"). */
  title?: string;
  /** One line that says what is inside, so people know whether to open it. */
  description?: string;
  defaultExpanded?: boolean;
  children: ReactNode;
}>;

/**
 * The fields a form can be saved without, closed until wanted. Its inputs stay mounted, so their values are kept, and
 * it opens by itself when one of them is wrong.
 */
export function MoreFields({ title = t('More options'), description, defaultExpanded = false, children }: Props) {
  const [open, setOpen] = useState(defaultExpanded);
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
        <Stack sx={{ minWidth: 0 }}>
          <Typography component="span" variant="subtitle2" sx={{ fontWeight: 700 }}>{title}</Typography>
          {description && <Typography component="span" variant="caption" color="text.secondary">{description}</Typography>}
          {bad && <Typography component="span" variant="caption" color="error">{t('Has errors')}</Typography>}
        </Stack>
      </AccordionSummary>
      <AccordionDetails id={`${id}-body`} ref={inside} sx={{ pt: 1.5 }}>{children}</AccordionDetails>
    </Accordion>
  );
}
