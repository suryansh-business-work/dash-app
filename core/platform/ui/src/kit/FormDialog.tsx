import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useId, useState, type FormEvent, type ReactNode } from 'react';
import { FormProblem, FormScope } from '../forms/Form.tsx';
import type { AnyForm } from '../forms/useSchemaForm.ts';
import { t } from '../i18n/texts.ts';
import { ApiError, errorMessage } from '../api.ts';
import { FormDrawer } from '../layout/FormDrawer.tsx';
import { theme } from '../theme.ts';

export type SubmitResult = void | { fields?: Record<string, string> };

type FrameProps = Readonly<{
  title: string;
  /** One line under the title. */
  description?: ReactNode;
  submitLabel?: string;
  /** The label while saving. */
  busyLabel?: string;
  /** A red (destructive) submit button. */
  danger?: boolean;
  maxWidth?: 'xs' | 'sm' | 'md' | 'lg';
  onClose: () => void;
  children: ReactNode;
  disabled?: boolean;
}>;

type Props = FrameProps & ({
  /** The form of `useSchemaForm`: it checks, sends and shows its errors at the fields. */
  form: AnyForm;
  onSubmit?: undefined;
} | {
  form?: undefined;
  /**
   * Called on submit. Throw (an `ApiError` with `fields` puts them on `onFieldErrors`) to keep the dialog open with the
   * message; resolve to close it is the caller's job (`onClose` in the caller's success path).
   */
  onSubmit: () => Promise<SubmitResult> | SubmitResult;
  /** Server field errors (422) for the caller to show under its fields. */
  onFieldErrors?: (fields: Record<string, string>) => void;
});

/**
 * A form that adds or changes something: it opens in a drawer (`FormDrawer`) with its title, fields, an error line,
 * Cancel and a submit button that shows progress. A `danger` one is a question before something is destroyed, so it
 * stays a small dialog. Neither closes while saving.
 */
export function FormDialog(props: Props) {
  if (!props.form) return <PlainDialog {...props} />;
  const { form, ...frame } = props;
  return <FormScope value={form}><DialogFrame {...frame} busy={form.busy} problem={form.problem} submit={form.submit} changed={form.changed} /></FormScope>;
}

function PlainDialog({ onSubmit, onFieldErrors, ...frame }: Extract<Props, { form?: undefined }>) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    // A dialog opened from inside another form: its submit must not reach that form.
    event.stopPropagation();
    if (busy) return;
    setProblem(null);
    setBusy(true);
    try {
      const result = await onSubmit();
      if (result && result.fields && Object.keys(result.fields).length) onFieldErrors?.(result.fields);
    } catch (error) {
      if (error instanceof ApiError && Object.keys(error.fields).length) onFieldErrors?.(error.fields);
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  return <DialogFrame {...frame} busy={busy} problem={problem} submit={submit} />;
}

function DialogFrame({ title, description, submitLabel = t('Save'), busyLabel = t('Saving…'), danger, maxWidth = 'sm', onClose, children, disabled, busy, problem, submit, changed }: FrameProps & Readonly<{ busy: boolean; problem: string | null; submit: (event: FormEvent) => Promise<unknown>; changed?: boolean }>) {
  const fullScreen = useMediaQuery(theme.breakpoints.down('sm'), { noSsr: true });
  const id = useId();
  const content = (
    <Stack spacing={2.5}>
      {description && <Typography variant="body2" color="text.secondary">{description}</Typography>}
      {children}
      <FormProblem problem={problem} />
    </Stack>
  );
  const save = <Button type="submit" variant="contained" color={danger ? 'error' : 'inherit'} disabled={busy || disabled}>{busy ? busyLabel : submitLabel}</Button>;
  if (!danger) {
    return <FormDrawer title={title} width={maxWidth} onClose={onClose} onSubmit={(event) => void submit(event)} busy={busy} changed={changed} actions={save}>{content}</FormDrawer>;
  }
  return (
    <Dialog open onClose={busy ? undefined : onClose} fullWidth maxWidth={maxWidth} fullScreen={fullScreen} aria-labelledby={`${id}-title`}>
      <form onSubmit={(event) => void submit(event)} noValidate>
        <DialogTitle id={`${id}-title`}>{title}</DialogTitle>
        <DialogContent dividers>{content}</DialogContent>
        <DialogActions>
          <Button color="inherit" onClick={onClose} disabled={busy}>{t('Cancel')}</Button>
          {save}
        </DialogActions>
      </form>
    </Dialog>
  );
}
